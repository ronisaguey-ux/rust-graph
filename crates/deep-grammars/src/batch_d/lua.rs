//! Lua 5.1 to 5.5 and LuaJIT: statements, tables, functions, expressions with
//! the precedence of the Lua manual.
//!
//! `lua_tokens` decides what each token is where it stands: whether a `{` is a
//! table or the argument of a call, an `=` belongs to a field, an `end` closes
//! anything. The lexer-side reader cuts with the same file, and the grammar is
//! left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **Nothing separates two statements**, so what follows a value that cannot
//!   be called begins the next one: `a = {} (b or c)()`.
//! - **`local function` and the name in `function a.b:c`** are one token each, as
//!   are `<const>`, `goto a` and `::a::`, which name nothing that runs.
//! - **`a:b()`** is a call of the `member` `a:b`.
//! - **A mark that belongs to nothing** (`$`, a second `)`, an `=` alone) stands
//!   between two statements, so only itself is lost, and what never closes ends
//!   with what is around it.

use std::cell::RefCell;

use super::lua_scan::Level;
use super::lua_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { LUA {
    name = "lua";
    lex = lex_lua;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        KEY_OPEN = "key_open" open keys,
        KEY_CLOSE = "key_close" close keys,
        LBRACE = "{" open tables,
        RBRACE = "}" close tables,
        FIELDS_OPEN = "fields_open" open fields,
        FIELDS_CLOSE = "fields_close" close fields,

        COMMA = ",",
        SEMI = ";",
        PAIR = "field_equals",
        ASSIGN = "=",
        EITHER = "or",
        BOTH = "and",
        COMPARE = "comparison_operator",
        OR = "|",
        XOR = "~",
        AND = "&",
        SHIFT = "shift_operator",
        CONCAT = "..",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "^",
        PREFIX = "prefix_operator",
        DOT = ".",

        IDENT = "identifier",
        KEY = "key",
        CONSTANT = "constant",
        STRING = "string",
        ARGUMENT = "string_argument",
        BAD_STRING = "bad_string" bad,
        ATTRIBUTE = "attribute",
        DECLARED = "declared_name",
        ROUTINE = "routine_name",
        JUMP = "jump",
        STRAY = "stray" bad,
        CLOSURE = "closure_function",

        KW_LOCAL = "local",
        KW_GLOBAL = "global",
        KW_LOCAL_FUNCTION = "local function",
        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_IN = "in",
        KW_DO = "do",
        KW_REPEAT = "repeat",
        KW_UNTIL = "until",
        KW_RETURN = "return",
        KW_END = "end",
    }

    chunk: _lines,
    block: _lines,
    _lines: (_statement | ";" | "," | _lost)*,
    /// What can begin nothing: the rest of a shape that is damaged.
    _lost: STRAY | PAIR | "=" | "then" | "in" | DOT | KEY | DECLARED | ATTRIBUTE | ROUTINE | _operator,
    _damaged: STRAY | PAIR | "=" | DOT | _operator,
    _operator: EITHER | BOTH | COMPARE | OR | XOR | AND | SHIFT | CONCAT | PLUS | TIMES | POWER,

    _statement:
        local_function
        | function_declaration
        | local_declaration
        | if_statement
        | while_statement
        | for_statement
        | repeat_statement
        | do_statement
        | return_statement
        | jump_statement
        | expression_statement,

    local_function: KW_LOCAL_FUNCTION [ROUTINE] [parameters] block ["end"],
    function_declaration: "function" [ROUTINE] [parameters] block ["end"],
    parameters: PARAMS_OPEN (DECLARED | ",")* PARAMS_CLOSE,

    local_declaration: _local (DECLARED | ATTRIBUTE | ",")* ["=" [_list]],
    _local: "local" | "global",

    if_statement: "if" [_expression] ["then"] block elseif_clause* [else_clause] ["end"],
    elseif_clause: "elseif" [_expression] ["then"] block,
    else_clause: "else" block,
    while_statement: "while" [_expression] ["do"] block ["end"],
    for_statement: "for" (DECLARED | ",")* [_range] ["do"] block ["end"],
    _range: _over [_list],
    _over: "=" | "in",
    repeat_statement: "repeat" block ["until" [_expression]],
    do_statement: "do" block ["end"],
    return_statement: "return" [_list],
    jump_statement: JUMP,

    expression_statement: _list ["=" [_list]],
    _list: _expression ("," [_expression])*,

    _expression: precedence _primary {
        left EITHER => binary,
        left BOTH => binary,
        left COMPARE => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left SHIFT => binary,
        right CONCAT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        right POWER => binary,
        postfix DOT IDENT => member,
        postfix call_arguments => call,
        postfix table_argument => call,
        postfix ARGUMENT => call,
        postfix index_arguments => element_reference,
    },

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    table_argument: FIELDS_OPEN _fields FIELDS_CLOSE,
    table: "{" _fields "}",
    parenthesized_expression: "(" _items ")",
    _items: (_expression | "," | _lost)*,
    _fields: (_field | "," | _damaged)*,
    _field: named_field | keyed_field | _expression,
    named_field: KEY [PAIR [_expression]],
    keyed_field: bracket_key [PAIR [_expression]],
    bracket_key: KEY_OPEN _items KEY_CLOSE,
    function_expression: CLOSURE [parameters] block ["end"],

    _primary: IDENT | CONSTANT | STRING | BAD_STRING | function_expression | table | parenthesized_expression,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_lua(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            (*tokens, *at) = (cut(c.source()), 0);
        }
        *at += 1;
        tokens.get(*at - 1).copied()
    });
    let Some(Token { class, start, end }) = token else { return UNKNOWN };
    let text = &c.source()[start..end];
    c.bump_n(end - start);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Name => IDENT,
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Argument => ARGUMENT,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Closure => CLOSURE,
        Class::Attribute => ATTRIBUTE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Jump => JUMP,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semicolon => SEMI,
        Class::Pair => PAIR,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Dot => DOT,
        Class::Other => STRAY,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Key => (KEY_OPEN, KEY_CLOSE),
        Bracket::Table => (LBRACE, RBRACE),
        Bracket::Fields => (FIELDS_OPEN, FIELDS_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Compare => COMPARE,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
        Level::Shift => SHIFT,
        Level::Concat => CONCAT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"local" => KW_LOCAL,
        b"global" => KW_GLOBAL,
        b"function" => KW_FUNCTION,
        b"if" => KW_IF,
        b"then" => KW_THEN,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"for" => KW_FOR,
        b"in" => KW_IN,
        b"do" => KW_DO,
        b"repeat" => KW_REPEAT,
        b"until" => KW_UNTIL,
        b"return" => KW_RETURN,
        b"end" => KW_END,
        _ if text.starts_with(b"global") => KW_FUNCTION,
        _ => KW_LOCAL_FUNCTION,
    }
}
