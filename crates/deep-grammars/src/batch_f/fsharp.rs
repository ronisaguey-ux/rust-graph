//! F#: modules, `let` bindings, type declarations and `match` expressions, on
//! the runtime's inferred layout tokens.
//!
//! F# is offside-sensitive: a binding's body is the indented block under it, so
//! the grammar uses `layout = NEWLINE INDENT DEDENT;` exactly as the Python one
//! does and consumes `INDENT`/`DEDENT` in `block`.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Application is juxtaposition only where a predicate can see it.** `f x`
//!   is an `application`, entered through `&(IDENT IDENT)`, `&(IDENT NUMBER)`
//!   and `&(IDENT STRING)`. `f (x)` is a call through the parenthesised form.
//!   A partial application whose argument starts with a bracket is not modelled.
//! - **`if`/`then`/`else` is the one-line form only.** The offside form (`then`
//!   on its own line with an indented body) is not modelled.
//! - **Classes, interfaces, members, `use`, `async`/`task` and computation
//!   expressions** are not modelled; `type` covers records, unions and
//!   abbreviations.
//! - **Active patterns, units of measure and inline IL** are not modelled.
//! - **A `match` pattern is parsed as an expression**, so binding patterns
//!   (`Some x`) are an application node rather than a pattern node.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { FSHARP {
    name = "fsharp";
    lex = lex_fsharp;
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
        ARRAY_OPEN = "[|" open arrays,
        ARRAY_CLOSE = "|]" close arrays,
        ANON_OPEN = "{|" open anon_records,
        ANON_CLOSE = "|}" close anon_records,
        QUOTE_OPEN = "<@" open quotes,
        QUOTE_CLOSE = "@>" close quotes,
        UQUOTE_OPEN = "<@@" open uquotes,
        UQUOTE_CLOSE = "@@>" close uquotes,
        COMMA = ",",
        SEMI = ";",
        COLON = ":",
        DOT = ".",
        BAR = "|",
        ARROW = "->",
        ASSIGN = "=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        PREFIX_OP = "prefix_operator",
        AMP = "amp",
        OP = "operator",
        UNDERSCORE = "_",
        IDENT = "identifier",
        TYPE_VAR = "type_variable",
        NUMBER = "number",
        STRING = "string_literal",
        CHAR = "char",
        INLINE_IL = "inline_il",
        /// One whole `[<...>]` attribute: its contents are metadata, not code
        /// the tree reads, and treating it as trivia lets attributes sit on
        /// types, members, union cases, fields, and parameters alike.
        ATTR = "attribute" trivia,
        BAD_STRING = "bad_string" bad,

        KW_MODULE = "module",
        KW_NAMESPACE = "namespace",
        KW_OPEN = "open",
        KW_LET = "let",
        KW_MUTABLE = "mutable",
        KW_ACCESS = "access",
        KW_MOD = "modifier",
        KW_TYPE = "type",
        KW_MEMBER = "member",
        KW_INTERFACE = "interface",
        KW_INHERIT = "inherit",
        KW_VAL = "val",
        KW_NEW = "new",
        KW_EXCEPTION = "exception",
        KW_EXTERN = "extern",
        KW_STRUCT = "struct",
        KW_CLASS = "class",
        KW_END = "end",
        KW_BEGIN = "begin",
        KW_LAZY = "lazy",
        KW_MATCH = "match",
        KW_WITH = "with",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_ELIF = "elif",
        KW_FOR = "for",
        KW_IN = "in",
        KW_TO = "to",
        KW_DOWNTO = "downto",
        KW_DO = "do",
        KW_DONE = "done",
        KW_WHILE = "while",
        KW_FUN = "fun",
        KW_FUNCTION = "function",
        KW_TRY = "try",
        KW_FINALLY = "finally",
        KW_OF = "of",
        KW_AS = "as",
        KW_WHEN = "when",
        KW_AND = "and",
        KW_NULL = "null",
    }

    module_file: _line*,

    _line: NEWLINE | SEMI | block | &("mutable" IDENT ":") record_field | _declaration | _continuation_line,

    _declaration:
        module_declaration
        | namespace_declaration
        | open_declaration
        | &("and" TYPE_VAR) type_declaration
        | &(KW_MOD* ("let" | "and")) let_binding
        | type_declaration
        | &(["modifier"] "val") val_declaration
        | &(KW_MOD* "do") do_statement
        | member_declaration
        | inherit_declaration
        | interface_declaration
        | exception_declaration
        | extern_declaration
        | &(KW_ACCESS* "new" parenthesized_pattern) new_constructor
        | expression_statement,

    /// Indented or same-column continuation lines (match/union arms, pipelines,
    /// `elif`/`else`, `with`/`finally`, `in`, `when`, `->`, `end`, infix ops).
    _continuation_line:
        bar_clause
        | ("." _dot_tail [_expression] [NEWLINE])
        | ("=" [_expression] [NEWLINE])
        | (OP | "*" | "<" | ">" | ":" | "as") _expression [NEWLINE]
        | ("," [_expression] [NEWLINE])
        | ("elif" _body _opt_nl_then _body)
        | ("else" _body)
        | ("then" _body)
        | ("with" [NEWLINE])
        | ("finally" _body)
        | ("in" _body)
        | ("when" _body ["->" clause_body] [NEWLINE])
        | ("->" clause_body)
        | ("of" (NEWLINE type_sig_block | _union_payload [NEWLINE]))
        | ("end" [NEWLINE]),

    bar_clause: "|" [_pattern_or ["when" _body] ["->" clause_body | "of" (NEWLINE type_sig_block | _union_payload [NEWLINE])]] [NEWLINE],

    _modifier: KW_MOD | KW_MUTABLE | KW_ACCESS,

    module_declaration: "module" _modifier* qualified_name ("=" (NEWLINE [block] | _expression [NEWLINE]) | NEWLINE),
    namespace_declaration: "namespace" [KW_MOD] qualified_name NEWLINE,
    open_declaration: "open" ["type"] qualified_name NEWLINE,
    qualified_name: IDENT ("." IDENT)*,

    let_binding: KW_MOD* ("let" | "and") _modifier* binding_pattern [":" _type] ("=" let_body | NEWLINE),
    binding_pattern: _binding_head [type_parameters] _argument_pattern* ["as" IDENT] ("," _argument_pattern+)*,
    _binding_head:
        IDENT
        | UNDERSCORE
        | "struct" parenthesized_pattern
        | &(paren_op) paren_op
        | parenthesized_pattern
        | list_literal
        | array_literal
        | record_expression,
    _argument_pattern:
        [PREFIX_OP | AMP] IDENT [OP _argument_pattern]
        | TYPE_VAR
        | UNDERSCORE
        | NUMBER
        | STRING
        | CHAR
        | "null" | "struct"
        | parenthesized_pattern
        | list_literal
        | array_literal
        | record_expression
        | "as" IDENT,
    _any_op: OP | AMP | PREFIX_OP | "=" | "<" | ">" | "*" | "+" | "-",
    paren_op: "(" _any_op ")",
    parenthesized_pattern: "(" [_pattern_inner] ")",
    _pattern_inner:
        _active_or_op
        | _expression ("->" _expression | "|" _expression)*,
    _active_or_op:
        "|" (_active_case "|")* [_active_case]
        | _non_prefix_op,
    _active_case: IDENT | UNDERSCORE,

    let_body: _body ["in" _body] [NEWLINE],
    block: INDENT _line* DEDENT,

    type_declaration:
        ("type" | "and") KW_ACCESS* [type_parameters | TYPE_VAR] IDENT [type_parameters] [primary_ctor] ["as" IDENT]
        ("=" [type_body] | "with" [NEWLINE] (type_block | _type_item_line) | NEWLINE [type_block]),
    primary_ctor: [KW_ACCESS] parenthesized_pattern,
    type_parameters: "<" [_type_param_item ("," _type_param_item)* [NEWLINE] [type_constraints]] ">",
    _type_param_item: ["+" | "-"] _type,
    type_constraints: "when" _type_constraint ("and" _type_constraint)*,
    _type_constraint: _type ((OP | ":" | "=") _type)*,
    type_body:
        [KW_ACCESS] (
            record_type
            | NEWLINE type_block
            | &("struct" NEWLINE) "struct" NEWLINE type_member_list ["end"] [NEWLINE]
            | "class" [NEWLINE] type_member_list ["end"] [NEWLINE]
            | &(IDENT "of") union_type
            | &("|") union_type
            | abbreviation
        ),
    record_type: record_body ["with" NEWLINE type_block] [NEWLINE],
    type_block: INDENT _type_item_line* DEDENT,
    type_member_list: _type_item_line*,
    _type_item_line:
        NEWLINE
        | &(["mutable"] IDENT ":") record_field
        | &("struct" NEWLINE) "struct" NEWLINE
        | "class" [NEWLINE]
        | _declaration
        | _continuation_line,
    record_body: "{" _record_item* "}",
    _record_item: NEWLINE | SEMI | &(["mutable"] IDENT ":") record_field | _declaration | _continuation_line,
    record_field: ["mutable"] IDENT ":" _type [NEWLINE | ";"],
    union_type: union_case_line+,
    union_case_line: ["|"] union_case [NEWLINE],
    union_case: KW_ACCESS* IDENT ["of" (NEWLINE type_sig_block | _union_payload) | "=" _expression],
    _union_payload: _union_field ("*" _union_field)*,
    _union_field: &(IDENT ":") IDENT ":" _type | _type,
    abbreviation: _type [NEWLINE],

    member_declaration:
        [KW_MOD] KW_MEMBER+ ["val"] _modifier*
        _member_target [type_parameters] _argument_pattern*
        [":" (NEWLINE type_sig_block | _type)]
        ["=" let_body | "with" _body [NEWLINE] | NEWLINE [block]],
    type_sig_block: INDENT _type_sig_line* DEDENT,
    _type_sig_line: NEWLINE | type_sig_block | _type [NEWLINE],
    _member_target: &(IDENT ".") IDENT "." member_name | member_name,
    member_name: IDENT | parenthesized_pattern,
    val_declaration: [KW_MOD] "val" _modifier* IDENT ":" _type ["=" let_body | NEWLINE],
    inherit_declaration: "inherit" _type [argument_list] [NEWLINE],
    interface_declaration: "interface" _type ["with" (NEWLINE block | _expression [NEWLINE]) | NEWLINE],
    exception_declaration: "exception" KW_ACCESS* IDENT ["of" _union_payload | "=" qualified_name] [NEWLINE],
    extern_declaration: "extern" _type IDENT parenthesized_pattern [NEWLINE],
    do_statement: [KW_MOD] "do" let_body,
    new_constructor: KW_ACCESS* "new" parenthesized_pattern ["as" IDENT] ("=" let_body | ":" _type [NEWLINE]),

    /// A type is a sequence of type words: `int`, `ILType`, `PublicKey
    /// option`, `int[]`, `Map<string, int>`, `int * string`, `int -> unit`,
    /// `'T`, `^T`, `#seq<'T>`, `struct (int * string)`.
    _type: _type_item+,
    _type_item:
        &(IDENT ":") IDENT ":"
        | PREFIX_OP _type_item
        | qualified_name
        | TYPE_VAR
        | UNDERSCORE
        | "struct" [parenthesized_type | anon_record]
        | "null"
        | array_type
        | generic_type
        | parenthesized_type
        | anon_record
        | function_type
        | tuple_type
        | OP _type_item
        | "|" "null"
        | NUMBER
        | type_constraints,
    array_type: "[" ","* "]",
    generic_type: "<" [_type ("," _type)* [NEWLINE] [type_constraints]] ">",
    parenthesized_type: "(" [_paren_type_inner] ")",
    _paren_type_inner:
        [KW_MOD] KW_MEMBER member_name ":" _type
        | "new" ":" _type
        | _type (("," | OP) _type)*,
    function_type: "->" [NEWLINE] [_type],
    tuple_type: "*" [NEWLINE] [_type],

    expression_statement: _expression [NEWLINE],

    _expression: precedence _operand {
        infix: left ";" | "," | ":" | "as" | "=" | "<" | ">" | "+" | "-" | "*" | AMP | OP => binary,
        unary: prefix "-" | "+" | AMP | PREFIX_OP | "new" | "struct" => unary,
        trailing: postfix &(OP NEWLINE) OP => binary,
        trailing_amp: postfix &(AMP NEWLINE) AMP => binary,
        trailing_eq: postfix &("=" NEWLINE) "=" => binary,
        trailing_comma: postfix &("," NEWLINE) "," => binary,
        trailing_semi: postfix &(";" NEWLINE) ";" => binary,
        trailing_star: postfix &("*" NEWLINE) "*" => binary,
        apply: postfix _app_arg => application,
        member: postfix "." _dot_tail => member_access,
    },

    _dot_tail:
        &(IDENT "<" (TYPE_VAR | UNDERSCORE)) IDENT generic_type
        | &(IDENT "<" IDENT (">" | "," | "<")) IDENT generic_type
        | IDENT
        | list_literal
        | &(paren_op) paren_op
        | parenthesized_expression,
    argument_list: "(" [_expression] ")",

    _app_arg: _simple_atom _postfix_tail*,
    _postfix_tail: "." _dot_tail,

    _operand:
        match_expression
        | function_expression
        | try_expression
        | if_expression
        | for_expression
        | while_expression
        | lazy_expression
        | lambda
        | _simple_atom,

    _simple_atom:
        &(IDENT "<" (TYPE_VAR | UNDERSCORE)) IDENT generic_type
        | &(IDENT "<" IDENT (">" | "," | "<")) IDENT generic_type
        | IDENT
        | TYPE_VAR
        | UNDERSCORE
        | NUMBER
        | STRING
        | CHAR
        | INLINE_IL
        | "null"
        | &(paren_op) paren_op
        | parenthesized_expression
        | list_literal
        | array_literal
        | record_expression
        | anon_record
        | typed_quotation
        | untyped_quotation
        | begin_expression,

    _non_prefix_op: OP | AMP | "=" | "<" | ">" | "*",

    parenthesized_expression: "(" [_paren_inner] ")",
    _paren_inner:
        &("|" _active_case "|") _active_or_op
        | _paren_item+,
    _paren_item:
        NEWLINE
        | SEMI
        | &(KW_MOD* ("let" | "and")) let_binding
        | &(KW_MOD* "do") do_statement
        | member_declaration
        | _expression ("->" _expression | "|" _expression)*
        | _continuation_line,

    list_literal: "[" _line* "]",
    array_literal: "[|" _line* "|]",

    record_expression: "{" _line* "}",
    anon_record: "{|" _line* "|}",

    typed_quotation: "<@" [_expression] "@>",
    untyped_quotation: "<@@" [_expression] "@@>",
    begin_expression: "begin" [_body] "end",
    lazy_expression: "lazy" _body,

    lambda: "fun" _argument_pattern+ [":" _type] "->" _body,
    _body: NEWLINE _line | let_binding | _expression,

    if_expression:
        "if" _body _opt_nl_then _body
        ("elif" _body _opt_nl_then _body)*
        ["else" _body],
    _opt_nl_then: &(NEWLINE "then") NEWLINE "then" | "then",

    for_expression:
        "for" _expression [("to" | "downto") _expression | "in" _expression]
        (_opt_nl_do | _opt_nl_arrow) _body ["done"],
    _opt_nl_do: &(NEWLINE "do") NEWLINE "do" | "do",
    _opt_nl_arrow: &(NEWLINE "->") NEWLINE "->" | "->",

    while_expression: "while" _body _opt_nl_do _body ["done"],

    try_expression:
        "try" _body
        (_opt_nl_with [NEWLINE] (indented_match_block | flat_match_block)
         | _opt_nl_finally _body),
    _opt_nl_with: &(NEWLINE "with") NEWLINE "with" | "with",
    _opt_nl_finally: &(NEWLINE "finally") NEWLINE "finally" | "finally",

    function_expression: "function" [NEWLINE] (indented_match_block | flat_match_block),

    match_expression: "match" _body _opt_nl_with [NEWLINE] (indented_match_block | flat_match_block),
    indented_match_block: INDENT match_clause+ DEDENT,
    flat_match_block: match_clause bar_clause*,
    match_clause: ["|"] _pattern_or ["when" _body] ["->" clause_body] [NEWLINE],
    _pattern_or: _expression ("|" _expression)*,
    clause_body: _body [NEWLINE],
} }

