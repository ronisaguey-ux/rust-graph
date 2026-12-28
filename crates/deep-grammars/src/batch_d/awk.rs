//! Awk: rules, functions, statements, expressions, and what gawk adds:
//! directives, qualified names, calls through a name, `switch`, `|&`.
//!
//! `awk_tokens` decides what each token is where it stands: whether a line end
//! closes a statement, a `(` calls the name before it, a `>` compares or names
//! a file, a `/` divides or begins a pattern. The lexer-side reader cuts with
//! the same file, and the grammar is left with no choice that takes more than
//! one token.
//!
//! Shapes worth knowing:
//!
//! - **A directive is one token** with its text: `@include "a"`.
//! - **Values that stand side by side** are a `concatenation`.
//! - **What stands left of an assignment is only the last operand**: `a && b = c`
//!   assigns to `b`, as it does in Awk.
//! - **The labels of a `switch`** are among its statements.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::awk_scan::Level;
use super::awk_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { AWK {
    name = "awk";
    lex = lex_awk;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        EACH_OPEN = "each_open" open eachs,
        EACH_CLOSE = "each_close" close eachs,
        LBRACKET = "[" open indexes,
        RBRACKET = "]" close indexes,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,

        COMMA = ",",
        END = "statement_end",
        WITHIN = "in",
        COLON = ":",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ASSIGN = "assignment_operator",
        EITHER = "||",
        BOTH = "&&",
        IN = "membership_operator",
        MATCH = "~",
        COMPARE = "comparison_operator",
        PIPE = "|",
        INPUT = "<",
        REDIRECT = "redirection_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "^",
        PREFIX = "prefix_operator",
        FIELD = "$",
        POSTFIX = "postfix_operator",

        IDENT = "identifier",
        BARE = "bare_call",
        DECLARED = "declared_name",
        ROUTINE = "routine_name",
        CONSTANT = "constant",
        BAD_STRING = "bad_string" bad,
        DIRECTIVE = "directive",

        KW_BEGIN = "BEGIN",
        KW_END = "END",
        KW_BEGINFILE = "BEGINFILE",
        KW_ENDFILE = "ENDFILE",
        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_FOR = "for",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_PRINT = "print",
        KW_GETLINE = "getline",
        KW_DELETE = "delete",
        KW_EXIT = "exit",
        KW_RETURN = "return",
    }

    source_file: (_item | END)*,
    _item: DIRECTIVE | function_definition | begin_block | end_block | beginfile_block | endfile_block | _clause | pattern_rule,

    function_definition: "function" [ROUTINE] [parameters] [block],
    parameters: PARAMS_OPEN (DECLARED | ",")* PARAMS_CLOSE,
    begin_block: "BEGIN" [block],
    end_block: "END" [block],
    beginfile_block: "BEGINFILE" [block],
    endfile_block: "ENDFILE" [block],
    /// `a, b { ... }`: from where `a` holds to where `b` does.
    pattern_rule: _list [block],

    block: LBRACE (_statement | END)* RBRACE,
    /// What a clause holds: `if (a) b;`, `else { ... }`.
    _body: _statement [END] | END,

    _statement: _clause | expression_statement,
    _clause:
        block
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | switch_statement
        | case_label
        | print_statement
        | delete_statement
        | exit_statement
        | return_statement,

    if_statement: "if" [head] [_body] [else_clause],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head | each_head] [_body],
    switch_statement: "switch" [head] [block],
    case_label: _case [COLON],
    _case: "case" [_expression] | "default",
    print_statement: "print" [_given] redirection*,
    _given: call_arguments | _list,
    redirection: REDIRECT [_expression],
    delete_statement: "delete" [_list],
    exit_statement: "exit" [_expression],
    return_statement: "return" [_expression],
    expression_statement: _list [block],
    _list: _expression ("," [_expression])*,

    head: HEAD_OPEN (_statement | END)* HEAD_CLOSE,
    each_head: EACH_OPEN (_expression | "," | WITHIN)* EACH_CLOSE,

    _expression: precedence _primary {
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        left EITHER => binary,
        left BOTH => binary,
        left IN => binary,
        left MATCH => binary,
        left COMPARE => binary,
        postfix PIPE getline_expression => pipe_getline,
        concat: postfix &(_begins) _expression@add => concatenation,
        add: left PLUS => binary,
        left TIMES => binary,
        right POWER => binary,
        prefix PREFIX => unary,
        postfix POSTFIX => update,
        postfix ASSIGN _expression@choice => assignment,
        field: prefix FIELD => field_expression,
        postfix call_arguments => call,
        postfix index_arguments => index,
    },

    _begins: IDENT | BARE | CONSTANT | BAD_STRING | parenthesized_expression | PREFIX | FIELD | KW_GETLINE,

    getline_expression: "getline" [_target] [INPUT _expression@add],
    _target: &(IDENT) _expression@field | &(FIELD) _expression@field,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: "[" _items "]",
    parenthesized_expression: "(" _items ")",
    _items: (_expression | ",")*,

    _primary:
        IDENT
        | BARE
        | CONSTANT
        | getline_expression
        | parenthesized_expression,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_awk(c: &mut Cursor) -> Kind {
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
        Class::Directive => DIRECTIVE,
        Class::Name => IDENT,
        Class::Bare => BARE,
        Class::Constant => CONSTANT,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Getline => KW_GETLINE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::End => END,
        Class::Within => WITHIN,
        Class::Colon => COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Pipe => PIPE,
        Class::Input => INPUT,
        Class::Redirect => REDIRECT,
        Class::Prefix => PREFIX,
        Class::Field => FIELD,
        Class::Postfix => POSTFIX,
        Class::Other => UNKNOWN,
        previous,
        UNKNOWN | NEWLINE | SEMI | COMMA | LBRACE | LPAREN | LBRACKET | QUESTION | COLON | DOUBLE_COLON
            | AND | OR | ASSIGN | PLUS_ASSIGN | MINUS_ASSIGN | STAR_ASSIGN | POW_ASSIGN | SLASH_ASSIGN
            | PERCENT_ASSIGN | CARET_ASSIGN | EQ | NE | LT | LE | GT | GE | MATCH | NOT_MATCH
            | PLUS | MINUS | STAR | POW | SLASH | PERCENT | CARET | BANG | PIPE | PIPE_AMP | APPEND
            | DOLLAR | AT | KW_DO | KW_ELSE | KW_IN | KW_CASE | KW_DEFAULT
    )
}

