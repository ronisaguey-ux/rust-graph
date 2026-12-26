//! AWK: rules (`pattern { action }`), `BEGIN`/`END`/`BEGINFILE`/`ENDFILE`,
//! functions, gawk directives/namespaces/indirect calls/switch, and full
//! expression grammar including string concatenation by juxtaposition.
//!
//! Statements end at a newline or `;` outside `(` and `[`, except after tokens
//! that continue an expression or header (`,` `{` `?` `:` `&&` `||` operators
//! `do` `else` `::` `@` or `\` line continuation). Inside `(` and `[`, a
//! newline is whitespace.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { AWK {
    name = "awk";
    lex = lex_statements;

    modes {
        BLOCK = lex_statements,
        GROUP = lex_group,
    }
    switch LPAREN => push GROUP;
    switch LBRACKET => push GROUP;
    switch LBRACE => push BLOCK;
    switch RPAREN => pop;
    switch RBRACKET => pop;
    switch RBRACE => pop;

    tokens {
        NEWLINE = "newline",
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        COMMA = ",",
        SEMI = ";",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        POW = "**",
        SLASH = "/",
        PERCENT = "%",
        CARET = "^",
        BANG = "!",
        AND = "&&",
        OR = "||",
        MATCH = "~",
        NOT_MATCH = "!~",
        INCR = "++",
        DECR = "--",
        PLUS_ASSIGN = "+=",
        MINUS_ASSIGN = "-=",
        STAR_ASSIGN = "*=",
        POW_ASSIGN = "**=",
        SLASH_ASSIGN = "/=",
        PERCENT_ASSIGN = "%=",
        CARET_ASSIGN = "^=",
        PIPE = "|",
        PIPE_AMP = "|&",
        QUESTION = "?",
        COLON = ":",
        DOUBLE_COLON = "::",
        DOLLAR = "$",
        AT = "@",
        APPEND = ">>",
        NAME = "identifier",
        NUMBER = "number",
        STRING = "string",
        REGEX = "regex",
        TYPED_REGEX = "typed_regex",
        BAD_STRING = "bad_string" bad,

        KW_BEGIN = "BEGIN",
        KW_END = "END",
        KW_BEGINFILE = "BEGINFILE",
        KW_ENDFILE = "ENDFILE",
        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_DO = "do",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_NEXT = "next",
        KW_NEXTFILE = "nextfile",
        KW_EXIT = "exit",
        KW_RETURN = "return",
        KW_DELETE = "delete",
        KW_IN = "in",
        KW_PRINT = "print",
        KW_PRINTF = "printf",
        KW_GETLINE = "getline",
        KW_AT_INCLUDE = "@include",
        KW_AT_LOAD = "@load",
        KW_AT_NAMESPACE = "@namespace",
    }

    program: (_stmt_end | _item)*,
    _stmt_end: NEWLINE | ";",
    _nl: NEWLINE*,

    _item:
        directive
        | function_definition
        | begin_block
        | end_block
        | beginfile_block
        | endfile_block
        | bare_block
        | pattern_rule,

    directive: ("@include" | "@load" | "@namespace") STRING,
    function_definition: "function" _qualified_name parameters _nl block,
    _qualified_name: NAME ("::" NAME)*,
    parameters: "(" [parameter ("," parameter)*] ")",
    parameter: NAME,
    begin_block: "BEGIN" _nl block,
    end_block: "END" _nl block,
    beginfile_block: "BEGINFILE" _nl block,
    endfile_block: "ENDFILE" _nl block,

    pattern_rule: _expression ["," _expression] [block],
    bare_block: block,
    block: "{" (_stmt_end | _statement_kind)* "}",

    _statement: _statement_kind [";"] | ";",
    _statement_kind:
        block
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | switch_statement
        | print_statement
        | return_statement
        | next_statement
        | exit_statement
        | break_statement
        | continue_statement
        | delete_statement
        | expression_statement,

    if_statement: "if" paren_expression _nl _statement [else_clause],
    else_clause: "else" _nl _statement,
    while_statement: "while" paren_expression _nl _statement,
    do_statement: "do" _nl _statement _stmt_end* "while" paren_expression,
    for_statement: "for" for_header _nl _statement,
    for_header: "(" _for_body ")",
    _for_body: [_simple_statement] [";" [_expression] ";" [_simple_statement]],
    _simple_statement: print_statement | delete_statement | expression_statement,

    switch_statement: "switch" paren_expression _nl switch_body,
    switch_body: "{" (_stmt_end | switch_case | switch_default)* "}",
    switch_case: "case" _expression ":" (_stmt_end | _statement_kind)*,
    switch_default: "default" ":" (_stmt_end | _statement_kind)*,

    print_statement: ("print" | "printf") [_print_arguments] [redirection],
    _print_arguments: _expression ("," _expression)*,
    redirection: (">" | ">>" | "|" | "|&") _expression,

    return_statement: "return" [_expression],
    next_statement: "next" | "nextfile",
    exit_statement: "exit" [_expression],
    break_statement: "break",
    continue_statement: "continue",
    delete_statement: "delete" _expression,

    expression_statement: _expression,
    paren_expression: "(" [_expression ("," _expression)*] ")",

    _expression: precedence _primary {
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "**=" => assignment,
        cond: postfix "?" _expression ":" _expression@assign => ternary,
        left "||" => logical_expression,
        left "&&" => logical_expression,
        left "in" => membership,
        left "~" | "!~" => match_expression,
        left "==" | "!=" | "<" | ">" | "<=" | ">=" => comparison,
        pipe_in: postfix &(("|" | "|&") "getline") ("|" | "|&") getline_expression => pipe_getline,
        concat: postfix &(_concat_start) _expression@add => concatenation,
        add: left "+" | "-" => arithmetic,
        mul: left "*" | "/" | "%" => arithmetic,
        unary: prefix "!" | "-" | "+" => unary,
        pow: right "^" | "**" => arithmetic,
        pre_inc: prefix "++" | "--" => increment,
        post_inc: postfix "++" | "--" => increment,
        field: prefix "$" => field,
        index: postfix array_reference => index,
    },

    _concat_start:
        NAME | NUMBER | STRING | REGEX | TYPED_REGEX | paren_expression | DOLLAR | BANG | AT | KW_GETLINE,

    getline_expression: "getline" [_getline_target] ["<" _expression@concat],
    _getline_target:
        _qualified_name array_reference*
        | "$" _field_operand,
    _field_operand:
        _qualified_name array_reference*
        | NUMBER
        | paren_expression
        | "$" _field_operand,

    indirect_call: "@" _indirect_callee call_arguments,
    _indirect_callee: _qualified_name array_reference* | paren_expression,

    call: _qualified_name call_arguments,
    call_arguments: "(" [(_expression %? ",")] ")",
    array_reference: "[" [_expression ("," _expression)*] "]",

    _primary:
        &(_qualified_name call_arguments) call
        | indirect_call
        | getline_expression
        | _qualified_name
        | NUMBER
        | STRING
        | REGEX
        | TYPED_REGEX
        | paren_expression,
} }

/// Outside `(` and `[`, where a newline may end a statement.
pub fn lex_statements(c: &mut Cursor) -> Kind {
    let kind = lex_token(c);
    if kind == NEWLINE && (continues_after(c.previous()) || else_follows(c.source(), c.pos())) {
        return WHITESPACE;
    }
    kind
}

/// True when the next significant token after whitespace/comments/newlines is `else`.
fn else_follows(src: &[u8], mut at: usize) -> bool {
    loop {
        while at < src.len() && matches!(src[at], b' ' | b'\t' | b'\r' | b'\n' | b'\x0c') {
            at += 1;
        }
        if at < src.len() && src[at] == b'#' {
            while at < src.len() && src[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        break;
    }
    if !src[at..].starts_with(b"else") {
        return false;
    }
    let next = src.get(at + 4).copied().unwrap_or(0);
    !lex::is_word_byte(next)
}

/// Inside `(` and `[`, where newlines never terminate a statement.
pub fn lex_group(c: &mut Cursor) -> Kind {
    let kind = lex_token(c);
    if kind == NEWLINE { WHITESPACE } else { kind }
}

/// True when a newline after `previous` does not end a statement.
fn continues_after(previous: Kind) -> bool {
    matches!(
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