pub fn lex_fsharp(c: &mut Cursor) -> Kind {
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\x0c'));
            WHITESPACE
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        b'\n' => { c.bump(); NEWLINE }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n' && byte != b'\r');
            COMMENT
        }
        b'#' if is_preprocessor(c) => {
            c.eat_while(|byte| byte != b'\n' && byte != b'\r');
            COMMENT
        }
        b'(' if c.peek_at(1) == b'*' && c.peek_at(2) != b')' => {
            super::super::batch_d::lex::block_comment(c, b"(*", b"*)", true);
            COMMENT
        }
        // Inline IL `(# ... #)` scanned as one atom token (supports nesting)
        b'(' if c.peek_at(1) == b'#' => {
            c.bump_n(2);
            let mut depth = 1u32;
            while !c.at_end() && depth > 0 {
                if c.peek() == b'(' && c.peek_at(1) == b'#' {
                    depth += 1;
                    c.bump_n(2);
                } else if c.peek() == b'#' && c.peek_at(1) == b')' {
                    depth -= 1;
                    c.bump_n(2);
                } else if c.peek() == b'"' {
                    scan_string(c);
                } else {
                    c.bump_char();
                }
            }
            INLINE_IL
        }
        // Verbatim string `@"..."` (with optional `B` suffix)
        b'@' if c.peek_at(1) == b'"' => {
            c.bump();
            scan_verbatim_string(c)
        }
        // Interpolated strings: `$"..."`, `$@"..."`, `@$"..."`, `$"""..."""`, `$$"""..."""`
        b'@' if c.peek_at(1) == b'$' && c.peek_at(2) == b'"' => {
            c.bump_n(2);
            scan_interpolated_verbatim(c)
        }
        b'$' if is_interpolated_string_start(c) => scan_interpolated_string(c),
        b'"' => scan_string(c),
        b'\'' => char_or_type_var(c),
        // Statically resolved type parameters (`^T`, `^U`, `^a`)
        b'^' if c.peek_at(1).is_ascii_alphabetic() || c.peek_at(1) == b'_' => {
            c.bump();
            c.eat_while(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'');
            TYPE_VAR
        }
        b'`' if c.peek_at(1) == b'`' => {
            c.bump_n(2);
            while !c.at_end() && c.peek() != b'\n' {
                if c.peek() == b'`' && c.peek_at(1) == b'`' {
                    c.bump_n(2);
                    break;
                }
                c.bump_char();
            }
            IDENT
        }
        b'0'..=b'9' => { scan_fsharp_number(c); NUMBER }
        b'.' if c.peek_at(1).is_ascii_digit() => { c.bump(); scan_fsharp_number(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xff => {
            let after_dot = c.previous() == DOT;
            let start = c.pos();
            c.eat_while(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'' || b >= 0x80);
            let word = c.since(start);
            if after_dot {
                return IDENT;
            }
            if c.peek() == b'!' && !is_op_byte(c.peek_at(1)) {
                if let Some(k) = bang_keyword(word) {
                    c.bump();
                    return k;
                }
            }
            keyword(word)
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' if c.peek_at(1) == b'<' => {
            scan_attribute(c);
            ATTR
        }
        b'[' if c.peek_at(1) == b'|' => { c.bump_n(2); ARRAY_OPEN }
        b'|' if c.peek_at(1) == b']' => { c.bump_n(2); ARRAY_CLOSE }
        b'{' if c.peek_at(1) == b'|' => { c.bump_n(2); ANON_OPEN }
        b'|' if c.peek_at(1) == b'}' => { c.bump_n(2); ANON_CLOSE }
        b'<' if c.peek_at(1) == b'@' && c.peek_at(2) == b'@' => { c.bump_n(3); UQUOTE_OPEN }
        b'@' if c.peek_at(1) == b'@' && c.peek_at(2) == b'>' => { c.bump_n(3); UQUOTE_CLOSE }
        b'<' if c.peek_at(1) == b'@' => { c.bump_n(2); QUOTE_OPEN }
        b'@' if c.peek_at(1) == b'>' => { c.bump_n(2); QUOTE_CLOSE }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b':' => {
            match (c.peek_at(1), c.peek_at(2)) {
                (b':', _) | (b'=', _) | (b'>', _) => { c.bump_n(2); OP }
                (b'?', b'>') => { c.bump_n(3); OP }
                (b'?', _) => { c.bump_n(2); PREFIX_OP }
                _ => { c.bump(); COLON }
            }
        }
        b'.' if c.peek_at(1) == b'.' => {
            c.bump_n(2);
            if c.peek() == b'.' { c.bump(); }
            OP
        }
        b'.' => { c.bump(); DOT }
        b'#' => { c.bump(); PREFIX_OP }
        b'\\' => { c.bump(); OP }
        b'`' => { c.bump(); OP }
        byte if is_op_byte(byte) => scan_operator(c),
        _ => { c.bump_char(); UNKNOWN }
    }
}