fn lex_token(c: &mut Cursor) -> Kind {
    match c.peek() {
        b' ' | b'\t' | b'\x0c' => { c.eat_while(|b| matches!(b, b' ' | b'\t' | b'\x0c')); WHITESPACE }
        b'\r' => { c.bump(); if c.peek() == b'\n' { c.bump(); NEWLINE } else { WHITESPACE } }
        b'\n' => { c.bump(); NEWLINE }
        b'\\' if c.peek_at(1) == b'\n' => { c.bump_n(2); WHITESPACE }
        b'\\' if c.peek_at(1) == b'\r' && c.peek_at(2) == b'\n' => { c.bump_n(3); WHITESPACE }
        b'#' => { lex::line_comment(c); COMMENT }
        b'"' => scan_awk_string(c),
        b'0'..=b'9' => { scan_awk_number(c); NUMBER }
        b'.' if c.peek_at(1).is_ascii_digit() => { c.bump(); scan_awk_number(c); NUMBER }
        b'@' if c.peek_at(1) == b'/' => { c.bump(); if scan_awk_regex(c) == REGEX { TYPED_REGEX } else { BAD_STRING } }
        b'@' => scan_directive(c).unwrap_or_else(|| { c.bump(); AT }),
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xff => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            keyword(&start[..length])
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' => { c.bump(); ASSIGN }
        b'!' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'!' if c.peek_at(1) == b'~' => { c.bump_n(2); NOT_MATCH }
        b'!' => { c.bump(); BANG }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.peek_at(1) == b'>' => { c.bump_n(2); APPEND }
        b'>' => { c.bump(); GT }
        b'~' => { c.bump(); MATCH }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); INCR }
        b'+' if c.peek_at(1) == b'=' => { c.bump_n(2); PLUS_ASSIGN }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); DECR }
        b'-' if c.peek_at(1) == b'=' => { c.bump_n(2); MINUS_ASSIGN }
        b'-' => { c.bump(); MINUS }
        b'*' if c.peek_at(1) == b'*' && c.peek_at(2) == b'=' => { c.bump_n(3); POW_ASSIGN }
        b'*' if c.peek_at(1) == b'*' => { c.bump_n(2); POW }
        b'*' if c.peek_at(1) == b'=' => { c.bump_n(2); STAR_ASSIGN }
        b'*' => { c.bump(); STAR }
        b'/' if regex_position(c.previous()) => scan_awk_regex(c),
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); SLASH_ASSIGN }
        b'/' => { c.bump(); SLASH }
        b'%' if c.peek_at(1) == b'=' => { c.bump_n(2); PERCENT_ASSIGN }
        b'%' => { c.bump(); PERCENT }
        b'^' if c.peek_at(1) == b'=' => { c.bump_n(2); CARET_ASSIGN }
        b'^' => { c.bump(); CARET }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); AND }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); OR }
        b'|' if c.peek_at(1) == b'&' => { c.bump_n(2); PIPE_AMP }
        b'|' => { c.bump(); PIPE }
        b'?' => { c.bump(); QUESTION }
        b':' if c.peek_at(1) == b':' => { c.bump_n(2); DOUBLE_COLON }
        b':' => { c.bump(); COLON }
        b'$' => { c.bump(); DOLLAR }
        _ => UNKNOWN,
    }
}

