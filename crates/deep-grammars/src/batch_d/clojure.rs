//! Clojure: forms, the special forms a scanner needs to see, and the literal
//! shapes (lists, vectors, maps, atoms, quoted forms).
//!
//! Clojure is data: `(f x)` is a list whose first element happens to be a
//! symbol. A scanner still wants `defn`, `def`, `defmacro` and `ns` as
//! definitions, so those names are keyword tokens and a list that starts with
//! one is a `definition_form` or `ns_form` rather than an anonymous `list`.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **A special form is special only in head position.** `(defn f [] ...)` is a
//!   `definition_form`, but `'defn`, `[ns]` and `(f defn)` are ordinary symbols.
//! - **Reader macros** `#'`, `@`, `^`, `~`, `` ` `` are not modelled; `'` (quote)
//!   and `#` (a dispatch prefix kept with its form) are.
//! - **Anonymous function literals** (`#(...)`) and **sets** (`#{...}`) are
//!   a `hash_form` over a list or a map, not a call or a set: the names inside
//!   are read, the collection kind is not.
//! - **Metadata** (`^:private`, `^{:doc "..."}`) is an annotation kept next
//!   to the form it decorates, not attached to it.
//! - **Reader conditionals** (`#?(...)`) are not modelled.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { CLOJURE {
    name = "clojure";
    lex = lex_clojure;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        QUOTE = "'",
        TILDE = "~",
        TILDE_AT = "~@",
        AT = "@",
        BACKTICK = "`",
        HASH_PREFIX = "#",
        META = "^",
        SYMBOL = "symbol",
        KEYWORD = "keyword",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        CHAR = "char_literal",

        KW_NS = "ns",
        KW_DEF = "def",
        KW_DEFN = "defn",
        KW_DEFN_PRIVATE = "defn-",
        KW_DEFMACRO = "defmacro",
        KW_NIL = "nil",
        KW_TRUE = "true",
        KW_FALSE = "false",
    }

    program: _form*,

    _form: ns_form | definition_form | quoted_form | hash_form | reader_form | meta_form | list | vector | map | atom,

    // Syntax-quoted macros write `(def ~name ...)` or `(defn ~(symbol ...) ...)`,
    // so the name slot after metadata may be either a symbol or a reader form.
    ns_form: "(" "ns" meta_form* _def_name _form* ")",
    definition_form: "(" definition_head meta_form* _def_name _form* ")",
    _def_name: SYMBOL | reader_form,
    definition_head: "def" | "defn" | "defn-" | "defmacro",

    // `^:private (defn ...)`, `(defn ^String name ...)`, `[^long x]`: the
    // metadata belongs to the form after it, so it is one annotation kept
    // beside the form it decorates (the name stays the definition's own child).
    meta_form: "^" _form,

    quoted_form: "'" _form,
    hash_form: "#" _form,
    reader_form: reader_prefix _form,
    reader_prefix: "~" | "~@" | "@" | "`",

    list: "(" _form* ")",
    vector: "[" _form* "]",
    map: "{" _form* "}",

    atom: SYMBOL | KEYWORD | NUMBER | STRING | CHAR | "nil" | "true" | "false",
} }

pub fn lex_clojure(c: &mut Cursor) -> Kind {
    use crate::deep::syntax::{COMMENT, UNKNOWN, WHITESPACE};
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b',' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b',' | b'\x0c'));
            WHITESPACE
        }
        b';' => { lex::line_comment(c); COMMENT }
        // A Clojure docstring is an ordinary string that carries raw newlines,
        // and its prose quotes forms that are text, not code: read to the
        // closing quote whatever lines it spans, as the one-pass lexer does.
        b'"' => {
            c.bump();
            if c.quoted(b'"', false) { STRING } else { BAD_STRING }
        }
        b'\\' => {
            // `\(`, `\"`, `\;` and `\ ` are one-character literals: the character
            // after the backslash is taken whatever it is, then the rest of a
            // named literal (`\newline`, `\u0041`) is read as a word.
            c.bump();
            if c.at_end() {
                BAD_STRING
            } else {
                c.bump_char();
                c.eat_while(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b';'));
                CHAR
            }
        }
        b'#' => { c.bump(); HASH_PREFIX }
        b'\'' => { c.bump(); QUOTE }
        b'~' if c.peek_at(1) == b'@' => { c.bump_n(2); TILDE_AT }
        b'~' => { c.bump(); TILDE }
        b'@' => { c.bump(); AT }
        b'^' => { c.bump(); META }
        b'`' => { c.bump(); BACKTICK }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b':' => {
            c.bump();
            c.eat_while(symbol_byte);
            KEYWORD
        }
        b'0'..=b'9' => { lex::number(c); NUMBER }
        b'-' if c.peek_at(1).is_ascii_digit() => { c.bump(); lex::number(c); NUMBER }
        b'+' if c.peek_at(1).is_ascii_digit() => { c.bump(); lex::number(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'*' | b'!' | b'?' | b'<' | b'>' | b'=' | b'/' | b'&' | b'%' | b'|' | b'+' | b'-' | b'.' => {
            let start = c.rest();
            let length = c.eat_while(symbol_byte);
            let text = &start[..length];
            // `defn` is the head of a definition only right after `(`; a local
            // named `ns` (`(fn [ns] ...)`), a quoted `'defn` or a map key is an
            // ordinary symbol, and reading it as the special form turned the
            // whole following form into an error.
            let head = c.previous() == LPAREN;
            match text {
                b"ns" if head => KW_NS,
                b"def" if head => KW_DEF,
                b"defn" if head => KW_DEFN,
                b"defn-" if head => KW_DEFN_PRIVATE,
                b"defmacro" if head => KW_DEFMACRO,
                b"nil" => KW_NIL,
                b"true" => KW_TRUE,
                b"false" => KW_FALSE,
                _ => SYMBOL,
            }
        }
        _ => UNKNOWN,
    }
}

// `'` is a non-terminating macro character in Clojure's reader: a leading `'`
// quotes the next form, while an interior or trailing `'` is part of the symbol
// or keyword (`in'`, `name'`, `form'`).
fn symbol_byte(byte: u8) -> bool {
    !byte.is_ascii_whitespace()
        && !matches!(byte, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b';' | b'`' | b'~' | b'@' | b'^' | b',')
}