#[inline]
fn is_op_byte(b: u8) -> bool {
    matches!(b, b'!' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|' | b'~')
}

fn is_preprocessor(c: &Cursor) -> bool {
    // Only directives at line start (leading whitespace only before `#`) or `#if`/`#else`/`#elif`/`#endif`/`#nowarn`/`#light`/`#r`/`#load`/`#line`/`#region`/`#endregion`.
    let src = c.source();
    let mut i = c.pos();
    while i > 0 {
        i -= 1;
        match src[i] {
            b' ' | b'\t' | b'\r' => continue,
            b'\n' => break,
            _ => return false,
        }
    }
    let next = c.peek_at(1);
    next.is_ascii_alphabetic() || next == b' ' || next == b'\t' || next.is_ascii_digit()
}

fn scan_attribute(c: &mut Cursor) {
    c.bump_n(2);
    let mut depth = 1u32;
    while !c.at_end() && depth > 0 {
        match c.peek() {
            b'[' if c.peek_at(1) == b'<' => {
                depth += 1;
                c.bump_n(2);
            }
            b'>' if c.peek_at(1) == b']' => {
                depth -= 1;
                c.bump_n(2);
            }
            b'@' if c.peek_at(1) == b'"' => {
                c.bump();
                scan_verbatim_string(c);
            }
            b'"' => {
                scan_string(c);
            }
            b'/' if c.peek_at(1) == b'/' => {
                c.eat_while(|b| b != b'\n' && b != b'\r');
            }
            b'(' if c.peek_at(1) == b'*' && c.peek_at(2) != b')' => {
                super::super::batch_d::lex::block_comment(c, b"(*", b"*)", true);
            }
            _ => c.bump_char(),
        }
    }
}

fn scan_fsharp_number(c: &mut Cursor) {
    super::super::batch_d::lex::number(c);
    // F# integer/byte suffixes: `y`, `uy`, `s`, `us`, `u`, `ul`, `UL`, `L`, `I`, `un`, `lf`, `Q`, `R`, `Z`
    c.eat_while(|b| matches!(b, b'y' | b'Y' | b'u' | b'U' | b's' | b'S' | b'l' | b'L' | b'f' | b'F' | b'm' | b'M' | b'n' | b'N' | b'I' | b'Q' | b'R' | b'Z'));
}

fn scan_string(c: &mut Cursor) -> Kind {
    if c.peek_at(1) == b'"' && c.peek_at(2) == b'"' {
        c.bump_n(3);
        loop {
            if c.at_end() {
                return BAD_STRING;
            }
            if c.starts_with(b"\"\"\"") {
                c.bump_n(3);
                // `""""` at end of triple-quoted string has trailing extra quotes
                while c.peek() == b'"' {
                    c.bump();
                }
                if c.peek() == b'B' {
                    c.bump();
                }
                return STRING;
            }
            c.bump_char();
        }
    }
    c.bump();
    while !c.at_end() {
        match c.peek() {
            b'\\' => {
                c.bump();
                if !c.at_end() {
                    c.bump_char();
                }
            }
            b'"' => {
                c.bump();
                if c.peek() == b'B' {
                    c.bump();
                }
                return STRING;
            }
            _ => c.bump_char(),
        }
    }
    BAD_STRING
}

fn scan_verbatim_string(c: &mut Cursor) -> Kind {
    c.bump(); // `"`
    while !c.at_end() {
        if c.peek() == b'"' {
            c.bump();
            if c.peek() == b'"' {
                c.bump();
                continue;
            }
            if c.peek() == b'B' {
                c.bump();
            }
            return STRING;
        }
        c.bump_char();
    }
    BAD_STRING
}

fn is_interpolated_string_start(c: &Cursor) -> bool {
    let rest = c.rest();
    let mut i = 0;
    while i < rest.len() && rest[i] == b'$' {
        i += 1;
    }
    if i == 0 || i >= rest.len() {
        return false;
    }
    if rest[i] == b'"' {
        return true;
    }
    i == 1 && rest[i] == b'@' && rest.get(i + 1) == Some(&b'"')
}

fn scan_interpolated_string(c: &mut Cursor) -> Kind {
    let mut dollars = 0usize;
    while c.peek() == b'$' {
        c.bump();
        dollars += 1;
    }
    if dollars == 1 && c.peek() == b'@' && c.peek_at(1) == b'"' {
        c.bump();
        return scan_interpolated_verbatim(c);
    }
    if c.starts_with(b"\"\"\"") {
        return scan_string(c);
    }
    c.bump(); // `"`
    let mut brace_depth = 0u32;
    while !c.at_end() {
        match c.peek() {
            b'\\' if brace_depth == 0 => {
                c.bump();
                if !c.at_end() {
                    c.bump_char();
                }
            }
            b'"' if brace_depth == 0 => {
                c.bump();
                return STRING;
            }
            b'"' if brace_depth > 0 => {
                scan_string(c);
            }
            b'{' => {
                if brace_depth == 0 && c.peek_at(1) == b'{' {
                    c.bump_n(2);
                } else {
                    brace_depth += 1;
                    c.bump();
                }
            }
            b'}' => {
                if brace_depth == 0 && c.peek_at(1) == b'}' {
                    c.bump_n(2);
                } else if brace_depth > 0 {
                    brace_depth -= 1;
                    c.bump();
                } else {
                    c.bump();
                }
            }
            _ => c.bump_char(),
        }
    }
    BAD_STRING
}

fn scan_interpolated_verbatim(c: &mut Cursor) -> Kind {
    c.bump(); // `"`
    let mut brace_depth = 0u32;
    while !c.at_end() {
        match c.peek() {
            b'"' if brace_depth == 0 => {
                c.bump();
                if c.peek() == b'"' {
                    c.bump();
                    continue;
                }
                return STRING;
            }
            b'"' if brace_depth > 0 => {
                scan_string(c);
            }
            b'{' => {
                if brace_depth == 0 && c.peek_at(1) == b'{' {
                    c.bump_n(2);
                } else {
                    brace_depth += 1;
                    c.bump();
                }
            }
            b'}' => {
                if brace_depth == 0 && c.peek_at(1) == b'}' {
                    c.bump_n(2);
                } else if brace_depth > 0 {
                    brace_depth -= 1;
                    c.bump();
                } else {
                    c.bump();
                }
            }
            _ => c.bump_char(),
        }
    }
    BAD_STRING
}

fn scan_operator(c: &mut Cursor) -> Kind {
    let start = c.pos();
    // Single-char brackets/delimiters inside operator runs must stop the run
    // (e.g. `|]` or `|}` or `@>` or `@@>` or `//` or `(*` or `>]` or `@"` or `$"`)
    let first = c.peek();
    // `<` and `>` as single tokens when they delimit generics/comparisons, unless
    // part of a known multi-char operator (`<=`, `>=`, `<>`, `<-`, `<|`, `<<`, `>>`, `>=>`, etc.).
    // Note: in F#, `>>` can also close nested generics `List<Option<int>>`!
    // Check known exact tokens first, then custom symbolic operator runs.
    if first == b'<' || first == b'>' {
        let next = c.peek_at(1);
        if first == b'<' && !matches!(next, b'=' | b'>' | b'-' | b'|' | b'<' | b'!' | b'*' | b'+' | b'/' | b'%' | b'^' | b'&' | b'?' | b'~' | b'$') {
            c.bump();
            return LT;
        }
        // Nested generic closing (`IModelValidation<'T>>`, `A<B<int>>>`): when `>`
        // immediately follows an identifier/type-var/bracket/`>`, emit a single `GT`
        // rather than merging into `>>` (`COMPOSE`) or `>>>` (`OP`).
        if first == b'>' && next == b'>' {
            let prev = c.behind(1);
            if prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'\'' | b']' | b')' | b'>') {
                c.bump();
                return GT;
            }
        }
        if first == b'>' && !matches!(next, b'=' | b'>' | b'|' | b'<' | b'!' | b'*' | b'+' | b'/' | b'%' | b'^' | b'&' | b'?' | b'~' | b'$' | b'-') {
            c.bump();
            return GT;
        }
    }
    c.bump();
    while !c.at_end() {
        let b = c.peek();
        if !is_op_byte(b) {
            break;
        }
        // Do not eat into `//`, `@"`, `$"`, `|]`, `|}`, `@>`, `@@>`
        if b == b'/' && c.peek_at(1) == b'/' { break; }
        if b == b'@' && c.peek_at(1) == b'"' { break; }
        if b == b'$' && is_interpolated_string_start(c) { break; }
        if b == b'|' && matches!(c.peek_at(1), b']' | b'}') { break; }
        if b == b'@' && c.peek_at(1) == b'>' { break; }
        // Keep `=` separate after `>`/`<`? No, `>=`/`<=` are 2-char. Keep `|` after `=`? No, `|=` is 2-char.
        // Stop before unary `-`/`!` when previous is `=`/`|`/`<`? Wait: `=-1` is `=` then `-` `1`!
        let so_far = c.since(start);
        if so_far == b"=" && matches!(b, b'-' | b'!' | b'+' | b'~') { break; }
        if so_far == b"|" && matches!(b, b'-' | b'!' | b'~') { break; }
        if so_far == b"->" || so_far == b"<-" || so_far == b"|>" || so_far == b"<|" { break; }
        if b == b'>' && so_far == b"-" { c.bump(); break; }
        if b == b'-' && so_far == b"<" { c.bump(); break; }
        if so_far == b"!" && b != b'=' && b != b'!' { break; }
        if so_far == b"~" && b != b'~' && b != b'-' && b != b'+' { break; }
        c.bump();
    }
    match c.since(start) {
        b"|" => BAR,
        b"=" => ASSIGN,
        b"<" => LT,
        b">" => GT,
        b"->" => ARROW,
        b"+" => PLUS,
        b"-" => MINUS,
        b"*" => STAR,
        b"&" | b"&&" => AMP,
        b"!" | b"?" | b"~" => PREFIX_OP,
        other if (other[0] == b'~' || (other[0] == b'!' && other != b"!=")) => PREFIX_OP,
        _ => OP,
    }
}

