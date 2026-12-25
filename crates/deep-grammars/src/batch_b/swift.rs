//! Swift through `grammar!`: one of Field 6's four languages (Ruby, PHP, Swift,
//! Scala).
//!
//! Swift is brace-delimited and has no statement terminator, so no layout rule
//! is needed: a line break is whitespace and a block ends at its `}`. Node
//! names follow Tree-sitter's Swift where that costs nothing; the tree is not
//! the same tree.
//!
//! What the DSL covers here:
//!
//! - **Declarations carry modifiers and attributes.** `@MainActor public final
//!   class`, `static func` and `private var` share a prefix, so each
//!   declaration alternative is entered through `&([declaration_modifiers]
//!   "keyword")`, the same answer Java's grammar uses.
//! - **`let`/`var` are declarations anywhere.** A local binding and a stored
//!   property are the same rule, because Swift makes them the same construct;
//!   the node is `property_declaration` in both places.
//! - **Closures are the weakest postfix row.** `foo { ... }` is a trailing
//!   closure, and the row sits below assignment so that a statement's
//!   expression takes it while an `if`/`while` condition, entered at
//!   `_expression@assign`, does not: that is what keeps `if x { ... }` a
//!   statement and its body rather than a call.
//! - **Optional chaining is one token.** `a?.b` lexes `?.`, so the ternary `?`
//!   row never sees it.
//! - **`>` before `>` is `GT_JOINED`**, as in the Rust, JavaScript and Java
//!   grammars, so `Foo<Bar<Baz>>` closes two type lists and `a >> b` is
//!   `GT_JOINED ">"`.
//! - **Strings are single tokens.** A string's `\(...)` interpolation is
//!   scanned with its parentheses and inner strings balanced and stays opaque;
//!   a multi-line string and a raw string are one token each.
//!
//! What the DSL cannot express, and how it is handled here instead:
//!
//! - **A string's interpolation is a mode switch.** `\(` returns to code and
//!   the matching `)` returns to the string; the DSL's one-function-per-token
//!   lexer has no mode stack, so the step lexer scans the whole literal and the
//!   fields stay unparsed. This is why `interpolation` is not a node.
//! - **Custom operators cannot be enumerated.** Swift lets a program declare
//!   any operator; a grammar cannot, so this one takes the fixed set the
//!   standard library uses (`+ - * / % == != < > <= >= && || ?? ... ..< =~`)
//!   and every augmentation of `=`. A file that declares its own operator
//!   lexes it as `UNKNOWN`.
//! - **Automatic semicolon insertion does not exist here.** A line break is
//!   whitespace, so `x = 1` followed by `y = 2` is two statements only because
//!   a second expression cannot continue the first without an operator. A file
//!   relying on a following line that begins with an operator (Swift allows
//!   neither) would parse differently; real Swift does not.
//! - **The type grammar is shallow.** `some`/`any`/`inout`, optionals,
//!   generics, tuples, dictionaries, arrays and function arrows are types;
//!   `where` constraints are parsed as types too. Opaque `some P & Q` and
//!   protocol compositions are not modelled.
//! - **A binding's initialiser and a condition's are different rules.** A
//!   `let` in a condition stops before the block (`if let x = foo {`), so its
//!   initialiser enters the expression table above the trailing-closure row;
//!   a stored property's initialiser takes the whole table, which is what lets
//!   `let doubled = numbers.map { ... }` keep its closure.
//! - **A decision sees three tokens.** Declarations sharing a modifier prefix
//!   and a closure's `(x: Int) in` head both need more, so they use `&(...)`
//!   predicates.
//! - **One kind per rule**, so `class`, `struct`, `enum`, `protocol`,
//!   `extension` and `actor` are six rules.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { SWIFT {
    name = "swift";
    lex = lex;

    /// A string's `\(...)` field is code again. `STRING_BODY` is the literal's
    /// text frame; `INTERPOLATION` is pushed by the field's `\(` and popped by
    /// the `)` that matches it at the field's own bracket depth, so a call
    /// written in a field is an ordinary `call_expression` in the tree.
    modes {
        STRING_BODY = lex_string_text,
        INTERPOLATION = lex_interpolation,
    }
    switch STRING_START => push STRING_BODY;
    switch STRING_END => pop;
    switch STRING_BAD => pop;
    switch INTERP_OPEN => push INTERPOLATION;
    switch INTERP_CLOSE => pop;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        NUMBER = "integer",
        FLOAT = "float",
        STRING = "string",
        /// A string or raw string with no end.
        BAD_LITERAL = "bad_literal" bad,
        /// The opening quote (and `#`s) of a literal that has a field.
        STRING_START = "string_start",
        /// The literal's text between fields.
        STRING_TEXT = "string_text",
        /// The closing quote (and `#`s) of a literal with a field.
        STRING_END = "string_end",
        /// A literal that cannot close: its frame pops and the parser reports it.
        STRING_BAD = "bad_string" bad,
        /// `\(` (or `\#(` in a raw string): code again until the matching `)`.
        INTERP_OPEN = "interpolation_open" open interpolation,
        /// The `)` that matches an interpolation's `(`.
        INTERP_CLOSE = "interpolation_close" close interpolation,

        KW_ACTOR = "actor",
        KW_ANY = "any",
        KW_AS = "as",
        KW_ASYNC = "async",
        KW_ASSOCIATEDTYPE = "associatedtype",
        KW_AWAIT = "await",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CLASS = "class",
        KW_CONTINUE = "continue",
        KW_DEFAULT = "default",
        KW_DEFER = "defer",
        /// Build-configuration lines: `#if os(Linux) && $Embedded`.
        KW_HASH_IF = "#if",
        KW_HASH_ELSEIF = "#elseif",
        KW_HASH_ELSE = "#else",
        KW_HASH_ENDIF = "#endif",
        KW_DEINIT = "deinit",
        KW_DO = "do",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXTENSION = "extension",
        KW_FALSE = "false",
