//! R: function definitions, control flow, calls, indexing and the assignment
//! operators, with the precedence table of R's own `gram.y`.
//!
//! A newline ends a statement in a block and at the top of the file, and is
//! whitespace inside `(` and `[`, after an operator and before `else`. The
//! innermost bracket decides, so brackets switch the lexer's mode. `r_tokens`
//! says where a token ends; the lexer-side reader cuts with the same file.
//!
//! Shapes worth knowing:
//!
//! - **A definition is an `assignment` whose right side is a `function_literal`.**
//!   R has no named function form.
//! - **Control flow is an expression**, as R has it: `x <- if (a) b else c`.
//! - **`:=` is an operator**: the packages that use it give it a meaning, R does
//!   not, and it binds no variable.
//! - **S4/S3 dispatch and `R6` classes** are ordinary calls.
//! - **A missing separator between two statements is accepted**: `x <- 1 y <- 2`
//!   on one line is two statements.

use super::r_tokens::{self as tokens, Class};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { R {
    name = "r";
    lex = lex_statements;

    modes {
        BLOCK = lex_statements,
        GROUP = lex_group,
        DOUBLE = lex_double,
    }
    switch LPAREN => push GROUP;
    switch LBRACKET => push GROUP;
    switch LDOUBLE => push DOUBLE;
    switch LBRACE => push BLOCK;
    switch RPAREN => pop;
    switch RBRACKET => pop;
    switch RDOUBLE => pop;
    switch RBRACE => pop;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LDOUBLE = "[[" open doubles,
        RDOUBLE = "]]" close doubles,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        NEWLINE = "newline",
        COMMA = ",",
        SEMI = ";",
        ASSIGN = "<-",
        SUPERASSIGN = "<<-",
        ASSIGN_RIGHT = "->",
        SUPERASSIGN_RIGHT = "->>",
        ASSIGN_ALT = "=",
        DEFINE = ":=",
        NATIVE_PIPE = "|>",
        PIPE_BIND = "=>",
        TILDE = "~",
        OR = "||",
        AND = "&&",
        VECTOR_OR = "|",
        VECTOR_AND = "&",
        EQ = "==",
        NE = "!=",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        SPECIAL = "special_operator",
        CARET = "^",
        COLON = ":",
        DOLLAR = "$",
        AT = "@",
        NAMESPACE = "::",
        NAMESPACE_INNER = ":::",
        BANG = "!",
        QUESTION = "?",
        IDENT = "identifier",
        CONSTANT = "constant",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,

        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_IN = "in",
        KW_WHILE = "while",
        KW_REPEAT = "repeat",
        KW_BREAK = "break",
        KW_NEXT = "next",
    }

    program: _line*,
    _line: NEWLINE | ";" | expression_statement,
    expression_statement: _expression,

    block: "{" _line* "}",

    function_literal: "function" parameters [NEWLINE] _expression,
    parameters: "(" [parameter ("," parameter)*] ")",
    parameter: IDENT ["=" [_expression]],

    if_expression: "if" paren_expression [NEWLINE] _expression [else_clause],
    else_clause: "else" _expression,
    for_expression: "for" for_header [NEWLINE] _expression,
    for_header: "(" IDENT "in" _expression ")",
    while_expression: "while" paren_expression [NEWLINE] _expression,
    repeat_expression: "repeat" _expression,

    paren_expression: "(" _expression ")",

    _expression: precedence _primary {
        left "?" => binary,
        prefix "?" => unary,
        right "=" => assignment,
        right "<-" | "<<-" => assignment,
        right ":=" => binary,
        left "->" | "->>" => right_assignment,
        left "~" => binary,
        prefix "~" => unary,
        left "||" | "|" => binary,
        left "&&" | "&" => binary,
        prefix "!" => unary,
        left "==" | "!=" | "<" | ">" | "<=" | ">=" => binary,
        left "+" | "-" => binary,
        left "*" | "/" => binary,
        left SPECIAL | "|>" => pipe,
        left "=>" => binary,
        left ":" => binary,
        prefix "-" | "+" => unary,
        right "^" => binary,
        postfix ("$" | "@") _field => member,
        postfix ("::" | ":::") _name => member,
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix element_arguments => index,
    },

    _name: IDENT | STRING,
    _field: _name | paren_expression,

    call_arguments: "(" _arguments ")",
    index_arguments: "[" _arguments "]",
    element_arguments: "[[" _arguments "]]",
    _arguments: [_argument] ("," [_argument])*,
    _argument: &(_argument_name "=") named_argument | _expression,
    named_argument: _argument_name "=" [_expression],
    _argument_name: IDENT | STRING | CONSTANT,

    _primary:
        IDENT
        | CONSTANT
        | NUMBER
        | STRING
        | block
        | paren_expression
        | function_literal
        | if_expression
        | for_expression
        | while_expression
        | repeat_expression
        | "break"
        | "next",
} }

