//! Nim: `import`/`include`, `type`/`const`/`var`/`let` sections, `proc`,
//! `func`, `method`, `iterator`, `template`, `macro` and `converter`
//! definitions, the `object`/`enum`/`tuple` type bodies, and the statements and
//! expressions a security scanner looks at.
//!
//! Nim is indentation-scoped, so the grammar uses the runtime's layout pass
//! (`layout = NEWLINE INDENT DEDENT`, the same machinery Python uses): the
//! lexer emits one `NEWLINE` per physical line and the runtime infers `INDENT`
//! and `DEDENT` from the columns, so `suite: NEWLINE INDENT _statement* DEDENT`
//! is a block and an inline `if x: y` is `_expression NEWLINE`.
//!
//! # What is modelled
//!
//! - **Imports.** `import std/[a, b]`, `from os import getEnv`, `include`,
//!   `export`.
//! - **Declarations.** `type` with `object` (and `ref object of Base`),
//!   `enum`, `tuple`, `distinct` and aliases; `const`/`var`/`let` sections,
//!   inline or indented, with export `*` markers and types.
//! - **Routines.** `proc`, `func`, `method`, `iterator`, `template`, `macro`,
//!   `converter`: generic parameters, parameters with defaults, a return type,
//!   a pragma and an inline or indented body.
//! - **Statements.** `if`/`elif`/`else`, `when`, `case`/`of`/`else`, `while`,
//!   `for ... in`, `try`/`except`/`finally`, `block`, `defer`, `discard`,
//!   `raise`, `return`, `yield`, `break`, `continue`, and command calls.
//! - **Expressions.** One precedence table with Nim's word operators (`and`,
//!   `or`, `not`, `div`, `mod`, `shl`, `shr`, `xor`, `in`, `notin`, `is`,
//!   `isnot`, `of`) and its punctuation ones; calls, indexing and field access.
//! - **The lexer** knows `#` and nested `#[ ]#` comments, `"..."`, `"""..."""`
//!   and `r"..."`, characters, `0x`/`0b`/`0o` numbers with `_`, `{.pragma.}` as
//!   one token, and backtick-quoted identifiers.
//!
//! # What is missing, named here rather than accepted silently
//!
//! - **`if`/`case` as expressions.** `let x = if c: a else: b` is not an
//!   expression here; the assignment stops at `if`.
//! - **Generic instantiation in an expression** (`foo[int](1)`) reads the `[`
//!   as indexing, so the call is not a call node.
//! - **`do` blocks and `async` macros** are not modelled; `->`/`=>` are only
//!   tokens in a type position.
//! - **Pragma contents are opaque.** `{.inline, raises: [].}` is one token, so
//!   the pragma's name is not a node.
//! - **Operator definitions** (`proc `+`(a, b: T)`) parse only through the
//!   backtick identifier, not as a named routine.

use super::super::batch_d::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { NIM {
    name = "nim";
    lex = lex;
    layout = NEWLINE INDENT DEDENT;

    tokens {
        NEWLINE = "newline",
        INDENT = "indent" open block,
        DEDENT = "dedent" close block,

        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,

        IDENT = "identifier",
        BACKTICK_IDENT = "operator_name",
        NUMBER = "number",
        STRING = "string",
        CHAR = "char",
        PRAGMA = "pragma",
        BAD_LITERAL = "bad_literal" bad,

        KW_ADDR = "addr",
        KW_AND = "and",
        KW_AS = "as",
        KW_ASM = "asm",
        KW_BIND = "bind",
        KW_BLOCK = "block",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CAST = "cast",
        KW_CONCEPT = "concept",
        KW_CONST = "const",
        KW_CONTINUE = "continue",
        KW_CONVERTER = "converter",
        KW_DEFER = "defer",
        KW_DISCARD = "discard",
        KW_DISTINCT = "distinct",
        KW_DIV = "div",
        KW_DO = "do",
        KW_ELIF = "elif",
        KW_ELSE = "else",
        KW_END = "end",
        KW_ENUM = "enum",
        KW_EXCEPT = "except",
        KW_EXPORT = "export",
        KW_FINALLY = "finally",
        KW_FOR = "for",
        KW_FROM = "from",
        KW_FUNC = "func",
        KW_GENERIC = "generic",
        KW_IF = "if",
        KW_IMPORT = "import",
        KW_IN = "in",
        KW_INCLUDE = "include",
        KW_INTERFACE = "interface",
        KW_IS = "is",
        KW_ISNOT = "isnot",
        KW_ITERATOR = "iterator",
        KW_LET = "let",
        KW_MACRO = "macro",
        KW_METHOD = "method",
        KW_MIXIN = "mixin",
        KW_MOD = "mod",
        KW_NIL = "nil",
        KW_NOT = "not",
        KW_NOTIN = "notin",
        KW_OBJECT = "object",
        KW_OF = "of",
        KW_OR = "or",
        KW_OUT = "out",
        KW_PROC = "proc",
        KW_PTR = "ptr",
        KW_RAISE = "raise",
        KW_REF = "ref",
        KW_RETURN = "return",
        KW_SHL = "shl",
        KW_SHR = "shr",
        KW_STATIC = "static",
        KW_TEMPLATE = "template",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_TRY = "try",
        KW_TUPLE = "tuple",
        KW_TYPE = "type",
        KW_USING = "using",
        KW_VAR = "var",
        KW_WHEN = "when",
        KW_WHILE = "while",
        KW_WITH = "with",
        KW_XOR = "xor",
        KW_YIELD = "yield",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        DOTDOT = "..",
        COLON = ":",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        TILDE = "~",
        BANG = "!",
        DOLLAR = "$",
        AT = "@",
        QUESTION = "?",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        AMP_EQ = "&=",
        PIPE_EQ = "|=",
        CARET_EQ = "^=",
        COLON_EQ = ":=",
        ARROW = "->",
        FATARROW = "=>",
    }
