//! Erlang: forms (attributes and functions, each ending with `.`), function
//! clauses (separated by `;`), and expressions (separated by `,`).
//!
//! Erlang's punctuation does the work a line-based language does with layout:
//! `.` ends a form, `;` ends a clause, `,` separates expressions, and `end`
//! closes `case`/`if`/`receive`/`fun`/`begin`. That makes every body a plain
//! repetition with an explicit terminator, so the grammar needs no lookahead
//! tricks.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Records (`#rec{field = V}`)** and **binaries (`<<A:8>>`)** are not
//!   modelled; a `#` or `<<` is an error where it stands.
//! - **`fun` clauses and `receive`** are modelled as keyword expressions with a
//!   clause list, without the message patterns.
//! - **A guard sequence** is a `;`-separated list inside a clause head, not a
//!   guard node.
//! - **Bit syntax inside a binary** is not modelled at all.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { ERLANG {
    name = "erlang";
    lex = lex_erlang;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        BIN_OPEN = "<<" open bins,
        BIN_CLOSE = ">>" close bins,
        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        ELLIPSIS = "...",
        RANGE = "..",
        COLON = ":",
        ARROW = "->",
        PIPE = "|",
        LIST_SEP = "||",
        ASSIGN = "=",
        ASSOC = "=>",
        UPDATE = ":=",
        DOUBLE_COLON = "::",
        GENERATOR = "<-",
        EQ = "==",
        EXACTLY = "=:=",
        NE = "/=",
        NOT_EXACTLY = "=/=",
        LE = "=<",
        LT = "<",
        GE = ">=",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        DIV = "div",
        REM = "rem",
        AND = "and",
        OR = "or",
        BAND = "band",
        BOR = "bor",
        BXOR = "bxor",
        BSL = "bsl",
        BSR = "bsr",
        NOT = "not",
        PLUS_PLUS = "++",
        MINUS_MINUS = "--",
        SEND = "!",
        HASH = "#",
        QUESTION = "?",
        ATOM = "atom",
        NAME = "name",
        VARIABLE = "variable",
        QUOTED_ATOM = "quoted_atom",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        CHAR = "char",
        ZIPPED = "&&",
        MATCH_OP = "?=",

        KW_MODULE = "module",
        KW_EXPORT = "export",
        KW_IMPORT = "import",
        KW_BEHAVIOUR = "behaviour",
        KW_INCLUDE = "include",
        KW_DEFINE = "define",
        KW_IFDEF = "ifdef",
        KW_ENDIF = "endif",
        KW_SPEC = "spec",
        KW_TYPE = "type",
        KW_RECORD = "record",
        KW_WHEN = "when",
        KW_OF = "of",
        KW_END = "end",
        KW_MAYBE = "maybe",
        KW_ELSE = "else",
        KW_ANDALSO = "andalso",
        KW_ORELSE = "orelse",
        KW_CASE = "case",
        KW_IF = "if",
        KW_RECEIVE = "receive",
        KW_AFTER = "after",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FUN = "fun",
        KW_BEGIN = "begin",
        KW_TRUE = "true",
        KW_FALSE = "false",
    }
