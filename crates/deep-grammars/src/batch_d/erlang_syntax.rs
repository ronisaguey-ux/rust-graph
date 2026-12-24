//! Erlang: attributes, functions, clauses and expressions, with the precedence
//! levels of the Erlang reference manual.
//!
//! `erlang_tokens` decides what each token is where it stands: which `.` ends a
//! form, which `fun` starts clauses, a type or the name of a function. The
//! lexer-side reader cuts with the same file.
//!
//! Shapes worth knowing:
//!
//! - **Every clause is one shape**, a `clause`: of a function, a `case`, a
//!   `receive`, a `try` and a `fun`. The head of a function is a call.
//! - **A type is an expression** with `::`, `|` and `..` among its operators,
//!   and so is a pattern.
//! - **What a bracket or an attribute holds is flat**: expressions and
//!   separators are siblings. That is what the body of a `-define` is made of
//!   too, which only has to be tokens: `-define(M, A -> B; C)`.
//! - **A macro stands before anything**: `?line ok = f()` is a `macro_use` with
//!   the atom in it, on the left of the `=`. A parameter of a macro may stand
//!   for an operator: `A Op B`.

use std::cell::RefCell;

use super::erlang_tokens::{Bracket, Class, Cutter, Level};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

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
        STOP = ".",
        DOT = "field_dot",
        COLON = ":",
        HASH = "#",
        ARROW = "->",
        BARS = "||",
        UNCLOSED = "unclosed_bracket",

        GENERATES = "generator_operator",
        FIELD = "field_operator",
        TYPED = "::",
        UNION = "|",
        MATCH = "match_operator",
        ORELSE = "orelse",
        ANDALSO = "andalso",
        COMPARE = "comparison_operator",
        RANGE = "..",
        JOIN = "list_operator",
        PLUS = "additive_operator",
        SIGN = "sign",
        TIMES = "multiplicative_operator",
        NOT = "not",

        OPENING = "attribute_name",
        ATOM = "atom",
        VARIABLE = "variable",
        MACRO = "macro",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,

        KW_FUN = "fun",
        REFER = "fun_of",
        TYPE_WORD = "fun_type_word",
        KW_CASE = "case",
        KW_IF = "if",
        KW_RECEIVE = "receive",
        KW_TRY = "try",
        KW_BEGIN = "begin",
        KW_MAYBE = "maybe",
        KW_OF = "of",
        KW_WHEN = "when",
        KW_CATCH = "catch",
        HANDLE = "handle",
        KW_AFTER = "after",
        KW_ELSE = "else",
        KW_END = "end",
    }

    forms: _form*,
    _form: attribute | function_definition,
    attribute: OPENING _loose STOP,

    /// A form that is only an expression is a macro standing for functions, or
    /// a term of a file of terms.
    function_definition: function_clause (";" function_clause)* STOP,
    function_clause: _expression [guard] ["->" [_body]],

    clause: _expression [guard] "->" [_body],
    test_clause: _tests "->" [_body],
    _clauses: clause (";" clause)*,
    guard: "when" _tests,
    _tests: _expression (("," | ";") _expression)*,
    _body: _expression ("," _expression)*,

    /// What stands in a bracket or in an attribute.
    _loose: (_expression | _operator | "," | ";" | "->" | "when" | BARS | UNCLOSED)*,
    /// An operator is an argument in `?CHECK(=:=, A, B)`.
    _operator: MATCH | COMPARE | JOIN | PLUS | TIMES | "orelse" | "andalso",

    _expression: precedence _primary {
        left GENERATES => generator,
        right FIELD => pair,
        right "::" => annotated,
        left "|" => binary,
        matching: right MATCH => match_expression,
        left "orelse" => binary,
        left "andalso" => binary,
        left COMPARE => binary,
        left ".." => binary,
        left JOIN => binary,
        left PLUS | SIGN => binary,
        times: left TIMES => binary,
        prefix SIGN | NOT => unary,
        postfix ":" _primary => remote,
        postfix arguments => call,
        postfix record => updated,
        postfix STRING => adjacent,
        postfix macro_use => adjacent,
        postfix VARIABLE => adjacent,
    },

    arguments: "(" _loose ")",
    parenthesized_expression: "(" _loose ")",
    list: "[" _loose "]",
    tuple: "{" _loose "}",
    binary_literal: "<<" _loose ">>",

    /// `#name{a = 1}`, `#name.a`, `#{a => 1}`, and `#module:name{}`.
    record: "#" [_record_name] [tuple | DOT _name],
    _record_name: _name [":" _name],
    _name: ATOM | VARIABLE | MACRO,

    macro_use: MACRO [_follower],
    /// What a macro without arguments can stand before.
    _follower:
        ATOM
        | VARIABLE
        | CONSTANT
        | STRING
        | list
        | tuple
        | binary_literal
        | macro_use
        | _keyworded,

    _keyworded:
        case_expression
        | if_expression
        | receive_expression
        | try_expression
        | begin_expression
        | maybe_expression
        | fun_expression
        | fun_reference
        | fun_type
        | catch_expression,

    case_expression: "case" _expression "of" [_clauses] "end",
    if_expression: "if" [test_clause (";" test_clause)*] "end",
    receive_expression: "receive" [_clauses] [timeout] "end",
    timeout: "after" _expression "->" [_body],
    try_expression: "try" [_body] ["of" [_clauses]] [handlers] [cleanup] "end",
    handlers: HANDLE [_clauses],
    cleanup: "after" [_body],
    begin_expression: "begin" [_body] "end",
    maybe_expression: "maybe" [_body] [otherwise] "end",
    otherwise: "else" [_clauses],
    fun_expression: "fun" [_clauses] "end",
    fun_reference: REFER _expression@times,
    fun_type: TYPE_WORD parenthesized_expression,
    catch_expression: "catch" _expression@matching,

    _primary:
        ATOM
        | VARIABLE
        | CONSTANT
        | STRING
        | macro_use
        | parenthesized_expression
        | list
        | tuple
        | binary_literal
        | record
        | _keyworded,
} }