/// `'a'`, `'\n'`, `'\u0020'`, `'a'B` are `CHAR`; `'T`, `'a`, `'State` are `TYPE_VAR`.
fn char_or_type_var(c: &mut Cursor) -> Kind {
    let rest = c.rest();
    // Check character literal: `'...'`
    if rest.len() >= 3 && rest[1] == b'\\' {
        // Escaped char: `'\n'`, `'\''`, `'\x41'`, `'\u1234'`, `'\U0001F600'`, `'\123'`
        let mut i = 2;
        if i < rest.len() {
            match rest[i] {
                b'u' => { i += 1; while i < rest.len() && i < 7 && rest[i].is_ascii_hexdigit() { i += 1; } }
                b'U' => { i += 1; while i < rest.len() && i < 11 && rest[i].is_ascii_hexdigit() { i += 1; } }
                b'x' => { i += 1; while i < rest.len() && i < 5 && rest[i].is_ascii_hexdigit() { i += 1; } }
                b'0'..=b'9' => { while i < rest.len() && i < 5 && rest[i].is_ascii_digit() { i += 1; } }
                _ => { i += 1; }
            }
        }
        if rest.get(i) == Some(&b'\'') {
            c.bump_n(i + 1);
            if c.peek() == b'B' {
                c.bump();
            }
            return CHAR;
        }
    } else if rest.len() >= 3 && rest[1] != b'\n' && rest[1] != b'\r' && rest[1] != b'\'' {
        // Single UTF-8 character followed immediately by `'`
        let ch_len = std::str::from_utf8(&rest[1..])
            .ok()
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
        if rest.get(1 + ch_len) == Some(&b'\'') {
            c.bump_n(2 + ch_len);
            if c.peek() == b'B' {
                c.bump();
            }
            return CHAR;
        }
    }
    // Generic type variable `'a`, `'T`, `'State`
    if rest.len() >= 2 && (rest[1].is_ascii_alphabetic() || rest[1] == b'_') {
        c.bump();
        c.eat_while(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'');
        return TYPE_VAR;
    }
    c.bump();
    OP
}

