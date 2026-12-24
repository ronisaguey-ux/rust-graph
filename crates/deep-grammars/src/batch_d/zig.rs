//! Zig: functions, `const`/`var` declarations, `struct`/`enum`/`union`/`opaque`
//! types, `comptime`/`asm`/`test` blocks, payload captures, and expressions.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { ZIG {
    name = "zig";
    lex = lex_zig;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        COMMA = ",",
        SEMI = ";",
        COLON = ":",
        DOT = ".",
        DOT2 = "..",
        ELLIPSIS = "...",
        DOT_STAR = ".*",
        DOT_QUEST = ".?",
        AT = "@",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        PLUS_EQ = "+=",
        PLUS2 = "++",
        PLUS_PCT = "+%",
        PLUS_PIPE = "+|",
        MINUS = "-",
        MINUS_EQ = "-=",
        MINUS_PCT = "-%",
        MINUS_PIPE = "-|",
        STAR = "*",
        MANY_STAR = "*?",
        STAR_EQ = "*=",
        STAR2 = "**",
        STAR_PCT = "*%",
        STAR_PIPE = "*|",
        SLASH = "/",
        SLASH_EQ = "/=",
        PERCENT = "%",
        PERCENT_EQ = "%=",
        AMP = "&",
        AMP_EQ = "&=",
        PIPE = "|",
        PIPE2 = "||",
        PIPE_EQ = "|=",
        CARET = "^",
        CARET_EQ = "^=",
        TILDE = "~",
        BANG = "!",
        QUESTION = "?",
        LSHIFT = "<<",
        LSHIFT_EQ = "<<=",
        LSHIFT_PIPE = "<<|",
        RSHIFT = ">>",
        RSHIFT_EQ = ">>=",
        WRAP_EQ = "+%=",
        ARROW = "->",
        FAT_ARROW = "=>",
        OR = "or",
        AND = "and",
        IDENT = "identifier",
        /// `name:` — a parameter or struct field, colon included.
        FIELD_NAME = "field_name",
        /// `blk:` — a label before a block, loop, or switch, colon included.
        LABEL_NAME = "label_name",
        NUMBER = "number",
        STRING = "string",
        CHAR = "char_literal",
        BAD_STRING = "bad_string" bad,

        KW_FN = "fn",
        KW_CONST = "const",
        KW_VAR = "var",
        KW_PUB = "pub",
        KW_EXPORT = "export",
        KW_EXTERN = "extern",
        KW_INLINE = "inline",
        KW_NOINLINE = "noinline",
        KW_THREADLOCAL = "threadlocal",
        KW_PACKED = "packed",
        KW_ALLOWZERO = "allowzero",
        KW_VOLATILE = "volatile",
        KW_NOALIAS = "noalias",
        KW_ALIGN = "align",
        KW_ADDRSPACE = "addrspace",
        KW_LINKSECTION = "linksection",
        KW_CALLCONV = "callconv",
        KW_STRUCT = "struct",
        KW_ENUM = "enum",
        KW_UNION = "union",
        KW_OPAQUE = "opaque",
        KW_ERROR = "error",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_SWITCH = "switch",
        KW_RETURN = "return",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_DEFER = "defer",
        KW_ERRDEFER = "errdefer",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_COMPTIME = "comptime",
        KW_TEST = "test",
        KW_USINGNAMESPACE = "usingnamespace",
        KW_ASM = "asm",
        KW_UNREACHABLE = "unreachable",
        KW_ANYTYPE = "anytype",
        KW_ANYFRAME = "anyframe",
        KW_ORELSE = "orelse",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_NULL = "null",
        KW_UNDEFINED = "undefined",
    }

    program: _container_item*,

    _container_item:
        [_visibility] _decl_head
        | test_declaration
        | &("comptime" (FIELD_NAME | "const" | "var")) comptime_declaration
        | field_declaration
        | container_expr_item
        | ",",

    _declaration:
        [_visibility] _decl_head
        | test_declaration
        | &("comptime" ("const" | "var")) comptime_declaration
        | expression_statement,

    _visibility: ["pub"] ["export" | "extern" [STRING]] ["threadlocal"],
    _decl_head: fn_declaration | var_declaration | usingnamespace_declaration,
    comptime_declaration: "comptime" (field_declaration | var_declaration),
    container_expr_item: _expression [align_clause] ["=" _expression] [","],

    fn_declaration: ["inline" | "noinline"] "fn" IDENT parameters [_fn_qual*] [_type_expr] (block | ";"),
    _fn_qual: align_clause | addrspace_clause | linksection_clause | callconv_clause,
    align_clause: "align" paren_expression,
    addrspace_clause: "addrspace" paren_expression,
    linksection_clause: "linksection" paren_expression,
    callconv_clause: "callconv" paren_expression,
    parameters: "(" [(parameter %? ",")] ")",
    parameter: ["comptime"] ["noalias"] (_name_and_type | "...") ["..."],
    _name_and_type: FIELD_NAME _expression | _expression,

    container_declaration: ["packed" | "extern"] ("struct" | "union" | "opaque") [paren_expression] container_body | "enum" [paren_expression] [container_body],
    container_body: "{" _container_item* "}",
    field_declaration: FIELD_NAME _expression [align_clause] ["=" _expression] [","],
    var_declaration: ("const" | "var") _var_binding [align_clause] [addrspace_clause] [linksection_clause] ("," [("const" | "var")] _var_binding)* ["=" _expression] [";"],
    _var_binding: (FIELD_NAME | LABEL_NAME) _expression | IDENT,
    test_declaration: "test" [STRING | IDENT ("." IDENT)*] block,
    usingnamespace_declaration: "usingnamespace" _expression [";"],

    block: "{" _statement* "}",

    _statement:
        _declaration
        | defer_statement,

    capture: "|" (capture_item %? ",") "|",
    capture_item: ["*"] IDENT,

    labeled_statement: LABEL_NAME (block | while_statement | for_statement | switch_statement),

    if_statement: "if" paren_expression [capture] _branch_body ["else" [capture] _branch_body],
    while_statement: ["inline"] "while" paren_expression [capture] [":" paren_expression] _branch_body ["else" [capture] _branch_body],
    for_statement: ["inline"] "for" paren_expression [capture] _branch_body ["else" _branch_body],
    _branch_body: defer_statement | _expression,
    switch_statement: "switch" paren_expression switch_body,
    switch_case: ["inline"] (switch_item %? ",") "=>" [capture] _branch_body [","],
    switch_item: "else" | _expression ["..." _expression],
    return_statement: "return" [_expression],
    break_statement: "break" [":" IDENT] [_expression],
    continue_statement: "continue" [":" IDENT] [_expression],
    defer_statement: ("defer" | "errdefer") [capture] _statement,

    expression_statement: _expression ("," [("const" | "var")] _expression)* [";"],

    _expression: precedence _expr_atom {
        right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" | "+%=" => assignment,
        left "or" | "orelse" => logical_expression,
        left "and" => logical_expression,
        left "==" | "!=" | "<" | ">" | "<=" | ">=" => comparison,
        left "catch" => catch_expression,
        left "||" => error_merge,
        left "&" | "|" | "^" => bitwise,
        left "<<" | ">>" | "<<|" => shift,
        left "+" | "-" | "++" | "+%" | "-%" | "+|" | "-|" => arithmetic,
        left "*" | "/" | "%" | "**" | "*%" | "*|" => arithmetic,
        left "!" => error_union,
        prefix "!" | "-" | "-%" | "~" | "?" | "try" | "comptime" | "&" | ptr_prefix | double_ptr_prefix | capture => unary,
        postfix range_tail => range_expression,
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix ".*" => deref,
        postfix ".?" => unwrap,
        postfix "." _member_ident => member,
    },

    _expr_atom: _block_expr | _value_chain,

    _value_chain: precedence _value_primary {
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix struct_body => struct_init,
        postfix ".*" => deref,
        postfix ".?" => unwrap,
        postfix "." _member_ident => member,
    },

    range_tail: ".." [_expression] | "..." _expression,

    _type_expr: precedence _primary {
        left "||" => error_merge,
        left "!" => error_union,
        prefix "!" | "?" | "comptime" | "&" | ptr_prefix | double_ptr_prefix => unary,
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix ".*" => deref,
        postfix ".?" => unwrap,
        postfix "." _member_ident => member,
    },

    _member_ident: IDENT | "null" | "true" | "false" | "undefined" | "error",
    ptr_prefix: "*" [_ptr_qual*],
    double_ptr_prefix: "**" [_ptr_qual*],
    _ptr_qual: "const" | "volatile" | "allowzero" | align_clause | addrspace_clause,

    call_arguments: "(" [(argument %? ",")] ")",
    argument: ["->"] _expression,
    index_arguments: "[" [_index_inner] "]",
    _index_inner: _expression [":" _expression] | FIELD_NAME _expression,
    builtin_name: "@" (IDENT | "export" | "extern"),
    builtin_call: builtin_name call_arguments,

    _primary: _block_expr | _value_primary,

    _block_expr:
        container_declaration
        | if_statement
        | switch_statement
        | while_statement
        | for_statement
        | labeled_statement
        | return_statement
        | break_statement
        | continue_statement
        | block,

    _value_primary:
        IDENT
        | NUMBER
        | STRING
        | CHAR
        | "true"
        | "false"
        | "null"
        | "undefined"
        | "unreachable"
        | "anytype"
        | "anyframe" ["->" _type_expr]
        | paren_expression
        | array_literal
        | struct_literal
        | enum_literal
        | builtin_call
        | error_expr
        | fn_type
        | asm_expr,

    error_expr: "error" ("." _member_ident | error_body),
    error_body: "{" [(_member_ident %? ",")] "}",
    fn_type: "fn" parameters [_fn_qual*] _type_expr,
    asm_expr: "asm" ["volatile"] asm_body,
    asm_body: "(" _asm_item* ")",
    _asm_item: _expression | ":" | "," | "->" | FIELD_NAME,

    paren_expression: "(" [(argument %? ",")] ")",
    array_literal: bracket_array [type_suffix],
    bracket_array: "[" [array_items] "]",
    type_suffix: [_ptr_qual*] _type_prefix,
    _type_prefix: ("?" | "!" | ptr_prefix | double_ptr_prefix) _type_prefix | _primary,
    array_items: MANY_STAR [":" _expression] | ":" _expression | FIELD_NAME _expression | _expression [( ":" _expression)* ] [";" _expression],
    struct_literal: "." struct_body,
    /// `.name`: an enum member, a switch case label, a default value.
    enum_literal: "." _member_ident,
    struct_body: "{" [(argument %? ",")] "}",
    switch_body: "{" switch_case* "}",
} }

