//! One forward walk over a file's tokens. Tokens collect into a statement; a
//! statement either opens a block (a definition, a branch) or becomes flow
//! events on the function it sits in. The only state is the open-block stack.

use std::collections::VecDeque;
use crate::expr::{lexeme, Emit};
use crate::facts::{Facts, Import, Symbol, IMPORT_MODULE, IMPORT_STAR, KIND_CLASS, KIND_FUNCTION, KIND_MODULE, VIS_PRIVATE, VIS_PUBLIC};
use crate::json::push_string;
use crate::langs::{Blocks, Imports, Language};
use crate::lexer::{Kind, Lexer, Token};

#[path = "parser/erlang.rs"]
mod erlang;
#[path = "parser/erlang_record.rs"]
pub(crate) mod erlang_record;
#[path = "parser/erlang_tree.rs"]
pub(crate) mod erlang_tree;
#[path = "parser/fortran.rs"]
pub(crate) mod fortran;
#[path = "parser/crystal.rs"]
mod crystal;
#[path = "parser/crystal_record.rs"]
pub(crate) mod crystal_record;
#[path = "parser/crystal_tree.rs"]
pub(crate) mod crystal_tree;
#[path = "parser/d.rs"]
mod d;
#[path = "parser/d_record.rs"]
pub(crate) mod d_record;
#[path = "parser/d_tree.rs"]
pub(crate) mod d_tree;
#[path = "parser/dart.rs"]
mod dart;
#[path = "parser/dart_record.rs"]
pub(crate) mod dart_record;
#[path = "parser/dart_tree.rs"]
pub(crate) mod dart_tree;
#[path = "parser/php.rs"]
mod php;
#[path = "parser/php_record.rs"]
pub(crate) mod php_record;
#[path = "parser/php_tree.rs"]
pub(crate) mod php_tree;
#[path = "parser/powershell.rs"]
mod powershell;
#[path = "parser/powershell_record.rs"]
pub(crate) mod powershell_record;
#[path = "parser/powershell_tree.rs"]
pub(crate) mod powershell_tree;
#[path = "parser/groovy.rs"]
mod groovy;
#[path = "parser/groovy_record.rs"]
pub(crate) mod groovy_record;
#[path = "parser/groovy_tree.rs"]
pub(crate) mod groovy_tree;
#[path = "parser/zig.rs"]
mod zig;
#[path = "parser/zig_record.rs"]
pub(crate) mod zig_record;
#[path = "parser/zig_tree.rs"]
pub(crate) mod zig_tree;
#[path = "parser/solidity.rs"]
mod solidity;
#[path = "parser/solidity_record.rs"]
pub(crate) mod solidity_record;
#[path = "parser/solidity_tree.rs"]
pub(crate) mod solidity_tree;
#[path = "parser/awk.rs"]
mod awk;
#[path = "parser/awk_record.rs"]
pub(crate) mod awk_record;
#[path = "parser/awk_tree.rs"]
pub(crate) mod awk_tree;
#[path = "parser/elm.rs"]
mod elm;
#[path = "parser/elm_tree.rs"]
pub(crate) mod elm_tree;
#[path = "parser/haskell.rs"]
mod haskell;
#[path = "parser/haskell_record.rs"]
pub(crate) mod haskell_record;
#[path = "parser/haskell_tree.rs"]
pub(crate) mod haskell_tree;
#[path = "parser/ruby_record.rs"]
mod ruby_record;
#[path = "parser/julia.rs"]
mod julia;
#[path = "parser/julia_record.rs"]
pub(crate) mod julia_record;
#[path = "parser/julia_tree.rs"]
pub(crate) mod julia_tree;
#[path = "parser/nim.rs"]
mod nim;
#[path = "parser/nim_record.rs"]
pub(crate) mod nim_record;
#[path = "parser/nim_tree.rs"]
pub(crate) mod nim_tree;
#[path = "parser/cobol.rs"]
mod cobol;
#[path = "parser/cobol_record.rs"]
pub(crate) mod cobol_record;
#[path = "parser/cobol_tree.rs"]
pub(crate) mod cobol_tree;
#[path = "parser/lua.rs"]
mod lua;
#[path = "parser/lua_record.rs"]
pub(crate) mod lua_record;
#[path = "parser/lua_tree.rs"]
pub(crate) mod lua_tree;
#[path = "parser/matlab.rs"]
mod matlab;
#[path = "parser/matlab_record.rs"]
pub(crate) mod matlab_record;
#[path = "parser/matlab_tree.rs"]
pub(crate) mod matlab_tree;
#[path = "parser/ocaml.rs"]
mod ocaml;
#[path = "parser/ocaml_record.rs"]
pub(crate) mod ocaml_record;
#[path = "parser/ocaml_tree.rs"]
pub(crate) mod ocaml_tree;
#[path = "parser/perl.rs"]
pub(crate) mod perl;
#[path = "parser/perl_record.rs"]
pub(crate) mod perl_record;
#[path = "parser/perl_tree.rs"]
pub(crate) mod perl_tree;
#[path = "parser/swift.rs"]
mod swift;
#[path = "parser/swift_record.rs"]
pub(crate) mod swift_record;
#[path = "parser/swift_tree.rs"]
pub(crate) mod swift_tree;
#[path = "parser/vbnet.rs"]
pub(crate) mod vbnet;
#[path = "parser/vbnet_record.rs"]
pub(crate) mod vbnet_record;
#[path = "parser/vbnet_tree.rs"]
pub(crate) mod vbnet_tree;
#[path = "parser/r.rs"]
mod r;
#[path = "parser/r_record.rs"]
pub(crate) mod r_record;

const MODIFIERS: [&str; 34] = [
    "export", "default", "public", "private", "protected", "internal", "static", "final", "abstract", "async", "pub",
    "virtual", "override", "inline", "extern", "sealed", "open", "data", "partial", "local", "declare", "readonly",
    "unsafe", "pure", "external", "view", "payable", "friend", "rec", "impure", "elemental", "recursive", "shared", "module",
];
/// The words Kotlin writes in front of a member. `lateinit`, `suspend`,
/// `vararg` and `reified` are not in [`MODIFIERS`], which is the C-family list.
fn is_kotlin_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"public"
            | b"private"
            | b"protected"
            | b"internal"
            | b"abstract"
            | b"final"
            | b"open"
            | b"sealed"
            | b"data"
            | b"value"
            | b"inner"
            | b"override"
            | b"lateinit"
            | b"const"
            | b"suspend"
            | b"inline"
            | b"infix"
            | b"operator"
            | b"tailrec"
            | b"external"
            | b"annotation"
            | b"vararg"
            | b"expect"
            | b"actual"
    )
}
/// A word Java writes in front of a member and binds nothing.
fn java_modifier(word: &str) -> bool {
    matches!(
        word,
        "public" | "private" | "protected" | "static" | "final" | "abstract" | "native" | "synchronized"
            | "transient" | "volatile" | "strictfp" | "default"
    )
}

const CONTROL: [&str; 24] = [
    "if", "elif", "elsif", "elseif", "else", "for", "foreach", "while", "until", "unless", "switch", "match", "try",
    "catch", "except", "finally", "rescue", "ensure", "do", "loop", "when", "with", "select", "repeat",
];
/// Kotlin's own control words. `with (x) { … }` is a call of the standard
/// library there, and `match`, `loop` and `switch` are names like any other.
const KT_CONTROL: [&str; 9] = ["if", "else", "for", "while", "do", "when", "try", "catch", "finally"];
/// Java's own control words. `CONTROL` also carries Python, Ruby and Go words
/// (`select`, `with`, `when`, `match`, `loop`, …), and in Java every one of
/// them is an ordinary method name: read as a header, `select(...)` was never
/// opened as a symbol and its whole body was written on the module
/// (QuantilesAlgorithm's `select`, 8 rows twice over).
const JAVA_CONTROL: [&str; 9] = ["if", "else", "for", "while", "do", "switch", "try", "catch", "finally"];
/// Python's own control words: `when`, `select` and `do` are names there.
const PY_CONTROL: [&str; 10] = ["if", "elif", "else", "for", "while", "try", "except", "finally", "with", "match"];
/// The control words of the C family. `match`, `with`, `select` and `loop` are
/// names there: read as a header, `match(...)` lost its symbol and its body.
const C_CONTROL: [&str; 10] = ["if", "else", "for", "foreach", "while", "do", "switch", "try", "catch", "finally"];
/// A word that continues the branch just closed instead of following it.
const ARMS: [&str; 11] =
    ["else", "elif", "elsif", "elseif", "catch", "except", "finally", "rescue", "ensure", "when", "case"];
const NOT_A_NAME: [&str; 10] = ["return", "sizeof", "new", "function", "throw", "await", "yield", "assert", "print", "defined"];
/// The words of `NOT_A_NAME` Java reserves: `void print(String s) {` and
/// `boolean defined(Object o) {` are methods like any other there.
const JAVA_NOT_A_NAME: [&str; 4] = ["return", "new", "throw", "assert"];
/// A `{` straight after one of these is a value or a destructuring pattern.
const VALUE_FOLLOWS: [&str; 7] = ["return", "import", "export", "const", "let", "var", "type"];
/// Words after which a `{` opens statements even in expression position, where
/// the body reads exactly like a shorthand field list.
/// Words that open a statement in Go. A brace whose first inner word is one of
/// these is a block: `if x == nil { return }`, `for { break }`.
const GO_STATEMENT_OPENERS: [&str; 16] = [
    "break", "case", "const", "continue", "default", "defer", "fallthrough", "for", "go", "goto", "if", "return",
    "select", "switch", "type", "var",
];

const BLOCK_WORDS: [&[u8]; 4] = [b"unsafe", b"async", b"move", b"try"];
/// Tokens a brace's body is read for before it is called a block. A field list
/// is short; a body past this is not a shape worth more lookahead.
const MAX_BRACE_SCAN: usize = 4096;
const SQL_DDL: &[&str] = &["create", "alter", "drop"];
const COLUMN_SKIP: [&str; 15] = [
    "module", "import", "data", "type", "newtype", "class", "instance", "where", "infixl", "infixr", "infix", "deriving",
    "open", "exposing", "port",
];

#[derive(PartialEq, Clone, Copy, Debug)]
enum FrameKind {
    Module,
    Class,
    Function,
    Control,
    Plain,
}

enum SavedStmt {
    /// A statement interrupted by a block, with whether it was inside a
    /// `var`/`let`/`const` declarator list (`Parser::declaring`).
    Expr(Vec<Token>, Vec<u8>, bool),
    /// `window.onerror = function(...) { ... }.bind()`: an assigned function
    /// expression whose enclosing statement may continue past `}`. The flag
    /// is whether it was a `var`/`let`/`const` declarator (see `close_block`).
    Assigned(Vec<Token>, Vec<u8>, bool),
    /// `return function map() { ... }.call(this)`: a function expression that
    /// names itself, inside a statement that may continue past `}`. Unlike
    /// `Assigned`, the symbol keeps its own name, as the CST writes it.
    Named(Vec<Token>, Vec<u8>, bool),
}

struct Frame {
    kind: FrameKind,
    symbol: usize,
    class: String,
    receiver: String,
    /// Column of the statement that opened the frame (indent blocks).
    col: u32,
    /// A statement interrupted by this block: `app.get('/x', (req) => {`.
    saved: Option<SavedStmt>,
    /// The symbol this frame defines, whose end line it sets on closing.
    defines: Option<usize>,
    /// The body of a type declaration: `interface { ... }`, `enum { ... }`.
    /// Its statements are type members and write no fact.
    type_only: bool,
    /// The body of a C# object or collection initialiser: `new Dto { A = 1 }`.
    /// Its `Name = value` statements set members, not variables.
    initialiser: bool,
    /// The body of a C# enum: a comma ends each member.
    enumerators: bool,
}

#[derive(Default)]
struct Head {
    name: String,
    owner: String,
    params: Vec<String>,
    /// Local variables introduced by the function signature itself (e.g. Go
    /// named result parameters `(out []byte, err error)`).
    locals: Vec<String>,
    receiver: String,
    /// Tokens after this index are the body (`def f(x) = x + 1`).
    body: Option<usize>,
    /// Whether `name`/`owner` came from an assignment target rather than the
    /// function's own identifier.
    assigned_name: bool,
}

pub struct Parser<'a> {
    src: &'a [u8],
    lang: &'static Language,
    lexer: Lexer<'a>,
    stmt: Vec<Token>,
    brackets: Vec<u8>,
    frames: Vec<Frame>,
    facts: Facts,
    /// A branch whose block just closed; the next word decides if it goes on.
    closed_branch: bool,
    /// The next `{` belongs to an arm of the open branch.
    rearmed: bool,
    /// The statement being read is a bodyless declaration: nothing followed it
    /// that opens a block, so a `;` or the line ends it.
    bodyless: bool,
    /// Pascal: a header waiting for its `begin`.
    pending: Option<Head>,
    /// Every symbol key already used, so `add_symbol` does not rescan the whole
    /// symbol list per definition. The scan was O(symbols²): 16,000 erlang
    /// functions cost 883 ms against 107 ms for 4,000, and a 1.82 MB OTP test
    /// file 1.28 s against 129 ms for its half.
    taken: std::collections::HashSet<String>,
    /// Next `#n` suffix to try per colliding `base@line` stem, avoiding O(N²)
    /// linear probing when many same-name symbols share one line.
    next_suffix: std::collections::HashMap<String, u32>,
    last_line: u32,
    /// Tokens read past the cursor to decide what a `{` opens, in stream order.
    ahead: VecDeque<Token>,
    /// Inside a `var`/`let`/`const` declarator list: every later top-level
    /// comma ends a declaration too, because the CST writes one event per
    /// declarator even when the list is broken over lines.
    declaring: bool,
    /// Whether an F# `and` at the margin continues a `let`, not a `type`.
    and_defines: bool,
    /// The `{` that just opened was a conditional type's object type
    /// (`typeof X extends { … } ? T : U`), so the `}` closes a type, and the
    /// `? T : U` that follows it is a type too.
    conditional_type_open: bool,
    /// The statement after such a `}` writes no fact: it is the type's tail.
    suppress_event: bool,
    /// The statement ends with its line and not with a `;`, so it is a macro.
    unclosed: bool,
    /// The frame a `typedef struct { … } Name;` body opened, as the stack depth
    /// that frame has. The `}` closes the body and the name after it is the
    /// declarator the C++ grammar files inside the declaration on the header's
    /// line, so the tail writes no event of its own.
    typedef_block: Option<usize>,
    /// Byte offset of each line's first byte, so a symbol's declaration line
    /// can be read back for its visibility modifiers.
    line_starts: Vec<u32>,
    /// Names bound as parameters, receivers or assignment targets in each
    /// symbol: a Go function value in value position that is a local is not a
    /// reference to a function of the same name.
    go_locals: std::collections::HashMap<usize, std::collections::HashSet<String>>,
}

pub fn parse(src: &[u8], lang: &'static Language) -> Facts {
    let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(12));
    let mut line_starts = vec![0u32];
    line_starts.extend(src.iter().enumerate().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| at as u32 + 1));
    let parser = Parser {
        src,
        lang,
        lexer: Lexer::new(src, lang),
        stmt: Vec::with_capacity(64),
        brackets: Vec::with_capacity(8),
        frames: Vec::with_capacity(8),
        facts: Facts { tag: lang.tag.to_string(), ..Facts::default() },
        closed_branch: false,
        rearmed: false,
        bodyless: false,
        pending: None,
        taken: std::collections::HashSet::new(),
        next_suffix: std::collections::HashMap::new(),
        last_line: 1,
        ahead: VecDeque::new(),
        declaring: false,
        and_defines: false,
        conditional_type_open: false,
        suppress_event: false,
        unclosed: false,
        typedef_block: None,
        line_starts,
        go_locals: std::collections::HashMap::new(),
    };
    parser.run()
}


#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceContext {
    Block,
    StructLiteral,
}

impl<'a> Parser<'a> {
    fn text(&self, token: &Token) -> String {
        lexeme(self.src, token, self.lang)
    }

    fn raw<'t>(&self, token: &'t Token) -> &'a [u8] {
        &self.src[token.start as usize..token.end as usize]
    }

    fn is_op(&self, token: &Token, op: &[u8]) -> bool {
        token.kind == Kind::Op && self.raw(token) == op
    }

    fn word_at(&self, toks: &[Token], index: usize) -> Option<String> {
        toks.get(index).filter(|token| token.kind == Kind::Ident).map(|token| self.text(token))
    }

    /// Whether the statement being read is a `var` / `let` / `const` declaration,
    /// possibly behind `export`, `declare` or `default`. Only those statements
    /// keep several bindings behind top-level commas; anywhere else a comma is
    /// the comma operator and belongs to the expression.
    fn declarator_list(&self) -> bool {
        self.declarator_list_in(&self.stmt)
    }

    fn declarator_list_in(&self, stmt: &[Token]) -> bool {
        for token in stmt {
            if token.kind == Kind::Ident {
                return matches!(self.raw(token), b"var" | b"let" | b"const");
            }
            match self.raw(token) {
                b"export" | b"declare" | b"default" => continue,
                _ => return false,
            }
        }
        false
    }

    /// Whether the statement so far is inside a `<...>` type-argument list.
    /// `const cfg = x satisfies Record<string, number>` has a comma at bracket
    /// depth zero - `<` is not a bracket - but it is a type, not a declarator
    /// separator, so the declarator rule must not split there.
    fn inside_type_arguments(&self) -> bool {
        if !matches!(self.lang.tag, "TS" | "TSX") {
            return false;
        }
        let mut depth = 0i32;
        for token in &self.stmt {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"<" | b"<=" => depth += 1,
                // An arrow ends the angle context it is in: `(e: A) => B` is a
                // function type, and its `=>` never closes a type-argument list
                // opened earlier on the line. Counting it as a close made the
                // depth negative, so the `<` of a return type's own list looked
                // unmatched and a declarator split at its comma -
                // `const t = (f: (e: A) => B): C<D, E> => 1` became two
                // statements where the CST reads one arrow with an annotation.
                b"->" | b"=>" => depth = 0,
                b">" | b">=" => depth -= 1,
                _ => {}
            }
        }
        depth > 0
    }

    /// Whether the statement has an unmatched `<` that opens a type-argument
    /// list rather than a comparison. `getRandomValues<` holds the angle against
    /// the name; a less-than is written with space on both sides, and `<=` is
    /// arithmetic on any reading.
    fn open_type_arguments(&self) -> bool {
        if !matches!(self.lang.tag, "TS" | "TSX") {
            return false;
        }
        let mut depth = 0i32;
        let mut open: Option<usize> = None;
        for (index, token) in self.stmt.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"<" => {
                    if depth == 0 {
                        open = Some(index);
                    }
                    depth += 1;
                }
                b">" => depth -= 1,
                b">>" => depth -= 2,
                b">>>" => depth -= 3,
                _ => {}
            }
        }
        if depth <= 0 {
            return false;
        }
        let Some(at) = open else { return false };
        at > 0 && self.stmt[at - 1].kind == Kind::Ident && self.stmt[at - 1].end == self.stmt[at].start
    }

    fn top(&self) -> &Frame {
        self.frames.last().expect("the module frame is never popped")
    }

    /// The next token, from the lookahead buffer before the lexer: a `{` whose
    /// meaning was decided by reading past it must not re-read those tokens
    /// from the lexer, which has already moved on.
    fn next_token(&mut self) -> Token {
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(1));
        self.ahead.pop_front().unwrap_or_else(|| self.lexer.next())
    }

    /// The n-th token past the cursor, filling the buffer from the lexer. `Eof`
    /// repeats, so a peek past the end is the end rather than a longer buffer.
    fn peek_token(&mut self, n: usize) -> Token {
        while self.ahead.len() <= n {
            if self.ahead.back().is_some_and(|token| token.kind == Kind::Eof) {
                return Token { kind: Kind::Eof, start: 0, end: 0, line: self.last_line, col: 0, interp: None };
            }
            let token = self.lexer.next();
            self.ahead.push_back(token);
        }
        self.ahead[n].clone()
    }

    /// The n-th token past the cursor that is not a line break. A struct
    /// literal written over several lines puts a break between its brace and
    /// its first field, so a field key is only visible past them.
    fn peek_word(&mut self, n: usize) -> Token {
        let mut seen = 0;
        let mut at = 0;
        loop {
            let token = self.peek_token(at);
            if token.kind == Kind::Eof {
                return token;
            }
            if token.kind != Kind::Newline {
                if seen == n {
                    return token;
                }
                seen += 1;
            }
            at += 1;
        }
    }

    fn run(mut self) -> Facts {
        self.facts.symbols.push(Symbol { key: "<module>".into(), kind: KIND_MODULE, line: 1, ..Symbol::default() });
        self.frames.push(Frame {
            kind: FrameKind::Module,
            symbol: 0,
            class: String::new(),
            receiver: String::new(),
            col: 0,
            saved: None,
            defines: None,
        type_only: false,
        initialiser: false,
        enumerators: false,
        });
        if self.lang.tag == "F90" {
            self.run_fortran();
        }
        if self.lang.tag == "R" {
            self.run_r();
        }
        if self.lang.tag == "JL" {
            self.run_julia();
            return self.facts;
        }
        if self.lang.tag == "CR" {
            self.run_crystal();
            return self.facts;
        }
        if self.lang.tag == "RB" {
            self.run_ruby();
            return self.facts;
        }
        if self.lang.tag == "VB" {
            self.run_vbnet();
            return self.facts;
        }
        if self.lang.tag == "NIM" {
            self.run_nim();
            return self.facts;
        }
        if self.lang.tag == "ERL" {
            self.run_erlang();
            return self.facts;
        }
        if self.lang.tag == "D" {
            self.run_d();
            return self.facts;
        }
        if self.lang.tag == "ZIG" {
            self.run_zig();
            return self.facts;
        }
        if self.lang.tag == "SOL" {
            self.run_solidity();
            return self.facts;
        }
        if self.lang.tag == "LUA" {
            self.run_lua();
            return self.facts;
        }
        if self.lang.tag == "M" {
            self.run_matlab();
            return self.facts;
        }
        if self.lang.tag == "ML" {
            self.run_ocaml();
            return self.facts;
        }
        if self.lang.tag == "GROOVY" {
            self.run_groovy();
            return self.facts;
        }
        if self.lang.tag == "DART" {
            self.run_dart();
            return self.facts;
        }
        if self.lang.tag == "SWIFT" {
            self.run_swift();
            return self.facts;
        }
        if self.lang.tag == "PS1" {
            self.run_powershell();
            return self.facts;
        }
        if self.lang.tag == "PHP" {
            self.run_php();
            return self.facts;
        }
        if self.lang.tag == "AWK" {
            self.run_awk();
            return self.facts;
        }
        if self.lang.tag == "PL" {
            self.run_perl();
            return self.facts;
        }
        if self.lang.tag == "COBOL" {
            self.run_cobol();
            return self.facts;
        }
        if self.lang.tag == "HS" {
            self.run_haskell();
            return self.facts;
        }
        if self.lang.tag == "ELM" {
            self.run_elm();
            return self.facts;
        }
        loop {
            let token = self.next_token();
            self.last_line = token.line;
            match token.kind {
                Kind::Eof => break,
                Kind::Newline => self.on_newline(),
                Kind::Directive => self.directive(&token),
                Kind::Op => self.on_op(token),
                _ => {
                    if self.objc_pragma_alone() {
                        self.end_statement();
                    }
                    self.settle_branch(Some(&token));
                    // `if constexpr (small<T>)` tests like any `if`.
                    if self.lang.tag == "CPP"
                        && self.raw(&token) == b"constexpr"
                        && self.stmt.last().is_some_and(|last| self.raw(last) == b"if")
                    {
                        continue;
                    }
                    self.stmt.push(token);
                }
            }
        }
        self.declaring = false;
        self.end_statement();
        self.settle_branch(None);
        while self.frames.len() > 1 {
            self.pop_frame();
        }
        self.facts.symbols[0].end_line = self.last_line;
        self.facts.lines = self.last_line;
        self.facts
    }

    fn uses_braces(&self) -> bool {
        self.lang.blocks == Blocks::Brace
    }

    fn next_line_start(&self, end: usize) -> Option<usize> {
        let mut at = end;
        let mut saw_newline = false;
        let has_block = self.lang.block_comments.iter().any(|&(open, _)| open == "/*");
        loop {
            while at < self.src.len() && matches!(self.src[at], b' ' | b'\t' | b'\r') {
                at += 1;
            }
            if self.src.get(at) == Some(&b'\n') {
                saw_newline = true;
                at += 1;
                continue;
            }
            if self.src.get(at..at + 2) == Some(b"//") {
                while at < self.src.len() && self.src[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            if has_block && self.src.get(at..at + 2) == Some(b"/*") {
                at += 2;
                while at < self.src.len() && self.src.get(at..at + 2) != Some(b"*/") {
                    if self.src[at] == b'\n' {
                        saw_newline = true;
                    }
                    at += 1;
                }
                if self.src.get(at..at + 2) == Some(b"*/") {
                    at += 2;
                }
                continue;
            }
            break;
        }
        saw_newline.then_some(at)
    }

    /// Whether the next bytes after `end` are a member access that begins a
    /// new line, ignoring spaces and tabs: `.name` or `?.name`.
    fn next_is_member_access(&self, end: usize) -> bool {
        let Some(at) = self.next_line_start(end) else { return false };
        matches!(self.src.get(at), Some(b'.')) || self.src.get(at..at + 2) == Some(b"?.")
    }

    /// Whether the next line begins with `?`, `:` or a binary operator — the
    /// continuation of a multi-line expression, never the start of a statement.
    fn next_starts_with_ternary(&self, end: usize) -> bool {
        let Some(at) = self.next_line_start(end) else { return false };
        // `in` and `instanceof` are binary operators: a line that starts with
        // one continues the expression above. `index` is a name, not the
        // operator, so the word has to end at the boundary.
        let word = |w: &[u8]| {
            self.src.get(at..at + w.len()) == Some(w)
                && self.src.get(at + w.len()).is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_' && *c != b'$')
        };
        if word(b"in") || word(b"instanceof") {
            return true;
        }
        // A comma opens the next element of a multi-line list or the next
        // operand of the comma operator; no JS statement begins with one.
        matches!(self.src.get(at), Some(b'?') | Some(b':') | Some(b'>') | Some(b','))
            || matches!(
                self.src.get(at..at + 2),
                Some(
                    b"||" | b"&&" | b"??" | b"==" | b"!=" | b"<=" | b"<<" | b"**"
                        | b"* " | b"+ " | b"- " | b"/ " | b"% " | b"| " | b"& " | b"^ " | b"< "
                )
            )
    }

    /// Whether the next line begins with `{`, the body of a function expression
    /// whose head was written on the line above.
    fn next_starts_with_brace(&self, end: usize) -> bool {
        let Some(at) = self.next_line_start(end) else { return false };
        self.src.get(at) == Some(&b'{')
    }

    /// Whether the next non-directive line begins with an identifier or keyword
    /// (first return) and whether a blank line or `#...` preprocessor directive
    /// separates it from `end` (second return).
    fn next_starts_with_name_and_break(&self, end: usize) -> (bool, bool) {
        let mut at = end;
        let mut newlines = 0usize;
        let mut separated = false;
        loop {
            while at < self.src.len() {
                match self.src[at] {
                    b'\n' => {
                        newlines += 1;
                        if newlines >= 2 {
                            separated = true;
                        }
                        at += 1;
                    }
                    b' ' | b'\t' | b'\r' => at += 1,
                    b'/' if self.src.get(at + 1) == Some(&b'/') => {
                        newlines = 0;
                        at += 2;
                        while at < self.src.len() && self.src[at] != b'\n' {
                            at += 1;
                        }
                    }
                    b'/' if self.src.get(at + 1) == Some(&b'*') => {
                        newlines = 0;
                        at += 2;
                        while at + 1 < self.src.len()
                            && !(self.src[at] == b'*' && self.src[at + 1] == b'/')
                        {
                            at += 1;
                        }
                        if at + 1 < self.src.len() {
                            at += 2;
                        }
                    }
                    _ => break,
                }
            }
            if self.src.get(at) == Some(&b'#') {
                separated = true;
                newlines = 0;
                loop {
                    while at < self.src.len() && self.src[at] != b'\n' {
                        at += 1;
                    }
                    let mut back = at;
                    while back > 0 && self.src[back - 1] == b'\r' {
                        back -= 1;
                    }
                    if back > 0 && self.src[back - 1] == b'\\' && at < self.src.len() {
                        at += 1;
                        continue;
                    }
                    break;
                }
                continue;
            }
            break;
        }
        let is_name = self.src.get(at).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_');
        (is_name, separated)
    }

    /// Whether the open statement is a semicolon-less C/C++ macro statement:
    /// `NAME(...)`, `[PREFIX ...] NAME(...)`, or — when separated from the next
    /// top-level declaration by a blank line or `#...` directive — a standalone
    /// `MACRO_NAME` (`COMPILER_WARNING_PUSH`, `_LIBCPP_BEGIN_NAMESPACE_STD`) or
    /// lowercase macro call (`libm_alias_finite(...)`, `hidden_proto(...)`).
    fn macro_call_statement(&self, separated: bool) -> bool {
        let is_all_caps = |raw: &[u8]| {
            !raw.is_empty() && raw.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
        };
        let at_top_level = !matches!(
            self.frames.last().map(|f| &f.kind),
            Some(FrameKind::Function | FrameKind::Control | FrameKind::Class)
        );
        if self.stmt.len() == 1 {
            let head = &self.stmt[0];
            let name = self.raw(head);
            return separated
                && at_top_level
                && head.kind == Kind::Ident
                && name.contains(&b'_')
                && name.iter().any(|b| b.is_ascii_uppercase())
                && is_all_caps(name);
        }
        let Some(open_at) = self.stmt.iter().position(|tok| self.is_op(tok, b"(")) else {
            return false;
        };
        if open_at == 0 || !self.stmt[..open_at].iter().all(|tok| tok.kind == Kind::Ident) {
            return false;
        }
        let head_ok = if open_at == 1 {
            let name = self.raw(&self.stmt[0]);
            let end = self.stmt.last().map_or(0, |last| last.end as usize);
            is_all_caps(name)
                // `make_op(and, &)` above `make_op(or, |)`: a file calls nothing.
                || at_top_level && self.next_starts_with_word(end, name)
                || (separated
                    && at_top_level
                    && !matches!(
                        name,
                        b"if"
                            | b"for"
                            | b"while"
                            | b"switch"
                            | b"catch"
                            | b"return"
                            | b"sizeof"
                            | b"typeof"
                            | b"__typeof"
                            | b"__typeof__"
                            | b"alignas"
                            | b"_Alignas"
                            | b"__attribute__"
                            | b"__attribute"
                            | b"__declspec"
                            | b"decltype"
                    ))
        } else {
            self.stmt[..open_at].iter().all(|tok| {
                let raw = self.raw(tok);
                raw.iter().any(|b| b.is_ascii_uppercase()) && is_all_caps(raw)
            })
        };
        if !head_ok {
            return false;
        }
        let mut depth = 0;
        for (at, token) in self.stmt.iter().enumerate().skip(open_at) {
            match self.raw(token) {
                b"(" => depth += 1,
                b")" => {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1 == self.stmt.len();
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Whether the next line begins with `word` as a standalone identifier.
    fn next_starts_with_word(&self, end: usize, word: &[u8]) -> bool {
        let Some(at) = self.next_line_start(end) else { return false };
        self.src.get(at..at + word.len()) == Some(word)
            && !self
                .src
                .get(at + word.len())
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    }

    /// How many `<` the open statement has not closed outside `(...)`/`[...]`/`{...}`.
    /// A type-parameter or type-argument list is the only reason TS leaves one
    /// open across a line; ignoring grouped `<`/`>` keeps default-parameter
    /// comparisons like `function f(x = a < b) {` from looking like a type list.
    fn angle_depth(&self) -> i32 {
        let mut depth = 0;
        let mut group = 0i32;
        for token in &self.stmt {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => group += 1,
                b")" | b"]" | b"}" if group > 0 => group -= 1,
                b"<" if group == 0 => depth += 1,
                b">" if group == 0 => depth -= 1,
                b">>" if group == 0 => depth -= 2,
                _ => {}
            }
        }
        depth
    }

    fn on_newline(&mut self) {
        if !self.brackets.is_empty() || self.stmt.is_empty() {
            return;
        }
        if self.lang.tag == "OBJC" && self.is_op(&self.stmt[0], b"@") {
            if !self.objc_directive_goes_on() {
                self.stmt.clear();
            }
            return;
        }
        if self.lang.tag == "OBJC" && self.stmt.len() >= 2 && self.is_op(&self.stmt[1], b"@") {
            self.stmt.clear();
            return;
        }
        // `NS_ASSUME_NONNULL_BEGIN`, `SENTRY_NO_INIT`: a bare all-caps macro
        // on its own line in Objective-C expands to declarations or pragmas
        // and ends at the newline instead of fusing with the next declaration.
        if self.lang.tag == "OBJC" && self.stmt.len() == 1 {
            let raw = self.raw(&self.stmt[0]);
            if raw.len() > 1 && raw.iter().all(|&byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_') {
                self.stmt.clear();
                return;
            }
        }
        // `JSON_NAMESPACE_BEGIN` on its own line expands to whole declarations,
        // or to a specifier of the one below. It names nothing in either case.
        if let ([word], true) = (&self.stmt[..], self.cpp_declares()) {
            let raw = self.raw(word);
            if raw.len() > 1 && raw.iter().all(|&byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_') {
                self.stmt.clear();
                return;
            }
        }
        // `VALIDATE_THREAD_LOCAL_TYPE(T)` on its own line, then `T value;`: a
        // C macro call whose expansion ends in `;` needs no `;` of its own.
        // Kept open, the next line's declaration was folded into the call's
        // value and written on the call's line, one line early.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") {
            let (next_is_name, separated) = self
                .stmt
                .last()
                .map_or((false, false), |last| self.next_starts_with_name_and_break(last.end as usize));
            if next_is_name && self.macro_call_statement(separated) {
                self.declaring = false;
                if !self.frames.iter().any(|frame| frame.kind == FrameKind::Function) {
                    self.brackets.clear();
                    self.stmt.clear();
                } else {
                    self.unclosed = true;
                    self.end_statement();
                }
                return;
            }
        }
        if self.lang.semicolons {
            return;
        }
        // `import kotlin.test.*` above a declaration: a star import is a whole
        // declaration, and the newline ends it. Continuing it (a trailing `*`
        // reads as an operator) folded the next declaration into the import
        // statement, which cost a class its symbol and made a primary
        // constructor or supertype a function.
        if self.lang.tag == "KT"
            && self.word_at(&self.stmt, 0).as_deref() == Some("import")
            && self.stmt.last().is_some_and(|last| self.raw(last) == b"*")
        {
            self.declaring = false;
            self.end_statement();
            return;
        }
        // `String(name)` ends a line and `.replace(…)` begins the next: a
        // statement cannot start with a member access, so the newline is
        // inside the expression. Splitting there gave the continuation its own
        // event, which the CST (rightly) writes once on the line the statement
        // starts, and the guard could not pair them — 160 JS files.
        if let Some(last) = self.stmt.last() {
            if self.next_is_member_access(last.end as usize) {
                return;
            }
            // `Pattern.UNIX_LINES or` newline `Pattern.CASE_INSENSITIVE or` newline
            // `Pattern.COMMENTS`: a binary operator at the end of a line means the
            // expression continues, and the CST keeps it one statement. Ended at the
            // break, the lexer invented one name per continuation line - 93 of the
            // 158 remaining kotlin rows are this shape.
            if self.lang.tag == "KT"
                && self.word_at(&self.stmt, 0).as_deref() != Some("import")
                && self.kotlin_trailing_operator(last)
            {
                return;
            }
            // A ternary written over three lines puts `?` and `:` at the start
            // of the continuation lines. A statement cannot begin with either,
            // so the newline is inside the expression: the CST writes one value
            // on the line the statement starts and the split lost it.
            if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && self.next_starts_with_ternary(last.end as usize)
            {
                return;
            }
            // Elixir multi-line `def`/`defp`/`defmacro` headers may break before
            // `when` guards, after `and`/`or` inside a guard, or before `do`/`do:`.
            // Keeping the header whole lets `end_family_statement` distinguish
            // bodyless default-argument heads (`def f(x \\ [])`) from `do ... end`
            // and `, do:` definitions.
            if self.lang.tag == "EX"
                && self.has_def_word(&self.stmt)
                && self.raw(last) != b"do"
                && !self.stmt.windows(2).any(|p| self.raw(&p[0]) == b"do" && self.is_op(&p[1], b":"))
                && (self.next_starts_with_word(last.end as usize, b"when")
                    || self.next_starts_with_word(last.end as usize, b"do")
                    || (self.stmt.iter().any(|t| t.kind == Kind::Ident && self.raw(t) == b"when")
                        && last.kind == Kind::Ident
                        && matches!(self.raw(last), b"and" | b"or")))
            {
                return;
            }
            // `getRandomValues<` newline `T extends` newline `| Int8Array,`
            // newline `>(buffer: T): T;` is one member signature: the
            // type-parameter list spans the breaks and ends at its own `>`.
            // Ended at the first break, each line became an expression the CST
            // never writes - the first one an `x` merge of the name, `T` and
            // `extends`.
            if self.open_type_arguments() {
                return;
            }
            // `var result,` newline `index = -1,`: a declarator list broken over
            // lines is one declaration to the CST only up to each comma — it
            // writes one event per declarator, so the lexer's single statement
            // blamed the first line for the names of the next.
            // `this.x = function()` newline `{ ... }`: the body of a function
            // expression written with the brace on the next line belongs to the
            // assignment. Ending the statement here wrote `a self.x 0` and left
            // the body in the enclosing symbol, which the CST never does.
            // `typeof globalThis extends` newline `{ onmessage: any; … } ? T : U`:
            // the object type of a conditional type opens on the next line, and
            // ending the statement here made that brace a block whose members
            // became statements the CST never writes.
            if matches!(self.lang.tag, "TS" | "TSX")
                && last.kind == Kind::Ident
                && self.raw(last) == b"extends"
                && self.stmt.iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"typeof")
                && self.next_starts_with_brace(last.end as usize)
            {
                return;
            }
            if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && self.is_op(&last, b")")
                && self.stmt.iter().any(|token| {
                    token.kind == Kind::Ident && self.raw(token) == b"function"
                })
                && self.next_starts_with_brace(last.end as usize)
            {
                return;
            }
            // `class X(...) :` newline `Super(...)` or `fun f():` newline `T`:
            // a heritage or return-type clause cannot end at the colon, so the
            // newline is inside the declaration. Also `fun f()` newline `= e`:
            // a leading `=` continues the declaration rather than starting a
            // statement.
            if self.lang.tag == "KT"
                && ((self.is_op(last, b":")
                    && self.stmt.iter().any(|token| {
                        token.kind == Kind::Ident
                            && matches!(self.raw(token), b"class" | b"interface" | b"object" | b"fun" | b"val" | b"var")
                    }))
                    || self.next_line_start(last.end as usize).is_some_and(|at| {
                        self.src.get(at) == Some(&b'=') && self.src.get(at + 1) != Some(&b'=')
                    }))
            {
                return;
            }
            // `fun <T, E> get(point: E): List<T>` newline `where T : Any, E : Base`:
            // the bounds of the type parameters close the head they belong to.
            if self.lang.tag == "KT" && self.kotlin_declares_only(&self.stmt) && self.next_starts_with_word(last.end as usize, b"where") {
                return;
            }
            // `typealias F =` newline `suspend context(A, B)` newline
            // `Route.() -> Unit`, `val m: Map<` newline `K, () -> V` newline
            // `> = f()`: neither a context list nor an open list of type
            // arguments ends a type.
            if self.lang.tag == "KT"
                && self.kotlin_declares_only(&self.stmt)
                && (self.kotlin_context_ends(&self.stmt)
                    || (self.angle_depth() > 0 && !self.stmt.iter().any(|token| self.is_op(token, b"="))))
            {
                return;
            }
            // `domainObjectSet(Action::class.java)` newline `as DomainObjectSet<Action>`.
            if self.lang.tag == "KT" && self.next_starts_with_word(last.end as usize, b"as") {
                return;
            }
            // `internal constructor` newline `(...) : Iterable<Char> {`: the
            // parameter list on the next line belongs to the constructor header.
            // Ending here turned `(...) : Iterable<Char>` into a standalone
            // value expression statement that the CST never writes.
            if self.lang.tag == "KT"
                && last.kind == Kind::Ident
                && self.raw(last) == b"constructor"
                && self.next_line_start(last.end as usize).is_some_and(|at| self.src.get(at) == Some(&b'('))
            {
                return;
            }
            // `interface I :` newline `@Suppress("DEPRECATION")` newline `Base,`:
            // an annotation in a supertype list prefixes the type on the next
            // line. Ended there, the type became a statement of its own.
            if self.lang.tag == "KT"
                && self
                    .stmt
                    .iter()
                    .any(|token| token.kind == Kind::Ident && matches!(self.raw(token), b"class" | b"interface" | b"object"))
                && self
                    .stmt
                    .iter()
                    .rposition(|token| self.is_op(token, b"@"))
                    .filter(|&at| at > 0 && matches!(self.raw(&self.stmt[at - 1]), b":" | b","))
                    .is_some_and(|at| self.kotlin_annotation_alone(&self.stmt[at..]))
            {
                return;
            }
            // `fun f() =` newline `@Suppress("UNCHECKED_CAST")` newline
            // `aggregate { ... }`: an annotation on the RHS of `=` prefixes the
            // expression on the next line, never ending the declaration.
            if self.lang.tag == "KT"
                && self
                    .top_level_assign(&self.stmt)
                    .is_some_and(|eq| self.kotlin_annotation_alone(&self.stmt[eq + 1..]))
            {
                return;
            }
            // `def tryAdvance(c: Int): Boolean =` newline `if (i <= 0) false`
            // newline `else {`: the `if` is the body of the definition and the
            // `else` block belongs to it. Ending at the first break closed the
            // function on the `if` line, and the block's statements were filed
            // under the enclosing symbol the CST never writes them to.
            if self.lang.tag == "SCALA"
                && self.next_starts_with_word(last.end as usize, b"else")
                && self.function_head(&self.stmt, false).is_some_and(|head| head.body.is_some())
            {
                return;
            }
            // `class Foo[...](...)` newline `extends Bar` / `with Baz` / `{`:
            // keep a multiline Scala class/trait/object header intact until its
            // body opens, and keep a curried `def f(...)\n (implicit ...)` header
            // intact across parameter lists.
            if self.lang.tag == "SCALA"
                && self.class_head(&self.stmt).is_some()
                && (self.next_starts_with_brace(last.end as usize)
                    || self.next_starts_with_word(last.end as usize, b"extends")
                    || self.next_starts_with_word(last.end as usize, b"with"))
            {
                return;
            }
            if self.lang.tag == "SCALA"
                && !self.stmt.iter().any(|t| self.is_op(t, b"="))
                && self.stmt.iter().any(|t| t.kind == Kind::Ident && self.raw(t) == b"def")
                && (self.is_op(last, b")") || self.is_op(last, b"]"))
                && self.next_line_start(last.end as usize).is_some_and(|at| self.src.get(at) == Some(&b'('))
            {
                return;
            }
            // `interface A extends B` newline `{` or `interface A<T>` newline
            // `extends B`: the header of a type declaration spans the line
            // break; ending here leaves `{` in `<module>` and turns its type
            // members into statements the CST never writes.
            if matches!(self.lang.tag, "TS" | "TSX")
                && self.type_declaration(&self.stmt)
                && (self.next_starts_with_brace(last.end as usize)
                    || self.next_starts_with_word(last.end as usize, b"extends")
                    // `export interface X<T> extends` ends the line with the
                    // keyword itself and the base type is on the next line. A
                    // heritage clause cannot end there, so the newline is
                    // inside the header: ended here, the continuation read as a
                    // value and the body it opens wrote type members as
                    // statements the CST never writes.
                    || (last.kind == Kind::Ident && self.raw(last) == b"extends")
                    // `export interface encodeKeys<` newline `  S extends Top & {…},`
                    // newline `> extends`: the type-parameter list of a type
                    // declaration spans lines, and a fragment of it is not a
                    // statement — read as one it wrote a value the CST never
                    // writes.
                    || self.angle_depth() > 0)
            {
                return;
            }
        }
        // `x = a ? // a comment` newline `b : c`: a trailing `?` in JS/TS
        // begins a ternary branch (or `??`), never ends a statement. Ending
        // here split the first branch out and orphaned the following `:`.
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
            && self.stmt.last().is_some_and(|last| self.is_op(last, b"?"))
        {
            return;
        }
        // `x = a ? b : // a comment` newline `c[0];`: the line ends with the
        // ternary's colon, so the next line continues the statement. Ending it
        // here gave the continuation its own event on the wrong line.
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
            && self.stmt.last().is_some_and(|last| self.is_op(last, b":"))
            && self.stmt.iter().any(|token| self.is_op(token, b"?"))
        {
            return;
        }
        if let Some(last) = self.stmt.last() {
            // `as Class<T>` / `List<Map<K, V>>`: a closing type-argument `>`
            // attached to the preceding token ends the expression rather than
            // continuing onto the next line like a binary comparison `a >`.
            let kotlin_closing_angle = self.lang.tag == "KT"
                && matches!(self.raw(last), b">" | b">>")
                && self.stmt.len() >= 2
                && self.stmt[self.stmt.len() - 2].end == last.start;
            // Elixir `case`/`cond`/`fn`/`receive` clause heads end with `->` on
            // their own line, bitstrings close with `>>`, and operator atoms
            // (`:==`, `:+`, `:<>`) are values, not trailing binary operators.
            let elixir_op_atom = self.lang.tag == "EX"
                && self.stmt.len() >= 2
                && self.is_op(&self.stmt[self.stmt.len() - 2], b":")
                && self.stmt[self.stmt.len() - 2].end == last.start;
            let elixir_non_cont = self.lang.tag == "EX"
                && (self.is_op(last, b"->") || self.is_op(last, b">>") || elixir_op_atom);
            // Scala symbolic member references (`scala.collection.immutable.::`,
            // `scala.collection.+:`, `scala.collection.:+`) end with an operator
            // immediately following `.`, which is a value, not a trailing binary
            // operator continuing onto the next line.
            let scala_member_op = self.lang.tag == "SCALA"
                && last.kind == Kind::Op
                && ((self.stmt.len() >= 2
                    && self.is_op(&self.stmt[self.stmt.len() - 2], b".")
                    && self.stmt[self.stmt.len() - 2].end == last.start)
                    || (self.stmt.len() >= 3
                        && self.is_op(&self.stmt[self.stmt.len() - 3], b".")
                        && self.stmt[self.stmt.len() - 3].end == self.stmt[self.stmt.len() - 2].start
                        && self.stmt[self.stmt.len() - 2].end == last.start));
            let continues = self.lang.operator_continues
                && last.kind == Kind::Op
                && !kotlin_closing_angle
                && !elixir_non_cont
                && !scala_member_op
                && !matches!(self.raw(last), b")" | b"]" | b"}" | b":" | b"++" | b"--" | b"=" | b"!" | b"?");
            let trailing_equal = self.lang.blocks != Blocks::Indent && self.lang.tag != "SH" && last.kind == Kind::Op && self.raw(last) == b"=";
            let trailing_nullish = self.stmt.len() >= 2
                && self.is_op(&self.stmt[self.stmt.len() - 1], b"?")
                && self.is_op(&self.stmt[self.stmt.len() - 2], b"?");
            let trailing_ternary = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && self.is_op(last, b"?");
            // Elixir boolean operators `and` / `or` continue onto the next line,
            // so `if a and\n for not in xs do` stays one header instead of
            // opening a second block for a parameter named `for`.
            let elixir_word_cont = self.lang.tag == "EX"
                && last.kind == Kind::Ident
                && matches!(self.raw(last), b"and" | b"or");
            // `func` newline `swap(x, y int) {`: Go ends a line behind a name or
            // a value, and none of these words is one.
            let go_word_cont = self.lang.tag == "GO"
                && last.kind == Kind::Ident
                && matches!(self.raw(last), b"func" | b"var" | b"const" | b"type" | b"map" | b"chan" | b"struct" | b"interface" | b"go" | b"defer" | b"range" | b"case");
            if continues || trailing_equal || trailing_nullish || trailing_ternary || elixir_word_cont || go_word_cont {
                return;
            }
        }
        self.declaring = false;
        self.end_statement();
    }

    /// Whether the statement being read is a Go control header, whose clauses
    /// a `;` separates: `for i := 0; i < n; i++ {`, `if err := f(); err != nil {`,
    /// `else if err := f(); err != nil {`.
    fn go_header_open(&self) -> bool {
        self.go_header(&self.stmt)
    }

    /// Whether `toks` start a Go control header.
    fn go_header(&self, toks: &[Token]) -> bool {
        self.lang.tag == "GO"
            && (self.word_at(toks, 0).as_deref().is_some_and(|word| matches!(word, "for" | "if" | "switch" | "select"))
                || (self.word_at(toks, 0).as_deref() == Some("else") && self.word_at(toks, 1).as_deref() == Some("if")))
    }

    /// Whether the Go statement in hand ends in the type of a composite
    /// literal: `[]string`, `map[string]types.UID`, `map[string]func(g *gen)`.
    /// The brackets stand where an operand does; behind a value they index it,
    /// and behind a parameter list they are a result.
    fn go_literal_type_ends(&self) -> bool {
        let toks = &self.stmt;
        let word = |at: usize| toks.get(at).filter(|token| token.kind == Kind::Ident).map(|token| self.raw(token));
        let Some(mut at) = self.go_signature_start(toks).or_else(|| {
            let mut at = toks.len().checked_sub(1).filter(|&at| word(at).is_some())?;
            while at >= 2 && self.is_op(&toks[at - 1], b".") && word(at - 2).is_some() {
                at -= 2;
            }
            Some(at)
        }) else {
            return false;
        };
        let mut typed = false;
        loop {
            while at > 0 && self.is_op(&toks[at - 1], b"*") {
                at -= 1;
            }
            if at == 0 || !self.is_op(&toks[at - 1], b"]") {
                break;
            }
            let Some(open) = self.go_group_open(toks, at - 1) else { return false };
            typed = true;
            at = if open > 0 && word(open - 1) == Some(b"map") { open - 1 } else { open };
        }
        typed
            && at.checked_sub(1).is_some_and(|before| match word(before) {
                Some(word) => matches!(word, b"range" | b"return" | b"if" | b"switch" | b"case"),
                None => toks[before].kind == Kind::Op && !matches!(self.raw(&toks[before]), b")" | b"]" | b"}"),
            })
    }

    /// Whether the Go statement in hand ends in `struct` or `interface`, whose
    /// brace opens the fields of the type.
    fn go_type_word_ends(&self) -> bool {
        self.stmt.last().is_some_and(|last| last.kind == Kind::Ident && matches!(self.raw(last), b"struct" | b"interface"))
    }

    /// Where the Go `func` stands whose parameters or results end `toks`.
    fn go_signature_start(&self, toks: &[Token]) -> Option<usize> {
        let mut at = toks.len();
        while at > 0 {
            at -= 1;
            let token = &toks[at];
            match self.raw(token) {
                b"func" if token.kind == Kind::Ident => return Some(at),
                b")" | b"]" => at = self.go_group_open(toks, at)?,
                b"}" => {
                    let open = self.go_group_open(toks, at)?;
                    if open > 0
                        && toks[open - 1].kind == Kind::Ident
                        && matches!(self.raw(&toks[open - 1]), b"struct" | b"interface")
                    {
                        at = open;
                    } else {
                        return None;
                    }
                }
                b"." | b"*" | b"<-" => {}
                _ if token.kind == Kind::Ident => {}
                _ => return None,
            }
        }
        None
    }

    /// The opening bracket that the one at `close` of `toks` ends.
    fn go_group_open(&self, toks: &[Token], close: usize) -> Option<usize> {
        let mut depth = 0i32;
        for at in (0..=close).rev().filter(|&at| toks[at].kind == Kind::Op) {
            match self.raw(&toks[at]) {
                b")" | b"]" | b"}" => depth += 1,
                b"(" | b"[" | b"{" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// `_Pragma("…")` is a statement of its own: no `;` follows it, and what
    /// stands behind it is the next declaration.
    fn objc_pragma_alone(&self) -> bool {
        self.lang.tag == "OBJC"
            && self.stmt.len() == 4
            && self.raw(&self.stmt[0]) == b"_Pragma"
            && self.is_op(&self.stmt[1], b"(")
            && self.is_op(&self.stmt[3], b")")
    }

    /// `operator==`, `operator()`, `operator[]`: the sign belongs to the name of
    /// a C++ operator. Whether `token` was read as a part of it.
    fn cpp_operator_sign(&mut self, token: &Token) -> bool {
        let Some(last) = self.stmt.last().filter(|last| matches!(self.lang.tag, "CPP" | "OBJC") && last.kind == Kind::Ident) else {
            return false;
        };
        // Outside C++ `operator` is an ordinary name: only signs that touch it
        // and end in front of the parameters are a part of it.
        if self.lang.tag == "OBJC" {
            let Some(name) = self.src[last.start as usize..].strip_prefix(b"operator") else { return false };
            let signs = if name.starts_with(b"()") { 2 } else { name.iter().take_while(|byte| b"=!<>+-*/%&|^~[]".contains(byte)).count() };
            let called = name[signs..].iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'(');
            if !called || token.end as usize > last.start as usize + b"operator".len() + signs {
                return false;
            }
        }
        let Some(sign) = self.raw(last).strip_prefix(b"operator") else { return false };
        let next = self.raw(token);
        let joins = match sign.trim_ascii() {
            b"" => next != b";" && next != b")" && next != b"::",
            b"(" => next == b")",
            b"[" => next == b"]",
            b"<=" => next == b">",
            b"->" => next == b"*",
            _ => false,
        };
        if joins {
            let end = token.end;
            self.stmt.last_mut().expect("the name is there").end = end;
        }
        joins
    }

    fn on_op(&mut self, token: Token) {
        if self.cpp_operator_sign(&token) {
            return;
        }
        let raw = self.raw(&token);
        if raw.len() != 1 {
            if self.lang.tag == "KT" && raw == b"->" && self.brackets.is_empty() && self.kotlin_arrow_head() {
                self.stmt.clear();
                return;
            }
            self.stmt.push(token);
            if self.lang.tag == "CPP" && raw == b">>" {
                self.cpp_template_header();
            }
            return;
        }
        // `private:`, `public slots:`: a label opens no statement, and what
        // follows it in the class stands alone.
        if raw[0] == b':' && self.lang.tag == "CPP" && self.stmt.len() <= 2 {
            let label = self.stmt.first().map_or(&b""[..], |first| self.raw(first));
            // `PRIVATE_UNLESS_TESTED:`: a class holds no other label.
            let alone = self.stmt.len() == 1 && self.top().kind == FrameKind::Class;
            if alone || matches!(label, b"public" | b"protected" | b"private" | b"signals" | b"Q_SIGNALS") {
                self.stmt.clear();
                return;
            }
        }
        // `NS_ASSUME_NONNULL_BEGIN` on its own line, then `@interface …`: an
        // Objective-C keyword never continues the statement before it, so the
        // newline in front of it ends that statement. Merged, the one-pass
        // reader wrote a single value for two lines - the macro and the whole
        // interface header - which no CST record can pair.
        if raw[0] == b'@'
            && self.lang.tag == "OBJC"
            && self.brackets.is_empty()
            && self.stmt.last().is_some_and(|last| last.line < token.line)
        {
            self.end_statement();
        }
        // `SU_EXPORT @interface A`: the macro belongs to the class.
        if raw[0] == b'@'
            && self.lang.tag == "OBJC"
            && !self.stmt.is_empty()
            && self.stmt.iter().all(|token| token.kind == Kind::Ident)
        {
            let next = self.peek_word(0);
            if matches!(self.raw(&next), b"interface" | b"protocol" | b"implementation" | b"class") {
                self.stmt.clear();
            }
        }
        // `MACRO_OF_THE_CLASS` on its own line, then `- (void)run`: a method
        // goes on with nothing either.
        if (raw[0] == b'-' || raw[0] == b'+')
            && self.stmt.last().is_some_and(|last| last.line < token.line)
            && self.objc_method_head(std::slice::from_ref(&token))
        {
            self.end_statement();
        }
        // `@try {`, `@synchronized (lock) {`: the sign only marks the keyword.
        if raw[0] == b'@' && self.lang.tag == "OBJC" && self.stmt.is_empty() {
            let next = self.peek_word(0);
            if matches!(self.raw(&next), b"try" | b"catch" | b"finally" | b"throw" | b"synchronized" | b"autoreleasepool") {
                return;
            }
        }
        match raw[0] {
            b'(' | b'[' => {
                self.brackets.push(raw[0]);
                self.stmt.push(token);
            }
            b')' | b']' => {
                let open = if raw[0] == b')' { b'(' } else { b'[' };
                if let Some(at) = self.brackets.iter().rposition(|byte| *byte == open) {
                    self.brackets.truncate(at);
                }
                self.stmt.push(token);
            }
            b'{' => self.on_open_brace(token),
            b'}' => self.on_close_brace(token),
            // Go writes a control header without parentheses - `for i := 0;
            // i < n; i++ {`, `if err := f(); err != nil {` - so a `;` inside
            // one separates clauses and is not a statement end. Ending the
            // statement there wrote the init as an event of its own and left
            // the body brace to be read as a composite literal, which folded
            // every statement of the body into one value.
            // `- (id)value; { … }`: the `;` in front of a method's body ends
            // nothing.
            b';' if self.objc_method_head(&self.stmt) && {
                let next = self.peek_word(0);
                self.is_op(&next, b"{")
            } => {}
            b';' if self.brackets.is_empty() && !self.go_header_open() => {
                self.declaring = false;
                self.end_statement();
                // The constants of a Java enum end here; members follow.
                if self.lang.tag == "JAVA" {
                    if let Some(frame) = self.frames.last_mut() {
                        frame.enumerators = false;
                    }
                }
            }
            // A match arm ends at its comma, not at the closing brace: without
            // this the whole match is one statement and every arm's value is
            // folded into one merge. An arm whose body was a block already
            // ended at `}`, so its trailing comma is not the start of the next
            // arm.
            b',' if self.brackets.is_empty() && self.stmt.is_empty() => {}
            // A declarator list is several bindings, and the CST writes one
            // event per binding: `var x0 = 0,` newline `x1 = 1;` is two
            // declarations on two lines, not one tuple on the first. Ending the
            // statement at a top-level comma inside var/let/const makes the
            // reader write the same two.
            b',' if self.brackets.is_empty()
                && matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && (self.declaring || self.declarator_list())
                && !self.inside_type_arguments() =>
            {
                // `var result,` newline `index = -1,` newline `length = a.length;`
                // is three declarations on three lines: the CST writes one event
                // per declarator, and the keyword is only on the first.
                self.declaring = true;
                self.end_statement();
            }
            b',' if self.brackets.is_empty() && self.frames.last().is_some_and(|frame| frame.enumerators) => {
                self.end_statement();
            }
            b',' if self.lang.tag == "RS"
                && self.brackets.is_empty()
                && self.stmt.iter().any(|token| self.is_op(token, b"=>")) =>
            {
                self.stmt.push(token);
                self.end_statement();
            }
            b'>' if self.lang.tag == "CPP" => {
                self.stmt.push(token);
                self.cpp_template_header();
            }
            // `outer: for (…) {`: a Java label names the statement behind it
            // and holds no value.
            b':' if self.lang.tag == "JAVA" && self.brackets.is_empty() && self.java_label() => {
                self.stmt.pop();
            }
            _ => self.stmt.push(token),
        }
    }

    /// `template <typename T, typename = decltype(make<T>())>`: parameters of
    /// the declaration that follows, which is read as if it stood alone. A
    /// default assigns nothing.
    fn cpp_template_header(&mut self) {
        let header = self.word_at(&self.stmt, 0).as_deref() == Some("template")
            && self.stmt.get(1).is_some_and(|token| self.is_op(token, b"<"));
        if header && self.brackets.is_empty() && self.cpp_angle_end(&self.stmt, 1) == Some(self.stmt.len()) {
            self.stmt.clear();
        }
    }

    /// Whether the statement in hand stands in a C++ class, namespace or file:
    /// it declares something, and no code runs there.
    fn cpp_declares(&self) -> bool {
        let inner = self.frames.iter().rev().find(|frame| matches!(frame.kind, FrameKind::Function | FrameKind::Control | FrameKind::Class));
        self.lang.tag == "CPP" && inner.is_none_or(|frame| frame.kind == FrameKind::Class)
    }

    /// Whether a C++ declaration gives a name its value. `= default`, `= delete`
    /// and the `= 0` of a pure virtual function give none.
    fn cpp_initialises(&self) -> bool {
        if self.cpp_designated_brace_init(&self.stmt).is_some() {
            return true;
        }
        let Some(equal) = self.top_level_assign(&self.stmt) else { return false };
        match &self.stmt[equal + 1..] {
            [value] if value.kind == Kind::Ident => !matches!(self.raw(value), b"default" | b"delete"),
            [_] => !self.stmt[..equal].iter().any(|token| self.is_op(token, b"(")),
            _ => true,
        }
    }

    /// `Pair a(1, 2), b(3, 4);`: the names it declares, each with its call.
    fn cpp_constructions(&self, stmt: &[Token]) -> Vec<(Token, Vec<Token>)> {
        if self.lang.tag != "CPP" || !stmt.last().is_some_and(|last| self.is_op(last, b")")) {
            return Vec::new();
        }
        let cuts = self.cpp_declarator_cuts(stmt);
        let first = cuts.first().map_or(stmt.len(), |&cut| cut - 1);
        let Some((name, value)) = self.cpp_construction(&stmt[..first]) else { return Vec::new() };
        let open = value.iter().position(|token| self.is_op(token, b"(")).unwrap_or(value.len());
        let class = value[..open].to_vec();
        let mut out = vec![(name, value)];
        for (index, &cut) in cuts.iter().enumerate() {
            let end = cuts.get(index + 1).map_or(stmt.len(), |&next| next - 1);
            if stmt.get(cut + 1).is_some_and(|open| self.is_op(open, b"(")) {
                out.push((stmt[cut].clone(), class.iter().chain(&stmt[cut + 1..end]).cloned().collect()));
            }
        }
        out
    }

    /// Where the second and later declarators of `toks` start: `b` and `c` in
    /// `a = f<x, y>(1), b = 2, *c`.
    fn cpp_declarator_cuts(&self, toks: &[Token]) -> Vec<usize> {
        let (mut cuts, mut depth, mut at) = (Vec::new(), 0i32, 0);
        while at < toks.len() {
            match self.raw(&toks[at]) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b"<" if depth == 0 => {
                    let end = self.cpp_angle_end(toks, at);
                    let names = |token: &Token| token.kind == Kind::Ident || matches!(self.raw(token), b"(" | b"{" | b"::" | b"*" | b"&");
                    if let Some(end) = end.filter(|&end| toks.get(end).is_some_and(names)) {
                        at = end;
                        continue;
                    }
                }
                b"," if depth == 0 => {
                    let signs = toks[at + 1..].iter().take_while(|token| self.is_op(token, b"*") || self.is_op(token, b"&")).count();
                    let name = at + 1 + signs;
                    let ends = toks.get(name + 1).is_none_or(|next| matches!(self.raw(next), b"=" | b"(" | b"{" | b"[" | b","));
                    if ends && toks.get(name).is_some_and(|token| token.kind == Kind::Ident) {
                        cuts.push(name);
                    }
                }
                _ => {}
            }
            at += 1;
        }
        cuts
    }

    /// `Parser<A> parser(input, 3);`: the name it declares and the type it
    /// constructs with those arguments. `None` for the declaration of a
    /// function, whose brackets hold parameters.
    fn cpp_construction(&self, stmt: &[Token]) -> Option<(Token, Vec<Token>)> {
        let (mut at, mut value) = (0, Vec::new());
        while !self.is_op(stmt.get(at)?, b"(") {
            let token = &stmt[at];
            if self.is_op(token, b"<") {
                at = self.cpp_angle_end(stmt, at)?;
                continue;
            }
            let word = self.text(token);
            let part = match token.kind {
                Kind::Ident => !crate::expr::c_declaration_word(&word) && !matches!(word.as_str(), "return" | "throw" | "new" | "delete" | "goto" | "case" | "else" | "typename" | "typedef" | "using" | "friend" | "co_return" | "co_await" | "co_yield"),
                _ => word == "::" || word == "&",
            };
            if matches!(word.as_str(), "const" | "static" | "constexpr" | "thread_local") {
                at += 1;
                continue;
            }
            if !part {
                return None;
            }
            value.push(token.clone());
            at += 1;
        }
        let name = value.pop().filter(|name| name.kind == Kind::Ident)?;
        value.retain(|token| !self.is_op(token, b"&"));
        let typed = value.last().is_some_and(|last| last.kind == Kind::Ident);
        if !typed || at + 2 == stmt.len() || self.matching_close(stmt, at) != Some(stmt.len() - 1) {
            return None;
        }
        let parameter = |part: &&[Token]| {
            let part = self.cpp_plain_names(part);
            let names = part.windows(2).any(|pair| pair[0].kind == Kind::Ident && pair[1].kind == Kind::Ident);
            let first = self.word_at(&part, 0).unwrap_or_default();
            let valued = part.get(1).is_some_and(|next| self.is_op(next, b"{") || self.is_op(next, b"("));
            let typed = crate::expr::c_declaration_word(&first) && !valued;
            names && first != "new" || typed || part.last().is_some_and(|last| self.is_op(last, b"&") || self.is_op(last, b"*"))
        };
        if self.top_commas(&stmt[at + 1..stmt.len() - 1]).iter().any(parameter) {
            return None;
        }
        value.extend_from_slice(&stmt[at..]);
        Some((name, value))
    }

    /// The name of the class whose head is `toks`, after its keyword, and what
    /// follows it: `class EXPORT [[nodiscard]] Name<int> final : public Base`.
    /// `None` if the class is only the type of something else.
    fn cpp_class_head(&self, toks: &[Token]) -> Option<(String, Vec<String>)> {
        let mut at = 0;
        let mut name = None;
        while let Some(token) = toks.get(at) {
            if self.is_op(token, b"(") {
                at = self.matching_close(toks, at)? + 1;
            } else if self.is_op(token, b"[") {
                while toks.get(at).is_some_and(|token| !self.is_op(token, b"]")) {
                    at += 1;
                }
                while toks.get(at).is_some_and(|token| self.is_op(token, b"]")) {
                    at += 1;
                }
            } else if self.is_op(token, b"<") {
                at = self.cpp_angle_end(toks, at)?;
            } else if self.is_op(token, b":") {
                break;
            } else if let Some(word) = self.word_at(toks, at) {
                if word != "final" || name.is_none() {
                    name = Some(word);
                }
                at += 1;
            } else if self.is_op(token, b"::") {
                at += 1;
            } else {
                return None;
            }
        }
        // `struct point origin()`: brackets after a name that no macro is.
        if at > 0 && self.is_op(&toks[at - 1], b")") {
            return None;
        }
        let mut bases = Vec::new();
        let mut base = None;
        at += 1;
        while let Some(token) = toks.get(at) {
            if self.is_op(token, b"<") {
                at = self.cpp_angle_end(toks, at)?;
                continue;
            }
            if self.is_op(token, b",") {
                bases.extend(base.take());
            } else if let Some(word) = self.word_at(toks, at) {
                if !matches!(word.as_str(), "public" | "private" | "protected" | "virtual" | "typename") {
                    base = Some(word);
                }
            }
            at += 1;
        }
        bases.extend(base);
        Some((name?, bases))
    }

    /// The index after the template arguments that open at `open`. A `<` that
    /// nothing closes within 4096 tokens compares.
    fn cpp_angle_end(&self, toks: &[Token], open: usize) -> Option<usize> {
        let (mut depth, mut group) = (0i32, 0i32);
        for (index, token) in toks.iter().enumerate().skip(open).take(4096) {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => group += 1,
                b")" | b"]" | b"}" => group -= 1,
                b"<" if group == 0 => depth += 1,
                b">" if group == 0 => depth -= 1,
                b">>" if group == 0 => depth -= 2,
                _ => {}
            }
            if depth <= 0 {
                return Some(index + 1);
            }
        }
        None
    }

    /// `toks` without template arguments.
    fn cpp_plain_names(&self, toks: &[Token]) -> Vec<Token> {
        let (mut plain, mut at) = (Vec::with_capacity(toks.len()), 0);
        while at < toks.len() {
            match self.is_op(&toks[at], b"<").then(|| self.cpp_angle_end(toks, at)).flatten() {
                Some(end) => at = end,
                None => {
                    plain.push(toks[at].clone());
                    at += 1;
                }
            }
        }
        plain
    }

    /// `operator bool(`: the name of the C++ conversion that `toks` define, where
    /// its keyword is and where its parameters open.
    fn cpp_conversion_head(&self, toks: &[Token]) -> Option<(String, usize, usize)> {
        let at = toks.iter().position(|token| self.lang.tag == "CPP" && self.raw(token) == b"operator")?;
        let mut open = at + 1;
        while !self.is_op(toks.get(open)?, b"(") {
            open = if self.is_op(&toks[open], b"<") { self.cpp_angle_end(toks, open)? } else { open + 1 };
        }
        let name = toks[at..open].iter().map(|token| String::from_utf8_lossy(self.raw(token))).collect();
        Some((name, at, open))
    }

    /// `macro_rules! name { \u2026 }`: the body is a matcher and a transcriber,
    /// not statements. The CST reader gets one opaque token tree here and writes
    /// no fact, so the token reader must not invent the bindings and calls inside
    /// it either — `line_first = Some(symbol);` in a macro body is not an
    /// assignment the source contains.
    fn macro_rules_head(&self) -> bool {
        self.lang.tag == "RS"
            && ((self.stmt.first().is_some_and(|token| self.text(token) == "macro_rules")
                && self.stmt.get(1).is_some_and(|token| self.is_op(token, b"!")))
                || self.decl_macro_head(&self.stmt))
    }

    /// `macro marker_impls { (…) => {…}, }` (unstable `decl_macro`, with an
    /// optional `pub` / `pub(crate)` in front): a macro definition whose body is
    /// rules, exactly as in `macro_rules!`. Read as statements, `macro name`
    /// became an expression and every transcriber line a call the source does
    /// not make. Only the brace form: `macro m($x:expr) { … }` already reads
    /// as a definition.
    fn decl_macro_head(&self, stmt: &[Token]) -> bool {
        let mut at = 0;
        if stmt.first().is_some_and(|token| self.text(token) == "pub") {
            at = 1;
            if stmt.get(1).is_some_and(|token| self.is_op(token, b"(")) {
                let Some(close) = stmt.iter().position(|token| self.is_op(token, b")")) else {
                    return false;
                };
                at = close + 1;
            }
        }
        stmt.len() == at + 2
            && self.text(&stmt[at]) == "macro"
            && stmt[at + 1].kind == Kind::Ident
    }

    /// `enum urlreject {` in C and C++: the body holds enumerators, which are
    /// declarations, and the CST writes one event for the whole enumerator
    /// list on the header line. Read as statements, every initialised
    /// enumerator (`REJECT_NADA = 2,`) became an assignment the CST never
    /// wrote, and the trailing comma swallowed the enumerators that follow it.
    fn c_enum_body(&self) -> bool {
        if !matches!(self.lang.tag, "C" | "CPP" | "OBJC") {
            return false;
        }
        let mut depth = 0i32;
        for (index, token) in self.stmt.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" => depth += 1,
                    b")" | b"]" => depth -= 1,
                    _ => {}
                }
            }
            if depth == 0 && self.word_at(&self.stmt, index).as_deref() == Some("enum") {
                return true;
            }
        }
        false
    }

    /// `type A interface {`, `type S struct {`: a Go type body holds member
    /// declarations, and `M()` there is a method specification, not a call.
    fn go_type_body(&self) -> bool {
        self.lang.tag == "GO"
            && self.word_at(&self.stmt, 0).as_deref() == Some("type")
            && self.stmt.iter().any(|token| {
                token.kind == Kind::Ident && matches!(self.raw(token), b"interface" | b"struct")
            })
    }

    /// Go: the statement so far ends in a `struct{…}` or `interface{…}` type
    /// whose closing `}` is the last token, so a brace here opens a composite
    /// literal of that type (`struct{}{`), not a block.
    fn go_type_literal_tail(&self) -> bool {
        let Some(last) = self.stmt.last() else {
            return false;
        };
        if last.kind != Kind::Op || self.raw(last) != b"}" {
            return false;
        }
        let mut depth = 0i32;
        for (index, token) in self.stmt.iter().enumerate().rev() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"}" => depth += 1,
                b"{" => {
                    depth -= 1;
                    if depth == 0 {
                        return index > 0
                            && self.stmt[index - 1].kind == Kind::Ident
                            && matches!(self.raw(&self.stmt[index - 1]), b"struct" | b"interface");
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// `enum class Kind {` in Kotlin: the body holds entries, and an entry
    /// with a body (`A { … }`) states no value of its own.
    fn kotlin_enum_body(&self) -> bool {
        self.lang.tag == "KT"
            && self.stmt.iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"enum")
    }

    /// `[Flags] public enum Mode : byte {`
    fn cs_enum_head(&self) -> bool {
        self.lang.tag == "CS"
            && self.brackets.is_empty()
            && self.stmt.iter().rev().take(6).any(|token| token.kind == Kind::Ident && self.raw(token) == b"enum")
    }

    /// Whether the last word of the statement stands where a Java statement
    /// begins: alone, or behind the header of an `if (…)`, an `else` or a loop.
    fn java_label(&self) -> bool {
        let Some((label, header)) = self.stmt.split_last() else { return false };
        let word = self.word_at(header, 0);
        label.kind == Kind::Ident
            && self.raw(label) != b"default"
            && match (header.len(), word.as_deref()) {
                (0, _) => true,
                (1, Some("else" | "do")) => true,
                (_, Some("if" | "while" | "for")) => self.matching_close(header, 1) == Some(header.len() - 1),
                _ => false,
            }
    }

    /// `public enum Level implements Named {`
    fn java_enum_head(&self) -> bool {
        self.lang.tag == "JAVA"
            && self.brackets.is_empty()
            && self.word_at(&self.stmt, self.skip_java_annotations(&self.stmt)).as_deref() == Some("enum")
    }

    /// `RED(255) {` in a Java enum: where the name of the constant whose body
    /// the brace opens stands.
    fn java_enum_constant(&self, stmt: &[Token]) -> Option<usize> {
        if self.lang.tag != "JAVA" || !self.top().enumerators {
            return None;
        }
        let at = self.skip_java_annotations(stmt);
        stmt.get(at).is_some_and(|token| token.kind == Kind::Ident).then_some(at)
    }

    /// The values a Java enum constant is made with, when they call something.
    fn java_enum_arguments(&mut self, stmt: &[Token], at: usize) {
        let Some((inner, close)) = self.group_at(stmt, at + 1).filter(|_| self.is_op(&stmt[at + 1], b"(")) else {
            return;
        };
        let value = self.values(&stmt[inner..close]);
        if value.contains("[\"c\",") {
            self.event(&format!("[\"x\",{},{value}]", stmt[at].line));
        }
    }

    /// Whether an Objective-C statement that opens with `@` runs on to the next
    /// line: `@property` and the like end with `;`, and the header of a class
    /// goes on while its protocol list is open.
    fn objc_directive_goes_on(&self) -> bool {
        match self.word_at(&self.stmt, 1).as_deref() {
            Some("property" | "class" | "synthesize" | "dynamic" | "import" | "compatibility_alias") => true,
            Some("interface" | "implementation" | "protocol") => {
                let last = self.stmt.last().expect("the directive is there");
                let angles = self.stmt.iter().fold(0i32, |open, token| match self.raw(token) {
                    b"<" => open + 1,
                    b">" => open - 1,
                    b">>" => open - 2,
                    _ => open,
                });
                angles > 0 || matches!(self.raw(last), b":" | b",") || matches!(self.c_next_byte(last.end as usize), Some(b':' | b'<' | b',' | b'('))
            }
            _ => false,
        }
    }

    /// The first byte of code behind `at`: blanks, comments and preprocessor
    /// lines are none.
    fn c_next_byte(&self, mut at: usize) -> Option<u8> {
        let mut fresh = false;
        loop {
            let rest = self.src.get(at..)?;
            let line = |from: &[u8]| from.iter().position(|&byte| byte == b'\n').unwrap_or(from.len());
            match *rest.first()? {
                byte if byte.is_ascii_whitespace() => {
                    fresh |= byte == b'\n';
                    at += 1;
                }
                b'/' if rest.starts_with(b"//") => at += line(rest),
                b'/' if rest.starts_with(b"/*") => at += rest.windows(2).skip(2).position(|pair| pair == b"*/")? + 4,
                b'#' if fresh => {
                    let mut end = line(rest);
                    while end < rest.len() && rest[..end].trim_ascii_end().ends_with(b"\\") {
                        end += 1 + line(&rest[end + 1..]);
                    }
                    at += end;
                }
                byte => return Some(byte),
            }
        }
    }

    /// Whether the statement declares something of an Objective-C class and has
    /// no value: a class header, a property, a method declaration.
    fn objc_declares(&self, stmt: &[Token]) -> bool {
        if self.lang.tag != "OBJC" {
            return false;
        }
        if self.objc_method_head(stmt) {
            return true;
        }
        stmt.first().is_some_and(|first| self.is_op(first, b"@"))
            && matches!(
                self.word_at(stmt, 1).as_deref(),
                Some(
                    "interface" | "implementation" | "protocol" | "end" | "class" | "property" | "optional" | "required"
                        | "compatibility_alias"
                )
            )
            && !stmt.get(2).is_some_and(|token| self.word_at(stmt, 1).as_deref() == Some("protocol") && self.is_op(token, b"("))
    }

    /// `- (void)run`, `+ (id)make:(int)x`: the head of an Objective-C method,
    /// which no function holds.
    fn objc_method_head(&self, stmt: &[Token]) -> bool {
        self.lang.tag == "OBJC"
            && self.brackets.is_empty()
            && stmt.first().is_some_and(|first| self.is_op(first, b"-") || self.is_op(first, b"+"))
            && !self.frames.iter().any(|frame| matches!(frame.kind, FrameKind::Function | FrameKind::Control))
    }

    /// `typedef NS_ENUM(NSInteger, Side) {`: the macro declares the type its
    /// last argument names.
    fn objc_enum_macro(&self, stmt: &[Token]) -> Option<String> {
        if self.lang.tag != "OBJC" {
            return None;
        }
        // `__attribute__((deprecated)) typedef NS_ENUM(…)`
        let attributed = self.word_at(stmt, 0).as_deref() == Some("__attribute__");
        let stmt = if attributed { &stmt[self.group_at(stmt, 1)?.1 + 1..] } else { stmt };
        if self.word_at(stmt, 0).as_deref() != Some("typedef") {
            return None;
        }
        let (inner, close) = self.group_at(stmt, 2)?;
        if close + 1 != stmt.len() || stmt[1].kind != Kind::Ident {
            return None;
        }
        self.word_at(&stmt[inner..close], (close - inner).checked_sub(1)?)
    }

    /// Where the `^` of a block literal stands whose head the statement ends
    /// with: `^`, `^(id each)`, `^NSString *(id each)`.
    fn objc_block_head(&self, stmt: &[Token]) -> Option<usize> {
        if self.lang.tag != "OBJC" {
            return None;
        }
        let mut at = stmt.len();
        // `x = ({ T y = f(); y; })`: the statements stand in a value too.
        if let Some(last) = stmt.last().filter(|last| self.is_op(last, b"(")) {
            return self.objc_braces_hold_statements(last.end as usize).then_some(at);
        }
        if at > 0 && self.is_op(&stmt[at - 1], b")") {
            let mut depth = 0i32;
            loop {
                at = at.checked_sub(1)?;
                if self.is_op(&stmt[at], b")") {
                    depth += 1;
                } else if self.is_op(&stmt[at], b"(") {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
        }
        let mut angles = 0i32;
        while let Some(before) = at.checked_sub(1) {
            let token = &stmt[before];
            match self.raw(token) {
                b"^" => return Some(before),
                b">" => angles += 1,
                b">>" => angles += 2,
                b"<" => angles -= 1,
                b"*" => {}
                b"," if angles > 0 => {}
                _ if token.kind == Kind::Ident => {}
                _ => return None,
            }
            at = before;
        }
        None
    }

    /// Whether a `;` stands in the braces that open behind `at`.
    fn objc_braces_hold_statements(&self, at: usize) -> bool {
        let mut depth = 0i32;
        let mut quote = None;
        let mut bytes = self.src[at..].iter();
        while let Some(&byte) = bytes.next() {
            match (quote, byte) {
                (Some(_), b'\\') => {
                    bytes.next();
                }
                (Some(open), _) => quote = Some(open).filter(|&open| open != byte),
                (None, b'"' | b'\'') => quote = Some(byte),
                (None, b';') => return depth > 0,
                (None, b'{') => depth += 1,
                (None, b'}') => {
                    depth -= 1;
                    if depth <= 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn on_open_brace(&mut self, token: Token) {
        // `@interface A : NSObject {`: the brace holds the variables of the
        // class, and the header in front of it states no value.
        if self.brackets.is_empty() && self.stmt.first().is_some_and(|first| self.is_op(first, b"@")) && self.objc_declares(&self.stmt) {
            self.stmt.clear();
        }
        // `r.(interface{ ForceFlush(ctx) error })`: the interface type of a
        // type assertion. Its members are method specifications, not calls,
        // so the body opens as a type body.
        let n = self.stmt.len();
        let go_type_literal = self.lang.tag == "GO"
            && n >= 3
            && self.is_op(&self.stmt[n - 3], b".")
            && self.is_op(&self.stmt[n - 2], b"(")
            && self.stmt[n - 1].kind == Kind::Ident
            && self.raw(&self.stmt[n - 1]) == b"interface";
        let opens_block = self.uses_braces() && (self.is_block() || go_type_literal);
        if opens_block {
            self.settle_branch(None);
            // `interface User extends Base {` opens a body of type members:
            // `greet(who: string): string` is a signature, not a call, and the
            // CST writes nothing for any of it.
            let conditional = matches!(self.lang.tag, "TS" | "TSX") && self.conditional_type_head(&self.stmt);
            let type_body = (matches!(self.lang.tag, "TS" | "TSX")
                && (self.type_declaration(&self.stmt) || conditional || self.is_declare_function(&self.stmt)))
                || (self.lang.tag == "RS" && {
                    let index = self.skip_modifiers(&self.stmt);
                    self.word_at(&self.stmt, index).is_some_and(|w| matches!(w.as_str(), "struct" | "enum" | "union"))
                })
                || (self.c_enum_body() && self.objc_block_head(&self.stmt).is_none())
                || self.objc_enum_macro(&self.stmt).is_some()
                || self.java_annotation_type_body()
                || self.go_type_body()
                || go_type_literal
                // `enum class Kind { A { … }, B { … } }`: an entry's body is a
                // type body too, and the entry itself (`A {`) is a member, not
                // a value. Read as a statement it wrote `x n:A`, which the CST
                // never writes (12 files of the kotlin dump).
                || self.kotlin_enum_body();
            // The header is a declaration and a type: `declare var M: typeof
            // globalThis extends`. Only the declarator is a name the CST writes;
            // `globalThis` and `extends` are type text here, and writing them
            // made the header line disagree on every conditional-type
            // declaration in the corpus. Truncate before the block saves it.
            if conditional {
                if let Some(colon) = self.stmt.iter().position(|token| self.is_op(token, b":")) {
                    // `declare var M:` — the declarator is the last name before
                    // the colon; the modifiers and the type are not values.
                    let name = self.stmt[..colon]
                        .iter()
                        .rposition(|token| token.kind == Kind::Ident)
                        .filter(|&name| name > 0);
                    if let Some(name) = name {
                        self.stmt = self.stmt[name..colon].to_vec();
                    } else {
                        self.stmt.truncate(colon);
                    }
                }
            }
            let macro_body = self.macro_rules_head();
            let initialiser = self.lang.tag == "CS" && self.cs_new_initialiser();
            let enumerators = self.cs_enum_head() || self.java_enum_head();
            let before = self.frames.len();
            let bound = self.facts.vars.len();
            self.open_block();
            // `v = new T() { … }.next();`: `v` holds what `next` returns.
            if self.lang.tag == "JAVA" && self.facts.vars.len() > bound && self.brace_closes_before(b".") {
                self.facts.vars.truncate(bound);
            }
            // `const a = 1, d = function (e, t) { this.type = e, this.x = t; };`:
            // a body starts outside the declarator list its function is a value
            // in. Left set, the body's comma operator was split as declarators,
            // so `this.x = t` moved to its own statement the CST never writes.
            if self.frames.len() > before {
                self.declaring = false;
            }
            if (type_body || macro_body) && self.frames.len() > before {
                self.frames[before].type_only = true;
            }
            if initialiser && self.frames.len() > before {
                self.frames[before].initialiser = true;
            }
            if enumerators && self.frames.len() > before {
                self.frames[before].enumerators = true;
            }
            if conditional {
                self.conditional_type_open = true;
            }
        } else {
            self.brackets.push(b'{');
            self.stmt.push(token);
        }
    }

    /// Whether `self.stmt` has a top-level C# `new` creation expression
    /// (`new() {`, `new[] {`, `new T() {`, `return new T {`), rather than a
    /// member-hiding `new` modifier (`public new void Foo() {`,
    /// `new string? SkipReason { get; }`).
    /// `=> from x in xs select new object[] {`, `=> Syntax() is Attribute {`: the
    /// body behind the arrow of a member is a value, and so is a brace in it.
    fn cs_arrow_value(&self, last: &Token) -> bool {
        let mut depth = 0i32;
        let arrow = self.stmt.iter().any(|token| {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" => depth += 1,
                    b")" | b"]" => depth -= 1,
                    raw => return depth == 0 && raw == b"=>",
                }
            }
            false
        });
        arrow && (self.is_op(last, b"]") || (last.kind == Kind::Ident && self.raw(last) != b"switch"))
    }

    fn cs_new_initialiser(&self) -> bool {
        let mut depth = 0i32;
        let mut in_where = false;
        let mut saw_where_colon = false;
        for (i, token) in self.stmt.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" => depth += 1,
                    b")" | b"]" => depth -= 1,
                    b":" if depth == 0 && in_where => saw_where_colon = true,
                    b"=" | b"=>" | b";" if depth == 0 => {
                        in_where = false;
                        saw_where_colon = false;
                    }
                    _ => {}
                }
            } else if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"where" {
                in_where = true;
                saw_where_colon = false;
            } else if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"new" {
                // `where T : I, new() {`: a `new()` type-parameter constraint
                // sits at depth 0 right before the method/class body `{`, not
                // an object initialiser.
                if saw_where_colon {
                    continue;
                }
                // Standalone `new ... {` at statement start: distinguish a `new`
                // creation expression (`new {`, `new() {`, `new[] {`, `new T {`,
                // `new T() {`) from a member-hiding `new` modifier (`new void Foo() {`,
                // `new string? SkipReason {`, `new (int, int) Pair {`).
                if i == 0 {
                    return self.cs_starts_with_new_expr();
                }
                let next_is_delim = self
                    .stmt
                    .get(i + 1)
                    .is_some_and(|t| t.kind == Kind::Op && matches!(self.raw(t), b"(" | b"["));
                if next_is_delim {
                    // `where T : ILogEventSink, new() {`: a generic constructor
                    // constraint sits after `where ... :`, never an initialiser.
                    if self.is_op(&self.stmt[i + 1], b"(") && self.cs_in_where_constraint(i) {
                        continue;
                    }
                    return true;
                }
                let prev_is_expr = self.stmt[i - 1].kind == Kind::Op
                    || (self.stmt[i - 1].kind == Kind::Ident
                        && matches!(
                            self.raw(&self.stmt[i - 1]),
                            b"return" | b"throw" | b"yield" | b"await" | b"in" | b"else" | b"case"
                        ));
                if prev_is_expr {
                    return true;
                }
            }
        }
        false
    }

    /// Returns whether `new` at `at` sits inside a C# `where T : ..., new()`
    /// generic constraint rather than an object or array initialiser.
    fn cs_in_where_constraint(&self, at: usize) -> bool {
        let mut depth = 0i32;
        let mut saw_where = false;
        for token in &self.stmt[..at] {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b":" if depth == 0 && saw_where => return true,
                    _ => {}
                }
            } else if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"where" {
                saw_where = true;
            }
        }
        false
    }

    /// Distinguishes a statement-start `new` creation expression (`new {`,
    /// `new() {`, `new T {`, `new A.B() {`) from a `new` member-hiding
    /// modifier (`new string? SkipReason {`, `new string[] Names {`,
    /// `new string this[int i] {`, `new string? M() {`).
    fn cs_starts_with_new_expr(&self) -> bool {
        let len = self.stmt.len();
        if len <= 1 {
            return true;
        }
        let last = &self.stmt[len - 1];
        if last.kind == Kind::Ident {
            // `new T {` and `new A.B.T {` have `new`, `.`, or `::` immediately
            // before the type name; a member declaration has `<Type> <Name>`.
            let prev = &self.stmt[len - 2];
            return (prev.kind == Kind::Ident && self.raw(prev) == b"new")
                || (prev.kind == Kind::Op && matches!(self.raw(prev), b"." | b"::"));
        }
        if self.is_op(last, b")") {
            let mut depth = 0i32;
            let mut open = None;
            for j in (0..len).rev() {
                if self.is_op(&self.stmt[j], b")") {
                    depth += 1;
                } else if self.is_op(&self.stmt[j], b"(") {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(j);
                        break;
                    }
                }
            }
            let Some(open) = open else { return true };
            if open <= 1 {
                // `new(...) {`
                return true;
            }
            let mut head = open - 1;
            if self.is_op(&self.stmt[head], b">") {
                let mut adepth = 0i32;
                let mut found = None;
                for j in (0..=head).rev() {
                    if self.is_op(&self.stmt[j], b">") {
                        adepth += 1;
                    } else if self.is_op(&self.stmt[j], b"<") {
                        adepth -= 1;
                        if adepth == 0 {
                            found = Some(j);
                            break;
                        }
                    }
                }
                let Some(lt) = found else { return true };
                if lt == 0 {
                    return true;
                }
                head = lt - 1;
            }
            if self.stmt[head].kind == Kind::Ident && head >= 1 {
                let prev = &self.stmt[head - 1];
                return (prev.kind == Kind::Ident && self.raw(prev) == b"new")
                    || (prev.kind == Kind::Op && matches!(self.raw(prev), b"." | b"::"));
            }
            return true;
        }
        if self.is_op(last, b"]") {
            let mut depth = 0i32;
            let mut open = None;
            for j in (0..len).rev() {
                if self.is_op(&self.stmt[j], b"]") {
                    depth += 1;
                } else if self.is_op(&self.stmt[j], b"[") {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(j);
                        break;
                    }
                }
            }
            if let Some(open) = open {
                if open > 1 && self.stmt[open - 1].kind == Kind::Ident && self.raw(&self.stmt[open - 1]) == b"this" {
                    return false;
                }
            }
        }
        true
    }

    fn on_close_brace(&mut self, token: Token) {
        if self.brackets.last() == Some(&b'{') {
            self.brackets.pop();
            self.stmt.push(token);
            // `add_impl! { usize u8 }` then `pub trait Sub<Rhs = Self> {`: a
            // brace-delimited macro call is a whole statement in Rust and
            // needs no `;`. Kept open, the next item was folded into it and
            // `Rhs = Self` read as an assignment the CST never wrote.
            if self.rust_brace_macro_closed() && {
                let next = self.peek_word(0);
                !(next.kind == Kind::Op && matches!(self.raw(&next), b"." | b"?"))
            } {
                self.declaring = false;
                self.end_statement();
            }
            return;
        }
        if !self.uses_braces() {
            self.stmt.push(token);
            return;
        }
        self.declaring = false;
        self.end_statement();
        self.settle_branch(None);
        let conditional = std::mem::take(&mut self.conditional_type_open);
        let depth = self.frames.len();
        self.close_block();
        // `typedef struct art_s { … } art_t;`: the closing `}` ends the body and
        // `art_t` is the declarator, which the C++ grammar files inside the
        // declaration on the header's line. Written on the closing line it was
        // a name the CST never had there (roaring.h, art.h, art.c).
        if self.typedef_block == Some(depth) && self.frames.len() < depth {
            self.typedef_block = None;
            self.suppress_event = true;
        }
        // `… extends { onmessage: any } ? T : typeof undici.M;`: what follows
        // the object type is the rest of the type, and a type writes no fact.
        if conditional {
            self.suppress_event = true;
        }
    }

    /// Whether the `}` just pushed closes the brace group of a statement that
    /// is exactly `name! { … }` (Rust): an identifier, `!`, then `{` whose
    /// group ends at the last token, with no bracket left open around it.
    fn rust_brace_macro_closed(&self) -> bool {
        if self.lang.tag != "RS" || !self.brackets.is_empty() {
            return false;
        }
        let [head, bang, open, .., _] = self.stmt.as_slice() else { return false };
        if head.kind != Kind::Ident || !self.is_op(bang, b"!") || !self.is_op(open, b"{") || self.text(head) == "macro_rules" {
            return false;
        }
        let mut depth = 0i32;
        for (at, token) in self.stmt.iter().enumerate().skip(2) {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"{" | b"(" | b"[" => depth += 1,
                b"}" | b")" | b"]" => {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1 == self.stmt.len();
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Whether the brace just read closes a block that a postfix chain
    /// continues: `{ … }.await`, `{ … }?`, `{ … }()`.
    fn brace_continued(&mut self) -> bool {
        let mut depth = 0i32;
        for at in 0..MAX_BRACE_SCAN {
            let token = self.peek_token(at);
            if token.kind == Kind::Eof {
                return false;
            }
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(&token) {
                b"{" | b"(" | b"[" => depth += 1,
                b"}" | b")" | b"]" => {
                    depth -= 1;
                    if depth < 0 {
                        // The chain may start on the line after the brace
                        // (`}\n    .catch_unwind()`), so the line breaks between
                        // them are skipped before the operator is read.
                        let mut next_at = at + 1;
                        loop {
                            let next = self.peek_token(next_at);
                            if next.kind == Kind::Newline {
                                next_at += 1;
                                continue;
                            }
                            if next.kind == Kind::Eof {
                                return false;
                            }
                            return next.kind == Kind::Op && matches!(self.raw(&next), b"." | b"?");
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Whether a `{` here starts statements rather than a value.
    /// Fast-path brace-context classifier: checks the previous token kind first
    /// to distinguish statement blocks from struct/composite literals and table
    /// constructors across languages without per-statement ad-hoc guards.
    fn classify_brace_context(&self) -> BraceContext {
        let Some(last) = self.stmt.last() else {
            return BraceContext::Block;
        };
        if last.kind != Kind::Op {
            return BraceContext::Block;
        }
        if self.lang.tag == "GO" && self.is_op(last, b"]") {
            let first = self.word_at(&self.stmt, 0);
            if !matches!(
                first.as_deref(),
                Some("if" | "for" | "switch" | "select" | "else" | "func" | "type" | "go" | "defer" | "case" | "default")
            ) && !(self.go_signature_start(&self.stmt).is_some() && !self.go_literal_type_ends())
            {
                let mut depth = 0i32;
                let mut open = None;
                for j in (0..self.stmt.len()).rev() {
                    if self.is_op(&self.stmt[j], b"]") {
                        depth += 1;
                    } else if self.is_op(&self.stmt[j], b"[") {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(j);
                            break;
                        }
                    }
                }
                if let Some(open) = open {
                    if open > 0 && self.stmt[open - 1].kind == Kind::Ident {
                        return BraceContext::StructLiteral;
                    }
                }
            }
        }
        // `return <div>{a}</div>`: the brace sits in a JSX element's children,
        // where it holds one expression and never opens a block. Read as a
        // block, the element split into statements (`return <div`, `{a}`,
        // `</div>`) the CST never writes, and a function whose return was such
        // an element fell back on the extra rows. Every child brace is one of
        // these, so the test is the element that encloses them, not the token
        // in front of the brace.
        if matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") && self.jsx_children_open() {
            return BraceContext::StructLiteral;
        }
        BraceContext::Block
    }

    fn is_block(&mut self) -> bool {
        if self.classify_brace_context() != BraceContext::Block {
            return false;
        }
        // `[list each:^(id one) {`: a block literal holds statements wherever
        // it is written.
        if self.objc_block_head(&self.stmt).is_some() {
            return true;
        }
        // `class json { PRIVATE_UNLESS_TESTED: … }`: a macro that stands for an
        // access label is no key of a value.
        if self.lang.tag == "CPP" && self.class_head(&self.stmt).is_some() {
            return true;
        }
        // `T take() && {`, `T peek() const& {`: a C++ method whose object is of
        // that kind. No operand starts with a brace.
        if self.lang.tag == "CPP" && self.stmt.last().is_some_and(|last| self.is_op(last, b"&&") || self.is_op(last, b"&")) {
            return true;
        }
        // `if e, a := []string{"x"}, f(); e != a {`, `map[string]func(g *gen){`:
        // the brace behind a literal type opens its elements, in a header too.
        // Checked before `go_type_literal_tail` so a function whose return type
        // ends in `interface{}` or `struct{}` (`func f() interface{} {`,
        // `func (c *C) Done() <-chan struct{} {`) still opens its body.
        if self.lang.tag == "GO" {
            let signature = self.go_signature_start(&self.stmt).is_some();
            if (signature || self.go_header_open()) && self.go_literal_type_ends() {
                return false;
            }
            // `f := func() int { x = h(); return x }`: the brace behind a
            // result opens the body, on the same line too.
            if signature && !self.go_type_word_ends() {
                return true;
            }
            // Go `return struct{}{}, nil`: the brace after a `struct{…}` or
            // `interface{…}` type is the composite literal's body, a value of the
            // statement. Read as a block, its `}` ended the statement and the
            // elements after it were written as statements of their own (the
            // `nil` of `nopEndpoint`, token_bucket_test.go:15).
            if self.go_type_literal_tail() {
                return false;
            }
        }
        // `if let Some(x) = e {`: the statement holds a `=` and the old test
        // read that as an assignment rather than a block opener, so the whole
        // body became one merged value.
        if self.lang.tag == "RS" {
            // `use {anyhow::Context as AnyhowContext, bstr::ByteVec};`: a use
            // tree may open on a bare brace. Read as a block, the statement
            // ended at `use`, both imports were lost and the group was filed as
            // a tuple value the CST never writes (23 of corpus45/rust's 24
            // fallback files, all in ripgrep).
            if self.stmt.last().is_some_and(|token| token.kind == Kind::Ident && self.raw(token) == b"use")
                && self.stmt.iter().find(|token| token.kind == Kind::Ident).is_some_and(|token| matches!(self.raw(token), b"use" | b"pub"))
            {
                return false;
            }
            // `let digits = |c: &mut Cursor| {` and
            // `let render = |out: &mut dyn Write| -> io::Result<()> {`: a
            // closure's block is statements of its own, whether the header
            // ends on the closing bar or on a return type after `->`.
            let bars: Vec<usize> = (0..self.stmt.len())
                .filter(|at| matches!(self.raw(&self.stmt[*at]), b"|" | b"||"))
                .collect();
            let line_of = |at: usize| self.stmt.get(at).map(|token| token.line);
            let header_on_one_line = match (bars.first(), bars.last()) {
                (Some(first), Some(last)) => line_of(*first) == line_of(*last),
                _ => false,
            };
            let closure_header = self.stmt.last().is_some_and(|token| matches!(self.raw(token), b"|" | b"||"))
                || if header_on_one_line && bars.len() <= 2 {
                    // `let fold = |pick: fn(f64, f64) -> f64, start: f64| Rgba {`:
                    // the `->` is a parameter's own type, so the header closes at
                    // the bar and this brace opens the struct literal the closure
                    // returns (001452:386).
                    bars.last().is_some_and(|bar| self.stmt[bar + 1..].iter().any(|token| self.is_op(token, b"->")))
                } else {
                    // A statement whose bars are rows apart is a merge, and its
                    // arrows belong to other declarations: the older reading is
                    // the one that keeps them from reading as one value.
                    !bars.is_empty() && self.stmt.iter().any(|token| self.is_op(token, b"->"))
                };
            if closure_header {
                return true;
            }
            // Rust has no object literal, so a brace straight after `=` opens a
            // block of statements: `let stem = { use …; static …; … };`. Read as
            // a value, the block's statements merged into one event the CST
            // never writes (001556_build_phase.rs:880). A block the chain keeps
            // (`{ … }.catch_unwind().await`) is still a value: the method that
            // follows it is the statement's own, and cutting the statement at the
            // brace lost that call's line (001072_polling_tests.rs:469).
            if self.stmt.last().is_some_and(|token| self.is_op(token, b"=")) && !self.brace_continued() {
                return true;
            }
            // `… && match sha256_file(io, file) { … } && …`: a `match` inside a
            // binary chain is a value of that chain, not a block statement. Opened
            // as a block, its `}` ended the statement and every later link of the
            // chain was stamped on a line the CST never wrote one for
            // (001556_build_phase.rs:716).
            {
                let mut depth = 0i32;
                let mut chain = false;
                let mut keyword = false;
                for token in &self.stmt {
                    if token.kind == Kind::Op {
                        match self.raw(token) {
                            b"(" | b"[" | b"{" => depth += 1,
                            b")" | b"]" | b"}" => depth -= 1,
                            b"&&" | b"||" | b"=" if depth == 0 => chain = true,
                            _ => {}
                        }
                    } else if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"match" {
                        keyword = true;
                    }
                }
                let control = self
                    .stmt
                    .iter()
                    .find(|token| token.kind == Kind::Ident)
                    .is_some_and(|token| matches!(self.raw(token), b"if" | b"while" | b"else" | b"for" | b"loop"));
                if chain && keyword && !control {
                    return false;
                }
            }
            if let Some(first) = self.stmt.iter().find(|token| token.kind == Kind::Ident) {
                if matches!(self.raw(first), b"if" | b"for" | b"while" | b"match" | b"loop" | b"else") {
                    // `if let Self::Enabled {` newline `core,` newline `..` newline
                    // `} = self`: the brace lists the fields of a pattern, and the
                    // body opens at the brace after the binding `=`. Opened as the
                    // body here, the fields became statements and the condition
                    // lost its value to the line below them.
                    if matches!(self.raw(first), b"if" | b"while" | b"else") && self.rust_let_pattern_open() {
                        return false;
                    }
                    // `if let Some(v) = unsafe { … } && let Some(v) = unsafe { … } {`:
                    // a block expression inside a condition. Opened as the body,
                    // its `}` ended the statement, so the second link of the chain
                    // started a statement of its own and the body brace after it
                    // was read as a value: everything down to the end of the
                    // function merged into one event (000928_runtime.rs:255).
                    // The block's text is a value of the condition, not the body.
                    if self
                        .stmt
                        .last()
                        .is_some_and(|token| token.kind == Kind::Ident && matches!(self.raw(token), b"unsafe" | b"const"))
                    {
                        return false;
                    }
                    return true;
                }
            }
            // `let Some(x) = g(1) else { ... };`: the else's brace opens the
            // divergence block. Read as part of the value, the whole let-else
            // became one merged expression the CST never writes.
            if self.stmt.last().is_some_and(|token| self.raw(token) == b"else")
                && self.stmt.first().is_some_and(|token| self.raw(token) == b"let")
            {
                return true;
            }
        }
        // Cloned, not borrowed: deciding what the brace opens reads past the
        // cursor, and that needs the parser itself.
        let Some(last) = self.stmt.last().cloned() else { return !self.declaring };
        if self.lang.tag == "TCL" && last.kind == Kind::Ident && self.has_def_word(&self.stmt) {
            return false;
        }
        // In Rust, `=> {` inside an expression (e.g. `let x = match y { Pat => { ... } }`)
        // is a match arm, not a lambda; opening a block here turns it into an anonymous
        // function and replaces the arm's body with `0` in the enclosing assignment.
        if (self.is_op(&last, b"=>") && !(self.lang.tag == "RS" && !self.brackets.is_empty()))
            || (self.is_op(&last, b"->") && !self.brackets.is_empty())
        {
            return true;
        }
        // `case 1: { ... }` and `default: { ... }`: the brace after a case label
        // opens a block, not an object. Read as an object the whole block became
        // one value on the case line, which the CST never writes - every case
        // with a block body lost its statements to a merge at the label's line.
        if self.is_op(&last, b":")
            && matches!(
                self.word_at(&self.stmt, 0).as_deref(),
                Some("case") | Some("default")
            )
        {
            return true;
        }
        // `case Box b -> { … }`: the arrow of a Java arm labels a block as well.
        if self.lang.tag == "JAVA"
            && self.is_op(&last, b"->")
            && matches!(self.word_at(&self.stmt, 0).as_deref(), Some("case" | "default"))
            && self.case_label_end(&self.stmt) == Some(self.stmt.len() - 1)
        {
            return true;
        }
        if !self.brackets.is_empty() {
            return (self.is_op(&last, b")") && self.function_word_in_tail())
                || (self.lang.tag == "CS" && self.raw(&last) == b"delegate")
                || self.expr_class_at(&self.stmt).is_some();
        }
        // `'label: { ... }`: a labeled block is a block of statements, not a
        // struct literal or expression value.
        let label = self.rust_label_prefix(&self.stmt);
        if label > 0 && self.stmt.len() == label {
            return true;
        }
        // `export function f(s: string): { readonly group: string } { ... }`:
        // the `{` after `:`, `&`, or `|` opens an inline return type literal,
        // not the function body. `declare function f(...): { ... }` has no
        // body and stays handled by `on_open_brace` as `type_only`.
        // `export interface encodeKeys<` newline `  S extends Top & { … },`
        // newline `> extends decodeTo<…> {` and `export declare function req<T>(x: T): ZodObject<{ … }>;`:
        // an object or mapped type inside an open `<…>` type-parameter or
        // type-argument list is not the declaration's body. Read as one, its
        // members became runtime statements the CST never writes.
        if matches!(self.lang.tag, "TS" | "TSX")
            && (self.type_declaration(&self.stmt) || self.has_def_word(&self.stmt))
            && self.angle_depth() > 0
        {
            return false;
        }
        // `[A] extends [B] ? { … } : …` — a brace after the `?` of a conditional
        // type opens a type literal, never a block, in every TypeScript
        // statement (there is no ternary whose arms are blocks). Read as a
        // block, its `}` ended the declaration and the rest of the conditional
        // chain became a merge on the arm's line (001886_Config.ts:492).
        let conditional_type_brace =
            matches!(self.lang.tag, "TS" | "TSX") && last.kind == Kind::Op && self.raw(&last) == b"?";
        let ts_return_type_brace = conditional_type_brace
            || (matches!(self.lang.tag, "TS" | "TSX")
                && last.kind == Kind::Op
                && matches!(self.raw(&last), b":" | b"&" | b"|")
                && !self.is_declare_function(&self.stmt));
        // `fun f(x: T): Boolean = ...?.let { ... } == true`: an expression-body
        // function already opened its body at `=`, so a `{` later in the
        // expression is a lambda or block expression inside that body, not the
        // function's own block. Opening the function frame here made `}` close
        // the function early and left the tail (`== true`) outside it.
        if self.lang.tag == "KT"
            && self.function_head(&self.stmt, false).is_some_and(|head| head.body.is_some())
        {
            return false;
        }
        // Go: `func (d *decodeState) valueQuoted() interface {`. The braces of
        // an `interface{…}` or `struct{…}` written in a signature close over
        // the type, so the brace here is the type's, not the body's. Opened as
        // the body, the function frame closed on the type's own `}` and the
        // real body became statements of the module: the symbol vanished
        // (`valueInterface`, `arrayInterface`, `objectInterface`,
        // `literalInterface`) and its statements lost the receiver, so the
        // lexer wrote `d.off` where the CST writes `self.off` (decode.go: 24
        // rows). `type T struct {` is a type body, not this shape.
        if self.lang.tag == "GO"
            && last.kind == Kind::Ident
            && matches!(self.raw(&last), b"interface" | b"struct")
            && self.word_at(&self.stmt, 0).as_deref() != Some("type")
        {
            return false;
        }
        if (!ts_return_type_brace && self.has_def_word(&self.stmt)) || self.assigned_class(&self.stmt).is_some() {
            return true;
        }
        if matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
            && self
                .top_level_assign(&self.stmt)
                .is_some_and(|equal| self.assigned_class_head(&self.stmt[equal + 1..]).is_some())
        {
            return true;
        }
        if self.assigned_class_statement(&self.stmt).is_some() {
            return true;
        }
        if matches!(self.lang.tag, "TS" | "TSX") && self.conditional_type_head(&self.stmt) {
            return true;
        }
        // Go writes a control header without parentheses: `for i := 0; i < n; i++ {`,
        // `if err := f(); err != nil {`, `switch v := f(x); v {`. The `:=` made the
        // last test below read the brace as a composite literal, so the whole body
        // merged into one value and every statement in it lost its own event.
        // The `;` is not needed to say it: the Go spec forbids a composite
        // literal in a control header unless it is parenthesised, so for these
        // four heads the brace always opens the body. `for !sawEOF {` has no
        // `;`, and its body's first `n, err := …` read as a field list, which
        // merged the whole loop into one value (transport.go:1548,
        // syscall_linux.go:1434).
        // `for _, tc := range []struct{ … }{ { … } } {`: the range expression
        // may be a composite literal without parentheses (the parenthesising
        // rule is for `if`/`switch` conditions), and the loop's body is the
        // brace after that literal closes. Read as the body, the literal's
        // brace became a block of its own: the element's `{` opened a plain
        // frame and the fields after a func literal split into statements the
        // CST writes only inside the element's value (consul_test: 2 rows,
        // block_test: 6).
        if self.lang.tag == "GO"
            && self.word_at(&self.stmt, 0).as_deref() == Some("for")
            && self.stmt.iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"range")
            && self.brace_closes_before(b"{")
        {
            return false;
        }
        if self.go_header_open() {
            return true;
        }
        // `enum Mode { Read, Write }`: the names are members, not the keys of a
        // value. Read as one, the enum had no end and took the next declaration
        // with it, class and all.
        if self.cs_enum_head() {
            return true;
        }
        // Go's `else {` always opens a block: `x, e := h(1)` behind it reads as
        // a field list `{x, ...` to the lookahead, which merged the else body
        // into one value on the `else` line.
        if last.kind == Kind::Ident
            && !BLOCK_WORDS.contains(&self.raw(&last))
            && !(self.lang.tag == "GO" && self.raw(&last) == b"else")
            && self.field_key_ahead()
        {
            return false;
        }
        // `return []T{ { A: 1, B: 2 } }`: the brace after the element type
        // opens the slice's element list, and the element's own brace opens a
        // struct literal — Go has no block expression, and no assignment is
        // involved. Read as a block, each field of the element became a
        // statement of its own (`x A:string`, `x B:string`) where the CST
        // writes one value for the whole literal (full-struct_test.go:50).
        // `field_key_ahead` cannot say it here: the word behind this brace is
        // the element's own `{`, not a key.
        if self.lang.tag == "GO"
            && last.kind == Kind::Ident
            && self.top_level_assign(&self.stmt).is_none()
            && !self.has_def_word(&self.stmt)
            // `else {`, `case x {`: an arm word opens the branch it names.
            && !self.is_control(&self.text(&last))
            && !ARMS.contains(&self.text(&last).as_str())
            // `lbls: func() Labels {`: a function literal written in a struct
            // literal's field list. The body brace follows the return type (an
            // identifier), and read as a composite literal the whole body
            // merged into the field's value while the CST files the body's
            // statements on their own lines (labels_test.go: 3 rows).
            && !self
                .stmt
                .iter()
                .any(|token| token.kind == Kind::Ident && self.raw(token) == b"func")
        {
            return false;
        }
        if last.kind == Kind::Op {
            let raw = self.raw(&last);
            if raw != b")"
                && raw != b">"
                && !(matches!(self.lang.tag, "RS" | "TS" | "TSX" | "CS" | "JAVA") && raw == b">>")
                && !(self.lang.tag == "JAVA" && raw == b">>>")
                // `where T : IStore? {`: no C# value opens with a brace.
                && !(self.lang.tag == "CS" && raw == b"?")
                && raw != b"]"
                && raw != b"}"
            {
                return false;
            }
        }
        // `s.prototype.m = function (): void {`: a function expression with a
        // return type ends its header on the type (`void`, `T`, `Promise<T>`),
        // not on `)`, so the assignment rule below read the body as an object
        // literal: the symbol vanished and its body merged into the value of
        // an assignment event the CST never writes (babylon's
        // `sceneClass.prototype.sortActiveAnimatables = function (): void {`).
        // The operators that keep a type open (`:`, `|`, `(`) were turned
        // away above.
        if matches!(self.lang.tag, "TS" | "TSX") {
            if let Some(equal) = self.top_level_assign(&self.stmt) {
                let mut at = equal + 1;
                if self.word_at(&self.stmt, at).as_deref() == Some("async") {
                    at += 1;
                }
                if self.word_at(&self.stmt, at).as_deref() == Some("function") {
                    return true;
                }
            }
        }
        let last_word = self.word_at(&self.stmt, self.stmt.len() - 1);
        // `int sides() const {`: in C++ a trailing `const` before `{` qualifies
        // a member function, never a JS-style `const { a } = x` destructuring.
        if last_word.is_some_and(|word| {
            VALUE_FOLLOWS.contains(&word.as_str()) && !(matches!(self.lang.tag, "CPP" | "OBJC") && word == "const")
                // `x is { Size: 1 } y`: the brace opens a pattern.
                || self.lang.tag == "CS" && matches!(word.as_str(), "is" | "not" | "and" | "or")
        }) {
            return false;
        }
        // Kotlin has no struct/object literals: `{ ... }` after a call target
        // in an assignment (`server.handler = ServletContextHandler().apply { ... }`)
        // is a trailing lambda block, not an aggregate value. Keep `val`/`var`
        // initializers, `get()`/`set()` accessors, and `object :` expressions on
        // their existing path.
        if self.lang.tag == "KT" && self.is_kotlin_assign_trailing_lambda() {
            return true;
        }
        // `new List<int>() { 1, 2, 3 }`, `new() { ... }`, `return new[] { ... }`:
        // a C# object, collection, or array initialiser is part of the
        // enclosing expression, not a statement block.
        if self.lang.tag == "CS" && (self.cs_new_initialiser() || self.cs_arrow_value(&last)) {
            return false;
        }
        // `new Boolean[] { Boolean.FALSE, Boolean.TRUE }`: in Java a `{` after
        // `]` is an array initialiser, never a statement block.
        if self.lang.tag == "JAVA" && self.is_op(&last, b"]") {
            return false;
        }
        let assign = self.top_level_assign(&self.stmt);
        // `T a = (T){ 0, YES };`: a value of the type in the brackets.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") && self.is_op(&last, b")") {
            let group = assign.filter(|&at| self.stmt.get(at + 1).is_some_and(|next| self.is_op(next, b"(")));
            if group.and_then(|at| self.group_at(&self.stmt, at + 1)).is_some_and(|(_, close)| close + 1 == self.stmt.len()) {
                return false;
            }
        }
        !(assign.is_some() && !self.is_op(&last, b")"))
    }

    /// Whether `self.stmt` is a Kotlin assignment (`lhs = rhs`) whose RHS ends
    /// in a call target followed by a trailing lambda `{ ... }` (not a
    /// `val`/`var` declaration, `get()`/`set()` accessor, or `object :` expr).
    fn is_kotlin_assign_trailing_lambda(&self) -> bool {
        let Some(eq) = self.top_level_assign(&self.stmt) else {
            return true;
        };
        let lhs = &self.stmt[..eq];
        let rhs = &self.stmt[eq + 1..];
        if lhs.iter().any(|t| t.kind == Kind::Ident && matches!(self.raw(t), b"val" | b"var")) {
            return false;
        }
        if lhs
            .windows(2)
            .any(|w| w[0].kind == Kind::Ident && matches!(self.raw(&w[0]), b"get" | b"set") && self.is_op(&w[1], b"("))
        {
            return false;
        }
        if rhs.iter().any(|t| t.kind == Kind::Ident && self.raw(t) == b"object") {
            return false;
        }
        true
    }

    /// Whether the statement so far ends inside the pattern of a `let`
    /// condition: `if let Self::Enabled`, `while let Some(Node::Branch`, and the
    /// later links of a let-chain. Everything between a condition's `let` and
    /// its binding `=` is a pattern, so a brace there names fields.
    fn rust_let_pattern_open(&self) -> bool {
        let Some(at) = self.stmt.iter().rposition(|token| token.kind == Kind::Ident && self.raw(token) == b"let") else {
            return false;
        };
        let opens_condition = at > 0 && {
            let before = &self.stmt[at - 1];
            (before.kind == Kind::Ident && matches!(self.raw(before), b"if" | b"while"))
                || (before.kind == Kind::Op && matches!(self.raw(before), b"&&" | b"||"))
        };
        if !opens_condition {
            return false;
        }
        let mut depth = 0i32;
        for token in &self.stmt[at + 1..] {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"=" if depth == 0 => return false,
                    _ => {}
                }
            }
        }
        true
    }

    /// Whether the brace just read opens a struct literal's field list rather
    /// than a block. Read as a block, `Kinds { definitions: A }` binds
    /// `definitions` as a statement of its own and the value the literal
    /// carries is lost.
    ///
    /// The shape is a key behind the brace (`definitions:`) or a shorthand
    /// field, which is a bare name (`Reader { bytes, pos: 0 }`). A path is the
    /// only thing that can name a struct, so the caller checks that first, and
    /// the definition keywords and the arm and control openers are decided
    /// above; what is left to rule out is a block in expression position, whose
    /// body can read as a shorthand list but carries a statement separator.
    fn field_key_ahead(&mut self) -> bool {
        // Kotlin has no struct/object literals; `{ ... }` is always a block or lambda.
        if self.lang.tag == "KT" {
            return false;
        }
        let first = self.peek_word(0);
        // C/C++ designated initialiser: `T x{ .field = val, ... }`.
        // A leading `.ident =` inside `{ ... }` is never a statement block.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") && self.is_op(&first, b".") {
            let second = self.peek_word(1);
            let third = self.peek_word(2);
            if second.kind == Kind::Ident && self.is_op(&third, b"=") {
                return !self.statements_ahead();
            }
        }
        if first.kind != Kind::Ident {
            return false;
        }
        // `if name == nil { return }`, `for { break }`: the word behind the brace
        // opens a statement, and Go has no shorthand field, so a bare word there
        // is never a key. Read as one, the brace was a value and the statement
        // behind it merged into the condition.
        if self.lang.tag == "GO"
            && std::str::from_utf8(self.raw(&first)).is_ok_and(|word| GO_STATEMENT_OPENERS.contains(&word))
        {
            return false;
        }
        // `let B {\n ref a,\n ref mut c,\n } = *b;`: in a Rust pattern `ref`
        // and `mut` are binding modes in front of a shorthand field, so the
        // key is the word after them. Read as the key, `ref` made the brace a
        // block and the destructuring statement lost its targets.
        let mut key = 0;
        if self.lang.tag == "RS" {
            while key < 2 {
                let token = self.peek_word(key);
                if token.kind == Kind::Ident && matches!(self.raw(&token), b"ref" | b"mut") {
                    key += 1;
                } else {
                    break;
                }
            }
            if self.peek_word(key).kind != Kind::Ident {
                return false;
            }
        }
        let after = self.peek_word(key + 1);
        let field = self.is_op(&after, b":") || self.is_op(&after, b",") || self.is_op(&after, b"}");
        field && !self.statements_ahead()
    }

    /// Whether the brace just read holds statements before it closes. A field
    /// list is one expression, so a separator or a binding at the brace's own
    /// depth is the mark of a block the shapes above could not tell apart.
    fn statements_ahead(&mut self) -> bool {
        let mut depth = 0i32;
        for at in 0..MAX_BRACE_SCAN {
            let token = self.peek_token(at);
            match token.kind {
                Kind::Eof => return false,
                Kind::Op => match self.raw(&token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" => depth -= 1,
                    b"}" if depth == 0 => return false,
                    b"}" => depth -= 1,
                    b";" if depth == 0 => return true,
                    _ => {}
                },
                Kind::Ident if depth == 0 && matches!(self.raw(&token), b"let") => return true,
                _ => {}
            }
        }
        // A body longer than the scan is a block: a field list that long is not
        // a shape this reader has to win.
        true
    }

    /// Whether the brace just read sits in the children of a JSX element: an
    /// opening tag (`<name …>` or `<>`) already closed, and what follows it is
    /// children. `<T>(x: T) => …` is a generic arrow — its `(` follows the tag
    /// it would need — so it is not this shape.
    fn jsx_children_open(&self) -> bool {
        let mut depth = 0i32;
        let mut open = None;
        for (index, token) in self.stmt.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b"<" if depth == 0 => {
                    let tag = self.stmt.get(index + 1).is_some_and(|next| {
                        next.kind == Kind::Ident || self.is_op(next, b">")
                    });
                    open = tag.then_some(index);
                }
                b">" if depth == 0 && open.is_some() => {
                    return self
                        .stmt
                        .get(index + 1)
                        .is_none_or(|next| !self.is_op(next, b"("));
                }
                _ => {}
            }
        }
        // The tag has not closed yet: this brace is inside it, and the shapes
        // above already read an attribute's `{` as a literal.
        false
    }

    /// Whether `follower` stands behind the brace that closes the one just read.
    /// `{` does behind a composite literal written where a block could also
    /// start (`range []T{ … } {`), `.` behind an anonymous class's body.
    fn brace_closes_before(&mut self, follower: &[u8]) -> bool {
        let mut depth = 1i32;
        for at in 0..MAX_BRACE_SCAN {
            let token = self.peek_token(at);
            if token.kind == Kind::Eof {
                return false;
            }
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(&token) {
                b"{" => depth += 1,
                b"}" => {
                    depth -= 1;
                    if depth == 0 {
                        let next = self.peek_token(at + 1);
                        return next.kind == Kind::Op && self.raw(&next) == follower;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn expr_class_at(&self, toks: &[Token]) -> Option<usize> {
        if !matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") {
            return None;
        }
        let mut depth = 0i32;
        for (i, token) in toks.iter().enumerate().rev() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b")" | b"]" | b"}" => depth += 1,
                    b"(" | b"[" | b"{" => {
                        if depth == 0 {
                            return None;
                        }
                        depth -= 1;
                    }
                    b"," | b";" if depth == 0 => return None,
                    _ => {}
                }
            } else if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"class" {
                let member = i > 0 && toks.get(i - 1).is_some_and(|t| t.kind == Kind::Op && matches!(self.raw(t), b"." | b"?."));
                let key = toks.get(i + 1).is_some_and(|t| self.is_op(t, b":"));
                if !member && !key {
                    return Some(i);
                }
            }
        }
        None
    }

    fn function_word_in_tail(&self) -> bool {
        let mut depth = 0usize;
        let mut open = None;
        for (index, token) in self.stmt.iter().enumerate().rev() {
            if self.is_op(token, b")") {
                depth += 1;
            } else if self.is_op(token, b"(") {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    open = Some(index);
                    break;
                }
            }
        }
        let Some(mut cursor) = open else { return false };
        if cursor > 0 && self.is_op(&self.stmt[cursor - 1], b">") {
            let mut angle = 0usize;
            for index in (0..cursor).rev() {
                if self.is_op(&self.stmt[index], b">") {
                    angle += 1;
                } else if self.is_op(&self.stmt[index], b"<") {
                    angle -= 1;
                    if angle == 0 {
                        cursor = index;
                        break;
                    }
                }
            }
        }
        if cursor > 0 && self.stmt[cursor - 1].kind == Kind::Ident {
            if self.lang.defs.iter().any(|word| word.as_bytes() == self.raw(&self.stmt[cursor - 1])) {
                return true;
            }
            // `Run(delegate (Row row) {`
            if self.lang.tag == "CS" && self.raw(&self.stmt[cursor - 1]) == b"delegate" {
                return true;
            }
            cursor -= 1;
        }
        if cursor > 0 && self.is_op(&self.stmt[cursor - 1], b"*") {
            cursor -= 1;
        }
        cursor > 0
            && self.stmt[cursor - 1].kind == Kind::Ident
            && self.lang.defs.iter().any(|word| word.as_bytes() == self.raw(&self.stmt[cursor - 1]))
    }

    /// Advance past leading modifiers, including Rust attributes (`#[...]`,
    /// `#![...]`) and visibility groups such as `pub(crate)` or `pub(super)`.
    fn skip_modifiers(&self, toks: &[Token]) -> usize {
        let mut index = 0;
        loop {
            if self.lang.tag == "RS" && toks.get(index).is_some_and(|t| self.is_op(t, b"#")) {
                let open = if toks.get(index + 1).is_some_and(|t| self.is_op(t, b"!")) {
                    index + 2
                } else {
                    index + 1
                };
                if toks.get(open).is_some_and(|t| self.is_op(t, b"[")) {
                    if let Some((_, close)) = self.group_at(toks, open) {
                        index = close + 1;
                        continue;
                    }
                    break;
                }
            }
            // `@SuppressWarnings("x")\nprivate record Person(...)`: a Java
            // annotation on its own line sits where the modifiers do, and a
            // head that is not skipped is no class head at all - the record
            // fell through to the function rule and opened a `function`
            // symbol named Person that the tree does not write. `@interface`
            // is not an annotation here; the class head below reads it.
            if self.lang.tag == "JAVA"
                && toks.get(index).is_some_and(|t| self.is_op(t, b"@"))
                && self.word_at(toks, index + 1).as_deref() != Some("interface")
            {
                let mut next = index + 1;
                if toks.get(next).is_some_and(|t| t.kind == Kind::Ident) {
                    next += 1;
                    while toks.get(next).is_some_and(|t| self.is_op(t, b"."))
                        && toks.get(next + 1).is_some_and(|t| t.kind == Kind::Ident)
                    {
                        next += 2;
                    }
                    if toks.get(next).is_some_and(|t| self.is_op(t, b"(")) {
                        if let Some((_, close)) = self.group_at(toks, next) {
                            next = close + 1;
                        } else {
                            break;
                        }
                    }
                    index = next;
                    continue;
                }
            }
            if self.lang.tag == "KT" && toks.get(index).is_some_and(|t| self.is_op(t, b"@")) {
                let mut next = index + 1;
                if toks.get(next).is_some_and(|t| t.kind == Kind::Ident) {
                    next += 1;
                    while toks.get(next).is_some_and(|t| self.is_op(t, b"."))
                        && toks.get(next + 1).is_some_and(|t| t.kind == Kind::Ident)
                    {
                        next += 2;
                    }
                    if toks.get(next).is_some_and(|t| self.is_op(t, b"(")) {
                        if let Some((_, close)) = self.group_at(toks, next) {
                            next = close + 1;
                        } else {
                            break;
                        }
                    }
                    index = next;
                    continue;
                }
            }
            let Some(word) = self.word_at(toks, index) else { break };
            if self.lang.defs.contains(&word.as_str()) || self.lang.classes.contains(&word.as_str()) {
                break;
            }
            // `data(int size)`: other languages' modifiers name things in C++.
            if self.lang.tag == "CPP" && matches!(word.as_str(), "data" | "open" | "local" | "module" | "shared" | "view") {
                break;
            }
            // Kotlin writes `actual fun`, `expect class`, `suspend fun` and
            // `operator fun`: these words bind nothing and sit where the other
            // languages put `public`, so the declaration behind them is the
            // definition the line writes. Left unskipped, the word was taken for
            // the statement's first word and the function it declares went
            // unregistered - `actual fun w(): L = f(X)` kept its event on the
            // module and lost the symbol.
            let kotlin_modifier = self.lang.tag == "KT"
                && matches!(
                    word.as_str(),
                    "actual" | "expect" | "suspend" | "operator" | "infix" | "tailrec" | "lateinit" | "noinline"
                        | "crossinline" | "vararg" | "reified" | "annotation" | "enum" | "inner" | "value"
                );
            // Scala writes `case class`, `implicit class` and `case object`:
            // `case` and `implicit` bind nothing, and leaving them in front of
            // the head made `class_head` miss the declaration, so the one-pass
            // reader opened a function symbol where the CST wrote a class.
            let scala_modifier = self.lang.tag == "SCALA" && matches!(word.as_str(), "case" | "implicit");
            // `pub const fn` and `pub const unsafe extern "C" fn`: in Rust
            // `const` qualifies a function item just like `async` and `unsafe`.
            let rust_modifier = self.lang.tag == "RS" && word == "const";
            if !MODIFIERS.contains(&word.as_str()) && !kotlin_modifier && !rust_modifier && !scala_modifier {
                break;
            }
            index += 1;
            if self.lang.tag == "RS" && word == "pub" && toks.get(index).is_some_and(|t| self.is_op(t, b"(")) {
                if let Some((_, close)) = self.group_at(toks, index) {
                    index = close + 1;
                } else {
                    break;
                }
            } else if self.lang.tag == "SCALA"
                && matches!(word.as_str(), "private" | "protected")
                && toks.get(index).is_some_and(|t| self.is_op(t, b"["))
            {
                // `private[akka] class X`, `protected[this] val x`: the
                // qualifier is a modifier, not a type argument. Left in front
                // of the head it stopped `class_head` from seeing `class`, so
                // every such declaration was filed as a function (`kind 1`)
                // and lost its symbol against the CST's class.
                if let Some((_, close)) = self.group_at(toks, index) {
                    index = close + 1;
                } else {
                    break;
                }
            } else if self.lang.tag == "RS"
                && word == "extern"
                && toks.get(index).is_some_and(|t| t.kind == Kind::Str)
            {
                index += 1;
            }
        }
        index
    }

    /// Advance past leading Rust attributes (`#[...]` / `#![...]`) before a declaration head.
    fn skip_rs_attrs(&self, toks: &[Token]) -> usize {
        let mut index = 0;
        while self.lang.tag == "RS" && toks.get(index).is_some_and(|t| self.is_op(t, b"#")) {
            let next = if toks.get(index + 1).is_some_and(|t| self.is_op(t, b"!")) {
                index + 2
            } else {
                index + 1
            };
            if toks.get(next).is_some_and(|t| self.is_op(t, b"[")) {
                if let Some((_, close)) = self.group_at(toks, next) {
                    index = close + 1;
                    continue;
                }
            }
            break;
        }
        // `[RunWith(typeof(StubRunner))] class Foo`: C# attributes precede the
        // declaration header; skipping them keeps `RunWith(...)` from looking
        // like a function header in `c_style_head`.
        while self.lang.tag == "CS" && toks.get(index).is_some_and(|t| self.is_op(t, b"[")) {
            if let Some((_, close)) = self.group_at(toks, index) {
                if close + 1 < toks.len() {
                    index = close + 1;
                    continue;
                }
            }
            break;
        }
        index
    }

    fn has_def_word(&self, toks: &[Token]) -> bool {
        let index = self.skip_modifiers(toks);
        self.word_at(toks, index).is_some_and(|word| {
            self.lang.defs.contains(&word.as_str())
                || (self.lang.tag == "RS" && self.lang.classes.contains(&word.as_str()))
        })
    }

    /// A `function` expression in a statement that continues past its closing
    /// brace (`return r = a, n = function() { ... }, n()`), where no open bracket
    /// marks expression position.
    fn expr_function(&self, stmt: &[Token]) -> bool {
        if !stmt.last().is_some_and(|token| self.is_op(token, b")")) {
            return false;
        }
        if self.head_word(stmt).is_some_and(|word| self.is_control(word.as_str())) {
            return false;
        }
        if self.function_head(stmt, true).is_some() {
            return false;
        }
        let mut depth = 0i32;
        for token in stmt {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    _ => {}
                }
            } else if depth == 0
                && token.kind == Kind::Ident
                && self.lang.defs.iter().any(|word| word.as_bytes() == self.raw(token))
            {
                return true;
            }
        }
        false
    }

    fn rust_label_prefix(&self, stmt: &[Token]) -> usize {
        if self.lang.tag != "RS" {
            return 0;
        }
        match (stmt.first(), stmt.get(1), stmt.get(2)) {
            (Some(first), Some(colon), _)
                if first.kind == Kind::Ident && self.raw(first).starts_with(b"'") && self.is_op(colon, b":") =>
            {
                2
            }
            (Some(quote), Some(name), Some(colon))
                if self.is_op(quote, b"'") && name.kind == Kind::Ident && self.is_op(colon, b":") =>
            {
                3
            }
            _ => 0,
        }
    }

    fn open_block(&mut self) {
        let mut stmt = std::mem::take(&mut self.stmt);
        // `Pat if guard => {`: an arm header is a pattern and a guard, and the
        // guard is an expression whose calls are facts. The header opens the
        // arm's block and is consumed there, so nothing formed it and every
        // call written in a guard (`_ if c.peek() == b'/' =>`) was missing
        // from the record. Read the guard on its own: the pattern before the
        // `if` is not a value, and the arm's body is the block that follows.
        if let Some(arrow) = stmt.iter().rposition(|token| self.is_op(token, b"=>")) {
            if let Some(if_at) = stmt[..arrow]
                .iter()
                .position(|token| token.kind == Kind::Ident && self.raw(token) == b"if")
            {
                let guard: Vec<Token> = stmt[if_at + 1..arrow].to_vec();
                if !guard.is_empty() {
                    self.with_emit(&guard, |emit, out| emit.mix(out, 0));
                }
            }
        }
        // `'descend: loop { … }` and `'label: { … }`: the label names the loop
        // or block for `continue`/`break` and is not its value. The CST writes
        // no event for the label, so the label and its colon are dropped.
        let label = self.rust_label_prefix(&stmt);
        if label > 0 {
            let control = stmt
                .get(label)
                .filter(|token| token.kind == Kind::Ident)
                .map(|token| self.raw(token))
                .is_some_and(|word| matches!(word, b"loop" | b"while" | b"for"));
            if stmt.len() == label || (control && stmt.len() > label) {
                stmt.drain(..label);
            }
        }
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC" | "CS")
            && stmt.len() >= 2
            && stmt[0].kind == Kind::Ident
            && self.is_op(&stmt[1], b":")
            && !matches!(self.word_at(&stmt, 0).as_deref(), Some("case") | Some("default"))
        {
            stmt.drain(..2);
        }
        // `case 1: if (x) {`: the block belongs to the statement behind the label.
        if self.lang.tag == "JAVA" && matches!(self.word_at(&stmt, 0).as_deref(), Some("case" | "default")) {
            if let Some(end) = self.case_label_end(&stmt).filter(|&end| end + 1 < stmt.len()) {
                if self.top().kind == FrameKind::Control {
                    self.event("[\"e\"]");
                }
                stmt.drain(..=end);
            }
        }
        // `if (path != null) try (…) {`: the block is the inner statement's, and
        // the headers in front of it are read as if they stood alone.
        while self.lang.tag == "JAVA" && !self.rearmed && matches!(self.word_at(&stmt, 0).as_deref(), Some("if" | "while" | "for")) {
            let Some(end) = self.matching_close(&stmt, 1).filter(|&end| end + 1 < stmt.len()) else { break };
            let header: Vec<Token> = stmt.drain(..=end).collect();
            self.control_condition(&header);
        }
        let in_expression = !self.brackets.is_empty();
        let rearmed = std::mem::take(&mut self.rearmed);
        let start_col = stmt.first().map_or(0, |token| token.col);
        // An arrow written at the start of a statement has no open bracket to
        // mark it as an expression (`return (rng, ...) => {`), but it is still
        // a function of its own: the CST makes it a symbol and files its body
        // there, and keeping the body in the enclosing symbol made every line
        // inside look lost.
        // Only where `=>` is an arrow. In Rust it is a match arm and in Elixir
        // it is a case clause: both are statements of the enclosing block, and
        // reading them as functions moved every following line into a symbol
        // the CST never made (rust 345 -> 417).
        // `type Fn = (x: number) => void` has an arrow and is still a type: the
        // statement is skipped as a declaration, and opening a function here
        // left `Fn` with a return event the CST never writes.
        let type_declaration = matches!(self.lang.tag, "TS" | "TSX") && self.type_declaration(&stmt);
        let arrow = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
            && !type_declaration
            && stmt.last().is_some_and(|token| self.is_op(token, b"=>"))
            // `const variance = (values) => {` is named by the assignment, and
            // taking it here made an `<anonymous>` twin the CST never has. A
            // member target (`module.exports = (a) => {`) is the case the
            // assignment cannot name, so that one stays anonymous.
            && self.top_level_assign(&stmt).map_or(true, |equal| {
                stmt[..equal].iter().any(|token| self.is_op(token, b".") || self.is_op(token, b"["))
                    || stmt[equal + 1..].iter().any(|token| self.is_op(token, b"?"))
            });
        let expr_function = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
            && !type_declaration
            && !in_expression
            && !arrow
            && self.expr_function(&stmt);
        if in_expression {
            if let Some(at) = self.expr_class_at(&stmt) {
                if let Some((name, bases)) = self.assigned_class_head(&stmt[at..]) {
                    let brackets = std::mem::take(&mut self.brackets);
                    let mut depth = 0i32;
                    let mut ext = None;
                    let mut imp = None;
                    for (i, t) in stmt[at..].iter().enumerate() {
                        if t.kind == Kind::Op {
                            match self.raw(t) {
                                b"(" | b"[" | b"{" => depth += 1,
                                b")" | b"]" | b"}" => depth -= 1,
                                _ => {}
                            }
                        } else if depth == 0 && t.kind == Kind::Ident {
                            if ext.is_none() && self.raw(t) == b"extends" {
                                ext = Some(at + i);
                            } else if ext.is_some() && self.raw(t) == b"implements" {
                                imp = Some(at + i);
                                break;
                            }
                        }
                    }
                    if let Some(ext_at) = ext {
                        if let Some(imp_at) = imp {
                            stmt.truncate(imp_at);
                        }
                        stmt.drain(at..ext_at + 1);
                    } else {
                        stmt.truncate(at);
                    }
                    self.push_class(name, bases, start_col, Some((stmt, brackets)));
                    return;
                }
            }
        }
        // `if err, done := func() (error, bool) {` … `}(); done {`: the function
        // is a value inside the header, and no one name is assigned to it.
        let header_function = !rearmed
            && self.go_header(&stmt)
            && self.go_signature_start(&stmt).is_some()
            && self.function_head(&stmt, true).is_none();
        let block_literal = self.objc_block_head(&stmt);
        if in_expression || arrow || expr_function || header_function || block_literal.is_some() {
            // `else h(function() { … });`: the brace opens a function inside the
            // arm's statement, not the arm's block. The arm ends with that
            // statement, so it is settled here rather than carried into the
            // function body: left pending, the body's first statement would
            // claim the arm and pop a frame of its own, and the control frame
            // then outlived the branch and swallowed the `}` that closes the
            // enclosing function.
            if rearmed {
                self.final_arm(&stmt);
                // `else if (x) f(function () { … });` carries a header of its
                // own and its condition is a value; a plain `else f(...)` has
                // no condition, and reading the call as one invented an event
                // the CST never writes.
                if self.word_at(&stmt, 1).as_deref() == Some("if") {
                    self.control_condition(&stmt);
                }
                self.event("[\"j\"]");
                if self.frames.len() > 1 {
                    self.pop_frame();
                }
            }
            // A block literal is a constant of the statement it is written in,
            // and its own statements belong to the method around it.
            if let Some(at) = block_literal {
                stmt.truncate(at);
                let brackets = std::mem::take(&mut self.brackets);
                let symbol = self.top().symbol;
                let class = self.top().class.clone();
                let receiver = self.top().receiver.clone();
                let saved = Some(SavedStmt::Expr(stmt, brackets, self.declaring));
                self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved, defines: None, type_only: false, initialiser: false, enumerators: false });
                return;
            }
            let head = self.lambda_head(&stmt);
            let brackets = std::mem::take(&mut self.brackets);
            if self.lang.tag == "GO" && matches!(self.word_at(&stmt, 0).as_deref(), Some("var" | "const")) {
                self.go_note_var_decl(&stmt);
            }
            self.push_function(head, start_col, Some((stmt, brackets)));
            return;
        }
        if rearmed {
            self.final_arm(&stmt);
            self.control_condition(&stmt);
            self.stmt.clear();
            return;
        }
        let scoped = self.cs_scoped_headers(&stmt);
        stmt.drain(..scoped);
        // `case 1:` and `default:` label the block that follows: the CST writes
        // no event for the label, and a label is not a value.
        let label_only = matches!(
            self.word_at(&stmt, 0).as_deref(),
            Some("case") | Some("default")
        );
        if !label_only {
            self.import_of(&stmt);
        }
        if let Some(at) = self.java_enum_constant(&stmt) {
            // `RED(255) { int hue() { … } }`: the members of the constant are
            // members of the enum.
            self.java_enum_arguments(&stmt, at);
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            self.frames.push(Frame { kind: FrameKind::Class, symbol, class, receiver: String::new(), col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
        } else if matches!(self.lang.tag, "JAVA" | "OBJC")
            && self.word_at(&stmt, 0).as_deref() == Some("synchronized")
            && stmt.get(1).is_some_and(|token| self.is_op(token, b"("))
        {
            // `synchronized (lock) {` reads the lock and runs its block.
            self.expression_event_at("x", &stmt[1..], stmt[0].line);
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
        } else if label_only || self.lang.tag == "OBJC" && self.word_at(&stmt, 0).as_deref() == Some("autoreleasepool") {
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
        } else if self.head_word(&stmt).is_some_and(|word| word == "extern")
            && (self.lang.tag == "RS"
                || (matches!(self.lang.tag, "C" | "CPP" | "OBJC")
                    && stmt.get(1).is_some_and(|token| token.kind == Kind::Str)))
        {
            // `extern "C" {`: a block header, and the CST writes no event for it.
            // The lexer's `m:[n:extern,0]` was a fact the CST never had, and
            // every extern block lost its file (8 corpus files). The C family
            // reads a `.h` holding `namespace` as CPP, and the C++ grammar's
            // linkage_specification writes nothing either, so the guarded
            // headers lost the same event (19 rows on the croaring corpus).
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
        } else if self.lang.tag == "RS"
            && stmt.len() > 2
            && stmt.last().is_some_and(|token| self.raw(token) == b"else")
            && stmt.first().is_some_and(|token| self.raw(token) == b"let")
        {
            // The let half writes its assignment; the else's body is statements
            // of the enclosing symbol, and the header itself names nothing.
            let head: Vec<Token> = stmt[..stmt.len() - 1].to_vec();
            self.statement(&head);
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
        } else if let Some((name, bases)) = self.class_head(&stmt).or_else(|| Some((self.objc_enum_macro(&stmt)?, Vec::new()))).or_else(|| {
            matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
                .then(|| {
                    self.top_level_assign(&stmt)
                        .and_then(|equal| self.assigned_class_head(&stmt[equal + 1..]))
                })
                .flatten()
        }) {
            self.push_class(name, bases, start_col, None);
        } else if let Some((name, bases)) = self.assigned_class(&stmt) {
            self.push_class(name, bases, start_col, None);
        } else if let Some((name, bases)) = self.assigned_class_statement(&stmt) {
            self.push_class(name, bases, start_col, None);
        } else if let Some(head) = self.function_head(&stmt, true) {
            let js_family = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX");
            let assigned = head.assigned_name && js_family;
            // `return function map() {` / `const v = function m() {`: the
            // keyword does not open the statement, so the function is a value
            // inside it, and `}.call(this)` goes on with that statement. Not
            // kept, the tail became an `x` event on the closing line that the
            // CST, which writes one `r` with the call, never has (node's
            // streams/operators.js).
            let named = js_family
                && !head.assigned_name
                && self
                    .word_at(&stmt, self.skip_modifiers(&stmt))
                    .is_some_and(|word| !self.lang.defs.contains(&word.as_str()));
            self.go_note_literal_binding(&stmt);
            self.push_function(head, start_col, None);
            // `if done := func() bool {` … `}(); done {`: the header goes on
            // behind the function it assigns.
            if self.go_header(&stmt) {
                let stmt = std::mem::take(&mut stmt);
                let brackets = std::mem::take(&mut self.brackets);
                if let Some(frame) = self.frames.last_mut() {
                    frame.saved = Some(SavedStmt::Expr(stmt, brackets, false));
                }
            } else if assigned || named {
                let declarator = self.declaring || self.declarator_list_in(&stmt);
                let stmt = std::mem::take(&mut stmt);
                let brackets = std::mem::take(&mut self.brackets);
                if let Some(frame) = self.frames.last_mut() {
                    frame.saved = Some(if assigned {
                        SavedStmt::Assigned(stmt, brackets, declarator)
                    } else {
                        SavedStmt::Named(stmt, brackets, declarator)
                    });
                }
            }
        } else if self.head_word(&stmt).is_some_and(|word| self.is_control(word.as_str())) {
            self.open_control(&stmt, start_col);
        } else {
            let typedef_block = matches!(self.lang.tag, "C" | "CPP" | "OBJC")
                && self.head_word(&stmt).as_deref() == Some("typedef");
            // `macro name {`: a definition header names no value; the
            // rules are read as a type body (see `decl_macro_head`).
            let decl_macro = self.lang.tag == "RS" && self.decl_macro_head(&stmt);
            // `get() { ... }` / `set(value) { ... }`: block-bodied Kotlin
            // property accessors at file or class scope are member headers,
            // not calls to `get`/`set`.
            let kt_accessor = self.lang.tag == "KT" && self.kotlin_accessor_block_head(&stmt);
            if !decl_macro && !kt_accessor {
                self.statement(&stmt);
            }
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col: start_col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
            if typedef_block {
                self.typedef_block = Some(self.frames.len());
            }
        }
        stmt.clear();
        self.stmt = stmt;
    }

    /// `using (Stream file = Open(path)) fixed (byte* p = data) …`: a header that
    /// scopes a resource is the statement written in it, and what follows is
    /// read as if it stood alone. The number of tokens the headers take.
    fn cs_scoped_headers(&mut self, stmt: &[Token]) -> usize {
        let mut at = 0;
        while self.lang.tag == "CS" {
            let word = at + usize::from(self.word_at(stmt, at).as_deref() == Some("await"));
            if !matches!(self.word_at(stmt, word).as_deref(), Some("using" | "fixed")) {
                break;
            }
            let Some(end) = self.matching_close(stmt, word + 1) else { break };
            self.statement(&stmt[word + 2..end]);
            at = end + 1;
        }
        at
    }

    /// `try (Reader in = open(path); lock) {`: a declared resource is the
    /// assignment it reads like, and a bare one states its name.
    fn java_resources(&mut self, header: &[Token]) {
        let mut depth = 0i32;
        let ends = header.split(|token| {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    _ => {}
                }
            }
            depth == 0 && self.is_op(token, b";")
        });
        let resources: Vec<&[Token]> = ends.filter(|resource| !resource.is_empty()).collect();
        for resource in resources {
            match resource.iter().position(|token| self.is_op(token, b"=")) {
                Some(equal) if equal > 0 => {
                    self.assignment(&resource[equal - 1..equal], &resource[equal + 1..], resource[0].line, false);
                }
                _ => self.expression_event("x", resource),
            }
        }
    }

    fn open_control(&mut self, mut stmt: &[Token], col: u32) {
        let mut peeled = false;
        // `if (a)` over `if (b) {`: every condition is an event of its own.
        while matches!(self.lang.tag, "C" | "CPP" | "OBJC") && matches!(self.word_at(stmt, 0).as_deref(), Some("if" | "for" | "while")) {
            let Some(end) = self.matching_close(stmt, 1) else { break };
            if !matches!(self.word_at(stmt, end + 1).as_deref(), Some("if" | "for" | "while" | "switch")) {
                break;
            }
            if self.word_at(stmt, 0).as_deref() == Some("for") {
                self.loop_header(&stmt[2..end], stmt[0].line);
            } else {
                self.expression_event("x", &stmt[2..end]);
            }
            self.event("[\"b\"]");
            stmt = &stmt[end + 1..];
        }
        while matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX" | "CS")
            && self
                .word_at(stmt, 0)
                .as_deref()
                .is_some_and(|w| matches!(w, "if" | "for" | "while") || (self.lang.tag == "CS" && matches!(w, "foreach" | "lock")))
        {
            let Some(end) = self.matching_close(stmt, 1) else { break };
            // `for (const e of expr) switch (e.kind) {`: a braceless body may
            // be a `switch` as well, and its subject is its own event to the
            // CST. Left on the loop's statement, it merged into the binding's
            // value (`m:[n:expr,n:e.kind]` against `n:expr`).
            if !self
                .word_at(stmt, end + 1)
                .as_deref()
                .is_some_and(|w| {
                    matches!(w, "if" | "for" | "while" | "switch") || (self.lang.tag == "CS" && matches!(w, "foreach" | "lock"))
                })
            {
                break;
            }
            if matches!(self.word_at(stmt, 0).as_deref(), Some("for" | "foreach")) {
                self.loop_header(&stmt[2..end], stmt[0].line);
            } else {
                self.expression_event("x", &stmt[2..end]);
            }
            peeled = true;
            self.event("[\"b\"]");
            stmt = &stmt[end + 1..];
        }
        let clauses = self.lang.tag == "OBJC" && stmt.iter().any(|token| self.is_op(token, b";"));
        if (peeled
            || clauses
            || (matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && stmt.iter().any(|t| self.is_op(t, b","))
                && stmt.iter().any(|t| self.is_op(t, b";"))))
            && self.word_at(stmt, 0).as_deref() == Some("for")
        {
            if let Some(end) = self.matching_close(stmt, 1) {
                self.loop_header(&stmt[2..end], stmt[0].line);
                self.event("[\"b\"]");
                let symbol = self.top().symbol;
                let class = self.top().class.clone();
                let receiver = self.top().receiver.clone();
                self.frames.push(Frame { kind: FrameKind::Control, symbol, class, receiver, col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
                return;
            }
        }
        self.control_condition_before(stmt);
        self.event("[\"b\"]");
        self.loop_binding(stmt);
        let symbol = self.top().symbol;
        let class = self.top().class.clone();
        let receiver = self.top().receiver.clone();
        self.frames.push(Frame { kind: FrameKind::Control, symbol, class, receiver, col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
    }

    /// `["f"]`: this arm has no condition, so the arms together cover every case.
    fn final_arm(&mut self, header: &[Token]) {
        if self.word_at(header, 0).as_deref() == Some("else") && header.len() == 1 {
            self.event("[\"f\"]");
        }
    }

    fn control_condition(&mut self, stmt: &[Token]) {
        self.control_condition_before(stmt);
        self.loop_binding(stmt);
    }

    /// Where the statement's head word sits: `async for row in xs` and
    /// `async with … as x` bind exactly like their plain forms, and the
    /// modifier is not a binder (it was read as one, so the target list was
    /// `["async","row"]` and the file fell back).
    fn binding_head(&self, stmt: &[Token]) -> usize {
        let word = |index: usize| stmt.get(index).filter(|token| token.kind == Kind::Ident).map(|token| self.raw(token));
        match word(0) {
            Some(b"async") if matches!(word(1), Some(b"for") | Some(b"with")) => 1,
            _ => 0,
        }
    }

    /// The colon of `(Item item : items)`, with or without its parentheses.
    /// The one of `(int i = a ? b : c; …)` stands behind an assignment.
    fn java_each_colon(&self, header: &[Token]) -> Option<usize> {
        let at = header.iter().position(|token| self.is_op(token, b":") || self.is_op(token, b"=") || self.is_op(token, b";"))?;
        (at > 0 && header[at - 1].kind == Kind::Ident && self.is_op(&header[at], b":")).then_some(at)
    }

    fn binding_index(&self, stmt: &[Token]) -> Option<usize> {
        // `for (Item item : items)`: a Java loop binds across its colon, and
        // `in`, `of` and `as` are names (`: List.of(a, b)`).
        if self.lang.tag == "JAVA" {
            return (self.word_at(stmt, 0).as_deref() == Some("for")).then(|| self.java_each_colon(&stmt[1..])).flatten().map(|at| at + 1);
        }
        // `if x in y` and `while x in y` test membership; only a loop, a
        // context manager or a handler binds a name across `in`/`of`/`as`.
        let head = self.binding_head(stmt);
        if let Some(first) = stmt.get(head).filter(|token| token.kind == Kind::Ident) {
            if !matches!(self.raw(first), b"for" | b"foreach" | b"with" | b"except" | b"catch" | b"rescue") {
                return None;
            }
        }
        let mut depth = 0;
        for (index, token) in stmt.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    _ => {}
                }
            }
            // Go's loop binds across `range`; `in` is an ordinary name there
            // (`for _, c := range in.comments` read the receiver `in` as the
            // keyword and bound `range` as the variable).
            // Python's `with f(lambda r: r in xs) as g:` binds across `as` alone.
            let binders: &[&[u8]] = match self.lang.tag {
                "GO" => &[b"range"],
                "PY" if self.word_at(stmt, head).as_deref() != Some("for") => &[b"as"],
                _ => &[b"in", b"of", b"as"],
            };
            if depth <= 1 && token.kind == Kind::Ident && index > head && binders.contains(&self.raw(token)) {
                return Some(index);
            }
        }
        None
    }

    /// Rust `let` patterns inside a condition: `if let Some(v) = x` and the
    /// let-chain `if a && let Some(v) = f() { … }`. Everything between a `let`
    /// and its binding `=` is a pattern, and a pattern is not a value, so the
    /// constructors inside it (`Some(`, `Tok::Open(`) were read as calls the CST
    /// never writes. `leading` allows the strip to start at the first token,
    /// which is right for a condition slice and wrong for a statement (where a
    /// leading `let` is a declaration that has its own path).
    fn strip_let_patterns(&self, toks: &[Token], leading: bool) -> Vec<Token> {
        let mut out: Vec<Token> = Vec::with_capacity(toks.len());
        let mut index = 0;
        while index < toks.len() {
            let token = &toks[index];
            let after_operator = out
                .last()
                .is_some_and(|last| last.kind == Kind::Op && matches!(self.raw(last), b"&&" | b"||"));
            let after_keyword = out
                .last()
                .is_some_and(|last| last.kind == Kind::Ident && matches!(self.raw(last), b"if" | b"while"));
            let boundary = after_operator || after_keyword || (leading && index == 0);
            if boundary && token.kind == Kind::Ident && self.raw(token) == b"let" {
                let mut depth = 0i32;
                let mut at = index + 1;
                let mut equal = None;
                while at < toks.len() {
                    let next = &toks[at];
                    if next.kind == Kind::Op {
                        match self.raw(next) {
                            b"(" | b"[" | b"{" => depth += 1,
                            b")" | b"]" | b"}" => depth -= 1,
                            b"=" if depth == 0 => {
                                equal = Some(at);
                                break;
                            }
                            _ => {}
                        }
                    }
                    at += 1;
                }
                match equal {
                    Some(at) => {
                        index = at + 1;
                        continue;
                    }
                    None => {
                        out.push(token.clone());
                        index += 1;
                        continue;
                    }
                }
            }
            out.push(token.clone());
            index += 1;
        }
        out
    }

    fn control_condition_before(&mut self, stmt: &[Token]) {
        // `catch (IOException ioe)` declares the handler's variable and assigns
        // nothing: the CST writes no value for the header, and read as one the
        // parameter became an `x` event with an empty target list — 1,246
        // losses over 438 files, the second-largest java cluster in the dump.
        if self.lang.tag == "JAVA" && self.word_at(stmt, 0).as_deref() == Some("catch") {
            return;
        }
        if self.lang.tag == "JAVA" && self.word_at(stmt, 0).as_deref() == Some("try") {
            if let Some(end) = self.matching_close(stmt, 1) {
                self.java_resources(&stmt[2..end]);
            }
            return;
        }
        // Python's `match subject:` is a switch and `case pattern:` is a label:
        // neither writes a value the CST records, and the guard read both
        // events as lost the moment the CST (rightly) wrote nothing.
        if self.lang.tag == "PY" && matches!(self.raw(&stmt[0]), b"match" | b"case") {
            return;
        }
        if self.binding_index(stmt).is_none() && stmt.len() > 1 {
            // `if let (Some(d), Action::Reduce(p)) = (def, act)` binds a pattern
            // and calls nothing, and so does a let-chain: `if a && let Some(v) =
            // f() { … }`. Everything between a `let` and its binding `=` is a
            // pattern — read whole, its constructors became calls the CST never
            // writes (the largest rust cluster in the shape table, and the 15
            // files whose condition continues on a `&&` line).
            if self.lang.tag == "RS" {
                let kept = self.strip_let_patterns(&stmt[1..], true);
                if kept.len() != stmt.len() - 1 {
                    // The condition is stamped where it starts, which is where
                    // the CST stamps its `let_condition`. A pattern written over
                    // several lines leaves the first kept token — the value
                    // after `=` — lines below the `let`, and stamped there the
                    // one condition was two events no line could pair.
                    let start = stmt[1..]
                        .iter()
                        .find(|token| !(token.kind == Kind::Ident && matches!(self.raw(token), b"if" | b"while")))
                        .map_or(stmt[1].line, |token| token.line);
                    self.expression_event_at("x", &kept, start);
                    return;
                }
            }
            // `if err := f(); err != nil {`: the statement in a Go header runs
            // before the condition is read, and each is an event of its own.
            if self.go_header(stmt) {
                let first = if self.word_at(stmt, 0).as_deref() == Some("else") { 2 } else { 1 };
                if let Some(cut) = self.go_header_cut(stmt) {
                    if first < cut {
                        self.statement(&stmt[first..cut]);
                    }
                    if cut + 1 < stmt.len() {
                        self.go_note_short_decl(&stmt[cut + 1..]);
                        self.expression_event("x", &stmt[cut + 1..]);
                    }
                    return;
                }
                if first < stmt.len() {
                    self.go_note_short_decl(&stmt[first..]);
                }
            }
            self.expression_event("x", &stmt[1..]);
        }
    }

    /// Where the statement of a Go `if` or `switch` header ends: its one `;`
    /// outside brackets.
    fn go_header_cut(&self, stmt: &[Token]) -> Option<usize> {
        if !matches!(self.word_at(stmt, 0).as_deref(), Some("if" | "else" | "switch")) {
            return None;
        }
        let mut depth = 0i32;
        stmt.iter().position(|token| {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b";" => return depth == 0,
                    _ => {}
                }
            }
            false
        })
    }

    /// `for a, b in c`, `for (const a of b)`, `with c as a`.
    fn loop_binding(&mut self, stmt: &[Token]) {
        let Some(at) = self.binding_index(stmt) else { return };
        let is_with = self.raw(&stmt[at]) == b"as";
        let head = self.binding_head(stmt);
        let value_start = if is_with { self.with_item_start(&stmt[head + 1..at]) } else { 0 };
        let (mut targets, value) = if is_with {
            (&stmt[at + 1..], &stmt[head + 1 + value_start..at])
        } else {
            (&stmt[head + 1..at], &stmt[at + 1..])
        };
        if self.lang.tag == "JAVA" {
            // The type in front of the name binds nothing.
            let end = value.len() - usize::from(value.last().is_some_and(|token| self.is_op(token, b")")));
            self.assignment(&stmt[at - 1..at], &value[..end], stmt[0].line, false);
            return;
        }
        let items: Vec<Token>;
        if is_with && self.lang.tag == "PY" {
            items = self.with_targets(stmt, at);
            targets = &items;
        }
        // `for k, v := range xs` binds `k, v`: the `:=` (or `=`) before the
        // keyword is the operator, not a name in the target list.
        if self.lang.tag == "GO" && !is_with {
            if targets.last().is_some_and(|token| self.is_op(token, b":=") || self.is_op(token, b"=")) {
                targets = &targets[..targets.len() - 1];
            }
            if targets.is_empty() {
                return;
            }
        }
        self.assignment(targets, value, stmt[0].line, false);
    }

    /// The binders of every item of a Python `with`, from the first `as` at
    /// `at` on: `with A() as (a1, a2), B() as (b1, b2):` binds all four names,
    /// and the CST writes them as one target list. Read as everything after
    /// the first `as`, the second item's call ended the target list and its
    /// names were lost (test_with's `testEnterReturnsTuple`). The items are
    /// split on the commas at the depth of that `as`, so the parenthesised
    /// form `with (A() as a, B() as b):` splits the same way and its closing
    /// paren ends the list.
    fn with_targets(&self, stmt: &[Token], at: usize) -> Vec<Token> {
        let mut base = 0i32;
        for token in &stmt[..at] {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => base += 1,
                    b")" | b"]" | b"}" => base -= 1,
                    _ => {}
                }
            }
        }
        let mut out: Vec<Token> = Vec::new();
        let mut depth = base;
        let mut binding = true;
        let mut separator: Option<&Token> = None;
        for token in &stmt[at + 1..] {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => {
                        depth -= 1;
                        if depth < base {
                            break;
                        }
                    }
                    b"," if depth == base => {
                        binding = false;
                        separator = Some(token);
                        continue;
                    }
                    _ => {}
                }
            }
            if !binding {
                if depth == base && token.kind == Kind::Ident && self.raw(token) == b"as" {
                    binding = true;
                    out.extend(separator.cloned());
                }
                continue;
            }
            out.push(token.clone());
        }
        out
    }

    /// Where the context manager an `as` binds starts. `with open(a), open(b)
    /// as fh:` binds `fh` to the second item, not to the whole clause; read
    /// from the `with`, the value was a tuple of every item and the CST's one
    /// call had no partner. The last comma at the clause's own depth is the
    /// boundary, so commas inside an item's call or literal do not split it.
    /// `with (a(), b() as c):` keeps its items in one group, which the item
    /// does not close.
    fn with_item_start(&self, clause: &[Token]) -> usize {
        let mut depth = 0i32;
        for (index, token) in clause.iter().enumerate().rev() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b")" | b"]" | b"}" => depth += 1,
                b"(" | b"[" | b"{" if depth > 0 => depth -= 1,
                b"," | b"(" if depth == 0 => return index + 1,
                _ => {}
            }
        }
        0
    }

    /// A word that opens a control header. C#'s `lock` is one, like `if`: its
    /// condition is an expression, not a declaration.
    fn is_control(&self, word: &str) -> bool {
        if self.lang.tag == "JAVA" {
            return JAVA_CONTROL.contains(&word);
        }
        if self.lang.tag == "KT" {
            return KT_CONTROL.contains(&word);
        }
        if self.lang.tag == "PY" {
            return PY_CONTROL.contains(&word);
        }
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") {
            return C_CONTROL.contains(&word);
        }
        CONTROL.contains(&word) || (self.lang.tag == "CS" && word == "lock")
    }

    /// Whether `word` in front of a parameter list and a body defines nothing.
    fn names_nothing(&self, word: &str) -> bool {
        if self.lang.tag == "JAVA" {
            return JAVA_NOT_A_NAME.contains(&word);
        }
        NOT_A_NAME.contains(&word)
    }

    fn head_word(&self, toks: &[Token]) -> Option<String> {
        toks.iter().find(|token| token.kind == Kind::Ident).map(|token| self.text(token)).filter(|_| toks[0].kind == Kind::Ident)
    }

    fn add_symbol(&mut self, name: String, owner: String, kind: u8, line: u32, params: Vec<String>) -> usize {
        let base = if owner.is_empty() { name.clone() } else { format!("{owner}.{name}") };
        let taken = !self.taken.insert(base.clone());
        let mut key = if taken { format!("{base}@{line}") } else { base };
        // A third symbol of one name on one line (three anonymous functions
        // in a minified line) would repeat `base@line`, and a key is unique
        // within the file: the graph merged the two symbols under one id.
        // The CST's add_symbol numbers them the same way.
        if taken && !self.taken.insert(key.clone()) {
            let stem = key;
            let next = self.next_suffix.entry(stem.clone()).or_insert(2);
            let mut n = *next;
            key = format!("{stem}#{n}");
            while !self.taken.insert(key.clone()) {
                n += 1;
                key = format!("{stem}#{n}");
            }
            *next = n + 1;
        }
        let visibility = self.visibility(&name, line);
        self.facts.symbols.push(Symbol { key, name, owner, kind, line, end_line: line, params, visibility, ..Symbol::default() });
        self.facts.symbols.len() - 1
    }

    /// The text of a 1-based line, without its line break.
    fn line_text(&self, line: u32) -> &'a [u8] {
        let at = line.saturating_sub(1) as usize;
        let start = self.line_starts.get(at).copied().unwrap_or(0) as usize;
        let end = self.line_starts.get(at + 1).copied().map_or(self.src.len(), |next| next as usize);
        &self.src[start..end.min(self.src.len())]
    }

    /// Words on a line, so `exportedThing` is not the keyword `export`.
    fn line_words(&self, line: u32) -> Vec<&'a [u8]> {
        let text = self.line_text(line);
        let mut words = Vec::new();
        let mut start = None;
        for (at, byte) in text.iter().enumerate() {
            let word = byte.is_ascii_alphanumeric() || *byte == b'_';
            match (word, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    words.push(&text[from..at]);
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = start {
            words.push(&text[from..]);
        }
        words
    }

    fn line_has(&self, line: u32, word: &[u8]) -> bool {
        self.line_words(line).iter().any(|candidate| *candidate == word)
    }

    /// Whether a declaration is exported API. Conservative by construction:
    /// anything this reader cannot justify stays private.
    fn visibility(&self, name: &str, line: u32) -> u8 {
        match self.lang.tag {
            // `pub(crate)` is not API: the word is `pub` but the line also
            // opens a restriction group.
            "RS" => {
                let text = self.line_text(line);
                let restricted = text.windows(4).any(|window| window == b"pub(" || window == b"pub (");
                if self.line_has(line, b"pub") && !restricted { VIS_PUBLIC } else { VIS_PRIVATE }
            }
            // `declare function f(): void` is ambient API with no body: it is
            // exported even without an `export` keyword (every .d.ts
            // declaration is written this way).
            "JS" | "TS" => {
                if self.line_has(line, b"export") || self.line_has(line, b"declare") { VIS_PUBLIC } else { VIS_PRIVATE }
            }
            _ => VIS_PRIVATE,
        }
    }

    fn push_class(&mut self, name: String, bases: Vec<String>, col: u32, saved: Option<(Vec<Token>, Vec<u8>)>) {
        let line = self.last_line;
        let index = self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
        self.facts.symbols[index].bases = bases;
        let symbol = self.top().symbol;
        self.frames.push(Frame {
            kind: FrameKind::Class,
            symbol,
            class: name,
            receiver: String::new(),
            col,
            saved: saved.map(|(stmt, brackets)| SavedStmt::Expr(stmt, brackets, self.declaring)),
            defines: Some(index),
            type_only: false,
            initialiser: false,
        enumerators: false,
        });
    }

    fn push_function(&mut self, head: Head, col: u32, saved: Option<(Vec<Token>, Vec<u8>)>) {
        let index = self.define(head.name, head.owner, head.params, self.last_line);
        let class = self.facts.symbols[index].owner.clone();
        self.frames.push(Frame {
            kind: FrameKind::Function,
            symbol: index,
            class,
            receiver: head.receiver,
            col,
            saved: saved.map(|(stmt, brackets)| SavedStmt::Expr(stmt, brackets, self.declaring)),
            defines: Some(index),
        type_only: false,
        initialiser: false,
        enumerators: false,
        });
        for local in head.locals {
            self.go_note_local(&local);
        }
    }

    fn define(&mut self, name: String, owner: String, mut params: Vec<String>, line: u32) -> usize {
        let owner = if owner.is_empty() && self.top().kind == FrameKind::Class { self.top().class.clone() } else { owner };
        if params.first().is_some_and(|first| matches!(first.as_str(), "self" | "cls" | "this")) {
            params.remove(0);
        }
        if params.is_empty() {
            params = self.lang.implicit_params.iter().map(|param| param.to_string()).collect();
        }
        let name = if name.is_empty() { format!("<anonymous>@{line}") } else { name };
        self.add_symbol(name, owner, KIND_FUNCTION, line, params)
    }

    /// The module frame is never popped. A braceless `else` arm closed by its
    /// own statement and then by a `}` the reader had already matched
    /// (`} else\n    f();\n}`, two C files in corpus45-large) asked for one pop
    /// too many, and the next `top()` panicked and aborted the whole build.
    fn pop_frame(&mut self) -> Option<Frame> {
        if self.frames.len() <= 1 {
            return None;
        }
        let frame = self.frames.pop()?;
        if let Some(index) = frame.defines {
            self.facts.symbols[index].end_line = self.last_line;
        }
        Some(frame)
    }

    fn continues_after_brace(&mut self) -> bool {
        let next = self.peek_word(0);
        next.kind == Kind::Op && matches!(self.raw(&next), b"." | b"?." | b"(" | b"[")
    }

    fn close_block(&mut self) {
        if self.frames.len() <= 1 {
            return;
        }
        if self.top().kind == FrameKind::Control {
            self.closed_branch = true;
            return;
        }
        let Some(frame) = self.pop_frame() else { return };
        match frame.saved {
            Some(SavedStmt::Expr(stmt, brackets, declaring)) => {
                self.stmt = stmt;
                self.brackets = brackets;
                // `v = e => n.some((t => { … })), O = (e, t) => {`: the `}` of the
                // callback ended nothing, the statement goes on, and so does its
                // declarator list - else the comma after it was the comma
                // operator and O and every later arrow lost its name (corpus45-
                // large local_script_rules.js, three copies).
                self.declaring = declaring;
                self.stmt.push(Token { kind: Kind::Lambda, start: 0, end: 0, line: self.last_line, col: 0, interp: None });
            }
            Some(SavedStmt::Assigned(stmt, brackets, _)) if self.continues_after_brace() => {
                // The function expression is the receiver/callee of `.bind()` / `()`,
                // not the value assigned to the LHS, so it stays anonymous.
                if let Some(index) = frame.defines {
                    let symbol = &mut self.facts.symbols[index];
                    let anon = format!("<anonymous>@{}", symbol.line);
                    symbol.key = anon.clone();
                    symbol.name = anon;
                    symbol.owner.clear();
                }
                self.stmt = stmt;
                self.brackets = brackets;
                self.stmt.push(Token { kind: Kind::Lambda, start: 0, end: 0, line: self.last_line, col: 0, interp: None });
            }
            // `const E = () => {` … `}, x = 1, N = e => {`: the `}` ended the
            // statement and with it the declarator list, so the next comma was
            // the comma operator, `x = 1, N = e =>` one statement, and every
            // later arrow in the list lost its name - its parameter defaults
            // were then filed as calls of the enclosing symbol (corpus45-large
            // local_script_rules.js, `n = new WeakMap`). A comma after the body
            // of a declarator's function goes on with the list.
            Some(SavedStmt::Named(stmt, brackets, _)) if self.continues_after_brace() => {
                self.stmt = stmt;
                self.brackets = brackets;
                self.stmt.push(Token { kind: Kind::Lambda, start: 0, end: 0, line: self.last_line, col: 0, interp: None });
            }
            Some(SavedStmt::Assigned(_, _, true)) | Some(SavedStmt::Named(_, _, true)) => {
                let next = self.peek_word(0);
                if next.kind == Kind::Op && self.raw(&next) == b"," {
                    self.declaring = true;
                }
            }
            Some(SavedStmt::Assigned(..)) | Some(SavedStmt::Named(..)) | None => {}
        }
    }

    /// After a closed branch: an arm word reopens it, anything else ends it.
    fn settle_branch(&mut self, next: Option<&Token>) {
        let arm_word = next.filter(|token| token.kind == Kind::Ident).map(|token| self.text(token));
        // In Scala, `match` is postfix (`x match {`) and partial functions are
        // plain `{ case ... => }` blocks, so `case` never continues a closed
        // `Control` frame (`if`/`else`/`while`/`for`/`try`). Treating `case` as
        // an arm of a closed `else { ... }` block re-armed that `Control` frame
        // and swallowed the enclosing `match`/`def` closing `}`.
        let is_arm = arm_word.as_deref().is_some_and(|w| {
            if self.lang.tag == "GO" {
                matches!(w, "else" | "case")
            } else {
                ARMS.contains(&w) && !(self.lang.tag == "SCALA" && w == "case")
            }
        });
        let is_switch_arm = matches!(arm_word.as_deref(), Some("case"))
            || (self.lang.tag != "GO" && arm_word.as_deref() == Some("when"));
        // An arm continues the branch it names, and that branch is the one that
        // opened at or outside the arm's column. A closed `if` sitting deeper
        // than the `case` that follows it is not that branch: `case a:` whose
        // body holds an `if` left the if's frame on the stack, the `case` below
        // re-armed it, and then the switch's and the function's `}` each closed
        // the wrong frame — the function's span ran to EOF and every
        // package-level `const`/`var` after it was filed inside the function
        // (http2.go, trace.go, transport.go: 20 rows of "no event on a line
        // both readers can mean"). Popping it here writes the branch-close the
        // if's own `}` owed and leaves the arm to the switch above it. Only a
        // switch arm (`case`/`when`) with an outer `Control` frame beneath can
        // step out of a closed `if`; `else`/`catch`/`finally` always belong to
        // the block whose `}` immediately precedes them, even when tabs mix
        // with spaces or minified lines wrap before `else`.
        while self.closed_branch
            && is_switch_arm
            && self.frames.len() >= 3
            && self.top().kind == FrameKind::Control
            && self.frames[self.frames.len() - 2].kind == FrameKind::Control
            && next.is_some_and(|token| token.col < self.top().col)
        {
            self.event("[\"j\"]");
            self.pop_frame();
            self.closed_branch = true;
        }
        if !self.closed_branch {
            return;
        }
        self.closed_branch = false;
        if self.frames.len() <= 1 || self.top().kind != FrameKind::Control {
            return;
        }
        if is_arm {
            self.event("[\"e\"]");
            self.rearmed = true;
        } else {
            self.event("[\"j\"]");
            self.pop_frame();
        }
    }

    fn event(&mut self, text: &str) {
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(9));
        let symbol = self.top().symbol;
        let events = &mut self.facts.symbols[symbol].events;
        if !events.is_empty() {
            events.push(',');
        }
        events.push_str(text);
    }

    fn with_emit(&mut self, toks: &[Token], write: impl FnOnce(&mut Emit, &mut String)) -> String {
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(10));
        let symbol = self.top().symbol;
        // `Emit` borrows the receiver for the length of the walk, so it is moved
        // out of the frame and put back rather than cloned: one allocation and
        // one copy saved per statement, and a large file has thousands.
        let receiver = std::mem::take(&mut self.frames.last_mut().expect("the module frame is never popped").receiver);
        let mut calls = std::mem::take(&mut self.facts.symbols[symbol].calls);
        let mut out = String::with_capacity(8 + toks.len() * 8);
        let mut emit = Emit {
            src: self.src,
            lang: self.lang,
            toks,
            pos: 0,
            calls: &mut calls,
            receiver: &receiver,
            bodyless: self.bodyless,
            fields: false,
            depth: 0,
        };
        write(&mut emit, &mut out);
        self.facts.symbols[symbol].calls = calls;
        self.frames.last_mut().expect("the module frame is never popped").receiver = receiver;
        out
    }

    fn expression_event(&mut self, form: &str, toks: &[Token]) {
        let Some(first) = toks.first() else { return };
        self.expression_event_at(form, toks, first.line);
    }

    /// An expression event stamped on a line the caller names, for a value
    /// whose first token is not where its statement starts.
    fn expression_event_at(&mut self, form: &str, toks: &[Token], line: u32) {
        if toks.is_empty() {
            return;
        }
        let value = self.values(toks);
        if self.lang.tag == "GO" {
            self.go_value_refs(toks, false);
        }
        if value != "0" || form == "r" {
            self.event(&format!("[\"{form}\",{line},{value}]"));
        }
    }

    /// A whole expression; several top-level values become one tuple.
    fn values(&mut self, toks: &[Token]) -> String {
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(3));
        if self.lang.tag == "RS"
            && toks.len() > 2
            && toks.iter().any(|t| t.kind == Kind::Ident && self.raw(t) == b"let")
        {
            let kept = self.strip_let_patterns(toks, false);
            if kept.len() != toks.len() {
                return self.values(&kept);
            }
        }
        let (items, count) = {
            let mut count = 0;
            let items = self.with_emit(toks, |emit, out| count = emit.list(out, 0, false));
            (items, count)
        };
        match count {
            0 => "0".to_string(),
            // A count with no text behind it means the reader stopped before it
            // wrote anything: an empty value is not a value, and left in the
            // event it produces `[,0]`, which is not JSON.
            1 if items.is_empty() => "0".to_string(),
            1 => items,
            _ => format!("[\"t\",[{items}]]"),
        }
    }

    /// Record a Go function-value reference (a bare name in value position).
    fn go_edge(&mut self, name: &str, line: u32) {
        if name.is_empty() {
            return;
        }
        let symbol = self.top().symbol;
        if self.go_is_local(name) {
            return;
        }
        if !self.facts.symbols[symbol].calls.iter().any(|call| call.path == name && call.line == line) {
            self.facts.symbols[symbol].calls.push(crate::facts::Call { path: name.to_string(), line });
        }
    }

    fn go_note_local(&mut self, name: &str) {
        if name.is_empty() || name.contains('.') {
            return;
        }
        let symbol = self.top().symbol;
        if symbol == 0 {
            return;
        }
        self.go_locals.entry(symbol).or_default().insert(name.to_string());
    }

    /// Record local variable names bound by a Go short declaration (`:=`) in a
    /// control header (`for i := 0; ...`, `switch v := x.(type)`, `case v := <-ch:`).
    fn go_note_short_decl(&mut self, toks: &[Token]) {
        if self.lang.tag != "GO" || self.top().symbol == 0 {
            return;
        }
        let mut depth = 0i32;
        let mut define = None;
        for (at, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b";" if depth == 0 => break,
                b":=" if depth == 0 => {
                    define = Some(at);
                    break;
                }
                _ => {}
            }
        }
        let Some(eq) = define else { return };
        let mut expect = true;
        let mut names = Vec::new();
        for token in &toks[..eq] {
            if token.kind == Kind::Newline {
                continue;
            }
            if token.kind == Kind::Op && self.raw(token) == b"," {
                expect = true;
            } else if expect && token.kind == Kind::Ident {
                names.push(self.text(token));
                expect = false;
            }
        }
        for name in names {
            self.go_note_local(&name);
        }
    }

    /// Record local variable names declared by a Go `var`/`const` declaration,
    /// both single (`var a, b T`) and parenthesized (`var ( a T; b U )`).
    /// When `(` is still open (e.g. entering a function literal inside a
    /// `var`/`const` block), only specs that have already ended before the
    /// current spec are recorded, matching Go's VarSpec/ConstSpec scope rule.
    fn go_note_var_decl(&mut self, stmt: &[Token]) {
        if self.lang.tag != "GO" || self.top().symbol == 0 {
            return;
        }
        let mut names = Vec::new();
        let mut at = 1usize;
        while at < stmt.len() && stmt[at].kind == Kind::Newline {
            at += 1;
        }
        if at < stmt.len() && self.is_op(&stmt[at], b"(") {
            let (inner, close, closed) = match self.group_at(stmt, at) {
                Some((inner, close)) => (inner, close, true),
                None => (at + 1, stmt.len(), false),
            };
            let mut spec_names = Vec::new();
            let mut depth = 0i32;
            let mut in_head = true;
            let mut expect = true;
            let mut prev_line = 0u32;
            let mut last_continues = false;
            for token in &stmt[inner..close] {
                if token.kind == Kind::Newline {
                    if depth == 0 && !expect && !last_continues {
                        names.append(&mut spec_names);
                        in_head = true;
                        expect = true;
                    }
                    continue;
                }
                if depth == 0 && prev_line != 0 && token.line != prev_line && !expect && !last_continues {
                    names.append(&mut spec_names);
                    in_head = true;
                    expect = true;
                }
                prev_line = token.line;
                last_continues = false;
                if token.kind == Kind::Op {
                    match self.raw(token) {
                        b"(" | b"[" | b"{" => {
                            depth += 1;
                            in_head = false;
                            expect = false;
                        }
                        b")" | b"]" | b"}" => depth -= 1,
                        b";" if depth == 0 => {
                            names.append(&mut spec_names);
                            in_head = true;
                            expect = true;
                        }
                        b"," if depth == 0 && in_head => {
                            expect = true;
                            last_continues = true;
                        }
                        raw if depth == 0 => {
                            if in_head {
                                in_head = false;
                                expect = false;
                            }
                            if matches!(
                                raw,
                                b"=" | b"," | b"+" | b"-" | b"*" | b"/" | b"%" | b"&" | b"|"
                                    | b"^" | b"<<" | b">>" | b"&^" | b"&&" | b"||" | b"=="
                                    | b"!=" | b"<" | b"<=" | b">" | b">=" | b"<-" | b":"
                            ) {
                                last_continues = true;
                            }
                        }
                        _ => {}
                    }
                } else if depth == 0 && in_head {
                    if expect && token.kind == Kind::Ident {
                        spec_names.push(self.text(token));
                        expect = false;
                    } else {
                        in_head = false;
                        expect = false;
                    }
                }
            }
            if closed {
                names.append(&mut spec_names);
            }
        } else {
            while at < stmt.len() {
                if stmt[at].kind == Kind::Newline {
                    at += 1;
                    continue;
                }
                if stmt[at].kind != Kind::Ident {
                    break;
                }
                names.push(self.text(&stmt[at]));
                at += 1;
                while at < stmt.len() && stmt[at].kind == Kind::Newline {
                    at += 1;
                }
                if at < stmt.len() && self.is_op(&stmt[at], b",") {
                    at += 1;
                } else {
                    break;
                }
            }
        }
        for name in names {
            self.go_note_local(&name);
        }
    }

    /// A Go function literal assigned to a local (g := func() { ... }) is a
    /// binding of the enclosing function, not a reference to a function of
    /// that name.
    fn go_note_literal_binding(&mut self, stmt: &[Token]) {
        if self.lang.tag != "GO" || self.top().kind == FrameKind::Module {
            return;
        }
        if let Some(eq) = self.top_level_assign(stmt) {
            if matches!(self.raw(&stmt[eq]), b":=" | b"=") {
                let names: Vec<String> = stmt[..eq]
                    .iter()
                    .filter(|token| token.kind == Kind::Ident)
                    .map(|token| self.text(token))
                    .collect();
                for name in names {
                    self.go_note_local(&name);
                }
            }
        }
    }

    fn go_is_local(&self, name: &str) -> bool {
        self.frames.iter().rev().any(|frame| {
            frame.symbol != 0
                && (self.facts.symbols[frame.symbol].params.iter().any(|param| param == name)
                    || frame.receiver == name
                    || self.go_locals.get(&frame.symbol).is_some_and(|names| names.contains(name)))
        })
    }

    fn go_next_sig(toks: &[Token], mut at: usize, end: usize) -> Option<usize> {
        while at < end {
            if toks[at].kind != Kind::Newline {
                return Some(at);
            }
            at += 1;
        }
        None
    }

    fn go_prev_sig(toks: &[Token], mut at: usize, start: usize) -> Option<usize> {
        while at > start {
            at -= 1;
            if toks[at].kind != Kind::Newline {
                return Some(at);
            }
        }
        None
    }

    fn go_match(&self, toks: &[Token], open: usize, end: usize, open_byte: u8, close_byte: u8) -> Option<usize> {
        let mut depth = 0i32;
        for (at, token) in toks.iter().enumerate().take(end).skip(open) {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                raw if raw == [open_byte] => depth += 1,
                raw if raw == [close_byte] => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn go_is_keyword(word: &str) -> bool {
        matches!(
            word,
            "break" | "case" | "chan" | "const" | "continue" | "default" | "defer" | "else" | "fallthrough"
                | "for" | "func" | "go" | "goto" | "if" | "import" | "interface" | "map" | "package" | "range"
                | "return" | "select" | "struct" | "switch" | "type" | "var"
        )
    }

    fn go_is_predeclared(word: &str) -> bool {
        matches!(
            word,
            "nil" | "true" | "false" | "iota" | "any" | "bool" | "byte" | "comparable" | "complex64"
                | "complex128" | "error" | "float32" | "float64" | "int" | "int8" | "int16" | "int32" | "int64"
                | "rune" | "string" | "uint" | "uint8" | "uint16" | "uint32" | "uint64" | "uintptr"
        )
    }

    /// Bare names in expression value positions: call arguments, composite and
    /// map literal elements, and (when `bare`) the expression itself. Skips
    /// callees, member paths, type heads, keys and local bindings.
    fn go_value_refs(&mut self, toks: &[Token], bare: bool) {
        if self.lang.tag != "GO" || toks.is_empty() {
            return;
        }
        let mut found: Vec<(String, u32)> = Vec::new();
        self.go_scan_tokens(toks, 0, toks.len(), bare, &mut found);
        for (name, line) in found {
            self.go_edge(&name, line);
        }
    }

    /// Whether the tokens starting at `at` form a Go selector chain ending in
    /// a call (`arr[i].Method(...)`, `x[k].Field.Call(...)`).
    fn go_selector_chain_is_call(&self, toks: &[Token], at: Option<usize>, end: usize) -> bool {
        let Some(mut cur) = at else { return false };
        if toks[cur].kind != Kind::Op || self.raw(&toks[cur]) != b"." {
            return false;
        }
        while cur < end {
            if toks[cur].kind == Kind::Newline {
                cur += 1;
                continue;
            }
            if toks[cur].kind == Kind::Op {
                match self.raw(&toks[cur]) {
                    b"." => {
                        let Some(next) = Self::go_next_sig(toks, cur + 1, end) else { return false };
                        if toks[next].kind == Kind::Ident {
                            cur = next + 1;
                            continue;
                        }
                        if toks[next].kind == Kind::Op && self.raw(&toks[next]) == b"(" {
                            let Some(close) = self.go_match(toks, next, end, b'(', b')') else { return false };
                            cur = close + 1;
                            continue;
                        }
                        return false;
                    }
                    b"[" => {
                        let Some(close) = self.go_match(toks, cur, end, b'[', b']') else { return false };
                        cur = close + 1;
                        continue;
                    }
                    b"(" => return true,
                    _ => return false,
                }
            }
            return false;
        }
        false
    }

    /// Skip a Go type expression (such as a `func(...)` return type) starting
    /// at `at`, returning the first token index after the type.
    fn go_skip_type(&self, toks: &[Token], at: usize, end: usize) -> usize {
        let Some(mut cur) = Self::go_next_sig(toks, at, end) else { return end };
        if toks[cur].kind == Kind::Op && self.raw(&toks[cur]) == b"(" {
            return self.go_match(toks, cur, end, b'(', b')').map_or(cur + 1, |close| close + 1);
        }
        while cur < end {
            if toks[cur].kind == Kind::Newline {
                cur += 1;
                continue;
            }
            if toks[cur].kind == Kind::Op {
                match self.raw(&toks[cur]) {
                    b"*" | b"<-" => {
                        cur += 1;
                        continue;
                    }
                    b"[" => {
                        if let Some(close) = self.go_match(toks, cur, end, b'[', b']') {
                            cur = close + 1;
                            continue;
                        }
                        return cur;
                    }
                    _ => return cur,
                }
            }
            if toks[cur].kind != Kind::Ident {
                return cur;
            }
            match self.raw(&toks[cur]) {
                b"chan" => {
                    cur += 1;
                    continue;
                }
                b"map" => {
                    cur += 1;
                    if let Some(j) = Self::go_next_sig(toks, cur, end)
                        .filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"[")
                    {
                        if let Some(close) = self.go_match(toks, j, end, b'[', b']') {
                            cur = close + 1;
                            continue;
                        }
                    }
                    return cur;
                }
                b"struct" | b"interface" => {
                    cur += 1;
                    if let Some(j) = Self::go_next_sig(toks, cur, end)
                        .filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"{")
                    {
                        if let Some(close) = self.go_match(toks, j, end, b'{', b'}') {
                            return close + 1;
                        }
                    }
                    return cur;
                }
                b"func" => {
                    cur += 1;
                    if let Some(j) = Self::go_next_sig(toks, cur, end)
                        .filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"(")
                    {
                        if let Some(close) = self.go_match(toks, j, end, b'(', b')') {
                            return self.go_skip_type(toks, close + 1, end);
                        }
                    }
                    return cur;
                }
                _ => {
                    cur += 1;
                    if let Some(dot) = Self::go_next_sig(toks, cur, end)
                        .filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b".")
                    {
                        if let Some(sel) = Self::go_next_sig(toks, dot + 1, end)
                            .filter(|&j| toks[j].kind == Kind::Ident)
                        {
                            cur = sel + 1;
                        }
                    }
                    if let Some(br) = Self::go_next_sig(toks, cur, end)
                        .filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"[")
                    {
                        if let Some(close) = self.go_match(toks, br, end, b'[', b']') {
                            cur = close + 1;
                        }
                    }
                    return cur;
                }
            }
        }
        cur
    }

    fn go_scan_tokens(&self, toks: &[Token], start: usize, end: usize, bare: bool, out: &mut Vec<(String, u32)>) {
        let mut at = start;
        while at < end {
            let token = &toks[at];
            if token.kind == Kind::Newline {
                at += 1;
                continue;
            }
            if token.kind != Kind::Ident {
                if token.kind == Kind::Op {
                    match self.raw(token) {
                        b"(" => {
                            if let Some(close) = self.go_match(toks, at, end, b'(', b')') {
                                let prev = Self::go_prev_sig(toks, at, start);
                                let type_assert = prev.is_some_and(|j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b".");
                                let next = Self::go_next_sig(toks, close + 1, end);
                                let call_after = next.is_some_and(|j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"(");
                                // `x.(T)` is a type assertion; `(chan int)(c)`, `(func() T)(nil)`
                                // in front of an operand is a conversion.
                                if !type_assert && !call_after {
                                    self.go_scan_tokens(toks, at + 1, close, bare, out);
                                }
                                at = close + 1;
                                continue;
                            }
                        }
                        b"[" => {
                            if let Some(close) = self.go_match(toks, at, end, b'[', b']') {
                                let mut head = at;
                                while let Some(p) = Self::go_prev_sig(toks, head, start) {
                                    if toks[p].kind == Kind::Op && self.raw(&toks[p]) == b"]" {
                                        if let Some(open) = self.go_group_open(toks, p) {
                                            if open >= start {
                                                head = open;
                                                continue;
                                            }
                                        }
                                    }
                                    break;
                                }
                                let prev = Self::go_prev_sig(toks, head, start);
                                let value_before = prev.is_some_and(|j| {
                                    let p = &toks[j];
                                    (p.kind == Kind::Ident && !Self::go_is_keyword(&self.text(p)))
                                        || matches!(p.kind, Kind::Str | Kind::Num)
                                        || (p.kind == Kind::Op && matches!(self.raw(p), b")" | b"}"))
                                });
                                let after = Self::go_next_sig(toks, close + 1, end);
                                let method_receiver = value_before && self.go_selector_chain_is_call(toks, after, end);
                                if value_before && !method_receiver {
                                    self.go_scan_tokens(toks, at + 1, close, bare, out);
                                }
                                at = close + 1;
                                continue;
                            }
                        }
                        b"{" => {
                            if let Some(close) = self.go_match(toks, at, end, b'{', b'}') {
                                let mut depth = 0i32;
                                let mut part = at + 1;
                                for j in at + 1..close {
                                    let piece = &toks[j];
                                    if piece.kind != Kind::Op {
                                        continue;
                                    }
                                    match self.raw(piece) {
                                        b"(" | b"[" | b"{" => depth += 1,
                                        b")" | b"]" | b"}" => depth -= 1,
                                        b"," if depth == 0 => {
                                            self.go_scan_literal_part(toks, part, j, out);
                                            part = j + 1;
                                        }
                                        _ => {}
                                    }
                                }
                                self.go_scan_literal_part(toks, part, close, out);
                                at = close + 1;
                                continue;
                            }
                        }
                        _ => {}
                    }
                }
                at += 1;
                continue;
            }
            let word = self.text(token);
            let next = Self::go_next_sig(toks, at + 1, end);
            let prev = Self::go_prev_sig(toks, at, start);
            if word == "func" {
                let type_context = prev.is_some_and(|j| {
                    let p = &toks[j];
                    (p.kind == Kind::Op && matches!(self.raw(p), b"]" | b"*"))
                        || (p.kind == Kind::Ident && self.text(p) == "chan")
                });
                let mut cursor = at + 1;
                if let Some(j) = Self::go_next_sig(toks, cursor, end).filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"(") {
                    if let Some(close) = self.go_match(toks, j, end, b'(', b')') {
                        cursor = close + 1;
                    }
                }
                // Skip optional return type `(R1, R2)` or `R` before `{` or `Kind::Lambda`.
                cursor = self.go_skip_type(toks, cursor, end);
                if let Some(j) = Self::go_next_sig(toks, cursor, end) {
                    if toks[j].kind == Kind::Lambda {
                        cursor = j + 1;
                    } else if !type_context && toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"{" {
                        if let Some(close) = self.go_match(toks, j, end, b'{', b'}') {
                            cursor = close + 1;
                        }
                    }
                }
                at = cursor;
                continue;
            }
            if word == "struct" || word == "interface" {
                let mut cursor = at + 1;
                if let Some(j) = Self::go_next_sig(toks, cursor, end).filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"{") {
                    if let Some(close) = self.go_match(toks, j, end, b'{', b'}') {
                        cursor = close + 1;
                    }
                }
                at = cursor;
                continue;
            }
            if word == "map" {
                let mut cursor = at + 1;
                if let Some(j) = Self::go_next_sig(toks, cursor, end).filter(|&j| toks[j].kind == Kind::Op && self.raw(&toks[j]) == b"[") {
                    if let Some(close) = self.go_match(toks, j, end, b'[', b']') {
                        cursor = close + 1;
                    }
                }
                at = cursor;
                continue;
            }
            if Self::go_is_keyword(&word) || Self::go_is_predeclared(&word) {
                at += 1;
                continue;
            }
            let next_op = next.map(|j| &toks[j]).filter(|t| t.kind == Kind::Op);
            let prev_op = prev.map(|j| &toks[j]).filter(|t| t.kind == Kind::Op);
            if let Some(j) = next.map(|j| &toks[j]).filter(|t| t.kind == Kind::Op && self.raw(t) == b"(").map(|_| next.unwrap()) {
                if let Some(close) = self.go_match(toks, j, end, b'(', b')') {
                    if bare && !prev_op.is_some_and(|t| self.raw(t) == b".") {
                        out.push((word.to_string(), token.line));
                    }
                    self.go_scan_tokens(toks, j + 1, close, true, out);
                    at = close + 1;
                    continue;
                }
            }
            if let Some(j) = next.map(|j| &toks[j]).filter(|t| t.kind == Kind::Op && self.raw(t) == b"[").map(|_| next.unwrap()) {
                if let Some(close) = self.go_match(toks, j, end, b'[', b']') {
                    let after = Self::go_next_sig(toks, close + 1, end);
                    let after_op = after.and_then(|k| (toks[k].kind == Kind::Op).then_some(self.raw(&toks[k])));
                    if after_op == Some(b"(") {
                        if let Some(k) = after {
                            if let Some(pclose) = self.go_match(toks, k, end, b'(', b')') {
                                self.go_scan_tokens(toks, k + 1, pclose, true, out);
                                at = pclose + 1;
                                continue;
                            }
                        }
                    } else if after_op == Some(b"{") {
                        // `T[A, B]{...}`: generic composite literal type head.
                        at = close + 1;
                        continue;
                    } else if self.go_selector_chain_is_call(toks, after, end) {
                        // `arr[i].Method(...)`: receiver of a method call.
                        at = close + 1;
                        continue;
                    } else {
                        let after_is_dot = after_op == Some(b".");
                        if bare && !prev_op.is_some_and(|t| self.raw(t) == b".") && !after_is_dot {
                            out.push((word.clone(), token.line));
                        }
                        self.go_scan_tokens(toks, j + 1, close, bare, out);
                        at = close + 1;
                        continue;
                    }
                }
            }
            let is_dot = prev_op.is_some_and(|t| self.raw(t) == b".") || next_op.is_some_and(|t| self.raw(t) == b".");
            let is_key = next_op.is_some_and(|t| self.raw(t) == b":");
            let is_type_head = next_op.is_some_and(|t| self.raw(t) == b"{");
            let type_after = prev_op.is_some_and(|t| self.raw(t) == b"]");
            if bare && !is_dot && !is_key && !is_type_head && !type_after {
                out.push((word, token.line));
            }
            at += 1;
        }
    }

    fn go_scan_literal_part(&self, toks: &[Token], start: usize, end: usize, out: &mut Vec<(String, u32)>) {
        let mut depth = 0i32;
        let mut colon = None;
        for j in start..end {
            let token = &toks[j];
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b":" if depth == 0 => {
                    colon = Some(j);
                    break;
                }
                _ => {}
            }
        }
        let value_start = colon.map_or(start, |at| at + 1);
        self.go_scan_tokens(toks, value_start, end, true, out);
    }

    /// Calls and value references inside a Go assignment target's index
    /// expressions and parenthesised subexpressions. The target's own name is
    /// bound, not read.
    fn go_target_lhs_calls(&mut self, lhs: &[Token]) {
        if self.lang.tag != "GO" || matches!(self.word_at(lhs, 0).as_deref(), Some("var" | "const")) {
            return;
        }
        let mut at = 0usize;
        while at < lhs.len() {
            if lhs[at].kind == Kind::Op {
                match self.raw(&lhs[at]) {
                    b"[" => {
                        if let Some(close) = self.go_match(lhs, at, lhs.len(), b'[', b']') {
                            let inner = &lhs[at + 1..close];
                            let _ = self.values(inner);
                            self.go_value_refs(inner, true);
                            at = close + 1;
                            continue;
                        }
                    }
                    b"(" => {
                        if let Some(close) = self.go_match(lhs, at, lhs.len(), b'(', b')') {
                            let inner: Vec<Token> = lhs[at + 1..close].to_vec();
                            self.go_target_lhs_calls(&inner);
                            at = close + 1;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            at += 1;
        }
    }

    fn end_statement(&mut self) {
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(2));
        let unclosed = std::mem::take(&mut self.unclosed);
        // A statement that opens with `.` is the tail of a chain whose head was
        // a block that just closed: `let line = if c { a } else { b }` then
        // `.max(1.0);`. The CST writes that chain inside the enclosing value, so
        // an event of its own is a line the other reader never writes
        // (001659_commit.rs:491).
        if self.lang.tag == "RS" && self.stmt.first().is_some_and(|token| self.is_op(token, b".")) {
            self.stmt.clear();
            self.brackets.clear();
            return;
        }
        if self.suppress_event {
            self.suppress_event = false;
            self.stmt.clear();
            self.brackets.clear();
            return;
        }
        if self.stmt.is_empty() {
            self.brackets.clear();
            return;
        }
        // `@dec` and `@Component({...})` written on their own line decorate the
        // declaration that follows: a decorator is not a statement, so it writes
        // no event. A decorator sharing its line with a declaration is not
        // caught here: that statement carries the class/function keyword and is
        // read normally.
        if matches!(self.lang.tag, "TS" | "TSX")
            && self.stmt.len() > 1
            && self.is_op(&self.stmt[0], b"@")
            && !self.stmt.iter().any(|token| {
                token.kind == Kind::Ident
                    && matches!(
                        self.raw(token),
                        b"class" | b"function" | b"interface" | b"enum" | b"namespace"
                            | b"module" | b"let" | b"const" | b"var" | b"export" | b"declare"
                            | b"abstract" | b"async"
                    )
            })
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // A C declaration is not a statement: `int __cxa_atexit(void (*)(void
        // *), void *);` names a function and calls nothing, `static double
        // pzero(double), qzero(double);` names two, and the one-pass reader
        // wrote every declarator as a call. `__attribute__((...))` contents
        // were calls too (`visibility("protected")`, `alloc_size(1)`). The CST
        // writes no value for a declaration, so nothing the lexer read out of
        // one is a fact the record should keep (18 corpus files).
        // `@private int x;` declares `x`. A class header, a property or a method
        // without a body declares something and has no value.
        while self.lang.tag == "OBJC"
            && self.is_op(&self.stmt[0], b"@")
            && matches!(self.word_at(&self.stmt, 1).as_deref(), Some("public" | "private" | "protected" | "package"))
            && self.stmt.len() > 2
        {
            self.stmt.drain(..2);
        }
        // `[unique, size_is(count)] node *first;`: an interface file's attribute.
        if self.lang.tag == "C" && self.is_op(&self.stmt[0], b"[") {
            let close = self.stmt.iter().position(|token| self.is_op(token, b"]"));
            if let Some(close) = close.filter(|&close| self.stmt.get(close + 1).is_some_and(|next| next.kind == Kind::Ident)) {
                self.stmt.drain(..=close);
            }
        }
        if self.objc_declares(&self.stmt) {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `typedef uint8_t art_key_chunk_t;` names a type: no runtime value is
        // bound, and a reader of the record needs no event for it. The C++
        // grammar's declaration_statement keeps the name and the C grammar keeps
        // the whole specifier chain, so the two readers wrote a different number
        // of names for the same declaration and every typedef header lost its
        // file (5 rows on the croaring corpus). Whether the specifier chain is
        // written is the C reader's choice; the lexer writes none.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && self.word_at(&self.stmt, 0).as_deref() == Some("typedef")
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `using api::iterator;` and `using Id = int;` are C++ declarations with
        // no runtime value: the C++ grammar reads them as a using_declaration and
        // the fact writer binds nothing for it. Read as an expression the lexer
        // wrote `m:[n:using,n:api.iterator]` on every guarded header that names
        // an alias (7 rows on the croaring corpus).
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && self.stmt.len() > 1
            && self.word_at(&self.stmt, 0).as_deref() == Some("using")
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `_Static_assert(...)` (C11) and `static_assert(...)` (C23/C++11) are
        // compile-time assertion declarations with no runtime call or value;
        // the CST writes nothing for them.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && matches!(
                self.word_at(&self.stmt, 0).as_deref(),
                Some("_Static_assert" | "static_assert")
            )
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // Outside a function body C has no call statement, so a macro call such
        // as `VALIDATE_THREAD_LOCAL_TYPE(T);` in a class body (or after a template
        // header the lexer does not open a class for) is a declaration-level
        // macro. Its expansion is static_asserts, as above, and the CST writes no
        // event for it; the lexer wrote a call on its line.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && !self.frames.iter().any(|frame| frame.kind == FrameKind::Function)
            && self.macro_call_statement(false)
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `Queue() = default;`
        let without_body = self.lang.tag == "OBJC"
            && self.stmt.last().is_some_and(|last| last.kind == Kind::Ident && matches!(self.raw(last), b"default" | b"delete"))
            && !self.cpp_initialises();
        if without_body || self.cpp_declares() && !self.cpp_initialises() {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `OPTIONAL` and `LONG(limit)` on two lines are two macros. Only what a
        // `;` ends declares `limit`.
        let constructions = if unclosed { Vec::new() } else { self.cpp_constructions(&self.stmt) };
        if !constructions.is_empty() {
            self.brackets.clear();
            self.stmt.clear();
            for (name, value) in constructions {
                let line = name.line;
                self.assignment(&[name], &value, line, false);
            }
            return;
        }
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") && self.c_declaration() {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        // `pub(super) fn parse_with(..) -> (Workspace, Outcome)` is a
        // declaration header, not a statement: the block it opens is the same
        // symbol, and the header carries no value the CST records.
        if self.lang.tag == "RS"
            && self.stmt.iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"fn")
            && !self.stmt.iter().any(|token| self.raw(token) == b"=")
            && !self.stmt.iter().any(|token| self.raw(token) == b"||")
        {
            self.brackets.clear();
            self.stmt.clear();
            return;
        }
        let stmt = std::mem::take(&mut self.stmt);
        self.brackets.clear();
        match self.lang.blocks {
            Blocks::Brace => self.brace_statement(&stmt),
            Blocks::Indent => self.indent_statement(&stmt),
            Blocks::End => self.end_family_statement(&stmt),
            Blocks::BeginEnd => self.pascal_statement(&stmt),
            Blocks::NamedEnd => self.named_end_statement(&stmt),
            Blocks::Column => self.column_statement(&stmt),
        }
        let mut stmt = stmt;
        stmt.clear();
        self.stmt = stmt;
    }

    /// Whether the statement in hand is a C declaration: a type or storage
    /// class opens it (after any `__attribute__((...))`), it carries a
    /// declarator's parenthesis, and it has no initializer and no body.
    fn c_declaration(&self) -> bool {
        let stmt = &self.stmt;
        if stmt.is_empty() {
            return false;
        }
        // `int x = f();` is a declaration whose value the CST writes, and its
        // call is real: only a declaration with nothing to initialise is one
        // the reader should keep nothing from. A body means a definition.
        // An inline aggregate parameter type (`void (*f)(union { int a; })`)
        // carries braces inside `(...)` and stays a declaration.
        let mut parens = 0i32;
        for (i, token) in stmt.iter().enumerate() {
            if self.is_op(token, b"=") {
                return false;
            }
            if self.is_op(token, b"(") {
                parens += 1;
            } else if self.is_op(token, b")") {
                parens -= 1;
            } else if self.is_op(token, b"{") {
                let inline_agg = parens > 0
                    && (i > 0 && matches!(self.raw(&stmt[i - 1]), b"struct" | b"union" | b"enum")
                        || i > 1
                            && stmt[i - 1].kind == Kind::Ident
                            && matches!(self.raw(&stmt[i - 2]), b"struct" | b"union" | b"enum"));
                if !inline_agg {
                    return false;
                }
            }
        }
        if !stmt.iter().any(|token| self.is_op(token, b"(")) {
            if stmt.len() == 2
                && stmt[0].kind == Kind::Ident
                && stmt[1].kind == Kind::Ident
                && !matches!(
                    self.raw(&stmt[0]),
                    b"return" | b"goto" | b"throw" | b"delete" | b"co_return" | b"co_await" | b"co_yield" | b"case"
                )
            {
                return true;
            }
            return stmt.len() == 1
                && stmt[0].kind == Kind::Ident
                && matches!(self.raw(&stmt[0]), b"__packed" | b"__aligned");
        }
        let mut at = 0;
        // `__attribute__((__visibility__("hidden"))) int f(void);` and
        // `__declspec(dllexport) int exported(void);`: an attribute is part of
        // the declaration it precedes, not a value or call of it. A trailing
        // `} __attribute__((packed));` after an aggregate body leaves only the
        // attribute clause before `;`, and it names no runtime call or value.
        while at < stmt.len()
            && stmt[at].kind == Kind::Ident
            && matches!(self.raw(&stmt[at]), b"__attribute__" | b"__attribute" | b"__declspec" | b"__aligned")
        {
            let mut depth = 0i32;
            at += 1;
            while at < stmt.len() {
                if self.is_op(&stmt[at], b"(") {
                    depth += 1;
                } else if self.is_op(&stmt[at], b")") {
                    depth -= 1;
                    if depth <= 0 {
                        at += 1;
                        break;
                    }
                }
                at += 1;
            }
        }
        if at == stmt.len() {
            return true;
        }
        let runs = self.frames.iter().any(|frame| matches!(frame.kind, FrameKind::Function | FrameKind::Control));
        // `SWIFT_CC(swift) SWIFT_API id describe(T *value);`
        if !runs && matches!(self.lang.tag, "C" | "CPP" | "OBJC") {
            at += self.leading_macro(&stmt[at..]);
        }
        // `return callee(y);` also opens with two words in a row, and the
        // "two words declare a type" rule below read it as a prototype: the
        // returned call vanished from every C function that returns one (the
        // caller→callee edge test caught it). A statement keyword opens no
        // declaration, whatever follows it.
        if self
            .word_at(stmt, at)
            .is_some_and(|word| {
                matches!(
                    word.as_str(),
                    "return" | "goto" | "if" | "else" | "do" | "for" | "while" | "switch" | "break" | "continue" | "sizeof"
                        | "throw" | "delete" | "co_return" | "co_await"
                )
            })
        {
            return false;
        }
        let Some(head) = stmt.get(at) else { return false };
        if head.kind != Kind::Ident {
            return false;
        }
        if crate::expr::c_declaration_word(&self.text(head)) {
            return true;
        }
        // `hidden void __synccall(void (*)(void *), void *);`: an annotation
        // macro sits exactly where a type does, so the word before a type word
        // is the declaration's first word.
        if stmt
            .get(at + 1)
            .is_some_and(|next| next.kind == Kind::Ident && crate::expr::c_declaration_word(&self.text(next)))
        {
            return true;
        }
        // `CURLcode (*done)(struct job *job);`: a field that points to a
        // function. Outside of a function nothing can be called; inside of one
        // the second brackets hold parameters, or `done(*next)(job)` is a call.
        let pointer = stmt[at..].windows(3).position(|part| self.is_op(&part[0], b"(") && self.is_op(&part[1], b"*") && part[2].kind == Kind::Ident);
        if pointer.is_some_and(|open| !runs || self.c_parameters(stmt, at + open + 4)) {
            return true;
        }
        // `NSArray<Pet *> *pets(NSString *name);`, `node *next(node *n);`: a
        // file runs nothing, so stars and type arguments between two names
        // belong to a type there.
        if !runs && self.lang.tag != "CPP" && self.typed_declarator(&stmt[at..]) {
            return true;
        }
        // `ArrayRef<T> parts(start, count);` declares `parts` in a body too.
        // There a star alone may multiply.
        let named = |sign: &[u8]| stmt.get(at + 1).is_some_and(|token| self.is_op(token, sign));
        if runs && self.lang.tag == "OBJC" && (named(b"<") || named(b"::")) && self.typed_declarator(&stmt[at..]) {
            return true;
        }
        // `size_t art_shrink_to_fit(art_t *art);`: the type is a name the
        // reader has no keyword for (`size_t`, `ART_ATTR`, a typedef), so the
        // head is two words in a row. A statement cannot open with two words
        // unless the first one declares the type, and a declarator's `(` is
        // already required above, so this is a prototype and not a call: the
        // declaration writes no value, and reading the declarator as a call
        // cost the header its file (3 rows on the croaring corpus).
        stmt.get(at + 1).is_some_and(|next| next.kind == Kind::Ident)
    }

    /// The length of a macro call in front of a function's type and name:
    /// `SWIFT_CC(swift) id describe(T *value)`.
    fn leading_macro(&self, toks: &[Token]) -> usize {
        if toks.first().is_none_or(|token| token.kind != Kind::Ident) || !toks.get(1).is_some_and(|token| self.is_op(token, b"(")) {
            return 0;
        }
        let Some((_, close)) = self.group_at(toks, 1) else { return 0 };
        let rest = &toks[close + 1..];
        let open = rest.iter().position(|token| self.is_op(token, b"(")).unwrap_or(0);
        let names = rest[..open].iter().filter(|token| token.kind == Kind::Ident).count();
        let plain = rest[..open].iter().all(|token| token.kind == Kind::Ident || self.is_op(token, b"*"));
        if plain && names > 1 { close + 1 } else { 0 }
    }

    /// Whether `stmt` opens with a type, a name and a parameter list:
    /// `T *f(`, `id<P> f(`, `T<X *> *_Nullable f(`.
    fn typed_declarator(&self, stmt: &[Token]) -> bool {
        let (mut angles, mut names) = (0i32, 0);
        for (at, token) in stmt.iter().enumerate() {
            if token.kind == Kind::Ident {
                let scoped = at > 0 && self.is_op(&stmt[at - 1], b"::");
                names += i32::from(angles == 0 && !scoped);
                continue;
            }
            match self.raw(token) {
                b"*" | b"::" if names > 0 => {}
                b"," if angles > 0 => {}
                b"<" if names > 0 => angles += 1,
                b">" => angles -= 1,
                b">>" => angles -= 2,
                b"(" => return angles == 0 && names > 1 && stmt[at - 1].kind == Kind::Ident,
                _ => return false,
            }
        }
        false
    }

    /// Whether the brackets at `open` end the statement and declare what they
    /// hold: `(int, node *next)`, not `(a, b + 1)`.
    fn c_parameters(&self, stmt: &[Token], open: usize) -> bool {
        if open + 2 >= stmt.len() || self.matching_close(stmt, open) != Some(stmt.len() - 1) {
            return false;
        }
        let name = |token: &Token| token.kind == Kind::Ident;
        let declared_type = |word: &str| {
            crate::expr::c_declaration_word(word)
                || (self.lang.tag == "OBJC"
                    && matches!(word, "id" | "SEL" | "Class" | "BOOL" | "IMP" | "instancetype"))
        };
        self.top_commas(&stmt[open + 1..stmt.len() - 1]).iter().any(|part| match part {
            [first, ..] if declared_type(&self.text(first)) => true,
            [first, second] => name(first) && (name(second) || self.is_op(second, b"*")),
            [first, star, last] => name(first) && self.is_op(star, b"*") && name(last),
            _ => false,
        })
    }

    /// The token that ends the label of a `case` or a `default`.
    ///
    /// The colon that opens the arm is the first one at the statement's own
    /// level: `case g(s[2:], flags):` carries the slice's `:` in `[2:]`, and
    /// reading that as the label's end filed the tail (`], flags)`) as a tuple
    /// the CST never writes (cobra: 2 rows). Java's `case X ->` has an arrow.
    fn case_label_end(&self, stmt: &[Token]) -> Option<usize> {
        let mut depth = 0i32;
        stmt.iter().position(|token| {
            if token.kind != Kind::Op {
                return false;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => {
                    depth += 1;
                    false
                }
                b")" | b"]" | b"}" => {
                    depth -= 1;
                    false
                }
                b":" => depth == 0,
                b"->" => depth == 0 && self.lang.tag == "JAVA",
                _ => false,
            }
        })
    }

    fn brace_statement(&mut self, stmt: &[Token]) {
        let rearmed = std::mem::take(&mut self.rearmed);
        let scoped = self.cs_scoped_headers(stmt);
        if scoped > 0 {
            self.brace_statement(&stmt[scoped..]);
            return;
        }
        let word = self.head_word(stmt);
        if matches!(word.as_deref(), Some("case" | "default")) {
            if self.top().kind == FrameKind::Control {
                self.event("[\"e\"]");
            }
            if let Some(colon) = self.case_label_end(stmt) {
                if self.lang.tag == "GO" && word.as_deref() == Some("case") && colon > 1 {
                    let label = &stmt[1..colon];
                    self.go_note_short_decl(label);
                    if let Some(first) = label.iter().find(|token| token.kind != Kind::Newline) {
                        self.expression_event_at("x", label, first.line);
                    }
                }
                self.brace_statement(&stmt[colon + 1..]);
            }
            return;
        }
        if rearmed {
            // `else x = y;`: the arm is this one statement.
            self.final_arm(&stmt[..1]);
            self.brace_statement(&stmt[1..]);
            self.event("[\"j\"]");
            if self.frames.len() > 1 {
                self.pop_frame();
            }
            return;
        }
        if word.as_deref() == Some("else") && stmt.len() > 1 {
            self.brace_statement(&stmt[1..]);
            return;
        }
        if let Some(word) = word
            .filter(|word| matches!(word.as_str(), "if" | "for" | "while" | "foreach") || (self.lang.tag == "CS" && word == "lock"))
        {
            let _ = word;
            if let Some(end) = self.matching_close(stmt, 1) {
                if end + 1 < stmt.len() {
                    // The loop header is an assignment of its variable to the
                    // iterable, not an expression: the CST writes `a` with the
                    // binder as the target. Read as `x` the header lost the
                    // iterable name it does read.
                    if matches!(word.as_str(), "for" | "foreach") {
                        self.loop_header(&stmt[2..end], stmt[0].line);
                    } else {
                        self.expression_event("x", &stmt[2..end]);
                    }
                    self.event("[\"b\"]");
                    self.brace_statement(&stmt[end + 1..]);
                    self.event("[\"j\"]");
                    return;
                } else if word == "for" {
                    self.loop_header(&stmt[2..end], stmt[0].line);
                    return;
                }
            }
        }
        if self.import_of(stmt) {
            return;
        }
        if self.function_head(stmt, false).is_some_and(|head| head.body.is_some()) {
            let head = self.function_head(stmt, false).unwrap_or_default();
            self.go_note_literal_binding(stmt);
            self.inline_function(head, stmt);
            return;
        }
        self.simple_statement(stmt);
    }

    /// `for (var k in m)` reads as `a` with the binder as the target and, for
    /// for-in/of, the iterable as the value; a classic `for` keeps only its
    /// declarator and writes the constant value the CST writes.
    fn loop_header(&mut self, header: &[Token], line: u32) {
        // Scala `for (j <- expr)` carries generators inside `(...)`, never C-style
        // declarators.
        if self.lang.tag == "SCALA" {
            self.expression_event("x", header);
            return;
        }
        let mut at = 0;
        let has_decl = header
            .first()
            .is_some_and(|token| matches!(self.raw(token), b"var" | b"let" | b"const"));
        if has_decl {
            at = 1;
        }
        let rest = &header[at..];
        if self.lang.tag == "JAVA" {
            if let Some(colon) = self.java_each_colon(rest) {
                self.assignment(&rest[colon - 1..colon], &rest[colon + 1..], line, false);
                return;
            }
        }
        let semi = rest.iter().position(|token| self.is_op(token, b";")).unwrap_or(rest.len());
        let bound = (semi == rest.len() && self.lang.tag != "JAVA")
            .then(|| rest.iter().position(|token| token.kind == Kind::Ident && matches!(self.raw(token), b"in" | b"of")))
            .flatten();
        match bound {
            Some(bound) => self.assignment(&rest[..bound], &rest[bound + 1..], line, false),
            None => {
                let init = &rest[..semi];
                // `for(var o=…,\n a=…;…)`: the CST files each declarator on
                // its own line, as a plain `var` list is read here; stamping
                // every part with the `for` line put a declarator two lines
                // down out of the guard's one-line window (a template
                // literal in an earlier initializer holds the newlines).
                let js = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX");
                let line_of = |part: &[Token]| if js { part.first().map_or(line, |token| token.line) } else { line };
                let mut depth = 0i32;
                let mut start = 0usize;
                for (i, token) in init.iter().enumerate() {
                    if token.kind == Kind::Op {
                        match self.raw(token) {
                            b"(" | b"[" | b"{" => depth += 1,
                            b")" | b"]" | b"}" => depth -= 1,
                            b"," if depth == 0 => {
                                let part = &init[start..i];
                                if let Some(eq) = self.bare_equal(part) {
                                    self.assignment(&part[..eq], &part[eq + 1..], line_of(part), false);
                                } else if has_decl && part.len() == 1 && part[0].kind == Kind::Ident {
                                    self.expression_event("x", part);
                                }
                                start = i + 1;
                            }
                            _ => {}
                        }
                    }
                }
                let part = &init[start..];
                if let Some(eq) = self.bare_equal(part) {
                    self.assignment(&part[..eq], &part[eq + 1..], line_of(part), false);
                } else if has_decl && part.len() == 1 && part[0].kind == Kind::Ident {
                    self.expression_event("x", part);
                } else if start == 0 && !part.is_empty() && !part.iter().any(|t| self.is_op(t, b"=")) {
                    self.assignment(part, &[], line_of(part), false);
                }
                if semi < rest.len() {
                    let _ = self.values(&rest[semi..]);
                }
            }
        }
    }

    /// The `=` of a loop initialiser part, outside every bracket.
    /// `for (i === c.entries && (warned = !0), i = 0; …)`: the first part is an
    /// expression whose operand assigns, and the CST writes no event for it.
    /// Split at the nested `=`, the lexer bound `warned` on the `for` line and
    /// nothing paired it.
    fn bare_equal(&self, part: &[Token]) -> Option<usize> {
        let mut depth = 0i32;
        for (index, token) in part.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b"=" if depth == 0 => return Some(index),
                _ => {}
            }
        }
        None
    }

    fn matching_close(&self, stmt: &[Token], open: usize) -> Option<usize> {
        if !stmt.get(open).is_some_and(|token| self.is_op(token, b"(")) {
            return None;
        }
        let mut depth = 0;
        for (index, token) in stmt.iter().enumerate().skip(open) {
            if self.is_op(token, b"(") {
                depth += 1;
            } else if self.is_op(token, b")") {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
        }
        None
    }

    /// The slices between the top-level commas of a token run: `a, f(b, c)`
    /// is two parts, `[a, b]` and `f(x, y)` are one each.
    /// `void (f) (int x)`: a declaration whose declared name is parenthesised,
    /// so the macro over that name cannot expand. It starts with the type, and
    /// the parenthesised name is followed by the parameter list.
    fn parenthesised_declarator(&self, stmt: &[Token]) -> bool {
        if stmt.first().is_none_or(|token| token.kind != Kind::Ident) {
            return false;
        }
        stmt.windows(4).any(|window| {
            self.is_op(&window[0], b"(")
                && window[1].kind == Kind::Ident
                && self.is_op(&window[2], b")")
                && self.is_op(&window[3], b"(")
        })
    }

    /// `int i = 0, cnt;` and `size_t size=0, nmem=0;`: a C declarator list
    /// declares one name per declarator, so the initialiser ends at the first
    /// top-level comma. Read as one value the lexer joined the next declarator
    /// to the initialiser and wrote a tuple — `t:[0,n:cnt]` — that the CST,
    /// which writes each declarator's own value, never has (musl mallocng,
    /// passwd: the "the CST wrote the value as the constant 0" losses).
    fn c_initialiser<'t>(&self, head: &[Token], value: &'t [Token]) -> &'t [Token] {
        if self.lang.tag != "C" || !self.c_typed_declarator(head) {
            return value;
        }
        self.top_commas(value).into_iter().next().unwrap_or(value)
    }

    /// Whether the words before a statement's `=` name a type and a declarator
    /// rather than an assignment target: `int i`, `size_t size`, `char *p`,
    /// `struct meta *m`. A target is one name or a path, so two identifiers and
    /// no member or index operator between them is a declaration (`x.y = 1` and
    /// `a[i] = 1` are assignments).
    fn c_typed_declarator(&self, head: &[Token]) -> bool {
        if head.iter().any(|token| {
            token.kind == Kind::Op && matches!(self.raw(token), b"." | b"[" | b"]" | b")" | b"->")
        }) {
            return false;
        }
        head.iter().filter(|token| token.kind == Kind::Ident).count() >= 2
    }

    fn top_commas<'t>(&self, toks: &'t [Token]) -> Vec<&'t [Token]> {
        let mut parts = Vec::new();
        let mut depth = 0i32;
        let mut start = 0;
        for (index, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" | b"<" => depth += 1,
                b")" | b"]" | b"}" | b">" => depth -= 1,
                b"," if depth == 0 => {
                    parts.push(&toks[start..index]);
                    start = index + 1;
                }
                _ => {}
            }
        }
        if start < toks.len() {
            parts.push(&toks[start..]);
        }
        parts
    }

    /// A definition whose body is the rest of its statement.
    fn inline_function(&mut self, head: Head, stmt: &[Token]) {
        let body = head.body.unwrap_or(stmt.len());
        self.push_function(head, stmt[0].col, None);
        self.expression_event("r", &stmt[body..]);
        self.last_line = stmt[stmt.len() - 1].line;
        self.pop_frame();
    }

    fn indent_statement(&mut self, stmt: &[Token]) {
        let col = stmt[0].col;
        let word = self.head_word(stmt);
        let colon = self.suite_colon(stmt);
        // `case = 1` after a block assigns: a Python arm has its colon.
        let arm = word.as_deref().is_some_and(|word| ARMS.contains(&word)) && (colon.is_some() || self.lang.tag != "PY");
        while self.frames.len() > 1 && self.top().col >= col {
            if self.top().col == col && arm && self.top().kind == FrameKind::Control {
                self.event("[\"e\"]");
                self.after_header(stmt, None);
                return;
            }
            if self.top().kind == FrameKind::Control {
                self.event("[\"j\"]");
            }
            self.pop_frame();
        }
        if self.import_of(stmt) {
            return;
        }
        let header = &stmt[..colon.unwrap_or(stmt.len())];
        // A Python `case pattern:` is a branch label, not a statement: it opens
        // the arm's suite and writes no value. Falling through to
        // simple_statement wrote an `x` event per case, and the CST writes none.
        if self.lang.tag == "PY" && word.as_deref() == Some("case") && colon.is_some() {
            if self.top().kind == FrameKind::Control {
                self.event("[\"e\"]");
            }
            self.after_header(stmt, colon);
            return;
        }
        if let Some((name, bases)) = self.class_head(header) {
            self.push_class(name, bases, col, None);
        } else if self.lang.tag == "PY" && colon.is_none() {
            // A Python block has a colon. `f = lambda a: a; b = 1` names a
            // function that ends with its value, not with the line.
            self.simple_statement(stmt);
            return;
        } else if let Some(mut head) = self.function_head(header, true) {
            head.body = None;
            self.push_function(head, col, None);
        } else if word.as_deref().is_some_and(|word| self.is_control(word)) && colon.is_some() {
            self.open_control(header, col);
        } else if word.as_deref() == Some("async")
            && self.word_at(header, 1).as_deref().is_some_and(|word| self.is_control(word))
            && colon.is_some()
        {
            self.open_control(&header[1..], col);
        } else {
            self.simple_statement(stmt);
            return;
        }
        self.after_header(stmt, colon);
    }

    /// The statement on the same line as a `:`.
    fn after_header(&mut self, stmt: &[Token], colon: Option<usize>) {
        let colon = colon.or_else(|| self.suite_colon(stmt));
        if let Some(at) = colon {
            if colon.is_some() && self.top().kind == FrameKind::Control && self.is_arm_header(stmt) {
                self.final_arm(&stmt[..at]);
                self.control_condition(&stmt[..at]);
            }
            if at + 1 < stmt.len() {
                self.simple_statement(&stmt[at + 1..]);
            }
        }
    }

    fn is_arm_header(&self, stmt: &[Token]) -> bool {
        self.head_word(stmt).is_some_and(|word| ARMS.contains(&word.as_str()))
    }

    /// The `:` that ends a block header.
    fn suite_colon(&self, stmt: &[Token]) -> Option<usize> {
        let mut depth = 0;
        let mut lambda = 0;
        for (index, token) in stmt.iter().enumerate() {
            // A lambda inside a bracket keeps its colon there: counted, it took
            // the header's (`with p(o, lambda c: "D") as x:`).
            if depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"lambda" {
                lambda += 1;
            }
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b":" if depth == 0 && lambda > 0 => lambda -= 1,
                b":" if depth == 0 => {
                    let first = self.head_word(stmt)?;
                    // `match: str = "a"`: the soft keyword is a name here.
                    if self.lang.tag == "PY" && index == 1 && matches!(first.as_str(), "match" | "case") {
                        return None;
                    }
                    let opens = self.is_control(first.as_str())
                        || self.lang.defs.contains(&first.as_str())
                        || self.lang.classes.contains(&first.as_str())
                        || first == "async"
                        // Python's `case pattern:` opens the arm's suite like a
                        // header, but it is not a control word: without this the
                        // colon was not a suite colon and the line fell through
                        // to the expression path as a value named `case`.
                        || (self.lang.tag == "PY" && first == "case");
                    return opens.then_some(index);
                }
                _ => {}
            }
        }
        None
    }

    fn end_family_statement(&mut self, stmt: &[Token]) {
        let Some(word) = self.head_word(stmt) else {
            self.simple_statement(stmt);
            return;
        };
        if self.lang.closers.contains(&word.as_str()) {
            self.close_end_block();
            return;
        }
        if ARMS.contains(&word.as_str()) && self.top().kind == FrameKind::Control {
            self.event("[\"e\"]");
            self.final_arm(stmt);
            // Python's `case pattern:` is a label, not a value: the CST writes
            // no event for it, so neither does the lexer.
            if !(self.lang.tag == "PY" && word == "case") {
                self.expression_event("x", &stmt[1..]);
            }
            return;
        }
        if self.import_of(stmt) {
            return;
        }
        let one_liner = self.word_at(stmt, stmt.len() - 1).is_some_and(|last| self.lang.closers.contains(&last.as_str()));
        let col = stmt[0].col;
        if let Some((name, bases)) = self.class_head(stmt) {
            if !one_liner {
                self.push_class(name, bases, col, None);
            }
            return;
        }
        if let Some(head) = self.function_head(stmt, true) {
            let inline_body = stmt
                .windows(2)
                .position(|pair| self.raw(&pair[0]) == b"do" && self.is_op(&pair[1], b":"))
                .map(|at| at + 2);
            let elixir_bodyless_def = self.lang.tag == "EX"
                && inline_body.is_none()
                && !one_liner
                && !stmt.iter().enumerate().any(|(i, t)| {
                    t.kind == Kind::Ident
                        && self.raw(t) == b"do"
                        && !stmt.get(i + 1).is_some_and(|n| self.is_op(n, b":"))
                        && !(i > 0 && [&b"."[..], b":"].iter().any(|op| self.is_op(&stmt[i - 1], op)))
                });
            if let Some(body) = inline_body {
                let mut head = head;
                head.body = Some(body);
                self.inline_function(head, stmt);
            } else if elixir_bodyless_def {
                self.push_function(head, col, None);
                self.pop_frame();
            } else if one_liner {
                self.push_function(head, col, None);
                self.simple_statement(&stmt[..stmt.len() - 1]);
                self.pop_frame();
            } else {
                self.push_function(head, col, None);
            }
            return;
        }
        if self.lang.openers.contains(&word.as_str()) {
            let elixir_inline_do = self.lang.tag == "EX"
                && stmt.windows(2).any(|pair| self.raw(&pair[0]) == b"do" && self.is_op(&pair[1], b":"));
            if elixir_inline_do {
                self.expression_event("x", stmt);
            } else if one_liner {
                self.simple_statement(stmt);
            } else {
                self.open_control(stmt, col);
            }
            return;
        }
        let opener = stmt.iter().enumerate().position(|(idx, token)| {
            token.kind == Kind::Ident
                && !(idx > 0 && [&b"."[..], b"&.", b"::", b":"].iter().any(|op| self.is_op(&stmt[idx - 1], op)))
                && self.lang.inline_openers.iter().any(|word| word.as_bytes() == self.raw(token))
        });
        if let Some(at) = opener {
            let balanced_in_stmt = self.lang.tag == "EX" && {
                let is_named = |i: usize| {
                    i > 0 && [&b"."[..], b"&.", b"::", b":"].iter().any(|op| self.is_op(&stmt[i - 1], op))
                };
                let opens = stmt[at..]
                    .iter()
                    .enumerate()
                    .filter(|&(off, t)| {
                        let idx = at + off;
                        if is_named(idx) || t.kind != Kind::Ident {
                            return false;
                        }
                        let raw = self.raw(t);
                        (raw == b"do" && !stmt.get(idx + 1).is_some_and(|n| self.is_op(n, b":"))) || raw == b"fn"
                    })
                    .count();
                let closes = stmt[at..]
                    .iter()
                    .enumerate()
                    .filter(|&(off, t)| {
                        !is_named(at + off)
                            && t.kind == Kind::Ident
                            && self.lang.closers.iter().any(|w| w.as_bytes() == self.raw(t))
                    })
                    .count();
                closes >= opens
            };
            self.simple_statement(&stmt[..at]);
            if !balanced_in_stmt {
                let symbol = self.top().symbol;
                let class = self.top().class.clone();
                let receiver = self.top().receiver.clone();
                self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
            }
            return;
        }
        // Elixir `do ... end` blocks on non-opener forms (`try do`, `receive do`,
        // `quote do`, `test "..." do`, `describe "..." do`, `defimpl ... do`):
        // push a plain frame so their `end` closes them instead of popping the
        // enclosing `def` or `defmodule`.
        if self.lang.tag == "EX"
            && stmt.last().is_some_and(|t| t.kind == Kind::Ident && self.raw(t) == b"do")
            && !(stmt.len() >= 2 && [&b"."[..], b":"].iter().any(|op| self.is_op(&stmt[stmt.len() - 2], op)))
            && !matches!(self.raw(&stmt[0]), b")" | b"]" | b"}" | b"when" | b"and" | b"or" | b"|>" | b"<-")
        {
            self.simple_statement(stmt);
            let symbol = self.top().symbol;
            let class = self.top().class.clone();
            let receiver = self.top().receiver.clone();
            self.frames.push(Frame { kind: FrameKind::Plain, symbol, class, receiver, col, saved: None, defines: None, type_only: false, initialiser: false, enumerators: false });
            return;
        }
        // `if n == 0 do n = 1; x end`:
        // the one-line body is split at `;`, so the `end` that closes the block
        // arrives as the last word of a plain statement. Read as a word it leaked
        // `n:end` and left the enclosing block/function open to the end of the file.
        if self.lang.tag == "EX" && self.trailing_closer(stmt) {
            self.simple_statement(&stmt[..stmt.len() - 1]);
            self.close_end_block();
            return;
        }
        self.simple_statement(stmt);
    }

    /// Whether the last word of `stmt` is an `end` that closes a block opened
    /// before the statement: more closers than openers in the statement, so
    /// `y = if c then 1 else 2 end` (which closes its own `if`) is not one.
    /// `.end`, `&.end`, `::end` and `:end` are names, not closers.
    fn trailing_closer(&self, stmt: &[Token]) -> bool {
        let word = |index: usize| -> Option<&[u8]> {
            let token = stmt.get(index).filter(|token| token.kind == Kind::Ident)?;
            let named = index > 0 && [&b"."[..], b"&.", b"::", b":"].iter().any(|op| self.is_op(&stmt[index - 1], op));
            (!named).then(|| self.raw(token))
        };
        let is = |list: &[&str], text: &[u8]| list.iter().any(|w| w.as_bytes() == text);
        if stmt.len() < 2 || !word(stmt.len() - 1).is_some_and(|text| is(self.lang.closers, text)) {
            return false;
        }
        let (mut opens, mut closes) = (0usize, 0usize);
        for index in 0..stmt.len() {
            let Some(text) = word(index) else { continue };
            if is(self.lang.closers, text) {
                closes += 1;
            } else if (text == b"do" && !stmt.get(index + 1).is_some_and(|n| self.is_op(n, b":"))) || text == b"fn" {
                opens += 1;
            }
        }
        closes > opens
    }

    fn close_end_block(&mut self) {
        if self.frames.len() <= 1 {
            return;
        }
        if self.top().kind == FrameKind::Control {
            self.event("[\"j\"]");
        }
        self.pop_frame();
    }

    fn pascal_statement(&mut self, stmt: &[Token]) {
        let Some(word) = self.head_word(stmt) else {
            self.simple_statement(stmt);
            return;
        };
        if self.import_of(stmt) {
            return;
        }
        // `class operator T.= (a, b: T): Boolean;` and `operator + (...): T;`
        // (optionally preceded by `implementation` / `interface` with no `;`)
        // declare operator overloads, never assignments to `T.`.
        let mut head_at = 0usize;
        while self.word_at(stmt, head_at).is_some_and(|w| {
            matches!(w.as_str(), "interface" | "implementation" | "initialization" | "finalization")
        }) {
            head_at += 1;
        }
        if let Some(hw) = self.word_at(stmt, head_at) {
            if hw == "operator"
                || (hw == "class" && self.word_at(stmt, head_at + 1).as_deref() == Some("operator"))
            {
                return;
            }
        }
        if self.lang.defs.contains(&word.as_str()) || self.has_def_word(stmt) {
            self.pending = self.function_head(stmt, true);
            return;
        }
        // `begin`, `end` and the block words arrive as the first word of what
        // may be a longer statement, because they carry no `;` of their own.
        let mut start = 0;
        let mut after_until = false;
        while let Some(word) = self.word_at(stmt, start) {
            if word == "begin" || word == "try" || word == "repeat" {
                match self.pending.take() {
                    Some(head) => self.push_function(head, 0, None),
                    None => {
                        let symbol = self.top().symbol;
                        let class = self.top().class.clone();
                        self.frames.push(Frame {
                            kind: FrameKind::Plain,
                            symbol,
                            class,
                            receiver: String::new(),
                            col: 0,
                            saved: None,
                            defines: None,
                            type_only: false,
                            initialiser: false,
                            enumerators: false,
                        });
                    }
                }
                start += 1;
            } else if self.lang.closers.contains(&word.as_str()) {
                if word == "until" {
                    after_until = true;
                }
                self.close_end_block();
                start += 1;
            } else {
                break;
            }
        }
        // `;` is a statement separator in Pascal, so `end` may terminate a
        // statement without a preceding `;` (`begin LE := not GT(a, b) end;`).
        let mut end = stmt.len();
        let mut trailing_ends = 0usize;
        while end > start && self.word_at(stmt, end - 1).as_deref() == Some("end") {
            end -= 1;
            trailing_ends += 1;
        }
        if start < end {
            // Balance mid-statement `begin`/`try`/`repeat`/`end` blocks (e.g.
            // `if cond then begin stmt;`) so a later `end;` pops that block
            // rather than the enclosing routine.
            let mut depth = 0i32;
            let mut inner_opens = 0usize;
            for idx in start..end {
                if stmt[idx].kind == Kind::Op {
                    match self.raw(&stmt[idx]) {
                        b"(" | b"[" => depth += 1,
                        b")" | b"]" => depth -= 1,
                        _ => {}
                    }
                } else if depth == 0 {
                    match self.word_at(stmt, idx).as_deref() {
                        Some("begin" | "try" | "repeat") => inner_opens += 1,
                        Some("end" | "until") => inner_opens = inner_opens.saturating_sub(1),
                        _ => {}
                    }
                }
            }
            for _ in 0..inner_opens {
                let symbol = self.top().symbol;
                let class = self.top().class.clone();
                self.frames.push(Frame {
                    kind: FrameKind::Plain,
                    symbol,
                    class,
                    receiver: String::new(),
                    col: 0,
                    saved: None,
                    defines: None,
                    type_only: false,
                    initialiser: false,
                    enumerators: false,
                });
            }
            if after_until {
                self.expression_event("x", &stmt[start..end]);
            } else {
                self.simple_statement(&stmt[start..end]);
            }
        }
        for _ in 0..trailing_ends {
            self.close_end_block();
        }
    }

    fn named_end_statement(&mut self, stmt: &[Token]) {
        let Some(word) = self.head_word(stmt) else {
            self.simple_statement(stmt);
            return;
        };
        if word == "end" {
            let next = self.word_at(stmt, 1);
            if next.is_none() || next.is_some_and(|next| self.lang.defs.contains(&next.as_str())) {
                if self.top().kind == FrameKind::Function {
                    self.pop_frame();
                }
            }
            return;
        }
        if self.import_of(stmt) {
            return;
        }
        if let Some(head) = self.function_head(stmt, true) {
            self.push_function(head, stmt[0].col, None);
            return;
        }
        self.simple_statement(stmt);
    }

    fn column_statement(&mut self, stmt: &[Token]) {
        // A SQL body is free to sit in column one; only DDL ends a routine.
        let sql_body = self.lang.tag == "SQL" && !self.word_at(stmt, 0).is_some_and(|word| SQL_DDL.contains(&word.as_str()));
        let starts_a_definition = stmt[0].col == 0 && !sql_body;
        if starts_a_definition {
            while self.frames.len() > 1 {
                self.pop_frame();
            }
            if self.import_of(stmt) {
                return;
            }
            if let Some(word) = self.word_at(stmt, 0).filter(|word| word != "and") {
                self.and_defines = word == "let";
            }
            if let Some(head) = self.column_head(stmt) {
                let body = head.body.unwrap_or(stmt.len());
                self.push_function(head, 0, None);
                if body < stmt.len() {
                    self.expression_event("r", &stmt[body..]);
                }
                return;
            }
            // `column_head` reads every F# definition; what is left is a
            // pattern or an item, whose nested `let` is not the name of it.
            if self.lang.tag != "FS" && self.function_head(stmt, true).is_some() {
                let mut head = self.function_head(stmt, true).unwrap_or_default();
                let body = head.body.take().unwrap_or(stmt.len());
                self.push_function(head, 0, None);
                if body < stmt.len() {
                    self.expression_event("r", &stmt[body..]);
                }
                return;
            }
        }
        self.simple_statement(stmt);
    }

    fn column_head(&self, stmt: &[Token]) -> Option<Head> {
        if self.lang.tag == "CLJ" {
            let word = self.word_at(stmt, 1)?;
            if !self.lang.defs.contains(&word.as_str()) {
                return None;
            }
            let name = self.word_at(stmt, 2)?;
            let open = stmt.iter().position(|token| self.is_op(token, b"["))?;
            let close = stmt.iter().position(|token| self.is_op(token, b"]"))?;
            let params = stmt[open + 1..close].iter().filter(|t| t.kind == Kind::Ident).map(|t| self.text(t)).collect();
            return Some(Head { name, params, body: Some(close + 1), ..Head::default() });
        }
        if self.lang.tag == "SQL" {
            // Only `CREATE [OR REPLACE] FUNCTION|PROCEDURE` defines a routine;
            // `DROP FUNCTION` and `ALTER FUNCTION` end any previous routine
            // frame (via `SQL_DDL`) without opening a new one.
            if self.word_at(stmt, 0).as_deref() != Some("create") {
                return None;
            }
            let keyword = (1..stmt.len().min(5)).find(|at| self.word_at(stmt, *at).is_some_and(|word| self.lang.defs.contains(&word.as_str())))?;
            let (name, owner, open) = self.name_chain(stmt, keyword + 1);
            let params = self.group_at(stmt, open).map_or_else(Vec::new, |(first, close)| self.params(&stmt[first..close]));
            return Some(Head { name, owner, params, ..Head::default() });
        }
        let mut index = 0;
        if !self.lang.defs.is_empty() {
            let and_defines = self.and_defines && self.word_at(stmt, 0).as_deref() == Some("and");
            if !and_defines && !self.word_at(stmt, 0).is_some_and(|word| self.lang.defs.contains(&word.as_str())) {
                return None;
            }
            index = 1;
            while self.word_at(stmt, index).is_some_and(|word| MODIFIERS.contains(&word.as_str())) {
                index += 1;
            }
        }
        let name = self.word_at(stmt, index)?;
        if COLUMN_SKIP.contains(&name.as_str()) || stmt.get(index + 1).is_some_and(|token| self.is_op(token, b"::")) {
            return None;
        }
        let equal = stmt.iter().position(|token| self.is_op(token, b"="))?;
        let params = stmt[index + 1..equal].iter().filter(|t| t.kind == Kind::Ident).map(|t| self.text(t)).collect();
        Some(Head { name, params, body: Some(equal + 1), ..Head::default() })
    }

    fn directive(&mut self, token: &Token) {
        let line = self.raw(token);
        let text = String::from_utf8_lossy(line);
        let rest = text.trim_start_matches('#').trim_start();
        let Some(operand) = rest.strip_prefix("include").or_else(|| rest.strip_prefix("import")) else { return };
        let operand = operand.strip_prefix("_next").unwrap_or(operand).trim_start();
        // `#include <a.h> /* for "struct a" */` has a string in its comment.
        let module = if let Some((path, _)) = operand.strip_prefix('"').and_then(|path| path.split_once('"')) {
            Some(path)
        } else if self.lang.tag == "CPP" {
            operand
                .strip_prefix('<')
                .and_then(|path| path.split_once('>').map(|(m, _)| m))
                .filter(|m| m.contains('/') && !m.bytes().any(|b| b.is_ascii_whitespace()))
        } else {
            None
        };
        if let Some(module) = module.filter(|m| !m.is_empty()) {
            self.facts.imports.push(Import { line: token.line, module: module.to_string(), kind: IMPORT_STAR, ..Import::default() });
        }
    }

    fn string_value(&self, token: &Token) -> String {
        let text = String::from_utf8_lossy(self.raw(token));
        text.trim_matches(|ch| matches!(ch, '"' | '\'' | '`')).to_string()
    }

    /// Records an import if this statement is one; true if nothing else is left in it.
    fn import_of(&mut self, stmt: &[Token]) -> bool {
        if stmt.is_empty() {
            return false;
        }
        match self.lang.imports {
            Imports::Python => self.python_import(stmt),
            Imports::Js => self.js_import(stmt),
            Imports::Path => self.path_import(stmt),
            Imports::Include | Imports::None => false,
        }
    }

    fn dotted(&self, toks: &[Token]) -> (String, usize) {
        let mut text = String::new();
        let mut index = 0;
        while let Some(token) = toks.get(index) {
            let raw = self.raw(token);
            let joins = token.kind == Kind::Op && raw.iter().all(|byte| *byte == b'.');
            if token.kind == Kind::Ident && !matches!(raw, b"import" | b"as") {
                if text.ends_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
                    break;
                }
            } else if !joins {
                break;
            }
            text.push_str(&String::from_utf8_lossy(raw));
            index += 1;
        }
        (text, index)
    }

    fn python_import(&mut self, stmt: &[Token]) -> bool {
        let line = stmt[0].line;
        match self.word_at(stmt, 0).as_deref() {
            Some("import") => {
                let parts: Vec<&[Token]> = stmt[1..].split(|token| self.is_op(token, b",")).collect();
                for part in parts {
                    let (module, used) = self.dotted(part);
                    let alias = if self.word_at(part, used).as_deref() == Some("as") {
                        self.word_at(part, used + 1).unwrap_or_default()
                    } else {
                        module.clone()
                    };
                    self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                }
                true
            }
            Some("from") => {
                let (module, used) = self.dotted(&stmt[1..]);
                let names = &stmt[(used + 2).min(stmt.len())..];
                let parts: Vec<&[Token]> = names.split(|token| token.kind == Kind::Op && matches!(self.raw(token), b"," | b"(" | b")")).collect();
                for part in parts {
                    let Some(first) = part.first() else { continue };
                    if self.is_op(first, b"*") {
                        self.facts.imports.push(Import { line, module: module.clone(), kind: IMPORT_STAR, ..Import::default() });
                        continue;
                    }
                    let name = self.text(first);
                    let alias = if part.len() >= 3 { self.text(&part[2]) } else { name.clone() };
                    self.facts.imports.push(Import { line, module: module.clone(), name, alias, kind: IMPORT_MODULE });
                }
                true
            }
            _ => false,
        }
    }

    fn js_import(&mut self, stmt: &[Token]) -> bool {
        let Some(line) = stmt.first().map(|token| token.line) else {
            return false;
        };
        let word = self.word_at(stmt, 0);
        // `from` is a contextual keyword and can be imported (`import {from} from 'm'`
        // or `import from from 'm'`); the clause keyword sits at brace depth 0
        // immediately before the module string.
        let mut depth = 0i32;
        let from = stmt.iter().enumerate().position(|(i, token)| {
            match self.raw(token) {
                b"(" | b"[" | b"{" if token.kind == Kind::Op => depth += 1,
                b")" | b"]" | b"}" if token.kind == Kind::Op => depth -= 1,
                b"from" if depth == 0 && token.kind == Kind::Ident => {
                    return stmt.get(i + 1).is_some_and(|next| next.kind == Kind::Str);
                }
                _ => {}
            }
            false
        });
        // `import x = require("m")` is a TypeScript import-equals declaration,
        // not a static import: the module sits inside `require`, not at the
        // position after `import`. Read as a static import it found no string at
        // position 1 and returned false, so the statement fell through to the
        // assignment path and `require(...)` became a call the CST never writes
        // (14 .d.ts files, the largest untouched ts cluster).
        if word.as_deref() == Some("import") {
            if let Some(equal) = self.top_level_assign(stmt) {
                let tail = &stmt[equal + 1..];
                if tail.first().is_some_and(|token| token.kind == Kind::Ident && self.raw(token) == b"require") {
                    let module = tail.iter().find(|token| token.kind == Kind::Str).map(|token| self.string_value(token));
                    let alias = stmt[..equal].iter().rev().find(|token| token.kind == Kind::Ident).map(|token| self.text(token));
                    if let (Some(module), Some(alias)) = (module, alias) {
                        self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                        return true;
                    }
                }
            }
        }
        let is_static = matches!(word.as_deref(), Some("import" | "export")) && !stmt.get(1).is_some_and(|t| self.is_op(t, b"("));
        if is_static {
            let module_at = match from {
                Some(at) => at + 1,
                None if word.as_deref() == Some("import") => 1,
                None => return false,
            };
            let Some(module) = stmt.get(module_at).filter(|token| token.kind == Kind::Str).map(|token| self.string_value(token)) else {
                return false;
            };
            self.js_bindings(&stmt[1..module_at.saturating_sub(1).max(1)], &module, line);
            return true;
        }
        let stmt = self.strip_outer_parens(stmt);
        let Some(at) = stmt.iter().position(|token| token.kind == Kind::Ident && self.raw(token) == b"require") else {
            return false;
        };
        // `require('../moment')` is a call with one string argument. Taking the
        // first string in the next three tokens read `require === 'function'`
        // as an import of the module "function" — the module must be the
        // argument, not a comparison operand.
        let module = match (stmt.get(at + 1), stmt.get(at + 2)) {
            // `require(\`${PROJECT_DIR}/lib/jake\`)` is a path the source builds,
            // not one it states: a template with an interpolation hole has no
            // module name until the program runs, and the CST records no import
            // for it. Reading the cooked text as the module invented fact
            // `import ${PROJECT_DIR}/lib/jake` (measured: jake's rule.js).
            // `require("caniuse-lite/data/regions/" + n + ".js")` builds its
            // path too: the string is only the first operand, so the argument
            // must be the string alone, closed by `)`.
            (Some(open), Some(argument))
                if self.is_op(open, b"(")
                    && argument.kind == Kind::Str
                    && argument.interp.is_none()
                    && stmt.get(at + 3).is_some_and(|close| self.is_op(close, b")")) =>
            {
                Some(self.string_value(argument))
            }
            _ => None,
        };
        let Some(module) = module else {
            return false;
        };
        let equal = self.top_level_assign(stmt);
        let rhs_start = equal.map_or(0, |index| index + 1);
        // Do not cross into nested scopes (`=>`, `function`, `class`) on the
        // RHS: `const getX = memoize(() => require("m"))` binds `getX` to
        // `memoize(...)`, not to module `"m"`.
        if at >= rhs_start
            && stmt[rhs_start..at].iter().any(|token| {
                self.is_op(token, b"=>")
                    || (token.kind == Kind::Ident && matches!(self.raw(token), b"function" | b"class"))
            })
        {
            return false;
        }
        // A method body is the same nested scope without the keyword:
        // `get X() { return require("./m") }` written inside an object literal
        // is a getter, and the require is the body's return value, not the
        // value the enclosing statement binds. Read as one statement, the
        // target of `module.exports = mergeExports(resolve, {…})` named the
        // require (alias `exports`), an alias the CST never writes (measured:
        // webpack's index.js).
        if at >= rhs_start && self.crosses_a_body(&stmt[rhs_start..at]) {
            return false;
        }
        // `webidl ??= require('internal/crypto/webidl')`: a conditional or
        // compound assignment updates a value the program already has, so it
        // creates no binding and the target does not name the module. Only `=`
        // initializes one; the CST records the module without an alias here
        // (measured: node's webcrypto.js).
        let Some(equal) = equal.filter(|&at| self.is_op(&stmt[at], b"=")) else {
            // `__exportStar(require('./a'), exports)` exports what `./a` does.
            // The helper of older TypeScript, `__export(require('./a'))`, too.
            // `typeof exports === 'object' ? factory(exports, require('./a')) : …`
            // is the head of a bundle, which uses it.
            let has = |names: &[&[u8]]| stmt.iter().any(|token| token.kind == Kind::Ident && names.contains(&self.raw(token)));
            if has(&[b"exports", b"__export"]) && !has(&[b"typeof"]) {
                self.facts.reexports.push((module.clone(), String::new()));
            }
            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
            return true;
        };
        let targets = &stmt[..equal];
        // `require('npmlog').level = 'warn'` writes a property of the module:
        // the target IS the require call, so `level` is not a binding and the
        // import has no alias. The CST reads it that way; taking the last name
        // of the target invented an alias the source never states.
        if targets.iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"require") {
            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
            return true;
        }
        if let Some(open) = targets.iter().position(|token| self.is_op(token, b"{")) {
            self.js_named(&targets[open + 1..], &module, line, b":");
        } else if let Some(name) = targets.iter().rev().find(|token| token.kind == Kind::Ident) {
            let alias = self.text(name);
            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
        true
    }

    fn js_bindings(&mut self, toks: &[Token], module: &str, line: u32) {
        // `import type { X } from './x'` and `import type Foo from './x'` are
        // type-only: they bind no value, so they are no value reference to X.
        // The word is a modifier only when it opens the clause (`type {`,
        // `type *`, `type Foo`); `import type from './x'` and
        // `import type, { X }` import a default named `type`.
        let type_only = toks.first().is_some_and(|token| token.kind == Kind::Ident && self.raw(token) == b"type")
            && match toks.get(1) {
                Some(token) if token.kind == Kind::Ident => !matches!(self.raw(token), b"from" | b"as"),
                Some(token) => self.is_op(token, b"{") || self.is_op(token, b"*"),
                None => false,
            };
        if type_only {
            return;
        }
        let mut index = 0;
        while index < toks.len() {
            let token = &toks[index];
            if self.is_op(token, b"{") {
                self.js_named(&toks[index + 1..], module, line, b"as");
                return;
            }
            if self.is_op(token, b"*") {
                let alias = if self.word_at(toks, index + 1).as_deref() == Some("as") {
                    self.word_at(toks, index + 2).unwrap_or_default()
                } else {
                    String::new()
                };
                let kind = if alias.is_empty() { IMPORT_STAR } else { IMPORT_MODULE };
                if kind == IMPORT_STAR {
                    self.facts.reexports.push((module.into(), "*".into()));
                }
                self.facts.imports.push(Import { line, module: module.into(), alias, kind, ..Import::default() });
                return;
            }
            if token.kind == Kind::Ident && self.raw(token) != b"type" {
                let alias = self.text(token);
                self.facts.imports.push(Import { line, module: module.into(), alias, kind: IMPORT_MODULE, ..Import::default() });
            }
            index += 1;
        }
    }

    fn js_named(&mut self, toks: &[Token], module: &str, line: u32, rename: &[u8]) {
        let close = toks.iter().position(|token| self.is_op(token, b"}")).unwrap_or(toks.len());
        let parts: Vec<&[Token]> = toks[..close].split(|token| self.is_op(token, b",")).collect();
        for part in parts {
            let Some(first) = part.iter().find(|token| token.kind == Kind::Ident) else { continue };
            // `import { type X }`: the word marks the specifier type-only, so X
            // is no value binding. `{ type }` and `{ type as t }` import a
            // member really named `type` and keep theirs.
            if self.raw(first) == b"type"
                && part.iter().filter(|token| token.kind == Kind::Ident).nth(1).is_some_and(|next| self.raw(next) != b"as")
            {
                continue;
            }
            let name = self.text(first);
            let renamed = part.iter().position(|token| self.raw(token) == rename);
            let alias = renamed.and_then(|at| part.get(at + 1)).map_or(name.clone(), |token| self.text(token));
            self.facts.imports.push(Import { line, module: module.into(), name, alias, kind: IMPORT_MODULE });
        }
    }

    fn path_import(&mut self, stmt: &[Token]) -> bool {
        let mut start = 0;
        let fsharp_open = self.lang.tag == "FS" && self.word_at(stmt, 0).as_deref() == Some("open");
        while !fsharp_open && self.word_at(stmt, start).as_deref().is_some_and(|word| MODIFIERS.contains(&word)) {
            start += 1;
            if stmt.get(start).is_some_and(|t| self.is_op(t, b"(")) {
                if let Some((_, close)) = self.group_at(stmt, start) {
                    start = close + 1;
                }
            }
        }
        let local_require = self.top_level_assign(stmt).filter(|equal| {
            self.word_at(stmt, equal + 1).is_some_and(|word| self.lang.import_words.contains(&word.as_str()))
        });
        if let Some(equal) = local_require {
            let module = stmt[equal..].iter().find(|token| token.kind == Kind::Str).map(|token| self.string_value(token));
            let alias = stmt[..equal].iter().rev().find(|token| token.kind == Kind::Ident).map(|token| self.text(token));
            if let (Some(module), Some(alias)) = (module, alias) {
                self.facts.imports.push(Import { line: stmt[0].line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                return true;
            }
            return false;
        }
        let Some(word) = self.word_at(stmt, start) else { return false };
        if !self.lang.import_words.contains(&word.as_str()) {
            return false;
        }
        // `$use = ltrim(…, '\\');` assigns the variable `$use`: a sigil
        // language's lexer drops the `$` from the name, so without this check
        // the variable read as the keyword and every string in the statement
        // was filed as a module (laravel CompilesUseStatements, import `\\`).
        if self.lang.sigils && stmt[start].start > 0 && matches!(self.src[stmt[start].start as usize - 1], b'$' | b'@') {
            return false;
        }
        let line = stmt[0].line;
        let rest = &stmt[start + 1..];
        // `local source="$1"` assigns a shell variable that is called `source`.
        if self.lang.tag == "SH" && rest.first().is_some_and(|token| self.is_op(token, b"=")) {
            return false;
        }
        // In Elixir, `alias = expr`, `alias: val`, `use(...)`, and clause
        // patterns (`alias when is_atom(alias) ->`) are never import directives.
        if self.lang.tag == "EX"
            && (rest.is_empty()
                || self.is_op(&rest[0], b"=")
                || self.is_op(&rest[0], b"(")
                || (self.is_op(&rest[0], b":") && stmt[start].end == rest[0].start)
                || (rest[0].kind == Kind::Ident && self.raw(&rest[0]) == b"when")
                || rest.iter().any(|t| self.is_op(t, b"->")))
        {
            return false;
        }
        // `using var ms = new MemoryStream();` and `using Socket s = …` are
        // using *statements*, not directives, and `using (…)` is a scope. Read
        // as an import they produced a module nothing could mean
        // (`varms`, `Socketsocket`) and 294 lost rows on one C# corpus alone.
        // A directive is a dotted name, an optional `static` or `alias =`,
        // and nothing else.
        if self.lang.tag == "CS" && word == "using" {
            let mut last_ident = false;
            let mut seen_eq = false;
            for token in rest {
                if self.is_op(token, b";") {
                    break;
                }
                if self.is_op(token, b"(") {
                    return false;
                }
                // `using ComPtr<IDXGIAdapter> adapter = default;` is a using
                // *declaration*: a generic type before any `=` can only be that,
                // because a directive names a type with generics only on the
                // right of its alias (`using V = Action<int>;`). Read as a
                // directive it filed the module `ComPtr`, two rows in Avalonia.
                if self.is_op(token, b"=") {
                    seen_eq = true;
                } else if self.is_op(token, b"<") && !seen_eq {
                    return false;
                }
                if token.kind == Kind::Ident && self.raw(token) == b"static" {
                    continue;
                }
                if matches!(token.kind, Kind::Ident | Kind::Str) {
                    if last_ident {
                        return false;
                    }
                    last_ident = true;
                } else if matches!(token.kind, Kind::Op) {
                    last_ident = false;
                }
            }
        }
        // `import kotlin.contracts.*` is a wildcard and ends the directive. The
        // statement reader lets the line continue past a trailing `*` (it can
        // open a multiplication), so the next line's string was read as this
        // import's module: `import kotlin.contracts.*` over `val s = "1.1"`
        // filed `import 1.1`, one row per generated stdlib file and per .kts
        // with a star import (359 import losses in corpus45/kotlin).
        let rest = if self.lang.tag == "KT" {
            match rest.iter().position(|token| self.is_op(token, b"*")) {
                Some(end) => &rest[..=end],
                None => rest,
            }
        } else {
            rest
        };
        // In Pascal, `uses Vcl.Forms, mfcMain in 'mfcMain.pas';` imports a
        // comma-separated list of unit names; `in 'file.pas'` is a file-location
        // hint for the preceding unit, never a string-path module import.
        if self.lang.tag == "PAS" {
            let mut i = 0usize;
            let mut added = false;
            while i < rest.len() {
                if self.is_op(&rest[i], b",") || self.is_op(&rest[i], b";") {
                    i += 1;
                    continue;
                }
                if rest[i].kind != Kind::Ident {
                    i += 1;
                    continue;
                }
                let mut module = self.text(&rest[i]);
                i += 1;
                while i + 1 < rest.len() && self.is_op(&rest[i], b".") && rest[i + 1].kind == Kind::Ident {
                    module.push('.');
                    module.push_str(&self.text(&rest[i + 1]));
                    i += 2;
                }
                if self.word_at(rest, i).as_deref() == Some("in") {
                    i += 1;
                    if rest.get(i).is_some_and(|t| t.kind == Kind::Str) {
                        i += 1;
                    }
                }
                let alias = module.rsplit('.').next().unwrap_or("").to_string();
                self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                added = true;
            }
            return added;
        }
        // In Elixir, `import`/`use`/`alias`/`require` always name a module or
        // atom, never a string path (any string is an option value).
        let bareword_import = self.lang.tag == "EX";
        let strings: Vec<&Token> = if bareword_import {
            Vec::new()
        } else {
            rest.iter().filter(|token| token.kind == Kind::Str).collect()
        };
        if self.lang.tag == "SH" {
            // `source "${KUBE_ROOT}/hack/lib/init.sh"`, `source $file`, and
            // `source $_brew_prefix/share/x.sh` build their path at runtime:
            // like JS template `require(\`${DIR}/x\`)`, the CST records no raw
            // import for an unresolved dynamic target. Check the first target
            // argument's raw bytes before whitespace or command separators.
            if let Some(first) = rest.first() {
                let mut arg_start = first.start as usize;
                while arg_start > 0
                    && !self.src[arg_start - 1].is_ascii_whitespace()
                    && !matches!(self.src[arg_start - 1], b';' | b'|' | b'&')
                {
                    arg_start -= 1;
                }
                let mut arg_end = first.end as usize;
                while arg_end < self.src.len()
                    && !self.src[arg_end].is_ascii_whitespace()
                    && !matches!(self.src[arg_end], b';' | b'|' | b'&' | b'>' | b'<')
                {
                    arg_end += 1;
                }
                let arg_bytes = &self.src[arg_start..arg_end];
                if first.interp.is_some() || arg_bytes.contains(&b'$') {
                    return false;
                }
            }
        }
        if !strings.is_empty() {
            for (index, token) in rest.iter().enumerate() {
                if token.kind != Kind::Str {
                    continue;
                }
                let module = self.string_value(token);
                if self.lang.tag == "SH" && (token.interp.is_some() || module.contains('$')) {
                    continue;
                }
                let named = index > 0 && rest[index - 1].kind == Kind::Ident;
                let last = module.rsplit('/').next().unwrap_or("").to_string();
                let alias = if named { self.text(&rest[index - 1]) } else { last };
                let kind = if self.lang.tag == "GO" || named { IMPORT_MODULE } else { IMPORT_STAR };
                self.facts.imports.push(Import { line, module, alias, kind, ..Import::default() });
                if self.lang.tag == "SH" {
                    break;
                }
            }
            return true;
        }
        let mut module = String::new();
        let mut alias = String::new();
        let mut index = 0;
        while let Some(token) = rest.get(index) {
            match token.kind {
                // `using Test = Xunit.FactAttribute;`: the name in front of
                // the `=` is the alias, not the module. Read as a break it left
                // the module as the alias's own name, and every aliased using
                // in the C# corpus disagreed with the tree that reads it right.
                Kind::Op if self.lang.tag == "CS" && !module.is_empty() && alias.is_empty() && self.is_op(token, b"=") => {
                    alias = module.clone();
                    module.clear();
                }
                // Java has no import alias: `import static …Assertions.as;`
                // names the member `as`, and read as the alias keyword the
                // segment left the module one level short (`Assertions` against
                // the CST's `Assertions.as`, three corpus rows).
                Kind::Ident if self.raw(token) == b"as" && self.lang.tag != "JAVA" => {
                    alias = self.word_at(rest, index + 1).unwrap_or_default();
                    index += 1;
                }
                // `import static java.util.Objects.requireNonNull`: `static`
                // is a modifier, not the first segment of the path. Pushed as
                // an identifier it glued onto the next word (`staticjava.…`),
                // and every static import in the Java corpus left a record
                // nothing else could mean.
                Kind::Ident
                    if module.is_empty() && matches!(self.text(token).as_str(), "static" | "module") =>
                {
                    if rest.get(index + 1).is_some_and(|next| self.is_op(next, b".")) {
                        index += 1;
                    }
                }
                Kind::Ident => module.push_str(&self.text(token)),
                Kind::Op if self.is_op(token, b"{") => {
                    let prefix = module.trim_end_matches('.').to_string();
                    let before = self.facts.imports.len();
                    self.path_use_list(&rest[index + 1..], &prefix, line);
                    return self.facts.imports.len() > before || !prefix.is_empty();
                }
                Kind::Op if self.lang.tag == "EX" && self.is_op(token, b",") => {
                    if let Some(pos) = rest[index + 1..].windows(3).position(|w| {
                        w[0].kind == Kind::Ident
                            && self.raw(&w[0]) == b"as"
                            && self.is_op(&w[1], b":")
                            && w[2].kind == Kind::Ident
                    }) {
                        let mut a_idx = index + 1 + pos + 2;
                        let mut custom = self.text(&rest[a_idx]);
                        while a_idx + 2 < rest.len()
                            && self.is_op(&rest[a_idx + 1], b".")
                            && rest[a_idx + 2].kind == Kind::Ident
                        {
                            custom.push('.');
                            custom.push_str(&self.text(&rest[a_idx + 2]));
                            a_idx += 2;
                        }
                        alias = custom;
                    }
                    break;
                }
                Kind::Op if self.lang.tag == "EX" && module.is_empty() && self.is_op(token, b":") => {}
                Kind::Op if matches!(self.raw(token), b"." | b"::" | b"\\" | b"/" | b":") => module.push('.'),
                Kind::Op if self.is_op(token, b"*") => {
                    self.facts.imports.push(Import {
                        line,
                        module: module.trim_end_matches('.').to_string(),
                        kind: IMPORT_STAR,
                        ..Import::default()
                    });
                    return true;
                }
                _ => break,
            }
            index += 1;
        }
        let module = module.trim_end_matches('.').to_string();
        if module.is_empty() {
            return false;
        }
        let alias = if alias.is_empty() { module.rsplit('.').next().unwrap_or("").to_string() } else { alias };
        self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        true
    }

    fn path_use_list(&mut self, toks: &[Token], base_module: &str, line: u32) {
        let mut depth = 0usize;
        let mut close = toks.len();
        for (i, token) in toks.iter().enumerate() {
            if self.is_op(token, b"{") {
                depth += 1;
            } else if self.is_op(token, b"}") {
                if depth == 0 {
                    close = i;
                    break;
                }
                depth -= 1;
            }
        }
        let mut start = 0usize;
        let mut nest = 0usize;
        for i in 0..=close {
            let at_end = i == close;
            let is_top_comma = !at_end && {
                let token = &toks[i];
                if self.is_op(token, b"{") {
                    nest += 1;
                    false
                } else if self.is_op(token, b"}") {
                    nest = nest.saturating_sub(1);
                    false
                } else {
                    nest == 0 && self.is_op(token, b",")
                }
            };
            if at_end || is_top_comma {
                let part = &toks[start..i];
                start = i + 1;
                self.path_use_item(part, base_module, line);
            }
        }
    }

    fn path_use_item(&mut self, part: &[Token], base_module: &str, line: u32) {
        if let Some(brace_at) = part.iter().position(|t| self.is_op(t, b"{")) {
            let sub: Vec<String> = part[..brace_at]
                .iter()
                .filter(|t| t.kind == Kind::Ident)
                .map(|t| self.text(t))
                .collect();
            let sub_str = sub.join(".");
            let next_module = match (base_module.is_empty(), sub_str.is_empty()) {
                (true, _) => sub_str,
                (_, true) => base_module.to_string(),
                _ => format!("{base_module}.{sub_str}"),
            };
            self.path_use_list(&part[brace_at + 1..], &next_module, line);
            return;
        }
        if let Some(star_at) = part.iter().position(|t| self.is_op(t, b"*")) {
            let sub: Vec<String> = part[..star_at]
                .iter()
                .filter(|t| t.kind == Kind::Ident)
                .map(|t| self.text(t))
                .collect();
            let sub_str = sub.join(".");
            let star_module = match (base_module.is_empty(), sub_str.is_empty()) {
                (true, _) => sub_str,
                (_, true) => base_module.to_string(),
                _ => format!("{base_module}.{sub_str}"),
            };
            self.facts.imports.push(Import {
                line,
                module: star_module,
                kind: IMPORT_STAR,
                ..Import::default()
            });
            return;
        }
        let rename_at = part
            .iter()
            .position(|t| (t.kind == Kind::Ident && self.raw(t) == b"as") || self.is_op(t, b"=>"));
        let path_slice = rename_at.map_or(part, |at| &part[..at]);
        let mut segs: Vec<String> = path_slice
            .iter()
            .filter(|t| t.kind == Kind::Ident)
            .map(|t| self.text(t))
            .collect();
        let Some(name) = segs.pop() else { return };
        let sub_str = segs.join(".");
        let item_module = match (base_module.is_empty(), sub_str.is_empty()) {
            (true, _) => sub_str,
            (_, true) => base_module.to_string(),
            _ => format!("{base_module}.{sub_str}"),
        };
        let alias = rename_at
            .and_then(|at| part.get(at + 1))
            .filter(|t| t.kind == Kind::Ident)
            .map_or_else(|| name.clone(), |t| self.text(t));
        self.facts.imports.push(Import {
            line,
            module: item_module,
            name,
            alias,
            kind: IMPORT_MODULE,
        });
    }

    fn strip_outer_parens<'b>(&self, mut toks: &'b [Token]) -> &'b [Token] {
        while toks.len() >= 2
            && toks.first().is_some_and(|t| self.is_op(t, b"("))
            && toks.last().is_some_and(|t| self.is_op(t, b")"))
        {
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (i, token) in toks.iter().enumerate() {
                if token.kind == Kind::Op {
                    match self.raw(token) {
                        b"(" | b"[" | b"{" => depth += 1,
                        b")" | b"]" | b"}" => depth -= 1,
                        _ => {}
                    }
                }
                if depth == 0 && i + 1 < toks.len() {
                    wraps_all = false;
                    break;
                }
            }
            if !wraps_all || depth != 0 {
                break;
            }
            toks = &toks[1..toks.len() - 1];
        }
        toks
    }

    /// Whether `toks` opens a body that is still open at its end — a `{`
    /// directly behind `)` is a method's or a function's statement block, and
    /// the tokens after it belong to that body rather than to the statement
    /// that surrounds it.
    fn crosses_a_body(&self, toks: &[Token]) -> bool {
        let mut depth = 0usize;
        let mut body: Option<usize> = None;
        for (index, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" => depth += 1,
                b")" | b"]" => depth = depth.saturating_sub(1),
                b"{" => {
                    depth += 1;
                    // The outermost open body is the one that decides: an
                    // `if (opts.showHidden) {` inside a method closed before
                    // the require and, written over the method's mark, left
                    // the method itself looking closed (node's encoding.js
                    // filed its `require` under `sharedProperties`).
                    if body.is_none() && index > 0 && self.is_op(&toks[index - 1], b")") {
                        body = Some(depth);
                    }
                }
                b"}" => {
                    depth = depth.saturating_sub(1);
                    if body.is_some_and(|open| depth < open) {
                        body = None;
                    }
                }
                _ => {}
            }
        }
        body.is_some()
    }

    fn top_level_assign(&self, toks: &[Token]) -> Option<usize> {
        let mut sql_set = false;
        let mut depth = 0;
        let mut angle = 0i32;
        let mut found = None;
        for (index, token) in toks.iter().enumerate() {
            if self.lang.tag == "SQL" && token.kind == Kind::Ident && depth == 0 {
                let word = self.text(token);
                if word == "set" {
                    let prev = index.checked_sub(1).and_then(|p| self.word_at(toks, p));
                    let next = self.word_at(toks, index + 1);
                    if !matches!(prev.as_deref(), Some("character" | "delete" | "update" | "grouping"))
                        && !matches!(
                            next.as_deref(),
                            Some("null" | "default" | "not" | "data" | "statistics" | "storage" | "compression" | "tablespace" | "schema" | "logged" | "unlogged" | "with" | "without" | "access" | "toast")
                        )
                    {
                        sql_set = true;
                    }
                } else if matches!(word.as_str(), "where" | "from" | "returning" | "having" | "on") {
                    sql_set = false;
                }
            }
            // `lambda *, k=v: None`: the `=` behind the word gives a parameter
            // its default. An assigned lambda has its own `=` in front.
            if self.lang.tag == "PY" && depth == 0 && token.kind == Kind::Ident && self.raw(token) == b"lambda" {
                break;
            }
            if token.kind != Kind::Op {
                continue;
            }
            // `@d := null`: only `=` assigns in a Python statement.
            if self.lang.tag == "PY" && self.raw(token) == b":=" {
                continue;
            }
            // SQL's `=` is a comparison operator in queries (`SELECT`, `WHERE`,
            // `HAVING`, `ON`, `IF`, `WHEN`) and only assigns inside a `SET`
            // clause; `:=` assigns in procedural blocks, while `<-` (`<->`),
            // `*=` and other compound operators are never SQL assignments.
            if self.lang.tag == "SQL"
                && !(self.raw(token) == b":=" || (self.raw(token) == b"=" && sql_set))
                && matches!(
                    self.raw(token),
                    b"=" | b"+=" | b"-=" | b".=" | b"|=" | b"||=" | b"&&=" | b"??=" | b"<-" | b"*=" | b"/=" | b"%="
                    | b"&=" | b"^=" | b"<<=" | b">>=" | b">>>=" | b"&^="
                )
            {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b"<" if depth == 0 => angle += 1,
                b">" if depth == 0 => angle = (angle - 1).max(0),
                b">>" if depth == 0 => angle = (angle - 2).max(0),
                b">>>" if depth == 0 => angle = (angle - 3).max(0),
                b"?" if depth == 0
                    && found.is_none()
                    && !toks.get(index + 1).is_some_and(|t| self.is_op(t, b":")) =>
                {
                    // `Class<?> x = ...;`: a `?` inside `<...>` in Java is a
                    // wildcard type argument, never a ternary operator.
                    if self.lang.tag == "JAVA" && angle > 0 {
                        continue;
                    }
                    // `fun f(): T? = e`: the mark of a nullable type.
                    if self.lang.tag == "KT" && toks.get(index + 1).is_some_and(|t| self.is_op(t, b"=")) {
                        continue;
                    }
                    // `private readonly Action? _dispose = null;`: a `?` after a
                    // type is the nullable marker in C#, not the start of a
                    // ternary. Bailing on it made the whole declaration read as
                    // one expression, so the field lost its assignment event and
                    // a merged value took its place - the largest single shape in
                    // the C# corpus. A ternary is only real when a `:` at this
                    // same depth follows it. Gated on C#: Kotlin's `?:` and the
                    // ternary bails elsewhere are load-bearing (the kotlin lambda
                    // arrow test caught exactly that when this ran everywhere).
                    if matches!(self.lang.tag, "CS" | "JAVA") {
                        // `Node? next = last ? null : row.Next;`: the first `?`
                        // ends the type of the name that is assigned.
                        if self.lang.tag == "CS"
                            && toks.get(index + 1).is_some_and(|t| t.kind == Kind::Ident)
                            && toks.get(index + 2).is_some_and(|t| self.is_op(t, b"="))
                        {
                            continue;
                        }
                        // The `:` must sit at the `?`'s own depth. A named
                        // argument's `:` inside a call (`Register<A, object?>(
                        // nameof(X), enableDataValidation: true)`) is not a
                        // ternary's colon, and matching it bailed the declaration.
                        let mut local = 0i32;
                        let mut ternary = false;
                        for token in &toks[index + 1..] {
                            if token.kind != Kind::Op {
                                continue;
                            }
                            match self.raw(token) {
                                b"(" | b"[" | b"{" => local += 1,
                                b")" | b"]" | b"}" => {
                                    local -= 1;
                                    if local < 0 {
                                        break;
                                    }
                                }
                                b":" if local == 0 => {
                                    ternary = true;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        if !ternary {
                            continue;
                        }
                    }
                    return None;
                }
                b"," if depth == 0
                    && angle == 0
                    && matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") =>
                {
                    return None
                }
                // `..=` is read as `.` then `.=`, so the range's `=` arrives as
                // an augmented assignment of a dot. It assigns nothing.
                b".=" if depth == 0
                    && toks.get(index.wrapping_sub(1)).is_some_and(|prev| {
                        prev.kind == Kind::Op && self.raw(prev) == b"." && prev.end == token.start
                    }) =>
                {
                    continue
                }
                // `b'a'..=b'z' | b'[' => 3`: the `=` of a range is not an
                // assignment. Read as one, the arm's pattern became an
                // assignment whose target was the range's dot (8 corpus files).
                b"=" if depth == 0
                    && toks.get(index.wrapping_sub(1)).is_some_and(|prev| {
                        prev.kind == Kind::Op && self.raw(prev).ends_with(b".") && prev.end == token.start
                    }) =>
                {
                    continue
                }
                b"=" | b":=" | b"+=" | b"-=" | b".=" | b"|=" | b"||=" | b"&&=" | b"??=" | b"<-" | b"*=" | b"/=" | b"%="
                | b"&=" | b"^=" | b"<<=" | b">>=" | b">>>=" | b"&^="
                    if depth == 0
                        && found.is_none()
                        // `var respHeaderTimer <-chan time.Time` declares a
                        // channel type: the `<-` there is part of the type and
                        // not the receive assignment, which gave the variable a
                        // value the CST never writes (transport.go:1215).
                        && !(self.raw(token) == b"<-"
                            && (toks.get(index + 1).is_some_and(|next| next.kind == Kind::Ident && self.raw(next) == b"chan")
                                || toks
                                    .get(index.wrapping_sub(1))
                                    .is_some_and(|prev| prev.kind == Kind::Ident && self.raw(prev) == b"chan")))
                        // `public void operator +=(int by)` declares the operator.
                        && !(self.lang.tag == "CS"
                            && toks
                                .get(index.wrapping_sub(1))
                                .is_some_and(|prev| prev.kind == Kind::Ident && matches!(self.raw(prev), b"operator" | b"checked")))
                        && !(matches!(self.lang.tag, "TS" | "TSX") && angle > 0) =>
                {
                    found = Some(index);
                    angle = 0;
                }
                _ => {}
            }
        }
        found
    }

    fn class_head(&self, toks: &[Token]) -> Option<(String, Vec<String>)> {
        let start = self.skip_rs_attrs(toks);
        let mut index = start + self.skip_modifiers(&toks[start..]);
        // `@InternalApi private[akka] class Foo(ns: Int) {`: Scala writes the
        // annotation in front of the head on the same line. It names nothing,
        // so skip it and any modifiers after it. Left in place, the `@` read as
        // the keyword and the class fell through to a function symbol.
        while self.lang.tag == "SCALA" && toks.get(index).is_some_and(|t| self.is_op(t, b"@")) {
            index += 1;
            if toks.get(index).is_some_and(|t| t.kind == Kind::Ident) {
                index += 1;
                while toks.get(index).is_some_and(|t| self.is_op(t, b"."))
                    && toks.get(index + 1).is_some_and(|t| t.kind == Kind::Ident)
                {
                    index += 2;
                }
            }
            if toks.get(index).is_some_and(|t| self.is_op(t, b"(")) {
                let (_, close) = self.group_at(toks, index)?;
                index = close + 1;
            }
            index += self.skip_modifiers(&toks[index..]);
        }
        // `public @interface Foo {`: in Java `@interface` declares an annotation
        // type, just like `interface` declares an interface.
        if self.lang.tag == "JAVA"
            && toks.get(index).is_some_and(|t| self.is_op(t, b"@"))
            && self.word_at(toks, index + 1).as_deref() == Some("interface")
        {
            index += 1;
        }
        // `readonly record struct Point(int X) {`
        if self.lang.tag == "CS"
            && self.word_at(toks, index).as_deref() == Some("record")
            && matches!(self.word_at(toks, index + 1).as_deref(), Some("struct" | "class"))
        {
            index += 1;
        }
        let keyword = self.word_at(toks, index)?;
        // `private @class Value { get; set; }`: a C# type somebody named `class`.
        if !self.lang.classes.contains(&keyword.as_str()) || (self.lang.tag == "CS" && self.raw(&toks[index]).starts_with(b"@")) {
            return None;
        }
        let mut at = index + 1;
        if keyword == "impl" {
            // `impl<T> Trait for Type`: the type owns the methods.
            if let Some(after) = toks.iter().position(|t| t.kind == Kind::Ident && self.raw(t) == b"for") {
                at = after + 1;
            } else if toks.get(at).is_some_and(|t| self.is_op(t, b"<")) {
                at = toks.iter().position(|t| self.is_op(t, b">"))? + 1;
            }
            if self.lang.tag == "RS" && self.word_at(toks, at).as_deref() == Some("dyn") {
                at += 1;
            }
            // `impl<'a> Reader for &'a Buffer {`: a borrow is not a name. Skip the
            // `&`, its lifetime and `mut` so the block opens the type it
            // implements — the CST names it `Buffer`, and without this the
            // methods inside had no owner at all.
            while self.lang.tag == "RS" {
                let Some(token) = toks.get(at) else { break };
                if self.is_op(token, b"&") {
                    at += 1;
                } else if self.is_op(token, b"'") {
                    at += 2;
                } else if token.kind == Kind::Ident && self.text(token).starts_with('\'') {
                    at += 1;
                } else if token.kind == Kind::Ident && matches!(self.text(token).as_str(), "mut" | "const") {
                    at += 1;
                } else {
                    break;
                }
            }
            // `impl MemRead for &mut (dyn Read + Unpin) {`: a parenthesised
            // trait object names no type at its `(`, so no class opened and
            // the function rule read `mut (…) {` as a function called `mut`.
            // The CST names the block by the last bound, `Unpin`.
            if self.lang.tag == "RS" && toks.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                let close = self.matching_close(toks, at)?;
                at = (at + 1..close).rev().find(|&i| toks[i].kind == Kind::Ident && self.text(&toks[i]) != "dyn")?;
            }
        }
        // `struct __attribute__ ((__packed__)) hdr { … }`: the attribute is not
        // the struct's name. Read as one it opened a class symbol called
        // `__attribute__` that the tree never writes, and the struct's own
        // members had no owner.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && matches!(self.word_at(toks, at).as_deref(), Some("__attribute__") | Some("__attribute"))
        {
            at += 1;
            if toks.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                if let Some(close) = self.matching_close(toks, at) {
                    at = close + 1;
                }
            }
        }
        // `struct group *getgrent() { … }`: in C, C++ and Objective-C a
        // definition whose return type is a struct or a class is a function,
        // not a struct with a body. Read as a class, the function's statements
        // belonged to a symbol the CST never writes — every event inside it
        // landed on the module and had to be paired against the whole file
        // (121 events on 68 musl files).
        // `struct TAG(node) {`: a macro directly after the word makes the name
        // of the struct. A function has its return type there.
        let tagged = toks.get(at + 1).is_some_and(|token| self.is_op(token, b"("))
            && self.matching_close(toks, at + 1).is_some_and(|close| toks.get(close + 1).is_none_or(|token| self.is_op(token, b"{")));
        if (matches!(self.lang.tag, "C" | "OBJC") || self.lang.tag == "CPP" && keyword == "enum")
            && !tagged
            && toks.get(at + 1..).is_some_and(|rest| rest.iter().any(|token| self.is_op(token, b"(")))
        {
            return None;
        }
        if self.lang.tag == "CPP" && matches!(keyword.as_str(), "class" | "struct" | "union") {
            return self.cpp_class_head(&toks[at..]);
        }
        // `struct EXPORTED node {`: the macro comes first.
        while self.lang.tag == "C" && !tagged && toks.get(at + 1).is_some_and(|token| token.kind == Kind::Ident) {
            at += 1;
        }
        let mut name = self.word_at(toks, at)?;
        // `impl tonic::client::X {`: a path names its type by its last segment.
        // Taking the first one opened a class called `tonic`, a symbol the CST
        // never writes (5 corpus files).
        if self.lang.tag == "RS" {
            let mut scan = at + 1;
            while scan < toks.len() {
                if self.is_op(&toks[scan], b"::") {
                    if let Some(segment) = self.word_at(toks, scan + 1) {
                        name = segment;
                        scan += 2;
                        continue;
                    }
                }
                if self.is_op(&toks[scan], b"<") {
                    let mut depth = 0i32;
                    while scan < toks.len() {
                        if self.is_op(&toks[scan], b"<") {
                            depth += 1;
                        } else if self.is_op(&toks[scan], b">") {
                            depth -= 1;
                            if depth == 0 {
                                scan += 1;
                                break;
                            }
                        }
                        scan += 1;
                    }
                    continue;
                }
                break;
            }
        }
        let mut bases = Vec::new();
        if self.lang.tag == "RS" {
            // Rust states bounds in a header, not inheritance: `struct S<'a, T: Clone>`
            // declares a parameter and its bound, and `where T: Send` states another.
            // Reading every identifier after `<` or `:` as a base made `T`, `Clone`
            // and `Send` bases of the class — three symbols the CST never writes. An
            // `impl` is the one place a name really is inherited: `impl Trait for X`.
            if keyword == "impl" {
                if let Some(for_at) = toks.iter().position(|t| t.kind == Kind::Ident && self.raw(t) == b"for") {
                    if let Some(trait_name) = self.type_before(toks, for_at) {
                        bases.push(trait_name);
                    }
                }
            }
            return Some((name, bases));
        }
        let mut inherits = false;
        for (offset, token) in toks[at + 1..].iter().enumerate() {
            if token.kind == Kind::Op && matches!(self.raw(token), b"(" | b":" | b"<") {
                inherits = true;
            } else if token.kind == Kind::Ident {
                let word = self.text(token);
                if matches!(word.as_str(), "extends" | "implements" | "with") {
                    inherits = true;
                } else if inherits && !toks.get(at + 2 + offset).is_some_and(|t| self.is_op(t, b".")) {
                    bases.push(word);
                }
            }
        }
        Some((name, bases))
    }

    /// The type spelled just before `at`, skipping a `<...>` argument list: the
    /// trait in `impl<T: Bound> Trait<U> for Type`. `None` when the tokens before
    /// `at` hold no type — `impl for` is not source any lexer should invent.
    fn type_before(&self, toks: &[Token], at: usize) -> Option<String> {
        let mut scan = at;
        while scan > 0 {
            scan -= 1;
            let token = &toks[scan];
            if self.is_op(token, b">") {
                let mut depth = 1i32;
                while scan > 0 {
                    scan -= 1;
                    if self.is_op(&toks[scan], b">") {
                        depth += 1;
                    } else if self.is_op(&toks[scan], b"<") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                continue;
            }
            if token.kind == Kind::Ident {
                let word = self.text(token);
                if !matches!(word.as_str(), "unsafe" | "const" | "default" | "dyn" | "impl") {
                    return Some(word);
                }
            }
        }
        None
    }

    /// The parameter list between two brackets.
    fn params(&self, toks: &[Token]) -> Vec<String> {
        let mut out = Vec::new();
        let mut depth = 0;
        let mut start = 0;
        for (index, token) in toks.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" | b"<" => depth += 1,
                    b")" | b"]" | b"}" | b">" => depth -= 1,
                    b"," if depth == 0 => {
                        out.extend(self.param(&toks[start..index]));
                        start = index + 1;
                    }
                    _ => {}
                }
            }
        }
        out.extend(self.param(&toks[start..]));
        out
    }

    fn param(&self, toks: &[Token]) -> Option<String> {
        let mut depth = 0;
        let mut end = toks.len();
        let mut typed = false;
        for (index, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"<" => depth += 1,
                b")" | b"]" | b">" => depth -= 1,
                b"=" if depth == 0 => {
                    end = index;
                    break;
                }
                b":" if depth == 0 => {
                    end = index;
                    typed = true;
                    break;
                }
                _ => {}
            }
        }
        let names = toks[..end].iter().filter(|token| token.kind == Kind::Ident);
        let word = if typed || self.lang.type_first {
            names.last()
        } else if self.lang.tag == "GO" {
            names.into_iter().next()
        } else {
            names.into_iter().find(|token| !matches!(self.raw(token), b"mut" | b"ref" | b"var" | b"val" | b"in" | b"out"))
        };
        word.map(|token| self.text(token)).filter(|name| name != "void")
    }

    /// Return the local variable names of a Go named result list (`(err error)`,
    /// `(a, b int)`), or empty if the result list is unnamed (`(int, error)`).
    fn go_named_results(&self, toks: &[Token]) -> Vec<String> {
        let mut items: Vec<&[Token]> = Vec::new();
        let mut depth = 0i32;
        let mut start = 0usize;
        for (index, token) in toks.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"," if depth == 0 => {
                        items.push(&toks[start..index]);
                        start = index + 1;
                    }
                    _ => {}
                }
            }
        }
        items.push(&toks[start..]);
        let has_named = items.iter().any(|part| {
            let sig: Vec<&Token> = part.iter().filter(|t| t.kind != Kind::Newline).collect();
            if sig.len() < 2 || sig[0].kind != Kind::Ident {
                return false;
            }
            if matches!(self.raw(sig[0]), b"func" | b"struct" | b"interface" | b"map" | b"chan") {
                return false;
            }
            if self.is_op(sig[1], b".") {
                return false;
            }
            if self.is_op(sig[1], b"[") {
                // `T[K]` is an unnamed generic type; `x []int` or `x [2]int` has a type after `]`.
                let mut d = 0i32;
                let mut close = None;
                for (i, t) in sig.iter().enumerate().skip(1) {
                    if t.kind == Kind::Op {
                        match self.raw(t) {
                            b"[" => d += 1,
                            b"]" => {
                                d -= 1;
                                if d == 0 {
                                    close = Some(i);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                return close.is_some_and(|c| c + 1 < sig.len());
            }
            true
        });
        if !has_named {
            return Vec::new();
        }
        items.into_iter().filter_map(|part| self.param(part)).collect()
    }

    fn name_chain(&self, toks: &[Token], mut at: usize) -> (String, String, usize) {
        let mut parts = Vec::new();
        // `fun Recv?.name(…)` spells the receiver separator as one token. Left
        // out of the separator set the chain stopped at the receiver, so the
        // declaration took the receiver type as its name (`String`);
        // `fun Recv.name(…)` already read as a chain.
        let mut nullable_receiver = false;
        while let Some(word) = self.word_at(toks, at) {
            parts.push(word);
            at += 1;
            let joined = toks.get(at).is_some_and(|t| {
                t.kind == Kind::Op
                    && (matches!(self.raw(t), b"." | b"::")
                        || (self.raw(t) == b":" && self.lang.tag != "PAS")
                        || (self.lang.tag == "KT" && self.raw(t) == b"?."))
            });
            if joined && self.raw(&toks[at]) == b"?." {
                nullable_receiver = true;
            }
            let next_is_word = self.word_at(toks, at + 1).is_some();
            if joined && next_is_word && self.lang.tag != "SCALA" {
                at += 1;
            } else {
                break;
            }
        }
        let name = parts.pop().unwrap_or_default();
        // An extension's receiver is a type, not an owner: the CST files
        // `fun String?.plus(…)` as `plus` and nothing else.
        let owner = if nullable_receiver {
            None
        } else {
            parts.into_iter().filter(|part| !matches!(part.as_str(), "exports" | "module" | "prototype" | "self")).last()
        };
        (name, owner.unwrap_or_default(), at)
    }

    /// The bracketed group opening at `open`, as (first inner, closing index).
    fn group_at(&self, toks: &[Token], open: usize) -> Option<(usize, usize)> {
        let mut depth = 0;
        for (index, token) in toks.iter().enumerate().skip(open) {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open + 1, index));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// A C# generic method head: `Name<…>(` with the `<` directly after a name
    /// and the `(` directly after the closing `>`. Returns the `<` index and the
    /// index just past the `>`.
    fn cs_generic_head(&self, toks: &[Token]) -> Option<(usize, usize)> {
        for open in 1..toks.len() {
            if !self.is_op(&toks[open], b"<") || toks[open - 1].kind != Kind::Ident {
                continue;
            }
            let close = self.skip_generics(toks, open);
            if close > open && toks.get(close).is_some_and(|token| self.is_op(token, b"(")) {
                return Some((open, close));
            }
        }
        None
    }

    fn skip_generics(&self, toks: &[Token], mut at: usize) -> usize {
        if toks.get(at).is_some_and(|token| self.is_op(token, b"<")) {
            let mut depth = 0i32;
            while let Some(token) = toks.get(at) {
                if self.is_op(token, b"<") {
                    depth += 1;
                } else if self.is_op(token, b">") {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1;
                    }
                } else if self.is_op(token, b">>") || self.is_op(token, b">>>") {
                    // `Readonly<[A, ...B[]]>>(`: two closing angles written
                    // next to each other are one token. Read as neither, the
                    // scan ran past the type and the head of
                    // `static create = <O extends R<Y>>(…) => …` was never
                    // found, so the field was blamed for an assignment the CST
                    // never writes.
                    depth -= if self.is_op(token, b">>") { 2 } else { 3 };
                    if depth <= 0 {
                        return at + 1;
                    }
                }
                at += 1;
            }
        }
        at
    }

    fn keyword_head(&self, toks: &[Token], keyword: usize) -> Option<Head> {
        let mut head = Head::default();
        let mut at = keyword + 1;
        if toks.get(at).is_some_and(|token| self.is_op(token, b"*")) {
            at += 1;
        }
        // Go: `func (s *Server) Handle(x string)` — only a top-level method has
        // a non-keyword name (followed by `(` or `[`) after the receiver `(...)`;
        // `func(x int) map[K]V` or `func(x int) T[K]` is a function literal.
        if self.lang.tag == "GO"
            && keyword == 0
            && self.top().kind == FrameKind::Module
            && toks.get(at).is_some_and(|token| self.is_op(token, b"("))
        {
            let (inner, close) = self.group_at(toks, at)?;
            if toks
                .get(close + 1)
                .is_some_and(|token| token.kind == Kind::Ident && !Self::go_is_keyword(&self.text(token)))
                && toks
                    .get(close + 2)
                    .is_some_and(|token| self.is_op(token, b"(") || self.is_op(token, b"["))
            {
                // `(v *V[K, T])`: the type's own parameters name no owner.
                let plain = toks[inner..close].iter().take_while(|token| !self.is_op(token, b"["));
                let names: Vec<String> = plain.filter(|t| t.kind == Kind::Ident).map(|t| self.text(t)).collect();
                if names.len() >= 2 {
                    if let Some(first) = names.first() {
                        head.receiver = first.clone();
                    }
                }
                if let Some(last) = names.last() {
                    head.owner = last.clone();
                }
                at = close + 1;
            }
        }
        // `public inline fun <reified R> Iterable<*>.filterIsInstance()`: the
        // receiver carries type arguments, and name_chain stops at `<`, so the
        // declaration took the receiver type as its name and every call in its
        // body was filed under it (kotlin 1 row).
        if self.lang.tag == "KT" {
            at = self.skip_generics(toks, at);
            loop {
                if !toks.get(at).is_some_and(|token| token.kind == Kind::Ident) {
                    break;
                }
                let after = self.skip_generics(toks, at + 1);
                if after > at + 1
                    && toks.get(after).is_some_and(|t| self.is_op(t, b".") || self.is_op(t, b"?."))
                    && toks.get(after + 1).is_some_and(|t| t.kind == Kind::Ident)
                {
                    at = after + 1;
                    continue;
                }
                break;
            }
        }
        // `public actual inline fun <T> arrayOf(vararg elements: T): Array<T>`:
        // the type parameters sit exactly where the name does, so the head had
        // no name at all and the declaration opened an anonymous frame that
        // swallowed every declaration after it (kotlin 1 row, and the file's
        // later functions lost their symbols with it).
        at = self.skip_generics(toks, at);
        if toks.get(at).is_some_and(|token| token.kind == Kind::Ident) {
            let (name, owner, next) = self.name_chain(toks, at);
            head.name = name;
            if !owner.is_empty() {
                head.owner = owner;
            }
            at = next;
        }
        at = self.skip_generics(toks, at);
        if self.lang.tag == "GO" && toks.get(at).is_some_and(|token| self.is_op(token, b"[")) {
            if let Some((_, close)) = self.group_at(toks, at) {
                at = close + 1;
            }
        }
        if toks.get(at).is_some_and(|token| self.is_op(token, b"(") || (self.lang.tag == "TCL" && self.is_op(token, b"{"))) {
            let (inner, close) = self.group_at(toks, at)?;
            head.params = self.params(&toks[inner..close]);
            at = close + 1;
            if self.lang.tag == "GO" && toks.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                if let Some((r_inner, r_close)) = self.group_at(toks, at) {
                    head.locals = self.go_named_results(&toks[r_inner..r_close]);
                    at = r_close + 1;
                }
            }
        }
        if let Some(equal) = toks[at.min(toks.len())..].iter().position(|token| self.is_op(token, b"=")) {
            head.body = Some(at + equal + 1);
        }
        Some(head)
    }

    /// `X = class Y { … }` and `module.exports = class …`: a class expression
    /// assigned to a name opens its own class frame on `{`, not a plain block.
    fn assigned_class(&self, stmt: &[Token]) -> Option<(String, Vec<String>)> {
        if !matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") {
            return None;
        }
        let equal = self.top_level_assign(stmt)?;
        self.assigned_class_head(&stmt[equal + 1..])
    }

    /// `class` as the value of an assignment: the name it spells, if any,
    /// and its bases. `= class extends B {` is anonymous — the CST gives that
    /// class no name of its own, so neither does the lexer.
    fn assigned_class_statement(&self, stmt: &[Token]) -> Option<(String, Vec<String>)> {
        if !matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") {
            return None;
        }
        let equal = self.top_level_assign(stmt)?;
        self.assigned_class_head(&stmt[equal + 1..])
    }

    fn assigned_class_head(&self, toks: &[Token]) -> Option<(String, Vec<String>)> {
        // The class must open the value: `const x = { class: 1 }` has the word
        // inside an object literal and names no class.
        let at = toks.iter().position(|t| t.kind == Kind::Ident && self.raw(t) == b"class")?;
        if at != 0 {
            return None;
        }
        let mut name = String::new();
        let mut bases = Vec::new();
        let mut next = at + 1;
        match self.word_at(toks, next) {
            Some(word) if word != "extends" => {
                name = word;
                next += 1;
            }
            _ => {}
        }
        if self.word_at(toks, next).as_deref() == Some("extends") {
            let (base, _, _) = self.name_chain(toks, next + 1);
            if !base.is_empty() {
                bases.push(base);
            }
        }
        Some((name, bases))
    }

    /// The colon of `name: Type`, outside every bracket.
    fn annotation_colon(&self, toks: &[Token]) -> Option<usize> {
        let mut depth = 0i32;
        toks.iter().position(|token| {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b":" => return depth == 0,
                    _ => {}
                }
            }
            false
        })
    }

    /// `name = function (a) {`, `name = (a) => ...`, `name <- function(a)`.
    fn assigned_head(&self, toks: &[Token]) -> Option<Head> {
        // F# and Scala have no JS/TS inline function-expression assignments
        // that declare named function symbols; in Scala only `def` declares a
        // function, while `val f = () => x` / `padding = () => x` bind values.
        if matches!(self.lang.tag, "FS" | "SCALA") {
            return None;
        }
        // `type Fn = (x: number) => void` is an assignment shape with a type on
        // the right, not a function: the CST writes no symbol for it.
        if matches!(self.lang.tag, "TS" | "TSX") && self.type_declaration(toks) {
            return None;
        }
        // `new Option<string>("-x") { DefaultValueFactory = (_) => "default" }`:
        // an object initialiser member is a property being set, not a function
        // declaration, and the CST writes no symbol for it.
        if self.lang.tag == "CS" && self.frames.last().is_some_and(|frame| frame.initialiser) {
            return None;
        }
        let mut equal = self.top_level_assign(toks)?;
        // `out = err = x => {`: a chain of plain names assigned one function.
        // The CST names the function after the innermost target (`err`); read
        // from the first `=`, the right side began with `err =` and named no
        // function, so the body's statements were filed under the enclosing
        // symbol (emscripten's checkUnflushedContent, 3 large-corpus rows).
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
            while toks.get(equal + 1).is_some_and(|token| token.kind == Kind::Ident)
                && toks.get(equal + 2).is_some_and(|token| self.is_op(token, b"="))
            {
                equal += 2;
            }
        }
        // Go: `t, ok := func() ...` destructures an IIFE into multiple targets,
        // not a function named `ok`.
        if self.lang.tag == "GO" && self.go_has_top_level_comma(&toks[..equal]) {
            return None;
        }
        // Python: `f, g = lambda: 1, lambda: 2` and `f = lambda: 1, 2` bind
        // tuples. A comma in front of a lambda's own colon is a parameter's.
        if self.lang.tag == "PY" && (self.python_tuple(&toks[..equal]) || self.python_tuple(&toks[equal + 1..])) {
            return None;
        }
        // `if done := func() bool { … }(); done {`: the body of the function is
        // read, and the brace here is the header's.
        if self.go_header(toks) && toks.iter().any(|token| token.kind == Kind::Lambda) {
            return None;
        }
        // Go: `var f Type = func(...)` puts the type between the name and `=`,
        // so the token before `=` is the type, not the variable name.
        let go_typed_var = self.lang.tag == "GO"
            && self.word_at(toks, 0).as_deref() == Some("var")
            && toks.get(1).is_some_and(|t| t.kind == Kind::Ident);
        // `on: Callable[[int], int] = lambda a: a`: the name of a Python lambda
        // stands in front of its annotation, whatever that ends with.
        let colon = if self.lang.tag == "PY" { self.annotation_colon(&toks[..equal]) } else { None };
        // Only the chain touching the `=`: `export const f`, `const f: T` name `f`.
        let mut start = if go_typed_var {
            1
        } else {
            match colon.unwrap_or(equal).checked_sub(1).filter(|at| toks[*at].kind == Kind::Ident) {
                Some(at) => at,
                // `const UPlotChart: FC<Props> = ({ data }) => {`: the token
                // before the `=` is the annotation's own closing `>`, so the
                // name is the one its colon follows. Read as no head, the arrow
                // was not a function: the declaration wrote a stray value event
                // at its own line that the CST never has, and the body's
                // statements were filed under the module (7 tsx rows).
                None if matches!(self.lang.tag, "TS" | "TSX")
                    && toks[equal + 1..].iter().any(|token| token.kind == Kind::Op && self.raw(token) == b"=>") =>
                {
                    let mut depth = 0i32;
                    let mut colon = None;
                    for (index, token) in toks[..equal].iter().enumerate() {
                        if token.kind != Kind::Op {
                            continue;
                        }
                        match self.raw(token) {
                            b"(" | b"[" | b"{" | b"<" => depth += 1,
                            b")" | b"]" | b"}" | b">" => depth -= 1,
                            b":" if depth == 0 => colon = Some(index),
                            _ => {}
                        }
                    }
                    let colon = colon?;
                    toks[..colon].iter().rposition(|token| token.kind == Kind::Ident)?
                }
                None => return None,
            }
        };
        if !go_typed_var {
            while start >= 2
                && toks[start - 2].kind == Kind::Ident
                && toks[start - 1].kind == Kind::Op
                && matches!(self.raw(&toks[start - 1]), b"." | b":")
            {
                start -= 2;
            }
        }
        // `export const g: (i: number) => number = (i: number): number => i`:
        // the annotation is a function type, so the token before the `=` is its
        // return type and the walk back over `name : T` pairs cannot reach the
        // name — `=>` is not a separator. The name is whatever the annotation's
        // own colon follows.
        if matches!(self.lang.tag, "TS" | "TSX") {
            let mut depth = 0i32;
            let mut angle = 0i32;
            let mut colon = None;
            let mut arrow = false;
            for (index, token) in toks[..equal].iter().enumerate() {
                if token.kind != Kind::Op {
                    continue;
                }
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"<" if depth == 0 => angle += 1,
                    b">" if depth == 0 => angle = (angle - 1).max(0),
                    b":" if depth == 0 && angle == 0 && colon.is_none() => colon = Some(index),
                    b"=>" if depth == 0 && angle == 0 => {
                        arrow = true;
                        break;
                    }
                    _ => {}
                }
            }
            if arrow {
                if let Some(colon) = colon {
                    if let Some(named) = toks[..colon].iter().rposition(|token| token.kind == Kind::Ident) {
                        start = named;
                    }
                }
            }
        }
        let annotated = toks[start..equal].iter().any(|token| self.is_op(token, b":"));
        let end = colon.unwrap_or(if annotated || go_typed_var { start + 1 } else { equal });
        let (name, owner, _) = self.name_chain(&toks[..end], start);
        let rhs = &toks[equal + 1..];
        let mut skip = 0;
        while self
            .word_at(rhs, skip)
            .is_some_and(|word| word == "async" || word == "local" || (word == "static" && self.lang.tag == "CS"))
        {
            skip += 1;
        }
        let first = self.word_at(rhs, skip);
        // `closed = delegate (object sender, EventArgs e) { … };`
        if self.lang.tag == "CS" && rhs.get(skip).is_some_and(|word| self.raw(word) == b"delegate") {
            let (params, body) = match self.group_at(rhs, skip + 1) {
                Some((inner, close)) => (self.params(&rhs[inner..close]), close + 1),
                None => (Vec::new(), skip + 1),
            };
            return Some(Head { name, owner, params, body: Some(equal + 1 + body), assigned_name: true, ..Head::default() });
        }
        if first.as_deref().is_some_and(|word| self.lang.defs.contains(&word) || word == "lambda") {
            let mut head = if first.as_deref() == Some("lambda") {
                let colon = self.lambda_colon(rhs, skip)?;
                let params = self.params(&rhs[skip + 1..colon]);
                Head { params, body: Some(equal + 1 + colon + 1), ..Head::default() }
            } else {
                let mut head = self.keyword_head(rhs, skip)?;
                head.body = head.body.map(|body| body + equal + 1);
                head
            };
            // `module.exports = function callBindBasic(args) {`: the function
            // names itself, and the CST keeps that name, so overriding it with
            // the assignment target made the two records disagree about a
            // symbol both of them saw. The target's name is only a fallback for
            // a function expression that has none.
            if head.name.is_empty() {
                head.name = name;
                head.owner = owner;
                head.assigned_name = true;
            }
            return Some(head);
        }
        let param_start = self.skip_generics(rhs, skip);
        let arrow = match rhs.get(param_start) {
            Some(token) if token.kind == Kind::Ident && param_start == skip => {
                if rhs.get(param_start + 1).is_some_and(|next| self.is_op(next, b"=>")) {
                    param_start + 1
                } else {
                    return None;
                }
            }
            Some(token) if self.is_op(token, b"(") => {
                let (_, close) = self.group_at(rhs, param_start)?;
                let after = close + 1;
                if rhs.get(after).is_some_and(|next| self.is_op(next, b"=>")) {
                    after
                } else if rhs.get(after).is_some_and(|next| self.is_op(next, b":")) {
                    let mut depth = 0i32;
                    let mut found = None;
                    for (index, token) in rhs.iter().enumerate().skip(after + 1) {
                        if token.kind == Kind::Op {
                            match self.raw(token) {
                                b"(" | b"[" | b"{" => depth += 1,
                                b")" | b"]" | b"}" => depth -= 1,
                                b"?" if depth == 0 => return None,
                                b"=>" if depth == 0 => {
                                    found = Some(index);
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                    found?
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let params = self.arrow_params(&rhs[param_start..arrow]);
        let body = equal + 1 + arrow + 1;
        Some(Head { name, owner, params, body: Some(body), assigned_name: true, ..Head::default() })
    }

    fn arrow_params(&self, toks: &[Token]) -> Vec<String> {
        match toks.first() {
            Some(token) if self.is_op(token, b"(") => {
                let Some((inner, close)) = self.group_at(toks, 0) else { return Vec::new() };
                self.params(&toks[inner..close])
            }
            Some(token) if token.kind == Kind::Ident => vec![self.text(token)],
            _ => Vec::new(),
        }
    }

    /// The `:` that ends the parameters of the Python lambda at `at`. A default
    /// may hold a lambda or a slice of its own (`lambda a=lambda: 1, b=c[1:]: a`).
    fn lambda_colon(&self, toks: &[Token], at: usize) -> Option<usize> {
        let (mut depth, mut open) = (0i32, 0);
        for (index, token) in toks.iter().enumerate().skip(at) {
            match self.raw(token) {
                b"lambda" if token.kind == Kind::Ident && depth == 0 => open += 1,
                b"(" | b"[" | b"{" if token.kind == Kind::Op => depth += 1,
                b")" | b"]" | b"}" if token.kind == Kind::Op => depth -= 1,
                b":" if token.kind == Kind::Op && depth == 0 => {
                    open -= 1;
                    if open == 0 {
                        return Some(index);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Whether a comma outside every bracket and lambda's parameters makes the
    /// value a tuple.
    fn python_tuple(&self, toks: &[Token]) -> bool {
        let (mut depth, mut at) = (0i32, 0);
        while let Some(token) = toks.get(at) {
            match self.raw(token) {
                b"lambda" if token.kind == Kind::Ident && depth == 0 => at = self.lambda_colon(toks, at).unwrap_or(at),
                b"(" | b"[" | b"{" if token.kind == Kind::Op => depth += 1,
                b")" | b"]" | b"}" if token.kind == Kind::Op => depth -= 1,
                b"," if token.kind == Kind::Op && depth == 0 => return true,
                _ => {}
            }
            at += 1;
        }
        false
    }

    fn lambda_head(&self, stmt: &[Token]) -> Head {
        let last = stmt.len() - 1;
        if self.is_op(&stmt[last], b"=>") || self.is_op(&stmt[last], b"->") {
            let mut start = last;
            if last > 0 && self.is_op(&stmt[last - 1], b")") {
                let mut depth = 0;
                for index in (0..last).rev() {
                    if self.is_op(&stmt[index], b")") {
                        depth += 1;
                    } else if self.is_op(&stmt[index], b"(") {
                        depth -= 1;
                        if depth == 0 {
                            start = index;
                            break;
                        }
                    }
                }
            } else if last > 0 {
                start = last - 1;
            }
            return Head { params: self.arrow_params(&stmt[start..last]), ..Head::default() };
        }
        let keyword = stmt.iter().rposition(|token| {
            token.kind == Kind::Ident && self.lang.defs.iter().any(|word| word.as_bytes() == self.raw(token))
        });
        keyword.and_then(|at| self.keyword_head(stmt, at)).unwrap_or_default()
    }

    fn go_has_top_level_comma(&self, toks: &[Token]) -> bool {
        let mut depth = 0i32;
        for token in toks {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"," if depth == 0 => return true,
                    _ => {}
                }
            }
        }
        false
    }

    /// `public @interface Retryable {`: the body of an annotation type holds
    /// element declarations, `long maxRetries() default 3;`. `default 3` is an
    /// element's value, not a call, and the CST writes no event for any of it,
    /// so the body is a type body like an interface's.
    fn java_annotation_type_body(&self) -> bool {
        // The header may start with annotations of its own (`@Target({…})
        // @Retention(…) public @interface Retryable {`), so any `@interface` counts.
        self.lang.tag == "JAVA"
            && (0..self.stmt.len()).any(|at| self.is_op(&self.stmt[at], b"@") && self.word_at(&self.stmt, at + 1).as_deref() == Some("interface"))
    }

    /// The tokens a Java declaration spends on annotations in front of its
    /// modifiers and type: `@Override`, `@Bean(name = "x")`, `@java.lang.Deprecated`,
    /// with modifiers allowed between them. `@interface` is a declaration, not
    /// an annotation, and stops the walk.
    fn skip_java_annotations(&self, toks: &[Token]) -> usize {
        let mut at = 0;
        loop {
            at += self.skip_modifiers(&toks[at..]);
            if !toks.get(at).is_some_and(|t| self.is_op(t, b"@")) || self.word_at(toks, at + 1).as_deref() == Some("interface") {
                return at;
            }
            at += 1;
            if self.word_at(toks, at).is_none() {
                return at;
            }
            at += 1;
            while toks.get(at).is_some_and(|t| self.is_op(t, b".")) && self.word_at(toks, at + 1).is_some() {
                at += 2;
            }
            if toks.get(at).is_some_and(|t| self.is_op(t, b"(")) {
                match self.group_at(toks, at) {
                    Some((_, close)) => at = close + 1,
                    None => return at,
                }
            }
        }
    }

    /// `ret name(args) ... {` where no keyword says it is a function.
    fn c_style_head(&self, toks: &[Token]) -> Option<Head> {
        // Go functions always open with `func` (`keyword_head`), never C-style
        // `ret name(args) {`. Returning early prevents `return func(...) {`
        // and `type G [len(xs)]map[string]struct{}` from inventing symbols.
        // Neither do Kotlin's (`tasks.register("x") {`) or Tcl's
        // (`html::tag* div class $config(class.main) {`, where `$arr(key)`
        // before `{` is an array element, not a parameter list).
        if matches!(self.lang.tag, "GO" | "KT" | "TCL" | "SCALA") {
            return None;
        }
        // `T Table<K, V>::find(const std::map<K, V>& in)`: the arguments of a
        // template name neither the function nor its owner nor a parameter.
        let templates = matches!(self.lang.tag, "CPP" | "OBJC");
        let plain = if templates { self.cpp_plain_names(toks) } else { Vec::new() };
        let toks = if templates { &plain } else { toks };
        // Skip leading modifiers (`private protected override (A, B) F()`):
        // otherwise a modifier before a tuple return type looks like `name(`.
        let mut mod_skip = self.skip_modifiers(toks);
        // `@Bean(name = "x") public Object make() {`.
        // The annotation's own parenthesised group is the first `name(` in the statement,
        // and it named the method `Bean`. Annotations before a declaration name nothing.
        if self.lang.tag == "JAVA" {
            mod_skip += self.skip_java_annotations(&toks[mod_skip..]);
        }
        if self.lang.tag == "OBJC" {
            mod_skip += self.leading_macro(&toks[mod_skip..]);
        }
        let toks = &toks[mod_skip..];
        // `guard(x) else {`: a macro in front of a block of its own.
        if self.lang.tag == "OBJC" && toks.last().is_some_and(|last| self.raw(last) == b"else") {
            return None;
        }
        // `typedef DWARF_ENUM(uint8_t, Name) { ... }`: a typedef declares a
        // type alias, never a function definition.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC") && self.word_at(toks, 0).as_deref() == Some("typedef") {
            return None;
        }
        if self.top_level_assign(toks).is_some_and(|equal| !toks[..equal].iter().any(|t| self.is_op(t, b"("))) {
            return None;
        }
        // `- (void)f:(char *)c`.
        if self.lang.tag == "OBJC" && toks.first().is_some_and(|t| self.is_op(t, b"-") || self.is_op(t, b"+")) {
            // `- copyWithZone:(NSZone *)zone`: a method may leave its type out.
            let typed = toks.get(1).is_some_and(|token| self.is_op(token, b"("));
            let named = if typed { self.group_at(toks, 1)?.1 + 1 } else { 1 };
            let name = self.word_at(toks, named)?;
            let mut params = Vec::new();
            let mut at = named + 1;
            while at < toks.len() {
                if self.is_op(&toks[at], b":") {
                    if let Some((_, end)) = self.group_at(toks, at + 1) {
                        // `(id)__unused sender`.
                        let unused = self.word_at(toks, end + 1).is_some_and(|word| word == "__unused");
                        at = end + 1 + usize::from(unused);
                        params.extend(self.word_at(toks, at));
                    }
                }
                at += 1;
            }
            return Some(Head { name, params, ..Head::default() });
        }
        if let Some((name, at, open)) = self.cpp_conversion_head(toks) {
            let scoped = at >= 2 && self.is_op(&toks[at - 1], b"::");
            let owner = scoped.then(|| self.word_at(toks, at - 2)).flatten().unwrap_or_default();
            let (inner, close) = self.group_at(toks, open)?;
            return Some(Head { name, owner, params: self.params(&toks[inner..close]), ..Head::default() });
        }
        let js_class = matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") && self.top().kind == FrameKind::Class;
        let mut depth = 0;
        let mut groups: Vec<usize> = Vec::new();
        for (index, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" => {
                    if depth == 0 {
                        groups.push(index);
                    }
                    depth += 1;
                }
                b")" => depth -= 1,
                b"[" if js_class || self.lang.tag == "CS" => depth += 1,
                b"]" if js_class || self.lang.tag == "CS" => depth -= 1,
                b":" if depth == 0 && !groups.is_empty() => break,
                _ => {}
            }
        }
        // `pub(super) fn parse_with(..)`: the visibility group is also a group
        // at depth zero, and taking it as the parameter list named the function
        // `pub` — or, once `pub` was refused, nothing at all. The head's group
        // is the first one that has a usable name in front of it.
        // In a JS/TS class body, `*[Symbol.iterator]()` has `]` before `(`.
        // `int __attribute__((__visibility__("default"))) foo(int x) {` and
        // `__declspec(dllexport) int bar(int y) {`: the attribute's group is
        // not the function's parameter list, so skip it to find the real name.
        // In C#, a generic method writes `<T, U>` between its name and `(`:
        // `public void Include<T>() where T : Base {`. Without stepping back
        // over `<...>`, `toks[open - 1]` is `>`, so `c_style_head` returned
        // None and `open_block` emitted the whole method header as an `x`
        // event in the module symbol (and dumped the method body there too).
        let name_before = |open: usize| -> Option<usize> {
            if open == 0 {
                return None;
            }
            let mut at = open - 1;
            if self.lang.tag == "CS" && (self.is_op(&toks[at], b">") || self.is_op(&toks[at], b">>")) {
                let mut depth = 0i32;
                loop {
                    if self.is_op(&toks[at], b">") {
                        depth += 1;
                    } else if self.is_op(&toks[at], b">>") {
                        depth += 2;
                    } else if self.is_op(&toks[at], b"<") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else if toks[at].kind == Kind::Op
                        && matches!(self.raw(&toks[at]), b";" | b"=" | b"==" | b"!=" | b"&&" | b"||")
                    {
                        return None;
                    }
                    if at == 0 {
                        return None;
                    }
                    at -= 1;
                }
                if at == 0 {
                    return None;
                }
                at -= 1;
            }
            Some(at)
        };
        let open = *groups.iter().find(|&&open| {
            name_before(open).is_some_and(|at| {
                self.word_at(toks, at).is_some_and(|name| {
                    !self.is_control(name.as_str())
                        && !self.names_nothing(name.as_str())
                        && !(matches!(self.lang.tag, "C" | "CPP" | "OBJC")
                            && matches!(name.as_str(), "__attribute__" | "__attribute" | "__declspec"))
                }) || (js_class && self.is_op(&toks[at], b"]"))
            })
        })?;
        let name_at = name_before(open)?;
        let computed = js_class && self.is_op(&toks[name_at], b"]");
        let name = if computed {
            String::new()
        } else {
            let name = self.word_at(toks, name_at)?;
            if self.is_control(name.as_str()) || self.names_nothing(name.as_str()) {
                return None;
            }
            name
        };
        if self.head_word(toks).is_some_and(|word| {
            self.is_control(word.as_str())
                || (self.lang.tag == "CS" && matches!(word.as_str(), "return" | "throw" | "yield" | "await"))
        }) {
            return None;
        }
        // `new List<int>() { 1, 2, 3 }`: object/collection initialiser, not a
        // generic method named `List`.
        if self.lang.tag == "CS"
            && name_at > 0
            && self.word_at(toks, name_at - 1).as_deref() == Some("new")
        {
            return None;
        }
        // `typedef struct TAG(node) {`: the word before the name makes it the
        // name of a type. A function returning a struct has two names there.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && name_at > 0
            && matches!(self.word_at(toks, name_at - 1).as_deref(), Some("struct" | "union" | "enum"))
        {
            return None;
        }
        // `return new Outer.Visitor() {`: the body of an anonymous Java class.
        if self.lang.tag == "JAVA" && toks[..name_at].iter().any(|token| token.kind == Kind::Ident && self.raw(token) == b"new") {
            return None;
        }
        // `go func() { … }()` and `defer f.Close()`: the Go statement keyword
        // comes first and the call follows, so `go func() {` is the shape of a
        // declaration — return type `go`, name `func`, parameters `()` — and it
        // opened a symbol called `func` that held the literal's body. A `go`,
        // `defer`, `range` or `select` in front makes the line a statement.
        if self.lang.tag == "GO"
            && self
                .head_word(toks)
                .is_some_and(|word| matches!(word.as_str(), "go" | "defer" | "range" | "select"))
        {
            return None;
        }
        // In JS/TS, a keyword-less function header before `{` is only a method
        // definition: never a dotted call (`t.advance(2)`), and nothing other
        // than a TS `: ReturnType` can sit between `)` and `{`.
        if !computed
            && matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
            && name_at > 0
            && self.is_op(&toks[name_at - 1], b".")
        {
            return None;
        }
        // `return x ? new ReadableStream(o) : function (...e) {`: the ternary's
        // `:` after the call looked like a TS return type, so the anonymous
        // function's body opened a symbol named `ReadableStream` the CST never
        // has (next's pages-api runtime). A method name never follows a `?`
        // or `new`; there the group is a call in an expression.
        if !computed
            && matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
            && name_at > 0
            && (self.is_op(&toks[name_at - 1], b"?") || self.word_at(toks, name_at - 1).as_deref() == Some("new"))
        {
            return None;
        }
        // `Node::~Node() {`: the sign is part of the name.
        let destructor = templates && name_at > 0 && self.is_op(&toks[name_at - 1], b"~");
        let name = if destructor { format!("~{name}") } else { name };
        let owner = if computed {
            String::new()
        } else if destructor {
            let scoped = name_at >= 3 && self.is_op(&toks[name_at - 2], b"::");
            scoped.then(|| self.word_at(toks, name_at - 3)).flatten().unwrap_or_default()
        } else {
            let mut chain_start = name_at - usize::from(destructor);
            while chain_start >= 2
                && toks[chain_start - 1].kind == Kind::Op
                && matches!(self.raw(&toks[chain_start - 1]), b"::" | b".")
                && toks[chain_start - 2].kind == Kind::Ident
            {
                chain_start -= 2;
            }
            self.name_chain(toks, chain_start).1
        };
        let (inner, close) = self.group_at(toks, open)?;
        // After the parameter list a method head can only be followed by its
        // body `{` or a TS return-type `:` — the latter also appears in a `.js`
        // file, where a type annotation is not a declaration but is still the
        // text after the head. Anything else is a call, not a definition.
        if matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
            && close + 1 < toks.len()
            && !self.is_op(&toks[close + 1], b":")
            && !self.is_op(&toks[close + 1], b"{")
        {
            return None;
        }
        let params = self.params(&toks[inner..close]);
        Some(Head { name, owner, params, ..Head::default() })
    }

    fn function_head(&self, toks: &[Token], at_block: bool) -> Option<Head> {
        let start = self.skip_rs_attrs(toks);
        let index = start + self.skip_modifiers(&toks[start..]);
        if let Some(word) = self.word_at(toks, index) {
            if self.lang.defs.contains(&word.as_str()) {
                return self.keyword_head(toks, index);
            }
        }
        if let Some(head) = self.assigned_head(toks) {
            return Some(head);
        }
        (at_block && self.uses_braces()).then(|| self.c_style_head(&toks[start..])).flatten()
    }

    /// A statement of constants, braces and commas alone: no name, no call,
    /// no operator that could make it a declaration. Only a file-scope
    /// initializer fragment reads that way in C, and it states no fact.
    fn constant_fragment(&self, stmt: &[Token]) -> bool {
        let mut constants = 0;
        for token in stmt {
            match token.kind {
                Kind::Num | Kind::Str => constants += 1,
                Kind::Op if matches!(self.raw(token), b"," | b"{" | b"}" | b"(" | b")") => {}
                Kind::Newline => {}
                _ => return false,
            }
        }
        constants > 0
    }

    fn simple_statement(&mut self, stmt: &[Token]) {
        if stmt.is_empty() {
            return;
        }
        let scoped = self.cs_scoped_headers(stmt);
        let stmt = &stmt[scoped..];
        let Some(first) = stmt.first() else { return };
        let line = first.line;
        if let Some(head) = self.assigned_head(stmt).filter(|head| head.body.is_some()) {
            self.inline_function(head, stmt);
            return;
        }
        // A statement that ends at `;` or the line, not at a block, is a
        // bodyless declaration when it is one (`void F<T>() where T : X;`).
        self.bodyless = !stmt.iter().any(|token| self.is_op(token, b"{"));
        self.statement(stmt);
        self.bodyless = false;
        let _ = line;
    }

    fn statement(&mut self, stmt: &[Token]) {
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC" | "CS")
            && stmt.len() >= 2
            && stmt[0].kind == Kind::Ident
            && self.is_op(&stmt[1], b":")
            && !matches!(self.word_at(stmt, 0).as_deref(), Some("case") | Some("default"))
        {
            self.statement(&stmt[2..]);
            return;
        }
        let _probe = crate::expr::prof::on().then(|| crate::expr::prof::Probe::enter(11));
        let Some(first) = stmt.first() else { return };
        // `pub extern crate grep_cli as cli;` is a crate alias, not an exported name: the lexer
        // wrote an `x` event the CST never had, and ripgrep's facade lost every alias line
        // (2 rows in crates/grep/src/lib.rs, and the same shape across cargo workspaces).
        if self.lang.tag == "RS" {
            let mut at = 0usize;
            while self.word_at(stmt, at).as_deref() == Some("pub") {
                at += 1;
                if stmt.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                    if let Some((_, close)) = self.group_at(stmt, at) {
                        at = close + 1;
                    } else {
                        break;
                    }
                }
            }
            if self.word_at(stmt, at).as_deref() == Some("extern")
                && self.word_at(stmt, at + 1).as_deref() == Some("crate")
            {
                return;
            }
        }
        if let Some(at) = self.java_enum_constant(stmt) {
            self.java_enum_arguments(stmt, at);
            return;
        }
        // A Java member declares; it never assigns by expression. An enum
        // constant with arguments (`ALL(Integer.MIN_VALUE),`) and an annotation
        // with arguments (`@SuppressWarnings("unchecked")`) are declarations,
        // and the CST writes no value for either — read as expressions they
        // were a call per constant and a call per annotation (java: 184 and 13
        // files). A member that binds nothing has no event; a field with an
        // initialiser has its `=` and keeps its own.
        if self.lang.tag == "JAVA"
            && self.top().kind == FrameKind::Class
            && !stmt.iter().any(|token| self.is_op(token, b"="))
        {
            return;
        }
        // `void MapFrom<TMember>(Expression<Func<TSource, TMember>> s);` in an interface or a
        // class body is a bodyless generic method. Read as an expression, `MapFrom < TMember >
        // (…)` was a comparison chain: the lexer wrote the names `MapFrom` and `TMember` and no
        // call, while the CST writes the declaration as a call to `MapFrom` with its parameters
        // (one line per declaration, interface members included). Drop the type-parameter list
        // and read the head as the plain `void MapFrom(…);`, which the lexer already reads as a
        // call. Only a type body qualifies, and not an expression-bodied member (`=> M<T>(x);`),
        // whose call the CST keeps with its type arguments.
        if self.lang.tag == "CS"
            && self.top().kind == FrameKind::Class
            && !stmt.iter().any(|token| self.is_op(token, b"=") || self.is_op(token, b"=>") || self.is_op(token, b"{"))
        {
            if let Some((open, close)) = self.cs_generic_head(stmt) {
                let trimmed: Vec<Token> = stmt[..open].iter().chain(stmt[close..].iter()).cloned().collect();
                self.statement(&trimmed);
                return;
            }
        }
        // `#![allow(unused)]` and a `#[derive(Debug)]` written on its own line
        // are layout: the CST writes nothing for them. Read as a value, the inner
        // attribute became the call `allow(unused)` on the module symbol. A
        // statement that is only attributes therefore writes nothing (P5-13).
        if self.lang.tag == "RS" {
            let after = self.skip_rs_attrs(stmt);
            if after > 0 && after >= stmt.len() {
                return;
            }
        }
        // `@Test` on a line of its own annotates the declaration below it and
        // states no value: the CST files an annotation's event only when the
        // annotation carries arguments (`@Suppress("x")`), so reading the bare
        // name as an expression invented one `x` event per annotated
        // declaration - 765 corpus45/kotlin files, the largest kotlin cluster
        // in the shape table.
        if self.lang.tag == "KT" && self.kotlin_annotation_alone(stmt) {
            return;
        }
        // `init { }`: an initializer block is a member of the class, not a
        // value. The brace opens the frame this statement is the head of, so
        // the keyword arrives alone and the block's own statements are read as
        // the class's. Read as an expression it wrote `n:init`, an event the
        // CST never has.
        if self.lang.tag == "KT" {
            if let Some((targets, equal)) = self.kotlin_binding(stmt) {
                let value = &stmt[equal + 1..];
                // `val size: Int get() = 0`: the value is the getter's, read
                // whenever the property is and bound to nothing.
                if self.is_op(&stmt[equal - 1], b")") && self.is_op(&stmt[equal - 2], b"(") {
                    self.expression_event("x", value);
                } else {
                    self.note_class(&targets, value);
                    self.assignment(&targets, value, targets[0].line, false);
                }
                return;
            }
            if let Some(delegation) = self.kotlin_secondary_constructor(stmt) {
                if let Some(start) = delegation {
                    self.expression_event("x", &stmt[start..]);
                }
                return;
            }
            if self.kotlin_declares_only(stmt) {
                return;
            }
        }
        // `_intercepted` / `?: (context[ContinuationInterceptor]?.…)` and
        // `this === other || other is Instant` / `&& this.nanosecondsOfSecond
        // == other.nanosecondsOfSecond`: a line that opens with the operator
        // continuing the statement above it belongs to that statement. The CST
        // folds it in and writes no event, so reading it as a statement of its
        // own invented one `x` per continuation (24 rows of the kotlin dump).
        // What it calls is still read (`}.also(f(x))`, `} ?: g()`).
        if self.lang.tag == "KT" && self.kotlin_continues(stmt) {
            self.values(stmt);
            return;
        }
        // `} builder {`, `} to listOf(1)`, `} override base.translator applyIf {`:
        // the infix call goes on with the value its lambda closed, whose event
        // stands on the line it began. Read as a statement, the rest of the
        // chain called its first name a value the CST never writes. What the
        // operands call is still read.
        if self.lang.tag == "KT" && self.kotlin_infix_tail(stmt) {
            self.values(&stmt[1..]);
            return;
        }
        // `A,` / `B;` / `}`: an enum's entry list arriving as one statement,
        // because the `;` that closes it ends the statement the entry lines
        // began. No Kotlin statement is a bare comma-separated list of names,
        // and the expression reader wrote it as a tuple the CST never writes
        // (`KmVersionRequirementVersionKind` and the rest of the `Jvm,` rows).
        if self.lang.tag == "KT" && self.kotlin_entry_list(stmt) {
            return;
        }
        // `context(KaSession)` in front of a declaration is a receiver list,
        // not a call: the CST reads it as the declaration's context and writes
        // nothing, while the expression reader filed `c context`.
        if self.lang.tag == "KT" && self.kotlin_context_head(stmt) {
            return;
        }
        // A C header's data tables are fragments of an initializer, not
        // statements. musl includes `ctype/alpha.h` inside a declaration
        // (`static const unsigned char table[] = {` … `};`) and
        // `locale/gb18030utf.h` inside an initializer list, so the file on its
        // own is one long run of constants (`alpha.h`: 3,904 of them) or one
        // run per table row (`{ 0x80, 36 },`). A run with no name and no call
        // states no fact; the CST, whose translation unit holds declarations,
        // writes none. Read as a statement it made every table row a loss
        // (240 events in 34 corpus45/c files, `no event on a line both readers
        // can mean`). A brace at file scope opens a block frame whose symbol is
        // still the module, so the module symbol, not the frame kind, is what
        // says the line is file scope.
        if self.top().symbol == 0 && matches!(self.lang.tag, "C" | "CPP" | "OBJC") && self.constant_fragment(stmt) {
            return;
        }
        // `export { a }` and `export * from …` name what leaves the module and
        // carry no value: the lexer read `export` as a name and the braces as a
        // merge. `export default X` is the value of X, not a merge with the
        // keyword in front of it.
        if self.lang.imports == crate::langs::Imports::Js
            && self.word_at(stmt, 0).as_deref() == Some("export")
        {
            match stmt.get(1) {
                Some(token) if self.is_op(token, b"{") || self.is_op(token, b"*") => return,
                _ if self.word_at(stmt, 1).as_deref() == Some("default") => {
                    self.expression_event("x", &stmt[2..]);
                    return;
                }
                _ => {}
            }
        }
        if self.import_of(stmt) {
            return;
        }
        // `18,17,19,…` and `{ 0x80, 36 },`: a file that is only a table's rows is
        // a data fragment, not a translation unit - musl includes these in the
        // brace list that declares the table. The CST reads no statement there,
        // and read as an expression the whole fragment became one event of
        // constants that the source never opened (13 c files, 218 rows). A
        // statement with no word in it cannot declare or bind anything.
        // The braces of `{ 0x80, 36 },` open a block in this reader, so the
        // rule is the statement's shape, not the frame it sits in.
        if self.lang.tag == "C" {
            let mut numbers = 0usize;
            let fragment = stmt.iter().all(|token| match token.kind {
                Kind::Num => {
                    numbers += 1;
                    true
                }
                Kind::Str => true,
                Kind::Op => matches!(&self.src[token.start as usize..token.end as usize], b"," | b"{" | b"}" | b"[" | b"]"),
                _ => false,
            });
            if fragment && numbers > 0 {
                return;
            }
        }
        // TypeScript declares types, and a type declaration writes no runtime
        // fact: `type Id = string | number` is not an assignment of `Id`, an
        // `enum` header is not a value, and `namespace NS` names no variable.
        // The CST writes nothing for any of them, so reading them as statements
        // only invented facts the other reader never had.
        if matches!(self.lang.tag, "TS" | "TSX") && self.type_declaration(stmt) {
            return;
        }
        // Go's `type (...)` and `type T ...` declarations bind types, never
        // runtime calls. Read as an expression, a grouped `type ( Reader
        // interface { Read(p []byte) (int, error) } )` turned `type` and every
        // interface method specification into a call the CST never writes.
        if self.lang.tag == "GO" && self.word_at(stmt, 0).as_deref() == Some("type") {
            return;
        }
        // A type body writes no facts: its statements are members, not values.
        if self.frames.iter().any(|frame| frame.type_only) {
            return;
        }
        // `class A { error; }` is a field declaration with no value, not an
        // expression: the CST writes no event for it, and the lexer's bare
        // `x n:error` had no counterpart in every SDK error class.
        if matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX")
            && self.top().kind == FrameKind::Class
            && stmt.len() == 1
            && stmt[0].kind == Kind::Ident
        {
            return;
        }
        // A class member declares its type after a colon, and the type is
        // erased at runtime: `readonly id: number = 1` binds `id`,
        // `name!: string` binds nothing, and `abstract area(): number` is a
        // signature. Read as one value, the annotation ended up in the merge
        // and the CST never wrote it.
        if matches!(self.lang.tag, "TS" | "TSX") && self.top().kind == FrameKind::Class {
            // `set x(v: T);` and `abstract area(): number` are member signatures
            // in a declaration: they bind nothing at runtime. Read as a value
            // the setter became a call of the property name, which the CST never
            // writes (21 losses in the .d.ts files). The colon cases already end
            // at the ), this catches the ones whose only colon is inside the
            // parameter list.
            if stmt.last().is_some_and(|token| self.is_op(token, b")"))
                && self.top_level_assign(stmt).is_none()
            {
                return;
            }
            if let Some(cut) = self.member_type_cut(stmt) {
                let head: Vec<Token> = stmt[..cut].to_vec();
                if head.last().is_some_and(|token| self.is_op(token, b")")) {
                    return;
                }
                let skip = head
                    .iter()
                    .take_while(|token| token.kind == Kind::Ident && MODIFIERS.contains(&self.text(token).as_str()))
                    .count();
                let Some(equal) = self.top_level_assign(stmt) else { return };
                let mut combined: Vec<Token> = head[skip..].to_vec();
                combined.extend_from_slice(&stmt[equal..]);
                let _ = cut;
                self.statement(&combined);
                return;
            }
        }
        // `impl<CT, RT> Handle<CT, RT> where ... {`: an item head writes no
        // value. The brace did not open a body (the header is not a block to this
        // reader), so the header was read as an expression and invented an event
        // the CST never writes.
        if self.lang.tag == "RS" {
            let index = self.skip_modifiers(stmt);
            if let Some(word) = self.word_at(stmt, index) {
                if matches!(word.as_str(), "struct" | "enum" | "impl" | "trait" | "mod" | "union" | "use" | "extern") {
                    return;
                }
            }
        }
        // `goto out;` jumps to a label and states no value: the CST writes no
        // event for a `goto_statement`, so reading the label as an expression
        // invented one on every cleanup jump in the C corpus. A computed
        // `goto *ptr;` is the same statement with an expression for a target.
        // Go's `goto` is the same statement (the generated lexers jump to
        // `yyruleN` this way).
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC" | "GO")
            && self.word_at(stmt, 0).as_deref() == Some("goto")
            && stmt.len() >= 2
        {
            return;
        }
        // `extern "C" {` opens a linkage block and states no value: the CST's
        // `linkage_specification` header writes no event, so the words form the
        // lexer invented here (`m:[n:extern,0]` — a keyword and a zero) had no
        // counterpart and cost every `#ifdef __cplusplus` header in the corpus.
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && self.word_at(stmt, 0).as_deref() == Some("extern")
            && stmt.get(1).is_some_and(|token| token.kind == Kind::Str)
            && stmt[2..]
                .iter()
                .all(|token| token.kind == Kind::Op && matches!(self.raw(token), b"{" | b"}"))
        {
            return;
        }
        let word = self.word_at(stmt, 0);
        // Elixir has no `return` keyword: `return = {:ok, x}` is an ordinary
        // variable assignment.
        if self.lang.tag != "EX" && matches!(word.as_deref(), Some("return")) {
            // A comment may part a Java `return` from its value, and the
            // statement is on the line of the word. So may a block literal,
            // whose body has been read when the statement ends.
            let line = if matches!(self.lang.tag, "JAVA" | "OBJC") { first.line } else { stmt.get(1).map_or(first.line, |token| token.line) };
            self.expression_event_at("r", &stmt[1..], line);
            return;
        }
        // C# `yield return v;` hands `v` out of the body exactly as `return v;`
        // does (the CST reader reads it the same way). Read as a bare expression
        // it was an `x` event, so an iterator accessor such as
        // `get { yield return f(); }` disagreed with the CST on its marker.
        if self.lang.tag == "CS"
            && matches!(word.as_deref(), Some("yield"))
            && stmt.len() > 1
            && self.word_at(stmt, 1).as_deref() == Some("return")
        {
            self.expression_event("r", &stmt[2..]);
            return;
        }
        let line = first.line;
        // A let-chain whose condition continues on the next line arrives as a
        // statement of its own: `&& let Some(old) = w.pop_front()`. Read as an
        // assignment, the callee became a call the CST never writes (15 files).
        if self.lang.tag == "RS"
            && stmt.len() > 2
            && stmt[0].kind == Kind::Op
            && matches!(self.raw(&stmt[0]), b"&&" | b"||")
        {
            let kept = self.strip_let_patterns(stmt, false);
            if kept.len() != stmt.len() {
                self.expression_event("x", &kept);
                return;
            }
        }
        // `for (var t = arguments.length, o = new Array(t), i = 1; i < t; i++) …`:
        // a loop header declares its binding even when the body is a bare
        // statement on the same line. Read as an assignment the whole header
        // became one tuple value of the first binding.
        if self.word_at(stmt, 0).as_deref() == Some("for") {
            if let Some(end) = self.matching_close(stmt, 1) {
                self.loop_header(&stmt[2..end], line);
                if end + 1 < stmt.len() {
                    self.simple_statement(&stmt[end + 1..]);
                }
                return;
            }
        }
        // `LUALIB_API void (luaL_setn) (lua_State *L, int t, int n);`: the
        // declared name is parenthesised so the macro over it cannot expand,
        // which is a declaration header and carries no value. Read as one, the
        // lexer wrote the name on its own line and the CST wrote the call
        // group, and every lua header lost the declaration (54 rows). A
        // parenthesised callee (`(f)(x);`) opens with the `(`; this one opens
        // with the type, so only a declaration head reaches it.
        if self.lang.tag == "C" && self.parenthesised_declarator(stmt) {
            return;
        }
        // `public static TValue GetValueOrDefault<TKey, TValue>(...) => expr;`:
        // a C# expression-bodied member's signature precedes `=>`, and any comma
        // inside type parameters or constraints splits `expr::list` before
        // `=>` can truncate it, leaving header tokens in the event. Drop the
        // signature up to the top-level `=>` and file the body on the member's
        // starting line, matching `deep_facts::cs_arrow_body`.
        if self.lang.tag == "CS" {
            let mut depth = 0i32;
            let mut arrow = None;
            for (index, token) in stmt.iter().enumerate() {
                if token.kind != Kind::Op {
                    continue;
                }
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" if depth > 0 => depth -= 1,
                    b"=>" if depth == 0 => {
                        arrow = Some(index);
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(arrow) = arrow.filter(|&at| self.top_level_assign(&stmt[..at]).is_none()) {
                let body = &stmt[arrow + 1..];
                if let Some(equal) = self.top_level_assign(body) {
                    let targets = &body[..equal];
                    let augmented = self.raw(&body[equal]) != b"="
                        && !matches!(self.raw(&body[equal]), b":=" | b"<-");
                    let value = self.c_initialiser(targets, &body[equal + 1..]);
                    // A compound assignment combines into a target that already
                    // has its type, and a Go send hands a value to a channel:
                    // neither stores the value's class on the target.
                    if !augmented && !Self::stores_no_class(self.lang.tag, self.raw(&body[equal])) {
                        self.note_class(targets, value);
                    }
                    self.assignment(targets, value, line, augmented);
                } else {
                    self.expression_event_at("x", body, line);
                }
                return;
            }
        }
        if let Some(equal) = self.top_level_assign(stmt) {
            // `<-cc.reqHeaderMu` on its own is a receive statement: the value
            // it receives is thrown away, and the CST writes no event for it.
            // Filed as an expression it was a value no CST record has, so every
            // Go file that waits on a channel kept a row of its own
            // (transport.go:1145,1172).
            if self.lang.tag == "GO" && equal == 0 && self.is_op(&stmt[0], b"<-") {
                return;
            }
            if self.lang.tag == "SH" && equal >= 1 && stmt[equal - 1].kind == Kind::Ident {
                let cmd_start = stmt[..equal]
                    .iter()
                    .rposition(|tok| {
                        (tok.kind == Kind::Op
                            && matches!(self.raw(tok), b"&&" | b"||" | b"|" | b";" | b"&" | b"!"))
                            || (tok.kind == Kind::Ident
                                && matches!(self.raw(tok), b"then" | b"else" | b"do"))
                    })
                    .map_or(0, |idx| idx + 1);
                if equal - cmd_start >= 2
                    && !matches!(
                        self.word_at(stmt, cmd_start).as_deref(),
                        Some(
                            "local" | "export" | "readonly" | "declare" | "typeset" | "let"
                                | "if" | "elif" | "while" | "until"
                        )
                    )
                {
                    return;
                }
            }
            // In Kotlin, `->` separates a `when` arm or lambda parameter header
            // from its body: `pat -> lhs = rhs` assigns `lhs`, not `pat.lhs`.
            let (targets, line) = if self.lang.tag == "KT" {
                let mut depth = 0i32;
                let mut arrow = None;
                for (index, token) in stmt[..equal].iter().enumerate() {
                    if token.kind != Kind::Op {
                        continue;
                    }
                    match self.raw(token) {
                        b"(" | b"[" | b"{" => depth += 1,
                        b")" | b"]" | b"}" => depth -= 1,
                        b"->" if depth == 0 => arrow = Some(index),
                        _ => {}
                    }
                }
                match arrow.and_then(|at| stmt[at + 1..equal].first().map(|first| (&stmt[at + 1..equal], first.line))) {
                    Some((after, line)) => (after, line),
                    None => (&stmt[..equal], line),
                }
            } else {
                (&stmt[..equal], line)
            };
            let augmented = self.raw(&stmt[equal]) != b"=" && !matches!(self.raw(&stmt[equal]), b":=" | b"<-");
            let value = self.c_initialiser(targets, &stmt[equal + 1..]);
            // `m.Role |= NodeRole(b) << shift` combines a value into a field
            // that already has its type; the assignment does not bind a class.
            if !augmented && !Self::stores_no_class(self.lang.tag, self.raw(&stmt[equal])) {
                self.note_class(targets, value);
            }
            self.assignment(targets, value, line, augmented);
        } else if let Some(open) = self.cpp_designated_brace_init(stmt) {
            self.assignment(&stmt[..open], &stmt[open..], stmt[open - 1].line, false);
        } else if !(self.lang.tag == "JAVA" && self.java_declares_only(stmt))
            && !(self.lang.tag == "KT" && self.kotlin_declares_only(stmt))
            && !(self.lang.tag == "CS" && self.cs_declares_only(stmt))
        {
            let expr = if self.lang.tag == "KT"
                && stmt.len() > 3
                && self.is_op(&stmt[0], b"@")
                && stmt[1].kind == Kind::Ident
                && self.is_op(&stmt[2], b":")
            {
                &stmt[3..]
            } else if self.lang.tag == "SH"
                && stmt.len() > 2
                && stmt[0].kind == Kind::Ident
                && self.raw(&stmt[0]) == b"elif"
                && self.is_op(&stmt[1], b"[")
                && stmt.last().is_some_and(|last| last.line == stmt[0].line && self.is_op(last, b"]"))
            {
                &stmt[1..]
            } else {
                stmt
            };
            if self.lang.tag == "GO" && matches!(self.word_at(stmt, 0).as_deref(), Some("var" | "const")) {
                self.go_note_var_decl(stmt);
            }
            self.expression_event("x", expr);
        }
    }

    /// C++ direct-list-initialised declaration with designated initialisers:
    /// `inline constexpr __fields __fields_bool{.__type_ = true};` or
    /// `__format_spec::__parser<_CharT> __parser_{.__alignment_ = ...};`.
    /// Returns the index of the opening `{` so `statement()` emits an
    /// assignment targeting the declared variable instead of a bare expression.
    fn cpp_designated_brace_init(&self, stmt: &[Token]) -> Option<usize> {
        if self.lang.tag != "CPP" || stmt.len() < 7 {
            return None;
        }
        if !stmt.last().is_some_and(|token| self.is_op(token, b"}")) {
            return None;
        }
        let mut depth = 0i32;
        let mut open = None;
        for index in (0..stmt.len()).rev() {
            if stmt[index].kind != Kind::Op {
                continue;
            }
            match self.raw(&stmt[index]) {
                b"}" => depth += 1,
                b"{" => {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(index);
                        break;
                    }
                }
                _ => {}
            }
        }
        let open = open?;
        if open < 2 || open + 4 >= stmt.len() {
            return None;
        }
        if !self.is_op(&stmt[open + 1], b".")
            || stmt[open + 2].kind != Kind::Ident
            || !self.is_op(&stmt[open + 3], b"=")
        {
            return None;
        }
        if stmt[open - 1].kind != Kind::Ident {
            return None;
        }
        let before = &stmt[open - 2];
        let valid_type_tail = match before.kind {
            Kind::Ident => !matches!(
                self.raw(before),
                b"return"
                    | b"co_return"
                    | b"throw"
                    | b"new"
                    | b"delete"
                    | b"case"
                    | b"else"
                    | b"do"
                    | b"try"
                    | b"sizeof"
                    | b"alignof"
                    | b"decltype"
            ),
            Kind::Op => matches!(self.raw(before), b">" | b">>" | b"*" | b"&" | b"&&"),
            _ => false,
        };
        valid_type_tail.then_some(open)
    }

    /// A Java member that declares and assigns nothing: a signature with no
    /// body (`V apply(K key);`, `public abstract void doIt();`, a `native` or an
    /// interface method), the modifier that opens an initializer block
    /// (`static {`), and an annotation written on its own line. The CST writes
    /// no event for any of them — a declaration is not an assignment — so
    /// reading each as an expression invented `x` events the other reader never
    /// had: 4,961 events over 1,204 files, the largest java cluster in the
    /// shape table.
    /// A statement that is nothing but annotations: `@Test`, `@file:JvmName`,
    /// `@org.junit.Test`. Kotlin files each as a call of its name, and the CST
    /// writes that call's event only when the annotation has an argument list,
    /// so a bare name on its own line states nothing both readers can agree on.
    fn kotlin_annotation_alone(&self, stmt: &[Token]) -> bool {
        if !stmt.first().is_some_and(|token| self.is_op(token, b"@")) {
            return false;
        }
        // `@Suppress("EXTENSION_SHADOWED_BY_MEMBER")` is the same annotation
        // with arguments: its parentheses and the string are part of it, and a
        // statement that is only annotations states no value. Left out, the
        // statement fell through to the expression reader, which filed the
        // annotation as a CALL named `Suppress` that the CST never has
        // (stdlib Maps.kt and Comparisons.kt).
        // `@[Suppress("DEPRECATION") OptIn(ExperimentalContextReceivers::class)]`
        // is the same statement written as a bracketed list, and
        // `OptIn(ExperimentalContextReceivers::class)` brings a `::` the
        // matcher also left out. Whatever the form, a line of annotations
        // states no value (kotlinx-metadata Readers.kt, Writers.kt).
        stmt.iter().all(|token| match token.kind {
            Kind::Ident | Kind::Str => true,
            Kind::Op => matches!(
                self.raw(token),
                b"@" | b":" | b"::" | b"." | b"(" | b")" | b"," | b"[" | b"]"
            ),
            _ => false,
        })
    }

    /// A Kotlin member that declares and assigns nothing: `public val log:
    /// Logger`, `public fun f(): Int`, `companion object`, `abstract val x:
    /// Int`, `internal lateinit var y: Channel`, `init {`. The CST writes no
    /// event for any of them — a declaration header is not a value — so reading
    /// each as an expression invented the event the other reader never had, and
    /// every interface member, companion object and initializer block in the
    /// corpus lost its line.
    /// A statement with a top-level `=` never reaches this: it is an
    /// assignment, and the initialiser is read as one.
    /// `context(KaSession)`: the receiver list in front of a declaration.
    fn kotlin_context_head(&self, stmt: &[Token]) -> bool {
        self.word_at(stmt, 0).as_deref() == Some("context")
            && stmt.get(1).is_some_and(|token| self.is_op(token, b"("))
    }

    /// A statement that is only names separated by commas and closed by `;`:
    /// the entry list of an enum, which the CST reads as entries and never as
    /// a comma expression.
    fn kotlin_entry_list(&self, stmt: &[Token]) -> bool {
        let mut names = 0usize;
        let mut comma = false;
        for token in stmt {
            if self.is_op(token, b",") {
                comma = true;
                continue;
            }
            if self.is_op(token, b";") {
                continue;
            }
            if token.kind != Kind::Ident {
                return false;
            }
            names += 1;
        }
        comma && names > 1
    }

    /// A line that opens with the operator continuing the statement above it:
    /// `?:`, `&&`, `||`, `<`, a chained `.`, or the `?` of a safe call. Such a
    /// line states no value of its own (in Kotlin, `<` cannot begin a statement).
    /// A token that cannot end a statement in Kotlin: the expression goes on.
    fn kotlin_trailing_operator(&self, token: &Token) -> bool {
        match token.kind {
            Kind::Ident => matches!(
                self.text(token).as_str(),
                "or" | "and" | "xor" | "shl" | "shr" | "ushr" | "inv" | "plus" | "minus"
                    | "times" | "div" | "rem"
            ),
            Kind::Op => matches!(
                self.raw(token),
                b"+" | b"-" | b"*" | b"/" | b"%" | b"&&" | b"||" | b"==" | b"!=" | b"==="
                    | b"!==" | b"?:"
            ),
            _ => false,
        }
    }

    fn kotlin_continues(&self, stmt: &[Token]) -> bool {
        stmt.first().is_some_and(|token| {
            token.kind == Kind::Op && matches!(self.raw(token), b"?" | b"?." | b"&&" | b"||" | b"." | b"<")
        })
    }

    /// `} to b`, `} builder {`: a name right behind the brace of a lambda, with
    /// its operand. Two statements on one line need a `;`, so the name is an
    /// infix function.
    fn kotlin_infix_tail(&self, stmt: &[Token]) -> bool {
        let [name, rest @ ..] = stmt else { return false };
        let before = self.src[..name.start as usize].iter().rposition(|byte| !matches!(byte, b' ' | b'\t'));
        name.kind == Kind::Ident
            && before.is_some_and(|at| self.src[at] == b'}')
            && rest.first().is_none_or(|operand| operand.kind != Kind::Op || (self.is_op(operand, b"(") && operand.start > name.end))
    }

    /// `task ->`, `(a, b), _ ->`, `Kind.A, is B ->`: what the arrow of a lambda
    /// or a `when` arm closes. The parameters and conditions are no part of the
    /// statement behind the arrow; a condition that calls is still read, for
    /// its calls.
    fn kotlin_arrow_head(&self) -> bool {
        let mut angles = 0i32;
        for (index, token) in self.stmt.iter().enumerate() {
            match token.kind {
                Kind::Ident => {
                    if matches!(self.raw(token), b"return" | b"throw" | b"as" | b"if" | b"for" | b"while") {
                        return false;
                    }
                }
                Kind::Op => match self.raw(token) {
                    b"(" if index > 0 && self.stmt[index - 1].kind == Kind::Ident => return false,
                    b"<" => angles += 1,
                    b">" => angles -= 1,
                    b">>" => angles -= 2,
                    b"(" | b")" | b"," | b"." | b":" | b"::" | b"?" | b"-" | b".." => {}
                    _ => return false,
                },
                Kind::Str if self.raw(token).contains(&b'$') && self.raw(token).contains(&b'{') => return false,
                _ => {}
            }
        }
        angles == 0 && !self.stmt.is_empty() && !self.kotlin_declares_only(&self.stmt)
    }

    /// `… context(A, B)`: the parameters a function type is called in the
    /// context of, with the type itself still to come.
    fn kotlin_context_ends(&self, stmt: &[Token]) -> bool {
        let open = stmt.iter().rposition(|token| self.is_op(token, b"("));
        stmt.last().is_some_and(|last| self.is_op(last, b")"))
            && open.is_some_and(|at| at > 1 && stmt[at - 1].kind == Kind::Ident && self.raw(&stmt[at - 1]) == b"context")
    }

    /// `val b: Map<K, V>? = t.run(1)`, `val (a, b) = pair`, `val x by lazy`:
    /// the names a declaration binds and where its value starts. The declared
    /// type between them is no target, whatever is written in it.
    fn kotlin_binding(&self, stmt: &[Token]) -> Option<(Vec<Token>, usize)> {
        if !self.kotlin_declares_only(stmt) {
            return None;
        }
        let (mut depth, mut angle, mut start, mut colon) = (0i32, 0i32, None, None);
        for (index, token) in stmt.iter().enumerate() {
            let raw = self.raw(token);
            let target = index >= 2 && self.is_op(&stmt[index - 2], b"@");
            let outer = depth == 0 && angle == 0;
            match (token.kind, raw) {
                (Kind::Ident, b"val" | b"var") if outer && start.is_none() => start = Some(index),
                (Kind::Ident, b"fun" | b"class" | b"interface" | b"object" | b"typealias") if outer && start.is_none() => return None,
                (Kind::Op, b"(" | b"[" | b"{") => depth += 1,
                (Kind::Op, b")" | b"]" | b"}") => depth -= 1,
                (Kind::Op, b"<") => angle += 1,
                (Kind::Op, b">") => angle -= 1,
                (Kind::Op, b">>") => angle -= 2,
                (Kind::Op, b":") if outer && !target && start.is_some() && colon.is_none() => colon = Some(index),
                (Kind::Op, b"=") | (Kind::Ident, b"by") if outer => {
                    let mut start = start?;
                    let mut end = colon.unwrap_or(index);
                    if self.is_op(&stmt[start + 1], b"(") && self.is_op(&stmt[end - 1], b")") {
                        (start, end) = (start + 1, end - 1);
                    } else if !self.is_op(&stmt[start + 1], b"[") && !self.is_op(&stmt[index - 1], b")") {
                        // `val Project.name by …`: the receiver is a type.
                        start = end.saturating_sub(2).max(start);
                    }
                    if end <= start + 1 || index + 1 >= stmt.len() {
                        return None;
                    }
                    // `val (a, b: Map<K, V>) = pair`: what follows a colon is a
                    // type up to the comma behind it.
                    let (mut names, mut typed, mut angle) = (Vec::new(), false, 0i32);
                    for token in &stmt[start + 1..end] {
                        match self.raw(token) {
                            b":" => typed = true,
                            b"<" => angle += 1,
                            b">" => angle -= 1,
                            b"," if angle == 0 => typed = false,
                            _ => {}
                        }
                        if !typed {
                            names.push(token.clone());
                        }
                    }
                    return (!names.is_empty()).then_some((names, index));
                }
                _ => {}
            }
        }
        None
    }

    fn kotlin_skip_annotation(&self, stmt: &[Token], mut index: usize) -> usize {
        index += 1;
        while index < stmt.len() && stmt[index].kind == Kind::Ident {
            index += 1;
            if index < stmt.len() && self.is_op(&stmt[index], b":") {
                index += 1;
                continue;
            }
            if index < stmt.len() && self.is_op(&stmt[index], b".") {
                index += 1;
                continue;
            }
            break;
        }
        if index < stmt.len() && self.is_op(&stmt[index], b"(") {
            let mut depth = 0usize;
            while index < stmt.len() {
                if self.is_op(&stmt[index], b"(") {
                    depth += 1;
                } else if self.is_op(&stmt[index], b")") {
                    depth -= 1;
                }
                index += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        index
    }

    fn kotlin_after_prefix(&self, stmt: &[Token]) -> usize {
        let mut index = 0;
        // `@SinceKotlin("1.1") public actual typealias Error = java.lang.Error`:
        // the annotation in front of a declaration is not a name, and reading
        // the line as an assignment invented the `a Error = java.lang.Error`
        // row the CST never writes (15 rows of the kotlin dump; the same line
        // without the annotation was already a declaration). The annotation's
        // dotted name, its use-site target (`@get:`) and its argument list are
        // one item, and there may be more than one.
        while index < stmt.len() {
            let token = &stmt[index];
            if self.is_op(token, b"@") {
                index = self.kotlin_skip_annotation(stmt, index);
                continue;
            }
            if token.kind == Kind::Ident && is_kotlin_modifier(self.raw(token)) {
                index += 1;
                continue;
            }
            break;
        }
        index
    }

    fn kotlin_declares_only(&self, stmt: &[Token]) -> bool {
        let index = self.kotlin_after_prefix(stmt);
        stmt.get(index).is_some_and(|token| {
            token.kind == Kind::Ident
                && matches!(
                    self.raw(token),
                    b"val"
                        | b"var"
                        | b"fun"
                        | b"class"
                        | b"interface"
                        | b"object"
                        | b"companion"
                        | b"enum"
                        | b"typealias"
                        | b"init"
                )
        })
    }

    /// `[annotations/modifiers] constructor(...) [: this(...)|super(...)]`:
    /// a secondary constructor header is not a call to `constructor`. When a
    /// delegation call follows `:`, returns the slice start of `this`/`super`.
    fn kotlin_secondary_constructor(&self, stmt: &[Token]) -> Option<Option<usize>> {
        let index = self.kotlin_after_prefix(stmt);
        let head = stmt.get(index)?;
        if head.kind != Kind::Ident || self.raw(head) != b"constructor" {
            return None;
        }
        if !stmt.get(index + 1).is_some_and(|t| self.is_op(t, b"(")) {
            return None;
        }
        let close = self.matching_close(stmt, index + 1)?;
        if close + 1 == stmt.len() {
            return Some(None);
        }
        if self.is_op(&stmt[close + 1], b":") {
            let target = stmt.get(close + 2)?;
            if target.kind == Kind::Ident && matches!(self.raw(target), b"this" | b"super") {
                return Some(Some(close + 2));
            }
        }
        None
    }

    /// `[annotations/modifiers] get()[: Type]` or `set(param[: Type])` opening
    /// a `{ ... }` block at file or class scope.
    fn kotlin_accessor_block_head(&self, stmt: &[Token]) -> bool {
        if !matches!(self.top().kind, FrameKind::Module | FrameKind::Class) {
            return false;
        }
        let index = self.kotlin_after_prefix(stmt);
        let Some(head) = stmt.get(index) else { return false };
        if head.kind != Kind::Ident {
            return false;
        }
        let word = self.raw(head);
        if word != b"get" && word != b"set" {
            return false;
        }
        if !stmt.get(index + 1).is_some_and(|t| self.is_op(t, b"(")) {
            return false;
        }
        let Some(close) = self.matching_close(stmt, index + 1) else { return false };
        if word == b"get" {
            close == index + 2 && (close + 1 == stmt.len() || self.is_op(&stmt[close + 1], b":"))
        } else {
            if close + 1 != stmt.len() {
                return false;
            }
            let inner = &stmt[index + 2..close];
            let mut p = 0;
            while p < inner.len() {
                if self.is_op(&inner[p], b"@") {
                    p = self.kotlin_skip_annotation(inner, p);
                    continue;
                }
                if inner[p].kind == Kind::Ident
                    && is_kotlin_modifier(self.raw(&inner[p]))
                    && inner.get(p + 1).is_some_and(|next| next.kind == Kind::Ident)
                {
                    p += 1;
                    continue;
                }
                break;
            }
            inner.get(p).is_some_and(|t| t.kind == Kind::Ident)
                && (p + 1 == inner.len() || self.is_op(&inner[p + 1], b":"))
        }
    }

    /// `T value;`: an uninitialised C# local variable declaration inside a
    /// method or accessor body binds no value and writes no event in the CST.
    /// Field declarations at class scope keep their event.
    fn cs_declares_only(&self, stmt: &[Token]) -> bool {
        if matches!(self.top().kind, FrameKind::Class | FrameKind::Module) || stmt.len() < 2 {
            return false;
        }
        let Some(last) = stmt.last() else { return false };
        if last.kind != Kind::Ident {
            return false;
        }
        let last_word = self.text(last);
        if matches!(
            last_word.as_str(),
            "break" | "continue" | "return" | "throw" | "yield" | "await" | "true" | "false" | "null"
        ) {
            return false;
        }
        let mut has_type_ident = false;
        stmt[..stmt.len() - 1].iter().all(|token| match token.kind {
            Kind::Ident => {
                let word = self.text(token);
                if matches!(
                    word.as_str(),
                    "return" | "throw" | "yield" | "await" | "case" | "goto" | "new" | "delete" | "typeof" | "sizeof"
                ) {
                    return false;
                }
                has_type_ident = true;
                true
            }
            Kind::Op => matches!(self.raw(token), b"<" | b">" | b">>" | b"?" | b"[" | b"]" | b"," | b"."),
            _ => false,
        }) && has_type_ident
    }

    fn java_declares_only(&self, stmt: &[Token]) -> bool {
        let Some(first) = stmt.first() else { return false };
        let word = |token: &Token| if token.kind == Kind::Ident { Some(self.text(token)) } else { None };
        // A type declaration is a value, and the CST writes one for it:
        // `public abstract class A {` is not this rule.
        if stmt.iter().any(|token| {
            matches!(word(token).as_deref(), Some("class" | "interface" | "enum" | "record"))
        }) {
            return false;
        }
        // `new X(...)` is a value even when no name takes it.
        if stmt.iter().any(|token| word(token).as_deref() == Some("new")) {
            return false;
        }
        // `static {` arrives as the modifier alone, the brace having opened the
        // block this statement is the head of.
        if stmt.len() == 1 && word(first).as_deref().is_some_and(java_modifier) {
            return true;
        }
        // `@Override` on a line of its own declares nothing the runtime assigns.
        if first.kind == Kind::Op && self.raw(first) == b"@" {
            return true;
        }
        // `void f() throws IOException`: the throws clause follows the params.
        let end = stmt
            .iter()
            .position(|token| word(token).as_deref() == Some("throws"))
            .unwrap_or(stmt.len());
        if end == 0 || !stmt.get(end - 1).is_some_and(|token| self.is_op(token, b")")) {
            return false;
        }
        let Some(open) = (0..end).find(|index| self.is_op(&stmt[*index], b"(")) else {
            return false;
        };
        // `V apply(` has the return type and the name in front of the parameter
        // list; `go(` has only the name and is a call.
        if open < 2 || stmt[open - 1].kind != Kind::Ident {
            return false;
        }
        // A receiver makes it a call: `System.out.println(x)`, `this.go(x)`.
        if stmt[..open].iter().any(|token| self.is_op(token, b".")) {
            return false;
        }
        // The head before the name states a type, so every word in it is a
        // modifier, a primitive or a type name — never a value.
        // An annotation in that head (`public abstract @Nullable C next(C
        // value);`) decorates the declaration and is not a value either: left in,
        // the `@` failed this test and the interface member wrote an `x` event
        // the CST never writes (guava's DiscreteDomain, 2 rows).
        let head = &stmt[..open - 1];
        let head = &head[self.skip_java_annotations(head)..];
        head.iter().all(|token| match token.kind {
            Kind::Ident => {
                let word = self.text(token);
                java_modifier(&word)
                    || matches!(
                        word.as_str(),
                        "int" | "long" | "short" | "byte" | "char" | "boolean" | "float" | "double" | "void"
                            | "extends" | "super"
                    )
                    || word.chars().next().is_some_and(|ch| ch.is_ascii_uppercase())
            }
            // `Collection<Entry<K, V>> entries();`: the `>>` that closes two type
            // arguments arrives as one shift operator, and it is the close of a
            // generic argument list exactly as `>` is. Missing here it made every
            // nested-generic member signature an expression the CST never writes
            // (guava's Multimap, junit's ClasspathScanner: 4 rows).
            Kind::Op => matches!(self.raw(token), b"<" | b">" | b">>" | b">>>" | b"[" | b"]" | b"," | b"?"),
            _ => false,
        })
    }

    /// `m.Status |= Status(b) << shift` (Go) updates a field whose type the
    /// declaration already states: the value is combined into the target, not
    /// stored as a new one, so the value's class is not the target's. Only the
    /// logical assignments can replace the target with the value. `ch <-
    /// MustNew(...)` (Go) is a channel send: it stores nothing in `ch`. R's
    /// `<-` is a plain assignment, so only Go's send is excluded.
    fn stores_no_class(lang: &str, op: &[u8]) -> bool {
        matches!(op, b"+=" | b"-=" | b"*=" | b"/=" | b"%=" | b"|=" | b"&=" | b"^=" | b"<<=" | b">>=" | b">>>=" | b".=")
            || (lang == "GO" && op == b"<-")
    }

    /// `repo = new Repo()` and `repo = Repo()` say what `repo.find` means.
    fn note_class(&mut self, targets: &[Token], value: &[Token]) {
        // `array_container_t *c_qua_array = CAST_array(c);` states the type in
        // the declaration, and a pointer declarator's binding is the specifier:
        // the C walk records no class for it, and the lexer's was the macro's
        // name, which is not a class at all (`CAST_array` is a #define). The
        // same reading caught `*type = CAST_shared(c)->typecode;`, whose target
        // is a dereference and whose class is the typecode's, not the cast's
        // (8 rows on the croaring corpus).
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && targets
                .iter()
                .any(|token| self.is_op(token, b"*") || self.is_op(token, b"&"))
        {
            return;
        }
        // `recv, send = RecvChannel(cid), SendChannel(cid)`: the class belongs
        // to the value in the same position. Read as one tuple, the last
        // target took the first value's class — `send = RecvChannel` — which
        // is a fact the source does not state. A target list longer than the
        // value list states no per-name class at all, so it names none.
        // Go `var _ error = ErrorCode(0)`, `const B Text = Text(a)`: the declaration is `var NAME TYPE`,
        // so the word before `=` is the type, and the binding is `NAME`. Read
        // as the target, the type named a variable of the call's class
        // (errcode/errors.go: 3 rows). `_` binds nothing at all.
        if self.lang.tag == "GO" && matches!(self.word_at(targets, 0).as_deref(), Some("var" | "const")) {
            match targets.get(1) {
                Some(name) if self.raw(name) == b"_" => return,
                Some(name) if targets.len() > 2 => {
                    let name = std::slice::from_ref(name);
                    self.note_class(name, value);
                    return;
                }
                _ => {}
            }
        }
        // `var {user: t} = Uo()`: an object pattern binds each property to its
        // own name, and none of them holds a `Uo`. target_path cut the pattern
        // at its first `:` as if it were an annotation and bound `user`, a key
        // the CST never declares (corpus45-large iife.js, 4 rows).
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
            let mut at = 0;
            while self.word_at(targets, at).is_some_and(|word| matches!(word.as_str(), "var" | "let" | "const")) {
                at += 1;
            }
            if targets.get(at).is_some_and(|token| self.is_op(token, b"{")) {
                return;
            }
        }
        let target_parts = self.top_commas(targets);
        if target_parts.len() > 1 {
            let value_parts = self.top_commas(value);
            if target_parts.len() == value_parts.len() {
                for (name, expr) in target_parts.iter().zip(value_parts.iter()) {
                    self.note_class(name, expr);
                }
            }
            return;
        }
        // Parentheses are typing, not construction: `let d = (Value::Object(m))`
        // holds the variant exactly like the unparenthesised form, and the Rust
        // CST reads both the same way. The other grammars keep the parentheses
        // in the tree, so unwrapping there would invent a binding the CST does
        // not have (measured: `var x = (GetIntrinsic(n))` in JS).
        let mut value = value;
        if matches!(self.lang.tag, "Rust") {
            loop {
                if !value.first().is_some_and(|token| self.is_op(token, b"(")) {
                    break;
                }
                let Some((inner, close)) = self.group_at(value, 0) else { break };
                if close + 1 != value.len() || inner == close || self.top_commas(value).len() > 1 {
                    break;
                }
                value = &value[inner..close];
            }
        }
        let mut at = 0;
        let explicit = self.word_at(value, 0).as_deref() == Some("new");
        if explicit {
            at = 1;
        }
        let Some(class) = self.word_at(value, at) else { return };
        let (_, owner, next) = self.name_chain(value, at);
        let called = value.get(next).is_some_and(|token| self.is_op(token, b"("));
        // A call that the value then continues past does not leave the variant
        // in the binding: `Value::Object(m).to_string()` holds a String and
        // `Value::Object(m)?` unwraps it, so neither names the variant. C
        // reaches the rest of the value through `->` as well: `mt =
        // G(L)->mt[i]` holds a table slot, not a `G`, and reading it as one
        // bound four lua files to a macro name. Any operator continues the
        // value: `noActiveHelp := GetConfig(c) == disable` holds a bool, and
        // the CST binds no class to it (go cobra, 1 row).
        if called {
            if let Some((_, close)) = self.group_at(value, next) {
                if value.get(close + 1).is_some_and(|token| token.kind == Kind::Op) {
                    return;
                }
            }
        }
        let capital = class.starts_with(|ch: char| ch.is_uppercase());
        let name = if owner.is_empty() { class } else { self.name_chain(value, at).0 };
        // C# methods are PascalCase too, so `var file = GetSubString(s)` is a
        // call whose result is a string, not a `GetSubString`. Only `new` makes
        // a C# value of a named class; the CST binds nothing else.
        let capital = capital && self.lang.tag != "CS";
        if called && (explicit || capital) && name.starts_with(|ch: char| ch.is_uppercase()) {
            // `self.nodes[mark.0] = Node::Rule(..)`: the element is written, not
            // the container. target_path names the receiver (`self.nodes`) for a
            // subscript target, so a class noted here would claim the vec holds
            // a Rule and the resolver would follow `self.nodes.push` as one.
            // `suite[0].children[a:b] = v` is the same shape: the element is
            // written, and `children` keeps its own type.
            if self.target_is_subscript(targets) {
                return;
            }
            if let Some(target) = self.target_path(targets) {
                // A C# declarator names one identifier; a dotted target is a
                // member being assigned, not a variable being declared.
                // `sock.LingerState = new LingerOption(…)` bound `sock.LingerState`
                // to `LingerOption` and the CST, which never declares that name,
                // lost a variable for every such line.
                // An object initialiser's member is a property being set, not a
                // variable being declared: `return new Dto { Address = new
                // Address() }` binds no `Address`, and the CST writes none.
                let initialiser = self.lang.tag == "CS" && self.frames.last().is_some_and(|frame| frame.initialiser);
                if !(self.lang.tag == "CS" && (target.contains('.') || initialiser)) {
                    self.facts.vars.push((target, name));
                }
            }
        }
    }

    /// `type Id = ...`, `interface User { ... }`, `namespace NS { ... }`,
    /// `enum E { ... }` and their `export` / `declare` / `abstract` / `const`
    /// prefixed spellings: a declaration of a type, not a binding.
    fn type_declaration(&self, stmt: &[Token]) -> bool {
        let mut at = 0;
        while let Some(word) = self.word_at(stmt, at) {
            match word.as_str() {
                "export" | "declare" | "default" | "abstract" => at += 1,
                "const" => {
                    // `const enum E {}` is a type; `const x = 1` is not.
                    if self.word_at(stmt, at + 1).as_deref() != Some("enum") {
                        break;
                    }
                    at += 1;
                }
                _ => break,
            }
        }
        matches!(
            self.word_at(stmt, at).as_deref(),
            Some("type") | Some("interface") | Some("namespace") | Some("module") | Some("enum")
        ) && self.word_at(stmt, at + 1).is_some()
    }

    /// `declare function f(...): { ... }`: an ambient function declaration has
    /// no body; its braced return type is a type body, not runtime statements.
    fn is_declare_function(&self, stmt: &[Token]) -> bool {
        if !stmt.last().is_some_and(|token| self.is_op(token, b":")) {
            return false;
        }
        let mut has_declare = false;
        let mut at = 0;
        while let Some(word) = self.word_at(stmt, at) {
            if self.lang.defs.contains(&word.as_str()) {
                return has_declare;
            }
            if !MODIFIERS.contains(&word.as_str()) {
                break;
            }
            if word == "declare" {
                has_declare = true;
            }
            at += 1;
        }
        false
    }

    /// `declare var M: typeof globalThis extends { onmessage: any; M: infer T }
    /// ? T : U`: the brace opens a conditional type's object type, not a block.
    /// Read as a block, its members became statements and the lexer wrote three
    /// events on the continuation line that the CST never writes.
    fn conditional_type_head(&self, stmt: &[Token]) -> bool {
        let mut depth = 0i32;
        let mut seen_typeof = false;
        // Where the first `extends` was seen, and at what depth a `?` followed
        // it. A conditional type's `? { … }` is a type branch, but a ternary
        // whose condition merely mentions a generic constraint
        // (`f<T extends U>(c) ? { … }`) must stay a value.
        let mut extends_depth: Option<i32> = None;
        let mut question_depth: Option<i32> = None;
        for token in stmt {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" | b"<" => depth += 1,
                    b")" | b"]" | b"}" | b">" => depth -= 1,
                    b">>" => depth -= 2,
                    b">>>" => depth -= 3,
                    b"?" if extends_depth.is_some() => question_depth = Some(depth),
                    _ => {}
                }
                continue;
            }
            if token.kind != Kind::Ident {
                continue;
            }
            match self.raw(token) {
                b"typeof" => seen_typeof = true,
                b"extends" => {
                    if seen_typeof {
                        return true;
                    }
                    extends_depth.get_or_insert(depth);
                }
                _ => {}
            }
        }
        // `[Arg] extends [ReadonlyArray<Config<any>>] ? {`: the `?` ends a
        // conditional type's head. `extends` at the statement's own depth (a
        // type alias) or a `?` inside an open type-argument list (a return
        // type written `): Config<`) is type syntax; `f<T extends U>(c) ?` is
        // a ternary and is not.
        match (extends_depth, question_depth) {
            (Some(extends), Some(question)) => extends == 0 || question > 0,
            _ => false,
        }
    }

    /// Where a class member's type annotation starts, if it has one: the first
    /// colon outside brackets and before any `=`.
    fn member_type_cut(&self, stmt: &[Token]) -> Option<usize> {
        let mut depth = 0i32;
        for (index, token) in stmt.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                // `<` counts: `connect<TOpaque = null>(options: T): U` has an
                // `=` and a `:` inside its generic parameter list, and a member
                // signature is not an assignment of `TOpaque`.
                b"(" | b"[" | b"{" | b"<" => depth += 1,
                b">>" => depth -= 2,
                b">>>" => depth -= 3,
                b")" | b"]" | b"}" | b">" => depth -= 1,
                b"=" | b"=>" if depth == 0 => return None,
                b":" if depth == 0 => return (index > 0).then_some(index),
                _ => {}
            }
        }
        None
    }

    /// Whether an assignment target ends in a subscript, `self.nodes[i]`,
    /// so the value is stored in an element and not in the named receiver.
    /// `target_path` deliberately drops the brackets to name the receiver, and
    /// that is right for the event's target but wrong for a class: the
    /// container's type does not change when one of its elements does.
    /// A type annotation is cut first, exactly as `target_path` cuts it, so
    /// `let key: [u8; 4] = ...` is a binding and not a subscript.
    fn target_is_subscript(&self, toks: &[Token]) -> bool {
        let mut depth = 0i32;
        let mut end = toks.len();
        for (index, token) in toks.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"<" => depth += 1,
                b")" | b"]" | b">" => depth -= 1,
                b":" if depth == 0 => {
                    end = index;
                    break;
                }
                _ => {}
            }
        }
        toks[..end].last().is_some_and(|token| self.is_op(token, b"]"))
    }

    /// `((Node<K, V>) root).next = n` binds a member of `root`: the tokens
    /// without the types they are cast to.
    fn java_uncast(&self, toks: &[Token]) -> Vec<Token> {
        let mut kept: Vec<Token> = Vec::with_capacity(toks.len());
        let mut at = 0;
        while at < toks.len() {
            let opens = self.is_op(&toks[at], b"(")
                && !kept.last().is_some_and(|last| last.kind == Kind::Ident || self.is_op(last, b")") || self.is_op(last, b"]"));
            if let Some((inner, close)) = self.group_at(toks, at).filter(|_| opens) {
                let typed = inner < close
                    && toks[inner..close].iter().all(|token| {
                        token.kind == Kind::Ident
                            || matches!(self.raw(token), b"." | b"," | b"<" | b">" | b">>" | b">>>" | b"[" | b"]" | b"?" | b"&")
                    });
                let casts = toks.get(close + 1).is_some_and(|next| next.kind == Kind::Ident || self.is_op(next, b"("));
                if typed && casts {
                    at = close + 1;
                    continue;
                }
            }
            kept.push(toks[at].clone());
            at += 1;
        }
        kept
    }

    /// Where the declarator in front of a `=` ends: `static fn_t table[] SECTION(".a") USED`
    /// declares `table`, and macros follow it.
    fn c_declarator_end(&self, toks: &[Token]) -> usize {
        if !matches!(self.lang.tag, "C" | "CPP" | "OBJC") {
            return toks.len();
        }
        let mut open = Vec::new();
        for (at, token) in toks.iter().enumerate().filter(|(_, token)| token.kind == Kind::Op) {
            match self.raw(token) {
                b"(" | b"[" => open.push(at),
                b")" => drop(open.pop()),
                b"]" => {
                    let sizes = open.pop().is_some_and(|start| start > 0 && toks[start - 1].kind == Kind::Ident);
                    if sizes && open.is_empty() && toks.get(at + 1).is_some_and(|next| next.kind == Kind::Ident) {
                        return at + 1;
                    }
                }
                _ => {}
            }
        }
        toks.len()
    }

    fn target_path(&self, toks: &[Token]) -> Option<String> {
        // `swatch.textBlock!.verticalAlignment = v`: TypeScript's non-null
        // assertion is erased at runtime, so the binding is
        // `swatch.textBlock.verticalAlignment`, as the CST writes it. The walk
        // below stopped at the `!` and named the target `.verticalAlignment`
        // (5 corpus45-large/typescript files). A `!` after a name or a group
        // and before a member or a subscript is that assertion, never a `not`.
        let unasserted: Vec<Token>;
        let toks = if matches!(self.lang.tag, "TS" | "TSX")
            && toks.windows(3).any(|w| self.is_non_null_assertion(&w[0], &w[1], &w[2]))
        {
            unasserted = toks
                .iter()
                .enumerate()
                .filter(|(at, _)| {
                    !(*at > 0
                        && *at + 1 < toks.len()
                        && self.is_non_null_assertion(&toks[at - 1], &toks[*at], &toks[at + 1]))
                })
                .map(|(_, token)| token.clone())
                .collect();
            unasserted.as_slice()
        } else if self.lang.tag == "CS" && toks.iter().any(|token| matches!(self.raw(token), b"!" | b"<" | b"?")) {
            // `_socket!.Max = v`, `Pool<T>.s_size = v`: neither the mark nor the
            // type arguments are part of the path.
            let mut kept: Vec<Token> = Vec::with_capacity(toks.len());
            let mut at = 0;
            while at < toks.len() {
                let after = self.skip_generics(toks, at);
                let marked = at > 0 && at + 1 < toks.len() && self.is_non_null_assertion(&toks[at - 1], &toks[at], &toks[at + 1]);
                if after > at && toks.get(after).is_some_and(|token| self.is_op(token, b".")) {
                    at = after;
                } else {
                    // `rows?[i].Size = v` binds a member of `rows`.
                    let conditional = self.is_op(&toks[at], b"?") && toks.get(at + 1).is_some_and(|token| self.is_op(token, b"["));
                    if !marked && !conditional {
                        kept.push(toks[at].clone());
                    }
                    at += 1;
                }
            }
            unasserted = kept;
            unasserted.as_slice()
        } else if self.lang.tag == "JAVA" && toks.first().is_some_and(|token| self.is_op(token, b"(")) {
            unasserted = self.java_uncast(toks);
            unasserted.as_slice()
        } else if self.lang.tag == "FS" && toks.windows(2).any(|w| self.is_op(&w[0], b"[") && self.is_op(&w[1], b"<")) {
            // F# inline attributes on `let` bindings (`let [<Literal>] X = 0`)
            // are metadata, not a subscript on `let`.
            let mut stripped = Vec::with_capacity(toks.len());
            let mut i = 0;
            while i < toks.len() {
                if i + 1 < toks.len() && self.is_op(&toks[i], b"[") && self.is_op(&toks[i + 1], b"<") {
                    i += 2;
                    while i < toks.len() {
                        if i + 1 < toks.len() && self.is_op(&toks[i], b">") && self.is_op(&toks[i + 1], b"]") {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                stripped.push(toks[i].clone());
                i += 1;
            }
            unasserted = stripped;
            unasserted.as_slice()
        } else {
            toks
        };
        let mut end = toks.len();
        let mut depth = 0;
        for (index, token) in toks.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"<" => depth += 1,
                    b")" | b"]" | b">" => depth -= 1,
                    // Tcl and SQL have no `name: type = value` annotation syntax; a single
                    // `:` before `=` (e.g., prose inside a critcl comment or a psql `:var`
                    // bind parameter in `UPDATE :clt SET col = val`) must not truncate the target.
                    b":" if depth == 0 && !matches!(self.lang.tag, "TCL" | "SQL") => {
                        end = index;
                        break;
                    }
                    _ => {}
                }
            }
        }
        let toks = &toks[..end];
        let mut at = toks.len();
        // Scala `sysmsgQueue ::= msg` is lexed as `::` followed by `=`, so `::`
        // is part of the compound assignment operator, not a path join.
        if self.lang.tag == "SCALA" && at > 0 && self.is_op(&toks[at - 1], b"::") {
            at -= 1;
        }
        if toks[..at].last().is_some_and(|token| self.is_op(token, b"]")) {
            // The subscript that ends the assignment, not the first `[` in the
            // target: `suite[0].children[a:b] = v` writes `suite[0].children`,
            // so the bracket to cut at is the one matching the final `]` and
            // the receiver walk continues from there.
            let mut depth = 0usize;
            let mut open = None;
            for index in (0..toks.len()).rev() {
                if self.is_op(&toks[index], b"]") {
                    depth += 1;
                } else if self.is_op(&toks[index], b"[") {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(index);
                        break;
                    }
                }
            }
            at = open?;
            if at > 0
                && (at == 1 || !self.is_join(&toks[at - 2]))
                && matches!(self.raw(&toks[at - 1]), b"const" | b"let" | b"var" | b"mut")
            {
                return None;
            }
        }
        let mut start = at;
        while start > 0 {
            if self.is_op(&toks[start - 1], b")") && start < toks.len() && self.is_op(&toks[start], b".") {
                // `(object).__proto__ = v`: the receiver is parenthesised, so the
                // path continues inside the group. Stopping at the `)` named the
                // target `.__proto__` and the assignment lost its receiver.
                let mut depth = 0usize;
                let mut open = None;
                let mut index = start - 1;
                loop {
                    let token = &toks[index];
                    if self.is_op(token, b")") {
                        depth += 1;
                    } else if self.is_op(token, b"(") {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(index);
                            break;
                        }
                    }
                    if index == 0 {
                        break;
                    }
                    index -= 1;
                }
                match open {
                    Some(index) => {
                        // Only a parenthesised primary is a receiver. When the
                        // group follows an identifier or another group it is a
                        // call's argument list, and stepping into it merged the
                        // argument into the path.
                        let is_call = index > 0
                            && (toks[index - 1].kind == Kind::Ident
                                || self.is_op(&toks[index - 1], b")")
                                || self.is_op(&toks[index - 1], b"]"));
                        if is_call || !self.is_receiver_group(&toks[index + 1..start - 1], !(index > 0 && self.is_op(&toks[index - 1], b"."))) {
                            break;
                        }
                        start = index;
                    }
                    None => break,
                }
                continue;
            }
            // `elements[i].innerHTML`: the subscript belongs to the receiver,
            // so the path continues before its `[`. Stopping at the `]` named
            // the target `.innerHTML` and the assignment lost its receiver.
            if self.is_op(&toks[start - 1], b"]") {
                let mut depth = 0usize;
                let mut index = start - 1;
                loop {
                    if self.is_op(&toks[index], b"]") {
                        depth += 1;
                    } else if self.is_op(&toks[index], b"[") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    if index == 0 {
                        break;
                    }
                    index -= 1;
                }
                // `byte[] keyBytes = new byte[n]`: an empty bracket straight
                // after a name is Java's array type suffix, not a subscript —
                // the path starts at the declarator that follows it. Read
                // across it, the type was pasted onto the target
                // (`bytekeyBytes`, `longLONG_ARRAY_NOT_SUPPORTED`), the one
                // java shape the CST never writes: 612 rows over 265 files.
                // C# spells an array type the same way, and pasted it on
                // (`byte[] bytes = Encoding.GetBytes(s)` bound `bytebytes`),
                // including rectangular arrays like `double[,] _overhead`.
                if matches!(self.lang.tag, "JAVA" | "CS")
                    && toks[index + 1..start - 1].iter().all(|token| self.is_op(token, b","))
                    && index > 0
                    && toks[index - 1].kind == Kind::Ident
                {
                    break;
                }
                start = index;
                continue;
            }
            let token = &toks[start - 1];
            // `self.0.value += 1`: a tuple field's index is a segment of the
            // path, not the end of it. The walk stopped at the number, so the
            // target was `.value` while the CST wrote `self.0.value`, and the
            // whole statement was refused as a target mismatch
            // (apollo-compiler validation/mod.rs, DifferentialTargetsDiffer).
            if token.kind == Kind::Num
                && self.lang.tag == "RS"
                && start >= 2
                && self.is_join(&toks[start - 2])
                && self.raw(token).iter().all(u8::is_ascii_digit)
            {
                start -= 1;
                continue;
            }
            let joins = self.is_join(token);
            if token.kind == Kind::Ident
                && (start == at || self.raw(&toks[start]) != b".")
                && start != at
                && !self.is_op(&toks[start], b"[")
            {
                if !self.is_join(&toks[start]) {
                    break;
                }
            }
            if token.kind != Kind::Ident && !joins {
                break;
            }
            start -= 1;
        }
        let mut path = String::new();
        let mut at_token = start;
        // Only the leftmost segment can be the receiver. Renaming every segment
        // whose text matches the receiver's name spelled `cc.cc.mu` as
        // `self.self.mu`, a target the CST never writes (transport.go:2959).
        let mut root = true;
        while at_token < at {
            let token = &toks[at_token];
            // A subscript names no part of the path, but its receiver does.
            if token.kind == Kind::Op && self.raw(token) == b"[" {
                let mut depth = 0usize;
                while at_token < at {
                    if self.is_op(&toks[at_token], b"[") {
                        depth += 1;
                    } else if self.is_op(&toks[at_token], b"]") {
                        depth -= 1;
                        if depth == 0 {
                            at_token += 1;
                            break;
                        }
                    }
                    at_token += 1;
                }
                continue;
            }
            // `self.rcvs.lock().await.inner = ..`: `.await` is a postfix
            // operator, not a member, and the CST names the target `.inner`.
            // Spelled as a segment the target was `.await.inner`, a place the
            // CST never writes.
            if self.lang.tag == "RS"
                && self.is_op(token, b".")
                && toks.get(at_token + 1).is_some_and(|next| next.kind == Kind::Ident && self.raw(next) == b"await")
            {
                at_token += 2;
                continue;
            }

            // `(x as any).async = v`: the cast's type is erased at runtime, so
            // the binding is `x.async`. The type is made of names like any
            // other, so the path took them and named the target
            // `xasany.async` — a name the source never has and the CST never
            // writes. Everything from `as` / `satisfies` to the closing paren
            // of the group it sits in is the type, and none of it is a segment.
            if matches!(self.lang.tag, "TS" | "TSX")
                && token.kind == Kind::Ident
                && matches!(self.text(token).as_str(), "as" | "satisfies")
                && !(at_token > start && self.is_join(&toks[at_token - 1]))
            {
                at_token += 1;
                let mut depth = 0usize;
                while at_token < at {
                    let inner = &toks[at_token];
                    if inner.kind == Kind::Op {
                        match self.raw(inner) {
                            b"(" | b"[" | b"{" => depth += 1,
                            b")" | b"]" | b"}" => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            _ => {}
                        }
                    }
                    at_token += 1;
                }

                continue;
            }
            at_token += 1;
            if token.kind == Kind::Ident {
                let word = self.text(token);
                // `#cache` is the syntactic spelling of the private name
                // `cache`; the CST names the binding, never the sigil, so a
                // private field recorded with its `#` was a var the CST does
                // not have.
                let word = if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
                    word.trim_start_matches('#').to_string()
                } else {
                    word
                };
                let receiver = self.top().receiver.as_str();
                // `this.inner` and `this[key]` are receivers: the CST names them
                // `self.inner` / `self[...]`. A bare `this` is a binding of its
                // own - Rust's `let this = self.project();` binds `this` - and
                // the CST writes `this` there, so mapping it named the target
                // after the receiver instead (000999 line 881).
                let this_is_a_receiver = word == "this"
                    && (self.lang.tag != "RS"
                        || toks
                            .get(at_token)
                            .is_some_and(|next| self.is_op(next, b".") || self.is_op(next, b"[")));
                if this_is_a_receiver || (root && !receiver.is_empty() && word == receiver) {
                    path.push_str("self");
                } else {
                    path.push_str(&word);
                }
                root = false;
            } else if token.kind == Kind::Op && matches!(self.raw(token), b"(" | b")") {
                // A parenthesised receiver contributes its contents, not a dot.
            } else if self.lang.tag == "GO" && self.is_op(token, b"*") {
                // A dereferenced receiver `(*p).x` contributes `p`, not a dot.
            } else if token.kind == Kind::Num {
                // A tuple index is a path segment written as a number:
                // `self.0.value`, not `self..value`.
                path.push_str(&self.text(token));
            } else {
                path.push('.');
            }
        }
        (!path.is_empty() && !(self.lang.tag == "SCALA" && path.bytes().all(|b| b == b'.'))).then_some(path)
    }

    /// `x!.y` / `f()![0]`: a `!` straight after a name or a closing bracket
    /// and straight before `.` or `[`.
    fn is_non_null_assertion(&self, before: &Token, bang: &Token, after: &Token) -> bool {
        self.is_op(bang, b"!")
            && (before.kind == Kind::Ident || self.is_op(before, b")") || self.is_op(before, b"]"))
            && (self.is_op(after, b".") || self.is_op(after, b"["))
            && before.end == bang.start
            && bang.end == after.start
    }

    fn is_join(&self, token: &Token) -> bool {
        // C# `label?.Content = v` is the null-conditional member, the same path
        // as `label.Content`: the CST writes the dotted target and binds nothing.
        // The walk stopped at `?.`, so the target was the bare `Content`.
        token.kind == Kind::Op
            && (self.raw(token) == b"."
                || (self.raw(token) == b"::" && self.lang.tag != "EX")
                || (self.raw(token) == b"->" && !matches!(self.lang.tag, "KT" | "EX"))
                || (self.raw(token) == b"?." && matches!(self.lang.tag, "CS" | "KT")))
    }

    /// True when a parenthesised group's top-level tokens form a path/call chain
    /// rather than an assignment or compound expression like `(a = b).c = d`.
    fn is_receiver_group(&self, inner: &[Token], allow_star: bool) -> bool {
        if inner.is_empty() {
            return false;
        }
        // `((IStore)this).Size = v`: a value that is cast is no path.
        if self.lang.tag == "CS" && self.is_op(&inner[0], b"(") {
            return false;
        }
        // `(await db.get(k)).private = True`: a Python group that calls or
        // holds an operator word is a value without a name.
        if self.lang.tag == "PY"
            && (inner.iter().any(|token| self.is_op(token, b"("))
                || inner.windows(2).any(|pair| pair[0].kind == Kind::Ident && pair[1].kind == Kind::Ident))
        {
            return false;
        }
        let mut i = 0;
        while i < inner.len() {
            let token = &inner[i];
            if token.kind == Kind::Ident || self.is_join(token) {
                i += 1;
            } else if self.lang.tag == "GO" && allow_star && i == 0 && self.is_op(token, b"*") {
                i += 1;
            } else if i > 0 && self.is_op(token, b"<") && matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
                // `(x as Record<string, unknown>).window`: a TypeScript type
                // argument list is one nested unit, and its commas separate
                // type arguments rather than paths. Read as a comparison the
                // group was rejected and the receiver's own name was lost, so
                // the target was the member alone (`.window`). A leading `<`
                // (`(<any>child.bone)._parent`) is an angle-bracket type
                // assertion, not a type argument list; stepping into it pasted
                // the cast type into the path (`.any.child.bone._parent`).
                let mut depth = 0usize;
                while i < inner.len() {
                    if self.is_op(&inner[i], b"<") {
                        depth += 1;
                    } else if self.is_op(&inner[i], b">") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else if self.is_op(&inner[i], b";") {
                        return false;
                    }
                    i += 1;
                }
                if depth != 0 {
                    return false;
                }
                i += 1;
            } else if self.is_op(token, b"(") || self.is_op(token, b"[") {
                let (open, close) = if self.is_op(token, b"(") { (b"(", b")") } else { (b"[", b"]") };
                let mut depth = 0usize;
                while i < inner.len() {
                    if self.is_op(&inner[i], open) {
                        depth += 1;
                    } else if self.is_op(&inner[i], close) {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    i += 1;
                }
                if depth != 0 {
                    return false;
                }
                i += 1;
            } else {
                return false;
            }
        }
        true
    }

    /// The words that introduce a binding, per language. A word is stripped
    /// from a target list only where the language has it as a keyword: in
    /// Python `var, callback = self.untraced.pop()` binds two names, and
    /// stripping `var` there lost the first target. `val` belongs to
    /// Kotlin/Scala alone, so `val[i] = x` in JS stays a subscript assignment.
    fn decl_word(tag: &str, word: &str) -> bool {
        match tag {
            "JS" | "TS" | "JSX" | "TSX" | "GO" | "CS" => {
                matches!(word, "const" | "let" | "var")
            }
            "KT" | "SCALA" => matches!(word, "const" | "val" | "var"),
            "PAS" => matches!(word, "const" | "var"),
            "RS" => matches!(word, "const" | "let" | "mut"),
            "SH" => matches!(word, "local"),
            _ => false,
        }
    }

    /// The declarators of a Go `var`/`const` statement, each reduced to its
    /// binder: `var W int = 1` binds `W`, `const lo, hi = 3, 70` binds both.
    fn go_declarators(&self, targets: &[Token]) -> Option<Vec<Token>> {
        if self.lang.tag != "GO" {
            return None;
        }
        let head = targets.first()?;
        if head.kind != Kind::Ident || !matches!(self.raw(head), b"var" | b"const") {
            return None;
        }
        let inner = &targets[1..];
        let mut picked: Vec<Token> = Vec::new();
        let mut depth = 0i32;
        let mut start = 0usize;
        for (index, token) in inner.iter().enumerate() {
            if token.kind != Kind::Op {
                continue;
            }
            match self.raw(token) {
                b"(" | b"[" | b"{" => depth += 1,
                b")" | b"]" | b"}" => depth -= 1,
                b"," if depth == 0 => {
                    if let Some(name) = inner[start..index].iter().find(|token| token.kind == Kind::Ident) {
                        picked.push(name.clone());
                    }
                    start = index + 1;
                }
                _ => {}
            }
        }
        if let Some(name) = inner[start..].iter().find(|token| token.kind == Kind::Ident) {
            picked.push(name.clone());
        }
        (!picked.is_empty()).then_some(picked)
    }

    fn unpack_targets(&self, toks: &[Token]) -> Option<Vec<String>> {
        let mut inner = toks;
        let class_field = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX");
        while let Some(word) = self.word_at(inner, 0) {
            let declaration = Self::decl_word(self.lang.tag, &word);
            // `static [entityKind] = "x"`: a class-field modifier is not the
            // binding. Stripped, the computed key is the target, which is what
            // the CST names; left in, the lexer named the field `static`.
            let modifier = class_field
                && matches!(
                    word.as_str(),
                    "static" | "public" | "private" | "protected" | "readonly" | "declare" | "abstract" | "override" | "accessor"
                );
            if !declaration && !modifier {
                break;
            }
            inner = &inner[1..];
        }
        let wrapped = inner.first().is_some_and(|t| self.is_op(t, b"(") || self.is_op(t, b"[") || self.is_op(t, b"{"));
        if wrapped {
            let (start, close) = self.group_at(inner, 0)?;
            if close + 1 == inner.len() {
                inner = &inner[start..close];
            }
            // `(a, b), c = xs`: the group is one element of a longer list, not
            // the list itself, so it is split below like any other element.
            // Returning here dropped the whole statement's targets and the
            // fall-through named only the last element.
        } else if !inner.iter().any(|token| self.is_op(token, b",")) {
            return None;
        }
        let mut targets = Vec::new();
        let mut depth = 0i32;
        let mut start = 0;
        // `Dictionary<TKey, Entry> items = new()`: in C# and Java a comma inside a
        // generic type argument list is not a declarator separator.
        let angles = matches!(self.lang.tag, "CS" | "JAVA");
        for (index, token) in inner.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"<" if angles => depth += 1,
                    b">" if angles && depth > 0 => depth -= 1,
                    b">>" if angles && depth > 0 => depth = (depth - 2).max(0),
                    b">>>" if angles && depth > 0 => depth = (depth - 3).max(0),
                    b"," if depth == 0 => {
                        targets.extend(self.unpack_one(&inner[start..index]));
                        start = index + 1;
                    }
                    _ => {}
                }
            }
        }
        targets.extend(self.unpack_one(&inner[start..]));
        Some(targets)
    }

    fn unpack_one(&self, part: &[Token]) -> Vec<String> {
        let mut depth = 0i32;
        let mut cut = part.len();
        for (index, token) in part.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"=" if depth == 0 => {
                        cut = index;
                        break;
                    }
                    _ => {}
                }
            }
        }
        let lhs = &part[..cut];
        // `{ a: b }` binds `b`; `{ a: { b, c } }` unpacks the nested pattern.
        let mut colon = None;
        let mut cdepth = 0i32;
        for (index, token) in lhs.iter().enumerate() {
            if token.kind == Kind::Op {
                match self.raw(token) {
                    b"(" | b"[" | b"{" => cdepth += 1,
                    b")" | b"]" | b"}" => cdepth -= 1,
                    b":" if cdepth == 0 => colon = Some(index),
                    _ => {}
                }
            }
        }
        let target = match colon {
            // In Scala tuple destructuring `(l: NumericRange[T], carry: Int) = ...`,
            // the colon introduces a type annotation on the binder to its left.
            Some(at) if self.lang.tag == "SCALA" => &lhs[..at],
            Some(at) => &lhs[at + 1..],
            None => lhs,
        };
        if target.first().is_some_and(|t| self.is_op(t, b"{") || self.is_op(t, b"[") || self.is_op(t, b"(")) {
            // Only a group that is the whole element is a nested pattern
            // (`(a, b), c = xs`). `(x or y)[k] = v` is a subscript whose
            // receiver is a group; recursing into it never shrank the slice.
            let spans = matches!(self.group_at(target, 0), Some((_, close)) if close + 1 == target.len());
            if spans {
                if let Some(nested) = self.unpack_targets(target) {
                    return nested;
                }
            }
        }
        let bound = self.target_path(target);
        // `{ a = true, b = null }`: a literal default is not a bound name, so
        // the CST keeps neither. `undefined` is an identifier and it does, and
        // so are all three words in Python.
        if self.lang.tag != "PY" && matches!(bound.as_deref(), Some("true" | "false" | "null")) {
            return Vec::new();
        }
        bound.into_iter().collect()
    }

    fn assignment(&mut self, targets: &[Token], value: &[Token], line: u32, augmented: bool) {
        let lhs = targets;
        // `let this: Handle<'a, JsValue> = ..`, `const m: Omit<A, B> = ..`:
        // the annotation is a type, not a target. Left in, its generic
        // argument was a comma at depth 0 and the binding split into three
        // names the CST never writes — and in TypeScript the type's own words
        // (`any`) became the statement's target list.
        let trimmed: Vec<Token>;
        // The declarator list of a C declaration, when the statement is one.
        let c_split: Vec<Token>;
        // A C declaration's comma-separated declarators are separate bindings:
        // `int l, o, m=0;` initialises `m` alone, and the initialiser belongs to
        // the declarator's line rather than the type's. Read as one run, every
        // declaration with more than one declarator gave the assignment every
        // name and the type's line, so musl's own `int l, o, m=0;` and every
        // constant whose type sits on the line above lost its line.
        let mut line = line;
        let mut targets = targets;
        // `std::array<int, 4> bytes = …`, `Table<T>::first = …`: the arguments of
        // a template are types, and the comma between them parts no targets.
        let named: Vec<Token>;
        if self.lang.tag == "CPP" && targets.iter().any(|token| self.is_op(token, b"<") || self.is_op(token, b"::")) {
            let mut plain = self.cpp_plain_names(targets);
            // `bool ::std::flag = …`: the type is not a scope.
            let typed = |token: &Token| crate::expr::c_declaration_word(&self.text(token)) || self.raw(token) == b"bool";
            if let Some(at) = plain.windows(2).rposition(|pair| typed(&pair[0]) && self.is_op(&pair[1], b"::")) {
                plain.drain(..at + 2);
            }
            named = plain;
            targets = &named;
        }
        // `size_t a = 1, b = f(a);`: every declarator has its own value.
        let mut value = value;
        let declares = |pair: &[Token]| pair[1].kind == Kind::Ident && (pair[0].kind == Kind::Ident || matches!(self.raw(&pair[0]), b"*" | b"&"));
        if matches!(self.lang.tag, "CPP" | "OBJC") && !augmented && targets.windows(2).any(declares) {
            let cuts = self.cpp_declarator_cuts(value);
            if let Some(&first) = cuts.first() {
                for (index, &cut) in cuts.iter().enumerate() {
                    let end = cuts.get(index + 1).map_or(value.len(), |&next| next - 1);
                    if value.get(cut + 1).is_some_and(|sign| self.is_op(sign, b"=")) {
                        self.assignment(&value[cut..=cut], &value[cut + 2..end], value[cut].line, false);
                    }
                }
                value = &value[..first - 1];
            }
        }
        if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
            && targets.first().is_some_and(|token| {
                token.kind == Kind::Ident && crate::expr::c_declaration_word(&self.text(token))
            })
        {
            let mut depth = 0i32;
            let mut cut = 0usize;
            for (index, token) in targets.iter().enumerate() {
                if token.kind != Kind::Op {
                    continue;
                }
                match self.raw(token) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"," if depth == 0 => cut = index + 1,
                    _ => {}
                }
            }
            if cut > 0 {
                c_split = targets[cut..].to_vec();
                targets = &c_split;
            }
            if let Some(token) = targets.iter().rev().find(|token| token.kind == Kind::Ident) {
                line = token.line;
            }
        }
        // `var W int = 1`, `const timeout time.Duration = 5s`: Go writes the
        // type between the binder and the `=`, and the path reader named the
        // type (`int`) instead of the binder. The binder is the first name of
        // each declarator.
        let go_decl: Vec<Token>;
        if let Some(names) = self.go_declarators(targets) {
            go_decl = names;
            targets = &go_decl;
        }
        // `implicit val s: Foo[Int, Bar] = ..`: the Scala annotation is a type,
        // and the comma inside its type arguments split the binder from its
        // type, so the statement named the type instead of `s`.
        if self.lang.tag == "SCALA" {
            let mut skip = self.skip_modifiers(targets);
            while targets.get(skip).is_some_and(|t| t.kind == Kind::Ident && matches!(self.raw(t), b"val" | b"var")) {
                skip += 1;
            }
            if skip > 0 {
                targets = &targets[skip..];
            }
        }
        // `a: dict[str, int] = {}`: Python's annotation names no target either.
        // A one-line suite (`if c: x = 1`) was split at its colon before this.
        if matches!(self.lang.tag, "RS" | "TS" | "TSX" | "SCALA" | "PY") {
            if let Some(colon) = self.annotation_colon(targets) {
                trimmed = targets[..colon].to_vec();
                targets = &trimmed;
            }
        }
        targets = &targets[..self.c_declarator_end(targets)];
        let unpacked = self.unpack_targets(targets);
        let weak = augmented || targets.last().is_some_and(|token| self.is_op(token, b"]"));
        let names = match unpacked {
            Some(names) => names,
            None => self.target_path(targets).into_iter().collect(),
        };
        let expr = self.values(value);
        if self.lang.tag == "GO" {
            self.go_target_lhs_calls(lhs);
            if matches!(self.word_at(lhs, 0).as_deref(), Some("var" | "const")) {
                self.go_note_var_decl(lhs);
            }
            for name in &names {
                self.go_note_local(name);
            }
            self.go_value_refs(value, true);
        }
        if names.is_empty() {
            if expr != "0" {
                self.event(&format!("[\"x\",{line},{expr}]"));
            }
            return;
        }
        use std::fmt::Write as _;
        let mut text = String::with_capacity(20 + expr.len() + names.len() * 12);
        let _ = write!(text, "[\"a\",{line},[");
        for (index, name) in names.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            push_string(&mut text, name);
        }
        let _ = write!(text, "],{expr},{}]", u8::from(weak));
        self.event(&text);
    }
}

#[cfg(test)]
mod brace_context_tests {
    use super::parse;

    #[test]
    fn brace_context_keeps_braced_initialiser_one_statement() {
        let go_src = b"package p\nfunc f() []Pair[int, string] {\n    return []Pair[int, string]{\n        {a: 1},\n    }\n}\n";
        let lang = crate::langs::by_content("go", go_src).unwrap();
        let go_facts = parse(go_src, lang);
        let f_sym = go_facts.symbols.iter().find(|sym| sym.key == "f").expect("f symbol");
        assert!(f_sym.events.starts_with("[\"r\",3,") && !f_sym.events.contains("[\"x\","), "expected 1 return event in f, got {:?}", f_sym.events);
    }

    #[test]
    fn cpp_designated_brace_init_targets_declarator() {
        let cpp_src = br#"
struct Fields { bool a; bool b; };
inline constexpr Fields kFlags{
    .a = true,
    .b = false,
};
template <class T>
struct Formatter {
    Parser<T> parser_{.alignment = Align::Right};
};
"#;
        let lang = crate::langs::by_content("hpp", cpp_src).unwrap();
        let facts = parse(cpp_src, lang);
        let events: String = facts.symbols.iter().map(|s| s.events.as_str()).collect();
        assert!(events.contains(r#"["a",3,["kFlags"]"#), "expected kFlags target, got {events}");
        assert!(events.contains(r#"["a",9,["parser_"]"#), "expected parser_ target, got {events}");
        assert!(!events.contains(r#"[".a"]"#) && !events.contains(r#"[".alignment"]"#), "designated field leaked as target: {events}");
    }

    #[test]
    fn tab_or_wrapped_else_never_pops_enclosing_function_or_module() {
        let c_src = b"static void f(int a, int b) {\n    if (a) {\n        if (b) {\n\t    g();\n\t}\n\telse\n\t    a = h();\n    }\n}\nstatic int next_fn(void) {\n    return 1;\n}\n";
        let c_lang = crate::langs::by_content("c", c_src).unwrap();
        let c_facts = parse(c_src, c_lang);
        assert!(c_facts.symbols.iter().any(|s| s.name == "f" && s.end_line == 9));
        assert!(c_facts.symbols.iter().any(|s| s.name == "next_fn"));

        let js_src = b"                    if (a) { b(); }\nelse c();\nfunction after() { return 1; }\n";
        let js_lang = crate::langs::by_content("js", js_src).unwrap();
        let js_facts = parse(js_src, js_lang);
        assert!(js_facts.symbols.iter().any(|s| s.name == "after"));
    }

    #[test]
    fn trailing_c_struct_attributes_emit_no_value_or_call() {
        let c_src = b"struct HFSExtentKey {\n    unsigned char keyLength;\n    unsigned int startBlock;\n} __attribute__((aligned(2), packed));\n";
        let c_lang = crate::langs::by_content("c", c_src).unwrap();
        let c_facts = parse(c_src, c_lang);
        let module = &c_facts.symbols[0];
        assert!(module.calls.is_empty(), "unexpected calls: {:?}", module.calls);
        assert!(!module.events.contains("packed"), "unexpected attribute event: {}", module.events);
    }

    #[test]
    fn shell_command_flag_and_argument_equals_emit_no_assignment() {
        let sh_src = b"xcodebuild -archivePath \"${ARCHIVE_PATH}\" CODE_SIGN_IDENTITY=\"-\"\n${KUBECTL} --kubeconfig=\"${CERT_DIR}/admin.kubeconfig\" logs\n() { echo ok; } &|\nalias k=kubectl\n[[ -z \"$FOO\" ]] && FOO=bar\nlocal BAR=baz\n";
        let sh_lang = crate::langs::by_content("sh", sh_src).unwrap();
        let sh_facts = parse(sh_src, sh_lang);
        let module = &sh_facts.symbols[0];
        assert!(!module.events.contains("CODE_SIGN_IDENTITY"), "unexpected arg target: {}", module.events);
        assert!(!module.events.contains("kubeconfig"), "unexpected flag target: {}", module.events);
        assert!(!module.events.contains("\"k\""), "unexpected alias target after &|: {}", module.events);
        assert!(module.events.contains("\"FOO\""), "expected && assignment target FOO: {}", module.events);
        assert!(module.events.contains("\"BAR\""), "expected local assignment target BAR: {}", module.events);
    }

    #[test]
    fn shell_dynamic_source_emits_no_import() {
        let sh_src = b"source \"${KUBE_ROOT}/hack/lib/init.sh\"\nsource $file\nsource $_brew_prefix/share/chruby/chruby.sh\nsource \"$SCRIPTDIR/make/$bundle\" \"$@\"\nsource \"$(dirname \"$0\")/lib.sh\"\nsource \"/usr/local/share/static.sh\"\nsource ./local.sh\n";
        let sh_lang = crate::langs::by_content("sh", sh_src).unwrap();
        let sh_facts = parse(sh_src, sh_lang);
        assert_eq!(sh_facts.imports.len(), 2, "expected only static imports: {:?}", sh_facts.imports);
        assert!(sh_facts.imports.iter().any(|im| im.module == "/usr/local/share/static.sh"));
        assert!(sh_facts.imports.iter().any(|im| im.module == "..local.sh" || im.module == "./local.sh" || im.module.ends_with("local.sh")));
    }

    #[test]
    fn erlang_capitalised_fun_calls_emit_no_class_var() {
        let erl_src = b"-module(m).\nf(Test, Config) ->\n    Res1 = Test(Config),\n    [\"a\"] = Wcf(\"*\"),\n    Res1.\n";
        let erl_lang = crate::langs::by_content("erl", erl_src).unwrap();
        let erl_facts = parse(erl_src, erl_lang);
        assert!(erl_facts.vars.is_empty(), "unexpected erlang vars: {:?}", erl_facts.vars);
    }

    #[test]
    fn lua_inline_and_semicolon_end_closers_close_control_frames() {
        let lua_src = b"local function f(nn)\n  if nn == 0 then nn = 1; a = b end\nend\nlocal function g(t)\n  if t.red then return t\n  else return t[1] end\nend\nlocal function after()\n  return 1\nend\n";
        let lua_lang = crate::langs::by_content("lua", lua_src).unwrap();
        let lua_facts = parse(lua_src, lua_lang);
        let f = lua_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        let g = lua_facts.symbols.iter().find(|s| s.name == "g").expect("g");
        assert_eq!(f.end_line, 3, "f stayed open: {:?}", f);
        assert_eq!(g.end_line, 7, "g stayed open: {:?}", g);
        assert!(!f.events.contains("\"end\""), "f leaked end: {}", f.events);
        assert!(!g.events.contains("\"end\""), "g leaked end: {}", g.events);
    }

    #[test]
    fn lua_group_led_continuation_with_trailing_end_closes_control_frame() {
        let lua_src = b"local function f(imark, m, vsreg, vreg)
  if (imark == \"I\" and (m == 1 or m == 2)) or
     (m == nil and (vsreg or vreg)) then waction(\"MARK\") end
end
local function after()
  return 1
end
";
        let lua_lang = crate::langs::by_content("lua", lua_src).unwrap();
        let lua_facts = parse(lua_src, lua_lang);
        let f = lua_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        let after = lua_facts.symbols.iter().find(|s| s.name == "after").expect("after");
        assert_eq!(f.end_line, 4, "f stayed open: {:?}", f);
        assert_eq!(after.end_line, 7, "after stayed open: {:?}", after);
        assert!(!f.events.contains("\"end\""), "f leaked end: {}", f.events);
    }

    #[test]
    fn go_else_if_header_opens_block_and_keeps_semicolon() {
        let go_src = b"package p\nfunc f(a, b bool) {\n\tif a {\n\t\tg()\n\t} else if !b {\n\t\th()\n\t} else if err := k(); err != nil {\n\t\tlog(err)\n\t}\n}\n";
        let go_lang = crate::langs::by_content("go", go_src).unwrap();
        let go_facts = parse(go_src, go_lang);
        let f = go_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        assert_eq!(f.end_line, 10, "f frame broken: {:?}", f);
        assert!(
            !f.events.contains("[\"a\",5,[\"err\"]"),
            "else-if init leaked onto prior arm line 5: {}",
            f.events
        );
        assert!(
            f.events.contains("[\"x\",7,"),
            "expected else-if header event on line 7: {}",
            f.events
        );
    }

    #[test]
    fn swift_multiline_if_and_guard_conditions_stay_open() {
        let swift_src = b"func f(a: Int, b: Int?) {\n    guard a == b,\n          let x = b\n    else {\n        return\n    }\n    if a == x,\n       let y = b\n    {\n        g(y)\n    }\n    if a == x,\n       let z = b,\n       a == z\n         && z > 0 {\n        g(z)\n    }\n}\n";
        let swift_lang = crate::langs::by_content("swift", swift_src).unwrap();
        let swift_facts = parse(swift_src, swift_lang);
        let f = swift_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        assert_eq!(f.end_line, 18, "f frame broken: {:?}", f);
        // Each condition, and what it binds, stands before the block it guards.
        let guarded = r#"["a",3,["x"],["n","b"],0],["b"],["e"],["f"],["r",5,0],["j"]"#;
        let own_line = r#"["a",8,["y"],["n","b"],0],["b"],["x",10,["c",0,0,[["n","y"]]]],["j"]"#;
        let last = r#"["x",14,["m",[["n","a"],["n","z"]]]],["b"],["x",16,["c",1,0,[["n","z"]]]],["j"]"#;
        for part in [guarded, own_line, last] {
            assert!(f.events.contains(part), "no {part} in {}", f.events);
        }
    }

    #[test]
    fn scala_headers_lambdas_for_loops_and_symbolic_vals() {
        let src = b"\
@meta.param class defaultArg(arg: Any) extends StaticAnnotation {
  def this() = this(null)
}
sealed abstract class <:<[-From, +To] extends (From => To) {
  def f(x: Int)
    (implicit ord: Ordering[Int]): Int = x
  def g(n: Int): Unit = {
    padding = () => n
    for (j <- 0 until n)
      xs(j) = j
  }
}
val :: = scala.collection.immutable.::
val :+ = scala.collection.:+
";
        let lang = crate::langs::by_content("scala", src).unwrap();
        let facts = parse(src, lang);
        assert!(facts.symbols.iter().any(|s| s.name == "defaultArg" && s.kind == crate::facts::KIND_CLASS));
        assert!(!facts.symbols.iter().any(|s| s.name == "extends"));
        assert!(!facts.symbols.iter().any(|s| s.name == "padding"));
        let g = facts.symbols.iter().find(|s| s.name == "g").expect("g symbol");
        assert!(!g.events.contains("[\"a\",9,[\"n\"]"), "for header must not emit assignment: {}", g.events);
        let root = &facts.symbols[0];
        assert!(!root.events.contains("[\"val\"]") && !root.events.contains("[\"val.\"]"), "symbolic val must not target keyword val: {}", root.events);

        let typed_tuple = b"class C {\n  private val (a: Array[Int], b: Int) = pair\n  def f(): Unit = { q ::= x }\n}\n";
        let tfacts = parse(typed_tuple, lang);
        assert!(tfacts.symbols[0].events.contains("[\"a\",\"b\"]"), "typed tuple must bind left-hand names: {}", tfacts.symbols[0].events);
        let f_sym = tfacts.symbols.iter().find(|s| s.name == "f").expect("f method");
        assert!(f_sym.events.contains("[\"q\"]") && !f_sym.events.contains("[\"q.\"]"), "::= must target q: {}", f_sym.events);
    }

    #[test]
    fn scala_case_after_else_block_closes_control_frame() {
        let scala_src = b"object O {\n  def f(x: Any): Int = x match {\n    case 1 =>\n      if (true) 1\n      else {\n        2\n      }\n    case _ => 3\n  }\n  def after(): Int = 4\n}\n";
        let scala_lang = crate::langs::by_content("scala", scala_src).unwrap();
        let scala_facts = parse(scala_src, scala_lang);
        let f = scala_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        assert_eq!(f.end_line, 9, "f swallowed outer brace: {:?}", f);
        assert!(scala_facts.symbols.iter().any(|s| s.name == "after" && s.line == 10));
    }

    #[test]
    fn typescript_angle_bracket_assertion_target_does_not_paste_type() {
        let ts_src = b"function f(child: any, mat: any) {\n  (<any>child.bone)._parent = 1;\n  (<StandardMaterial>mat).emissiveColor = new Color3(1, 1, 1);\n  (child as Record<string, unknown>).window = 2;\n}\n";
        let ts_lang = crate::langs::by_content("ts", ts_src).unwrap();
        let ts_facts = parse(ts_src, ts_lang);
        let f = ts_facts.symbols.iter().find(|s| s.name == "f").expect("f");
        assert!(f.events.contains("[\"._parent\"]"), "bad target for <any> cast: {}", f.events);
        assert!(!f.events.contains(".any."), "leaked cast type into target: {}", f.events);
        assert!(f.events.contains("[\"child.window\"]"), "broke as Record<K, V> receiver: {}", f.events);
        assert!(
            ts_facts.vars.iter().any(|(t, c)| t == ".emissiveColor" && c == "Color3"),
            "unexpected vars: {:?}",
            ts_facts.vars
        );
    }

    #[test]
    fn c_macro_call_flushes_across_preprocessor_directives() {
        let c_src = b"__MINGW_TYPEDEF_AW(DESKTOPENUMPROC)\n#endif\n#define X \\\n  1\nstatic int x = 1;\n";
        let c_lang = crate::langs::by_content("c", c_src).unwrap();
        let c_facts = parse(c_src, c_lang);
        let top = &c_facts.symbols[0];
        assert!(
            top.events.contains("[\"a\",5,[\"x\"],0,0]"),
            "assignment stamped on macro line instead of line 5: {}",
            top.events
        );
        assert!(
            !top.events.contains("[\"a\",1,[\"x\"]"),
            "macro line swallowed assignment: {}",
            top.events
        );
    }

    #[test]
    fn perl_bareword_use_and_require_stop_before_qw_and_modifiers() {
        let pl_src = b"use vars qw(\n  $a\n  $b\n);\nrequire DBI unless $is_dbi;\nrequire 'meta_notation.pm';\n";
        let pl_lang = crate::langs::by_content("pl", pl_src).unwrap();
        let pl_facts = parse(pl_src, pl_lang);
        assert!(
            pl_facts.imports.iter().any(|im| im.module == "vars" && im.alias == "vars"),
            "missing vars import: {:?}",
            pl_facts.imports
        );
        assert!(
            !pl_facts.imports.iter().any(|im| im.module.contains("qw(")),
            "qw() misread as module: {:?}",
            pl_facts.imports
        );
        assert!(
            pl_facts.imports.iter().any(|im| im.module == "DBI" && im.alias == "DBI"),
            "DBI unless misread: {:?}",
            pl_facts.imports
        );
        assert!(
            pl_facts.imports.iter().any(|im| im.module == "meta_notation.pm"),
            "quoted require lost: {:?}",
            pl_facts.imports
        );
    }

    #[test]
    fn c_top_level_macro_statements_flush_across_blanks_and_directives() {
        let c_src = b"COMPILER_WARNING_PUSH\n#if 1\nCOMPILER_WARNING_IGNORED(x)\n#endif\nstatic const double a = 1;\n\n_LIBCPP_BEGIN_NAMESPACE_STD\n\nstatic const int b = 2;\n\nPHPAPI ZEND_DECLARE_MODULE_GLOBALS(pcre)\n#ifdef X\nstatic int c = 3;\n#endif\n\nhidden_proto (foo)\n\n#else\nstatic int d = 4;\n#endif\n\nlibm_alias_finite (f1, f2)\n\nstatic const double e = 5;\n";
        let c_lang = crate::langs::by_content("c", c_src).unwrap();
        let c_facts = parse(c_src, c_lang);
        let top = c_facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(top.events.contains("[\"a\",5,[\"a\"]"), "a shifted: {}", top.events);
        assert!(top.events.contains("[\"a\",9,[\"b\"]"), "b shifted: {}", top.events);
        assert!(top.events.contains("[\"a\",13,[\"c\"]"), "c shifted: {}", top.events);
        assert!(top.events.contains("[\"a\",19,[\"d\"]"), "d shifted: {}", top.events);
        assert!(top.events.contains("[\"a\",24,[\"e\"]"), "e shifted: {}", top.events);
    }

    /// The callees OCaml `source` calls, with their lines.
    fn ml_calls(source: &str) -> Vec<(String, u32)> {
        let facts = parse(source.as_bytes(), crate::langs::by_content("ml", source.as_bytes()).unwrap());
        facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| (call.path.clone(), call.line))).collect()
    }

    #[test]
    fn ocaml_heads_types_and_arguments_call_nothing() {
        let call = |name: &str, line| (name.to_string(), line);
        assert_eq!(ml_calls("let f x (y, z) = g x (h y)\n"), [call("g", 1), call("h", 1)]);
        assert_eq!(ml_calls("let f x =\n  let g (a : int) b = a in\n  k (fun s t -> s) x\n"), [call("k", 3)]);
        assert_eq!(ml_calls("let f a = if g a then (b) else c\n"), [call("g", 1)]);
        assert_eq!(ml_calls("external f : 'a list -> int = \"f\"\n"), []);
        assert_eq!(ml_calls("let f x = g x [@@deprecated \"no\"]\n"), [call("g", 1)]);
    }

    #[test]
    fn an_ocaml_application_runs_over_lines() {
        let source = "let f a b =\n  g a\n    b;\n  h b\n";
        assert_eq!(ml_calls(source), [("g".to_string(), 2), ("h".to_string(), 4)]);
    }

    #[test]
    fn an_ocaml_definition_is_named_past_its_attribute_and_annotation() {
        let source = "let[@inline] rec fast x = slow x\nlet rec poly :\n  type a. a -> a = fun x -> x\n";
        let facts = parse(source.as_bytes(), crate::langs::by_content("ml", source.as_bytes()).unwrap());
        let names: Vec<&str> = facts.symbols.iter().map(|symbol| symbol.name.as_str()).filter(|name| !name.is_empty()).collect();
        assert_eq!(names, ["fast", "poly"]);
    }

    #[test]
    fn an_ocaml_and_defines_what_its_item_defines() {
        let source = "let f x = x\nand g y =\n  let z = y in z\ntype t = int\nand u = t\nlet () = f 1\n";
        let facts = parse(source.as_bytes(), crate::langs::by_content("ml", source.as_bytes()).unwrap());
        let names: Vec<&str> = facts.symbols.iter().map(|symbol| symbol.name.as_str()).filter(|name| !name.is_empty()).collect();
        assert_eq!(names, ["f", "g"]);
    }

    #[test]
    fn an_ocaml_comparison_assigns_nothing() {
        let events = |source: &str| {
            let facts = parse(source.as_bytes(), crate::langs::by_content("ml", source.as_bytes()).unwrap());
            facts.symbols.iter().map(|symbol| symbol.events.clone()).collect::<String>()
        };
        assert!(!events("let f a b =\n  g a;\n  a = b\n").contains("[\"a\""));
        assert!(!events("let f a b =\n  g a;\n  a >>= b\n").contains("[\"a\""));
        assert!(events("let f a b =\n  g a;\n  a.x <- b\n").contains("[\"a\",3,[\"a.x\"]"));
        assert!(events("let f a =\n  g a;\n  a >>= fun b ->\n  a.x <- b\n").contains("[\"a\",4,[\"a.x\"]"));
    }

    #[test]
    fn sql_comparisons_and_distance_ops_assign_nothing() {
        let events = |source: &str| {
            let facts = parse(source.as_bytes(), crate::langs::by_content("sql", source.as_bytes()).unwrap());
            facts.symbols.iter().map(|symbol| symbol.events.clone()).collect::<String>()
        };
        assert!(!events("SELECT a, b FROM t WHERE c = 1;\n").contains("[\"a\""));
        assert!(!events("SELECT a FROM t ORDER BY f1 <-> '0,1';\n").contains("[\"a\""));
        assert!(!events("SELECT a FROM t GROUP BY a HAVING a *= 1;\n").contains("[\"a\""));
        assert!(events("UPDATE t SET x = 1 WHERE y = 2;\n").contains("[\"a\",1,[\"x\"]"));
        assert!(events("SET enable_seqscan = off;\n").contains("[\"a\",1,[\"enable_seqscan\"]"));
        assert!(events("CREATE FUNCTION f() RETURNS void AS $$\nBEGIN\n  x := 1;\nEND $$;\n").contains("[\"a\",3,[\"x\"]"));
        let drop_src = "CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; END $$;\nDROP FUNCTION f();\nALTER FUNCTION f() IMMUTABLE;\nSELECT 2;\n";
        let facts = parse(drop_src.as_bytes(), crate::langs::by_content("sql", drop_src.as_bytes()).unwrap());
        let fn_lines: Vec<(&str, u32)> = facts.symbols.iter().filter(|s| !s.name.is_empty()).map(|s| (s.name.as_str(), s.line)).collect();
        assert_eq!(fn_lines, [("f", 1)]);
    }

    #[test]
    fn elixir_and_continuation_keeps_for_param_in_if_condition() {
        let ex_src = b"defmodule M do\n  defexception left: @v, context: :==\n  @doc \"hi\"\n  def check(for, env) do\n    if for != Any and\n         for not in env.mods do\n      :warn\n    end\n    :ok\n  end\n  def next_fn do\n    :done\n  end\nend\n";
        let ex_lang = crate::langs::by_content("ex", ex_src).unwrap();
        let ex_facts = parse(ex_src, ex_lang);
        let top = ex_facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(
            !top.events.contains("[\"a\",2,"),
            "operator atom :== misread as assignment: {}",
            top.events
        );
        assert!(
            top.events.contains("[\"x\",3,"),
            "operator atom :== merged next line: {}",
            top.events
        );
        let check = ex_facts.symbols.iter().find(|s| s.name == "check").expect("check");
        assert_eq!(check.end_line, 10, "check frame leaked past end: {:?}", check);
        assert!(ex_facts.symbols.iter().any(|s| s.name == "next_fn" && s.line == 11));
    }

    #[test]
    fn dart_metadata_annotations_end_at_newline_and_preserve_decl_lines() {
        let dart_src = b"class Platform {\n  @pragma(\"vm:platform-const\")\n  @pragma(\"vm:shared\")\n  static final operatingSystem = _Platform.operatingSystem;\n\n  @Deprecated(\n    'Use newName instead.',\n  )\n  final int oldName = 1;\n}\n@patch\nextension Ext on Object {\n  int get v => 1;\n}\n";
        let dart_lang = crate::langs::by_content("dart", dart_src).unwrap();
        let facts = parse(dart_src, dart_lang);
        let top = facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(
            top.events.contains("[\"a\",4,[\"operatingSystem\"]"),
            "operatingSystem should stamp on line 4, not line 2: {}",
            top.events
        );
        assert!(
            top.events.contains("[\"a\",9,[\"oldName\"]"),
            "oldName should stamp on line 9, not line 6: {}",
            top.events
        );
        assert!(
            facts.symbols.iter().any(|s| s.name == "Ext" && s.line == 12),
            "extension Ext should be recognized past @patch: {:?}",
            facts.symbols.iter().map(|s| (&s.name, s.line)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn dart_ctor_initializers_extensions_and_generators_open_blocks() {
        let dart_src = b"class C {\n  C(int x) : _x = x {\n    bodyCall(x);\n  }\n  Iterable<int> gen() sync* {\n    yield 1;\n  }\n}\nextension E on Object? {\n  int get v => 1;\n}\nextension F<T> on Iterable<Future<T>> {\n  int get w => 2;\n}\n";
        let dart_lang = crate::langs::by_content("dart", dart_src).unwrap();
        let facts = parse(dart_src, dart_lang);
        let top = facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(
            !top.events.contains("[\"a\",2,"),
            "ctor body should open a block rather than folding into header: {}",
            top.events
        );
        assert!(facts.symbols.iter().any(|s| s.name == "E" && s.line == 9));
        assert!(facts.symbols.iter().any(|s| s.name == "F" && s.line == 12));
        assert!(facts.symbols.iter().any(|s| s.name == "gen" && s.line == 5));
    }

    #[test]
    fn pascal_uses_in_hint_and_parameterless_function_return_type() {
        let src = b"program Demo;\nuses\n  Vcl.Forms,\n  mfcMain in 'mfcMain.pas' {Form1};\nfunction TList.GetCurrent: T;\nbegin\n  Result := T(1);\nend;\n";
        let lang = crate::langs::by_content("pas", src).unwrap();
        let facts = parse(src, lang);
        assert!(
            facts.imports.iter().any(|i| i.module == "vcl.forms" && i.alias == "forms"),
            "missing vcl.forms import: {:?}",
            facts.imports
        );
        assert!(
            facts.imports.iter().any(|i| i.module == "mfcmain" && i.alias == "mfcmain"),
            "missing mfcmain import: {:?}",
            facts.imports
        );
        assert!(
            !facts.imports.iter().any(|i| i.module.contains("mfcMain.pas") || i.alias == "in"),
            "Pascal `in 'file.pas'` hint must not emit a string import: {:?}",
            facts.imports
        );
        assert!(
            facts.symbols.iter().any(|s| s.name == "getcurrent" && s.owner == "tlist"),
            "parameterless Pascal function should name `getcurrent`, not return type `t`: {:?}",
            facts.symbols.iter().map(|s| (&s.name, &s.owner)).collect::<Vec<_>>()
        );
        assert!(
            !facts.symbols.iter().any(|s| s.name == "t"),
            "return type `T` must not be recorded as the function symbol"
        );
    }

    #[test]
    fn pascal_trailing_end_class_operator_and_until_condition() {
        let src = b"implementation\nclass operator TItem. = (a, b: TItem): Boolean;\nbegin\n  Result := False;\nend;\nfunction LE(a, b: Double): Boolean; begin LE := a <= b end;\nprocedure After;\nbegin\n  repeat\n    Inc(x);\n  until ((x - 1) mod step) = 0;\nend;\n";
        let lang = crate::langs::by_content("pas", src).unwrap();
        let facts = parse(src, lang);
        let top = facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(
            !top.events.contains(r#"["a",1,"#) && !top.events.contains(r#"["a",2,"#),
            "class operator header must not emit assignment: {}",
            top.events
        );
        let le = facts.symbols.iter().find(|s| s.name == "le").expect("le");
        assert!(
            !le.events.contains("inc"),
            "trailing `end` must close `LE` before `After`: {}",
            le.events
        );
        let after = facts.symbols.iter().find(|s| s.name == "after").expect("after");
        assert!(
            !after.events.contains(r#"["a",11,["step"]"#),
            "`until ((...) mod step) = 0` must not assign to `step`: {}",
            after.events
        );
    }

    #[test]
    fn tcl_array_element_before_brace_is_not_a_c_style_function() {
        let src = b"proc Body {} {\n    html::tag* div class $config(class.main) {\n        puts ok\n    }\n}\n";
        let lang = crate::langs::by_content("tcl", src).unwrap();
        let facts = parse(src, lang);
        assert!(
            facts.symbols.iter().any(|s| s.name == "Body"),
            "expected proc Body: {:?}",
            facts.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        assert!(
            !facts.symbols.iter().any(|s| s.name == "config"),
            "Tcl `$config(class.main) {{` must not invent a C-style function symbol: {:?}",
            facts.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn fsharp_module_or_type_header_does_not_steal_nested_let_as_function() {
        let src = b"module Intermediate =\n    let CONTINUE: HttpHandler = setStatusCode 100 >=> setBody [||]\n    let [<Literal>] ULong = 1\n";
        let lang = crate::langs::by_content("fs", src).unwrap();
        let facts = parse(src, lang);
        assert!(
            !facts.symbols.iter().any(|s| s.name == "HttpHandler"),
            "F# typed let after module header must not invent type symbol HttpHandler: {:?}",
            facts.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        let top = facts.symbols.iter().find(|s| s.name.is_empty()).expect("top");
        assert!(
            top.events.contains(r#"["a",3,["ULong"]"#) && !top.events.contains("letULong"),
            "F# `let [<Literal>] ULong = 1` must target `ULong`, not `letULong`: {}",
            top.events
        );
    }

    #[test]
    fn cpp_unbraced_else_call_closes_control_frame_before_next_override_method() {
        let src = b"class V {\n    void visit(TypeSArray *t) override\n    {\n        if (t->dim)\n        {\n            t->next->accept(this);\n        }\n        else\n            assert(0);\n    }\n    void visit(TypeVector *t) override\n    {\n        t->elementType()->accept(this);\n    }\n};\n";
        let lang = crate::langs::by_content("cc", src).unwrap();
        let facts = parse(src, lang);
        let visits: Vec<u32> = facts
            .symbols
            .iter()
            .filter(|s| s.name == "visit" && s.kind == crate::parser::KIND_FUNCTION)
            .map(|s| s.line)
            .collect();
        assert_eq!(visits, vec![3, 12], "expected both visit overrides as methods: {visits:?}");
        assert!(
            facts.symbols.iter().all(|s| !s.calls.iter().any(|c| c.path == "visit" && c.line == 11)),
            "second visit override header must not be misread as a call inside the first visit"
        );
    }
}