fn scan_directive(c: &mut Cursor) -> Option<Kind> {
    let rest = c.rest();
    for (word, kind) in [
        (b"@include".as_slice(), KW_AT_INCLUDE),
        (b"@load".as_slice(), KW_AT_LOAD),
        (b"@namespace".as_slice(), KW_AT_NAMESPACE),
    ] {
        if rest.starts_with(word) {
            let next = rest.get(word.len()).copied().unwrap_or(0);
            if !lex::is_word_byte(next) && next != b'(' {
                c.bump_n(word.len());
                return Some(kind);
            }
        }
    }
    None
}

fn bump_escape(c: &mut Cursor) {
    c.bump();
    if c.peek() == b'\r' && c.peek_at(1) == b'\n' { c.bump_n(2); } else if !c.at_end() { c.bump_char(); }
}

fn scan_awk_string(c: &mut Cursor) -> Kind {
    c.bump();
    loop {
        if c.at_end() { return BAD_STRING; }
        match c.peek() {
            b'\\' => bump_escape(c),
            b'"' => { c.bump(); return STRING; }
            b'\n' => return BAD_STRING,
            _ => c.bump_char(),
        }
    }
}

fn scan_awk_regex(c: &mut Cursor) -> Kind {
    c.bump();
    let (mut in_class, mut class_start) = (false, false);
    loop {
        if c.at_end() { return BAD_STRING; }
        match c.peek() {
            b'\\' => { bump_escape(c); class_start = false; }
            b'\n' => return BAD_STRING,
            b'/' if !in_class => { c.bump(); return REGEX; }
            b'[' if !in_class => { c.bump(); in_class = true; class_start = true; }
            b'^' if in_class && class_start => c.bump(),
            b'[' if in_class && matches!(c.peek_at(1), b':' | b'.' | b'=') => {
                let delim = c.peek_at(1);
                c.bump_n(2);
                while !c.at_end() && c.peek() != b'\n' {
                    if c.peek() == delim && c.peek_at(1) == b']' {
                        c.bump_n(2);
                        break;
                    }
                    c.bump_char();
                }
                class_start = false;
            }
            b']' if in_class => {
                c.bump();
                if class_start {
                    class_start = false;
                } else {
                    in_class = false;
                }
            }
            _ => {
                c.bump_char();
                class_start = false;
            }
        }
    }
}

fn scan_awk_number(c: &mut Cursor) {
    if c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X') && c.peek_at(2).is_ascii_hexdigit() {
        c.bump_n(2);
        c.eat_while(|b| b.is_ascii_hexdigit());
        if c.peek() == b'.' {
            c.bump();
            c.eat_while(|b| b.is_ascii_hexdigit());
        }
        if matches!(c.peek(), b'p' | b'P') {
            let sign = usize::from(matches!(c.peek_at(1), b'+' | b'-'));
            if c.peek_at(1 + sign).is_ascii_digit() {
                c.bump_n(1 + sign);
                c.eat_while(|b| b.is_ascii_digit());
            }
        }
        return;
    }
    c.eat_while(|b| b.is_ascii_digit());
    if c.peek() == b'.' {
        c.bump();
        c.eat_while(|b| b.is_ascii_digit());
    }
    if matches!(c.peek(), b'e' | b'E') {
        let sign = usize::from(matches!(c.peek_at(1), b'+' | b'-'));
        if c.peek_at(1 + sign).is_ascii_digit() {
            c.bump_n(1 + sign);
            c.eat_while(|b| b.is_ascii_digit());
        }
    }
}

/// `/` starts a regular expression where an operand may start.
fn regex_position(previous: Kind) -> bool {
    !matches!(
        previous,
        NAME | NUMBER | STRING | REGEX | TYPED_REGEX | RPAREN | RBRACKET | INCR | DECR
    )
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"BEGIN" => KW_BEGIN,
        b"END" => KW_END,
        b"BEGINFILE" => KW_BEGINFILE,
        b"ENDFILE" => KW_ENDFILE,
        b"function" | b"func" => KW_FUNCTION,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"for" => KW_FOR,
        b"do" => KW_DO,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"next" => KW_NEXT,
        b"nextfile" => KW_NEXTFILE,
        b"exit" => KW_EXIT,
        b"return" => KW_RETURN,
        b"delete" => KW_DELETE,
        b"in" => KW_IN,
        b"print" => KW_PRINT,
        b"printf" => KW_PRINTF,
        b"getline" => KW_GETLINE,
        _ => NAME,
    }
}