thread_local! {
    /// What is open in the file being lexed. A file is lexed in one pass from
    /// its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_erlang(c: &mut Cursor) -> Kind {
    let (class, end) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if c.pos() == 0 {
            *cutter = Cutter::default();
        }
        cutter.next(c.source(), c.pos())
    });
    let text = &c.source()[c.pos()..end];
    c.bump_n(end - c.pos());
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Attribute => OPENING,
        Class::Atom => ATOM,
        Class::Variable => VARIABLE,
        Class::Macro => MACRO,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Handlers => HANDLE,
        Class::Refer => REFER,
        Class::FunType => TYPE_WORD,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semicolon => SEMI,
        Class::Stop => STOP,
        Class::Dot => DOT,
        Class::Colon => COLON,
        Class::Hash => HASH,
        Class::Arrow => ARROW,
        Class::Bars => BARS,
        Class::Unclosed => UNCLOSED,
        Class::Infix(level) => infix(level),
        Class::Sign => SIGN,
        Class::Not => NOT,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Tuple => (LBRACE, RBRACE),
        Bracket::Binary => (BIN_OPEN, BIN_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Generator => GENERATES,
        Level::Field => FIELD,
        Level::Typed => TYPED,
        Level::Union => UNION,
        Level::Match => MATCH,
        Level::OrElse => ORELSE,
        Level::AndAlso => ANDALSO,
        Level::Compare => COMPARE,
        Level::Range => RANGE,
        Level::Join => JOIN,
        Level::Plus => PLUS,
        Level::Times => TIMES,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"case" => KW_CASE,
        b"if" => KW_IF,
        b"receive" => KW_RECEIVE,
        b"try" => KW_TRY,
        b"begin" => KW_BEGIN,
        b"maybe" => KW_MAYBE,
        b"of" => KW_OF,
        b"when" => KW_WHEN,
        b"catch" => KW_CATCH,
        b"after" => KW_AFTER,
        b"else" => KW_ELSE,
        b"end" => KW_END,
        _ => KW_FUN,
    }
}