pub fn lex_zig(c: &mut Cursor) -> Kind {
    use crate::deep::syntax::{COMMENT, UNKNOWN, WHITESPACE};
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => { lex::line_comment(c); COMMENT }
        b'\\' if c.peek_at(1) == b'\\' => {
            loop {
                lex::line_comment(c);
                let rest = c.rest();
                let mut i = 0;
                while i < rest.len() && matches!(rest[i], b' ' | b'\t' | b'\r' | b'\n') {
                    i += 1;
                }
                if i + 1 < rest.len() && rest[i] == b'\\' && rest[i + 1] == b'\\' {
                    c.bump_n(i);
                } else {
                    break;
                }
            }
            STRING
        }
        b'"' => if lex::quoted(c, b'"') { STRING } else { BAD_STRING },
        b'\'' => {
            let closed = {
                c.bump();
                c.quoted(b'\'', true)
            };
            if closed { CHAR } else { BAD_STRING }
        }
        b'0'..=b'9' => {
            let is_hex = byte == b'0' && matches!(c.peek_at(1), b'x' | b'X');
            lex::number(c);
            if is_hex && c.peek() == b'.' && c.peek_at(1).is_ascii_hexdigit() {
                c.bump();
                c.eat_while(|b| b.is_ascii_hexdigit() || b == b'_');
                if matches!(c.peek(), b'p' | b'P') {
                    c.bump();
                    if matches!(c.peek(), b'+' | b'-') { c.bump(); }
                    c.eat_while(|b| b.is_ascii_digit() || b == b'_');
                }
            }
            NUMBER
        }
        b'@' if c.peek_at(1) == b'"' => {
            c.bump();
            if lex::quoted(c, b'"') {
                if c.peek() == b':' && c.peek_at(1) != b':' {
                    c.bump();
                    if is_label_follower(c.rest()) { LABEL_NAME } else { FIELD_NAME }
                } else {
                    IDENT
                }
            } else {
                BAD_STRING
            }
        }
        b'@' => { c.bump(); AT }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            let kind = keyword(&start[..length]);
            if kind == IDENT && c.peek() == b':' && c.peek_at(1) != b':' {
                c.bump();
                if is_label_follower(c.rest()) {
                    return LABEL_NAME;
                }
                return FIELD_NAME;
            }
            kind
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b':' => { c.bump(); COLON }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' => { c.bump_n(3); ELLIPSIS }
        b'.' if c.peek_at(1) == b'.' => { c.bump_n(2); DOT2 }
        b'.' if c.peek_at(1) == b'*' => { c.bump_n(2); DOT_STAR }
        b'.' if c.peek_at(1) == b'?' => { c.bump_n(2); DOT_QUEST }
        b'.' => { c.bump(); DOT }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); FAT_ARROW }
        b'=' => { c.bump(); ASSIGN }
        b'!' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'!' => { c.bump(); BANG }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) == b'|' && c.peek_at(3) == b'=' => { c.bump_n(4); WRAP_EQ }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) == b'|' => { c.bump_n(3); LSHIFT_PIPE }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) == b'=' => { c.bump_n(3); LSHIFT_EQ }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'<' => { c.bump_n(2); LSHIFT }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'>' && c.peek_at(2) == b'=' => { c.bump_n(3); RSHIFT_EQ }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.peek_at(1) == b'>' => { c.bump_n(2); RSHIFT }
        b'>' => { c.bump(); GT }
        b'+' if matches!(c.peek_at(1), b'%' | b'|') && c.peek_at(2) == b'=' => { c.bump_n(3); WRAP_EQ }
        b'+' if c.peek_at(1) == b'%' => { c.bump_n(2); PLUS_PCT }
        b'+' if c.peek_at(1) == b'|' => { c.bump_n(2); PLUS_PIPE }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); PLUS2 }
        b'+' if c.peek_at(1) == b'=' => { c.bump_n(2); PLUS_EQ }
        b'+' => { c.bump(); PLUS }
        b'-' if matches!(c.peek_at(1), b'%' | b'|') && c.peek_at(2) == b'=' => { c.bump_n(3); WRAP_EQ }
        b'-' if c.peek_at(1) == b'%' => { c.bump_n(2); MINUS_PCT }
        b'-' if c.peek_at(1) == b'|' => { c.bump_n(2); MINUS_PIPE }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'=' => { c.bump_n(2); MINUS_EQ }
        b'-' => { c.bump(); MINUS }
        b'*' if matches!(c.peek_at(1), b'%' | b'|') && c.peek_at(2) == b'=' => { c.bump_n(3); WRAP_EQ }
        b'*' if c.peek_at(1) == b'%' => { c.bump_n(2); STAR_PCT }
        b'*' if c.peek_at(1) == b'|' => { c.bump_n(2); STAR_PIPE }
        b'*' if c.peek_at(1) == b'*' => { c.bump_n(2); STAR2 }
        b'*' if c.peek_at(1) == b'=' => { c.bump_n(2); STAR_EQ }
        b'*' if matches!(c.peek_at(1), b']' | b':') => { c.bump(); MANY_STAR }
        b'*' => { c.bump(); STAR }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); SLASH_EQ }
        b'/' => { c.bump(); SLASH }
        b'%' if c.peek_at(1) == b'=' => { c.bump_n(2); PERCENT_EQ }
        b'%' => { c.bump(); PERCENT }
        b'&' if c.peek_at(1) == b'=' => { c.bump_n(2); AMP_EQ }
        b'&' => { c.bump(); AMP }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); PIPE2 }
        b'|' if c.peek_at(1) == b'=' => { c.bump_n(2); PIPE_EQ }
        b'|' => { c.bump(); PIPE }
        b'^' if c.peek_at(1) == b'=' => { c.bump_n(2); CARET_EQ }
        b'^' => { c.bump(); CARET }
        b'~' => { c.bump(); TILDE }
        b'?' => { c.bump(); QUESTION }
        _ => UNKNOWN,
    }
}