/// In a block or at the top of the file, where a newline may end a statement.
pub fn lex_statements(c: &mut Cursor) -> Kind {
    let kind = token(c);
    if kind != NEWLINE || starts_or_continues(c.previous()) || tokens::else_follows(c.source(), c.pos()) {
        return if kind == NEWLINE { WHITESPACE } else { kind };
    }
    NEWLINE
}

/// Inside `(` and `[`, where it never does.
pub fn lex_group(c: &mut Cursor) -> Kind {
    let kind = token(c);
    if kind == NEWLINE { WHITESPACE } else { kind }
}

/// Inside `[[`, which a `]]` closes.
pub fn lex_double(c: &mut Cursor) -> Kind {
    if c.starts_with(b"]]") {
        c.bump_n(2);
        return RDOUBLE;
    }
    lex_group(c)
}

/// True when a newline after `previous` ends nothing: no statement was read
/// since the last end, or the one being read needs more.
fn starts_or_continues(previous: Kind) -> bool {
    !matches!(
        previous,
        IDENT | CONSTANT | NUMBER | STRING | BAD_STRING | RPAREN | RBRACKET | RDOUBLE | RBRACE | KW_BREAK | KW_NEXT
    )
}

fn token(c: &mut Cursor) -> Kind {
    let (class, end) = tokens::scan(c.source(), c.pos());
    let text = &c.source()[c.pos()..end];
    c.bump_n(end - c.pos());
    match class {
        Class::Blank => WHITESPACE,
        Class::Newline => NEWLINE,
        Class::Comment => COMMENT,
        Class::Word => word(text),
        Class::Quoted => IDENT,
        Class::Number => NUMBER,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Operator => operator(text),
        Class::Other => UNKNOWN,
    }
}

fn word(text: &[u8]) -> Kind {
    match text {
        b"function" => KW_FUNCTION,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"for" => KW_FOR,
        b"in" => KW_IN,
        b"while" => KW_WHILE,
        b"repeat" => KW_REPEAT,
        b"break" => KW_BREAK,
        b"next" => KW_NEXT,
        _ if tokens::constant(text) => CONSTANT,
        _ => IDENT,
    }
}

fn operator(text: &[u8]) -> Kind {
    match text {
        b"(" => LPAREN,
        b")" => RPAREN,
        b"[[" => LDOUBLE,
        b"[" => LBRACKET,
        b"]" => RBRACKET,
        b"{" => LBRACE,
        b"}" => RBRACE,
        b"," => COMMA,
        b";" => SEMI,
        b"<-" => ASSIGN,
        b"<<-" => SUPERASSIGN,
        b"->" => ASSIGN_RIGHT,
        b"->>" => SUPERASSIGN_RIGHT,
        b"=" => ASSIGN_ALT,
        b":=" => DEFINE,
        b"|>" => NATIVE_PIPE,
        b"=>" => PIPE_BIND,
        b"~" => TILDE,
        b"||" => OR,
        b"&&" => AND,
        b"|" => VECTOR_OR,
        b"&" => VECTOR_AND,
        b"==" => EQ,
        b"!=" => NE,
        b"<" => LT,
        b">" => GT,
        b"<=" => LE,
        b">=" => GE,
        b"+" => PLUS,
        b"-" => MINUS,
        b"*" => STAR,
        b"/" => SLASH,
        b"^" | b"**" => CARET,
        b":" => COLON,
        b"$" => DOLLAR,
        b"@" => AT,
        b"::" => NAMESPACE,
        b":::" => NAMESPACE_INNER,
        b"!" => BANG,
        b"?" => QUESTION,
        // `\(x) x + 1`: the short spelling of `function`.
        b"\\" => KW_FUNCTION,
        _ => SPECIAL,
    }
}
