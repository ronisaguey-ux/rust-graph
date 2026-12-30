//! MATLAB and Octave: scripts, functions, classes, commands and expressions with
//! the precedence of the Octave manual.
//!
//! `matlab_tokens` decides what each token is where it stands: whether a `'`
//! transposes, a blank separates two elements, a `(` calls, an `end` closes
//! anything. The lexer-side reader cuts with the same file, and the grammar is
//! left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A function without an `end`** goes on to the next one, so its body is all
//!   that stands before another `function`.
//! - **`hold on`** is a `command`, and what it is given is one token.
//! - **`(Access = private)`, the type of a property and a method that is only
//!   declared** are one token each: they name nothing that runs.
//! - **What damaged code leaves over** stands between two statements, so only
//!   itself is lost, and what never closes ends with what is around it.

use std::cell::RefCell;

use super::matlab_scan::Level;
use super::matlab_tokens::{cut_into, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { MATLAB {
    name = "matlab";
    lex = lex_matlab;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        OUTPUTS_OPEN = "outputs_open" open results,
        OUTPUTS_CLOSE = "outputs_close" close results,
        LBRACK = "[" open matrices,
        RBRACK = "]" close matrices,
        LBRACE = "{" open cells,
        RBRACE = "}" close cells,
        ELEMENT_OPEN = "element_open" open elements,
        ELEMENT_CLOSE = "element_close" close elements,
        FIELD_OPEN = ".(" open fields,
        FIELD_CLOSE = "field_close" close fields,

        COMMA = ",",
        SEMI = ";",
        NEWLINE = "newline",
        SPACE = "space",
        PAIR = "argument_equals",
        ASSIGN = "=",
        EITHER = "||",
        BOTH = "&&",
        OR = "|",
        AND = "&",
        COMPARE = "comparison_operator",
        RANGE = ":",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "^",
        PREFIX = "prefix_operator",
        SUFFIX = "postfix_operator",
        DOT = ".",
        INHERITS = "inherits",

        IDENT = "identifier",
        KEY = "key",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        HANDLE = "function_handle",
        INHERITED = "inherited_method",
        COMMAND_NAME = "command_name",
        ARGUMENT = "command_argument",
        ATTRIBUTE = "attribute",
        SIGNATURE = "signature",
        DECLARED = "declared_name",
        ROUTINE = "routine_name",
        TYPE = "type_name",
        BASE = "base_name",
        JUMP = "jump",
        STRAY = "stray" bad,
        CLOSURE = "@",

        KW_FUNCTION = "function",
        KW_HEADER = "function_header",
        KW_CLASSDEF = "classdef",
        KW_MEMBERS = "members",
        KW_GLOBAL = "global",
        KW_IF = "if",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_SPMD = "spmd",
        KW_DO = "do",
        KW_UNTIL = "until",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_OTHERWISE = "otherwise",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_UNWIND = "unwind_protect",
        KW_CLEANUP = "unwind_protect_cleanup",
        KW_RETURN = "return",
        KW_END = "end",
        KW_END_FUNCTION = "endfunction",
        KW_END_CLASSDEF = "endclassdef",
        KW_END_MEMBERS = "endmembers",
        KW_END_IF = "endif",
        KW_END_WHILE = "endwhile",
        KW_END_FOR = "endfor",
        KW_END_SPMD = "endspmd",
        KW_END_SWITCH = "endswitch",
        KW_END_TRY = "end_try_catch",
        KW_END_UNWIND = "end_unwind_protect",
    }

    program: (_statement | open_function | _separator | _lost)*,
    block: (_statement | _separator | _lost)*,
    _separator: NEWLINE | ";" | ",",
    /// What can begin nothing: the rest of a shape that is damaged.
    _lost: DECLARED | ATTRIBUTE | SIGNATURE | ROUTINE | TYPE | BASE | INHERITS | ARGUMENT | SPACE | KEY | _damaged,
    _damaged: STRAY | PAIR | "=" | DOT | SUFFIX | EITHER | BOTH | OR | AND | COMPARE | RANGE | PLUS | TIMES | POWER,

    _statement:
        function_definition
        | class_definition
        | members_block
        | global_declaration
        | if_statement
        | while_statement
        | for_statement
        | spmd_statement
        | do_statement
        | switch_statement
        | try_statement
        | unwind_statement
        | return_statement
        | jump_statement
        | command
        | expression_statement,

    function_definition: "function" _head block ["end" | "endfunction"],
    open_function: KW_HEADER _head block,
    _head: [DECLARED | outputs] ["="] [ROUTINE] [parameters],
    outputs: OUTPUTS_OPEN (DECLARED | "," | SPACE | _lost_parameter)* OUTPUTS_CLOSE,
    parameters: PARAMS_OPEN (parameter | "," | _lost_parameter)* PARAMS_CLOSE,
    parameter: DECLARED [PAIR [_expression]],
    /// `~`, for one that is not used.
    _lost_parameter: CONSTANT | STRAY | IDENT | NEWLINE | ";" | "=",

    class_definition: "classdef" [ATTRIBUTE] [TYPE] (BASE | INHERITS)* block ["end" | "endclassdef"],
    members_block: KW_MEMBERS [ATTRIBUTE] _members ["end" | "endmembers"],
    _members: (SIGNATURE | field | _statement | _separator)*,
    field: DECLARED [ATTRIBUTE] ["=" [_expression]],

    global_declaration: "global" global_name*,
    global_name: DECLARED ["=" [_expression]],

    if_statement: "if" [_expression] block (elseif_clause | else_clause)* ["end" | "endif"],
    elseif_clause: "elseif" [_expression] block,
    else_clause: "else" block,
    while_statement: "while" [_expression] block ["end" | "endwhile"],
    for_statement: "for" [_expression] block ["end" | "endfor"],
    spmd_statement: "spmd" block ["end" | "endspmd"],
    do_statement: "do" block ["until" [_expression]],
    switch_statement: "switch" [_expression] block (case_clause | otherwise_clause)* ["end" | "endswitch"],
    case_clause: "case" [_expression] block,
    otherwise_clause: "otherwise" block,
    try_statement: "try" block catch_clause* ["end" | "end_try_catch"],
    catch_clause: "catch" [DECLARED] block,
    unwind_statement: "unwind_protect" block cleanup_clause* ["end" | "end_unwind_protect"],
    cleanup_clause: "unwind_protect_cleanup" block,
    return_statement: "return",
    jump_statement: JUMP,
    command: COMMAND_NAME [ARGUMENT],
    expression_statement: _expression,

    _expression: precedence _primary {
        right ASSIGN => assignment,
        left EITHER => binary,
        left BOTH => binary,
        left OR => binary,
        left AND => binary,
        left COMPARE => binary,
        left RANGE => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        left POWER => binary,
        postfix SUFFIX => postfix,
        postfix DOT IDENT => member,
        postfix field_name => element_reference,
        postfix call_arguments => call,
        postfix element_arguments => element_reference,
    },

    call_arguments: CALL_OPEN _arguments CALL_CLOSE,
    element_arguments: ELEMENT_OPEN _items ELEMENT_CLOSE,
    field_name: FIELD_OPEN _items FIELD_CLOSE,
    _arguments: (named_argument | _expression | _between)*,
    named_argument: KEY [PAIR [_expression]],
    parenthesized_expression: "(" _items ")",
    matrix: "[" _items "]",
    cell: "{" _items "}",
    _items: (_expression | _between)*,
    _between: "," | ";" | NEWLINE | SPACE | _damaged,
    anonymous_function: CLOSURE [parameters] [_expression],

    _primary: IDENT | CONSTANT | STRING | BAD_STRING | HANDLE | INHERITED | anonymous_function | matrix | cell | parenthesized_expression,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_matlab(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            cut_into(c.source(), tokens);
            *at = 0;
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
        Class::Newline => NEWLINE,
        Class::Space => SPACE,
        Class::Name => IDENT,
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Handle => HANDLE,
        Class::Inherited => INHERITED,
        Class::Command => COMMAND_NAME,
        Class::Argument => ARGUMENT,
        Class::Keyword => keyword(text),
        Class::Header => KW_HEADER,
        Class::Members => KW_MEMBERS,
        Class::Attribute => ATTRIBUTE,
        Class::Signature => SIGNATURE,
        Class::Closure => CLOSURE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Type => TYPE,
        Class::Base => BASE,
        Class::Inherits => INHERITS,
        Class::Jump => JUMP,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semicolon => SEMI,
        Class::Pair => PAIR,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => SUFFIX,
        Class::Dot => DOT,
        Class::Other => STRAY,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Outputs => (OUTPUTS_OPEN, OUTPUTS_CLOSE),
        Bracket::Matrix => (LBRACK, RBRACK),
        Bracket::Cell => (LBRACE, RBRACE),
        Bracket::Element => (ELEMENT_OPEN, ELEMENT_CLOSE),
        Bracket::Field => (FIELD_OPEN, FIELD_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Or => OR,
        Level::And => AND,
        Level::Compare => COMPARE,
        Level::Range => RANGE,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"function" => KW_FUNCTION,
        b"classdef" => KW_CLASSDEF,
        b"global" | b"persistent" => KW_GLOBAL,
        b"if" => KW_IF,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"for" | b"parfor" => KW_FOR,
        b"spmd" => KW_SPMD,
        b"do" => KW_DO,
        b"until" => KW_UNTIL,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"otherwise" => KW_OTHERWISE,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"unwind_protect" => KW_UNWIND,
        b"unwind_protect_cleanup" => KW_CLEANUP,
        b"return" => KW_RETURN,
        b"end" => KW_END,
        b"endfunction" => KW_END_FUNCTION,
        b"endclassdef" => KW_END_CLASSDEF,
        b"endif" => KW_END_IF,
        b"endwhile" => KW_END_WHILE,
        b"endfor" | b"endparfor" => KW_END_FOR,
        b"endspmd" => KW_END_SPMD,
        b"endswitch" => KW_END_SWITCH,
        b"end_try_catch" => KW_END_TRY,
        b"end_unwind_protect" => KW_END_UNWIND,
        _ => KW_END_MEMBERS,
    }
}