fn is_label_follower(rest: &[u8]) -> bool {
    let mut i = 0;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    let tail = &rest[i..];
    if tail.starts_with(b"{") {
        return true;
    }
    for kw in [b"while".as_slice(), b"for", b"switch", b"inline"] {
        if tail.starts_with(kw) && !tail.get(kw.len()).is_some_and(|&b| lex::is_word_byte(b)) {
            return true;
        }
    }
    false
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"fn" => KW_FN,
        b"const" => KW_CONST,
        b"var" => KW_VAR,
        b"pub" => KW_PUB,
        b"export" => KW_EXPORT,
        b"extern" => KW_EXTERN,
        b"inline" => KW_INLINE,
        b"noinline" => KW_NOINLINE,
        b"threadlocal" => KW_THREADLOCAL,
        b"packed" => KW_PACKED,
        b"allowzero" => KW_ALLOWZERO,
        b"volatile" => KW_VOLATILE,
        b"noalias" => KW_NOALIAS,
        b"align" => KW_ALIGN,
        b"addrspace" => KW_ADDRSPACE,
        b"linksection" => KW_LINKSECTION,
        b"callconv" => KW_CALLCONV,
        b"struct" => KW_STRUCT,
        b"enum" => KW_ENUM,
        b"union" => KW_UNION,
        b"opaque" => KW_OPAQUE,
        b"error" => KW_ERROR,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"for" => KW_FOR,
        b"switch" => KW_SWITCH,
        b"return" => KW_RETURN,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"defer" => KW_DEFER,
        b"errdefer" => KW_ERRDEFER,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"comptime" => KW_COMPTIME,
        b"test" => KW_TEST,
        b"usingnamespace" => KW_USINGNAMESPACE,
        b"asm" => KW_ASM,
        b"unreachable" => KW_UNREACHABLE,
        b"anytype" => KW_ANYTYPE,
        b"anyframe" => KW_ANYFRAME,
        b"orelse" => KW_ORELSE,
        b"or" => OR,
        b"and" => AND,
        b"true" => KW_TRUE,
        b"false" => KW_FALSE,
        b"null" => KW_NULL,
        b"undefined" => KW_UNDEFINED,
        _ => IDENT,
    }
}