fn bang_keyword(text: &[u8]) -> Option<Kind> {
    match text {
        b"let" | b"use" | b"and" => Some(KW_LET),
        b"do" => Some(KW_DO),
        b"match" => Some(KW_MATCH),
        b"return" | b"yield" => Some(IDENT),
        _ => None,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        b"namespace" => KW_NAMESPACE,
        b"open" => KW_OPEN,
        b"let" | b"use" => KW_LET,
        b"mutable" => KW_MUTABLE,
        b"private" | b"internal" | b"public" => KW_ACCESS,
        b"rec" | b"inline" | b"static" => KW_MOD,
        b"type" => KW_TYPE,
        b"member" | b"override" | b"default" | b"abstract" => KW_MEMBER,
        b"interface" => KW_INTERFACE,
        b"inherit" => KW_INHERIT,
        b"val" => KW_VAL,
        b"new" => KW_NEW,
        b"exception" => KW_EXCEPTION,
        b"extern" => KW_EXTERN,
        b"struct" => KW_STRUCT,
        b"class" => KW_CLASS,
        b"end" => KW_END,
        b"begin" => KW_BEGIN,
        b"lazy" => KW_LAZY,
        b"match" => KW_MATCH,
        b"with" => KW_WITH,
        b"if" => KW_IF,
        b"then" => KW_THEN,
        b"else" => KW_ELSE,
        b"elif" => KW_ELIF,
        b"for" => KW_FOR,
        b"in" => KW_IN,
        b"to" => KW_TO,
        b"downto" => KW_DOWNTO,
        b"do" => KW_DO,
        b"done" => KW_DONE,
        b"while" => KW_WHILE,
        b"fun" => KW_FUN,
        b"function" => KW_FUNCTION,
        b"try" => KW_TRY,
        b"finally" => KW_FINALLY,
        b"of" => KW_OF,
        b"as" => KW_AS,
        b"when" => KW_WHEN,
        b"and" => KW_AND,
        b"or" => OP,
        b"null" => KW_NULL,
        _ => IDENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        (
            "Program.fs",
            &[
                "module_declaration",
                "open_declaration",
                "let_binding",
                "let_binding",
                "let_binding",
                "expression_statement",
            ],
        ),
        (
            "Types.fs",
            &["module_declaration", "type_declaration", "type_declaration", "type_declaration", "let_binding"],
        ),
        (
            "Params.fs",
            &["module_declaration", "let_binding", "let_binding", "let_binding"],
        ),
        (
            "Attributes.fs",
            &["module_declaration", "type_declaration", "type_declaration", "let_binding"],
        ),
        (
            "Pipeline.fs",
            &[
                "module_declaration",
                "let_binding",
                "let_binding",
                "let_binding",
                "let_binding",
                "let_binding",
            ],
        ),
        ("Loops.fs", &["module_declaration", "let_binding", "let_binding", "let_binding"]),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("fsharp", &FSHARP, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "fsharp_broken.fs",
            &FSHARP,
            &["module_declaration", "let_binding", "let_binding", "let_binding"],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("fsharp", &FSHARP);
        harness::dump("malformed", &FSHARP);
    }

    #[test]
    fn lexes_a_char_a_string_and_a_comment() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"let c = 'a'\nlet s = \"hi\" // note\n";
        let mut tokens = Tokens::default();
        lex(src, &FSHARP, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| FSHARP.name(tokens.kind[i]))
            .filter(|kind| !matches!(*kind, "whitespace" | "newline" | "indent" | "dedent"))
            .collect();
        assert_eq!(kinds, ["let", "identifier", "=", "char", "let", "identifier", "=", "string_literal", "comment"]);
    }

    #[test]
    fn lexes_type_vars_strings_backticks_and_attributes() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"[<AutoOpen>]\nlet inline ``my op``<'T, ^U> (x: 'T | null) = @\"a\"\"b\", $\"v={x}\", '\\u0020'\n";
        let mut tokens = Tokens::default();
        lex(src, &FSHARP, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| FSHARP.name(tokens.kind[i]))
            .filter(|kind| !matches!(*kind, "whitespace" | "newline" | "indent" | "dedent"))
            .collect();
        assert!(kinds.contains(&"attribute"));
        assert!(kinds.contains(&"type_variable"));
        assert!(!kinds.contains(&"bad_string"));
        assert!(!kinds.contains(&"UNKNOWN"));
    }

    #[test]
    fn parses_modern_fsharp_constructs_without_errors() {
        let src = br#"
namespace Giraffe

[<AutoOpen>]
module internal ModelValidation =
    type IModelValidation<'T> =
        abstract member Validate: unit -> Result<'T, HttpHandler>

    type OptionBuilder() =
        member __.Bind(v, f) = Option.bind f v
        member __.Return v = Some v

    let validateModel<'T when 'T :> IModelValidation<'T>> (f: 'T -> HttpHandler) (model: 'T) : HttpHandler =
        if isNull (box model) then
            failwith "null"
        else
            match model.Validate() with
            | Ok _ -> f model
            | Error err -> err

    let (|Active|_|) (x: string | null) =
        for i = 0 to 10 do
            arr.[i] <- i
        try Some x with _ -> None
"#;
        let parsed = harness::parse(&FSHARP, src);
        assert_eq!(parsed.errors, 0, "unexpected errors:\n{}", harness::sexp(&FSHARP, src));
        assert!(parsed.complete);
    }

    #[test]
    fn parses_infix_amp_operators_comprehensions_and_multiline_constructs() {
        let src = br#"
namespace GrammarCoverage

module Ops =
    let inline (+) a b = (# "add" a b : int #)
    let inline (?+) (x: int) y = x + y
    let inline (?+?) x y = x + y
    let inline hashNested x = (# "or" (# "shl" x 16 : int #) x : int #)

    type Empty = class end

    type 'T wrapper =
        | Wrap of
            value: 'T *
            tag: int
    and 'T refAlias = 'T wrapper

    type Counter() =
        static let mutable count = 0
        static do count <- count + 1
        member _.Next
            (step: int)
            =
            let ok =
                step > 0 &&
                count >= 0 ||
                step = 0
            let arr = [| for i in 0 .. step -> i + count |]
            let tail = arr[1..step]
            let sum = (let a = Checked.(+) step 1
                       let b = (~+) a
                       (~~~) b)
            let ptr = &count
            match ok with
            | true when
                sum > 0 &&
                tail.Length >= 0 -> ptr
            | _ -> ptr
"#;
        let parsed = harness::parse(&FSHARP, src);
        assert_eq!(parsed.errors, 0, "unexpected errors:\n{}", harness::sexp(&FSHARP, src));
        assert!(parsed.complete);
    }
}
