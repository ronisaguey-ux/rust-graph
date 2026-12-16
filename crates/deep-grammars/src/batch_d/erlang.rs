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

    forms: _form*,

    _form: attribute | function_definition,

    attribute: "-" attribute_name [declaration_name] [attribute_group] [attribute_tail] ".",
    declaration_name: ATOM | QUOTED_ATOM,
    attribute_tail: attribute_type | spec_clause | _expression,
    spec_clause: [guard] "->" _expression [spec_guard] (";" spec_continuation)*,
    spec_continuation: [parameter_group] [guard] "->" _expression [spec_guard],
    /// A spec's trailing guard is comma-separated: a `;` there starts the next
    /// clause (`; (Args) -> ...`), so it is not a guard alternative.
    spec_guard: "when" _expression ("," _expression)*,
    attribute_type: "::" _expression,
    attribute_group: "(" [attribute_arguments] ")",
    attribute_name: ATOM | NAME,
    /// A macro body is not an expression: `-define(M, A -> B; C)` is real, so
    /// punctuation that cannot start an expression is accepted as its own item.
    attribute_arguments: attribute_argument*,
    attribute_argument: _expression [guard] | ARROW | COMMA | SEMI | PIPE | LIST_SEP | ASSOC | UPDATE | GENERATOR,

    function_definition: function_head (";" function_head)* ".",
    function_head: function_name parameter_group [guard] "->" body,
    parameter_group: "(" [parameters] ")",
    function_name: ATOM | QUOTED_ATOM,
    parameters: _expression ("," _expression)*,

    guard: "when" guard_sequence,
    guard_sequence: _expression guard_tail*,
    /// A `;` continues a guard only when the guard's `->` follows it: in a
    /// `-spec` the same `;` starts the next clause, whose parameter list
    /// `(A, B) ->` is not a guard expression.
    guard_tail: "," _expression | &(";" _expression (("," | ";") _expression)* "->") ";" _expression,
    body: _expression ("," _expression)*,

    _expression: precedence _primary {
        right "::" => type_annotation,
        left "|" => type_union,
        left ".." => range_expression,
        right "=" => match_expression,
        left "!" => send_expression,
        left "or" | "and" | "andalso" | "orelse" => logical_expression,
        left "==" | "/=" | "=:=" | "=/=" | "<" | ">" | "=<" | ">=" => comparison,
        left "++" | "--" => list_operation,
        left "+" | "-" => arithmetic,
        left "bor" | "bxor" | "band" | "bsl" | "bsr" => bitwise,
        left "*" | "/" => arithmetic,
        left "div" | "rem" => arithmetic,
        prefix "not" | "-" | "+" | "catch" => unary,
        postfix call_arguments => call,
        postfix &(":" module_name call_arguments) module_call => remote_call,
        postfix map_update => map_update_expression,
        postfix record_suffix => record_update,
        postfix "." NAME => record_access,
        postfix STRING => string_concat,
    },

    call_arguments: "(" [(argument %? ",")] ")",
    argument: _expression,
    module_name: ATOM | VARIABLE | QUOTED_ATOM | "type" | "module" | "export" | "import" | "record" | "include" | "define" | "spec" | "behaviour",
    module_call: ":" module_name [call_arguments],

    _primary:
        ATOM
        | VARIABLE
        | QUOTED_ATOM
        | NUMBER
        | STRING
        | CHAR
        | "true"
        | "false"
        | "module"
        | NAME
        | ELLIPSIS
        | paren_expression
        | list_literal
        | tuple_literal
        | case_expression
        | if_expression
        | fun_expression
        | begin_expression
        | receive_expression
        | try_expression
        | map_literal
        | record_ref
        | binary_literal
        | maybe_expression
        | macro_reference,

    paren_expression: "(" _expression ")",
    list_literal: "[" [(list_item %? ",")] [list_tail] [list_comp_tail] "]",
    list_comp_tail: "||" qualifier ("," qualifier)*,
    list_item: _expression,
    list_tail: "|" _expression,
    tuple_literal: "{" [(_expression %? ",")] "}",
    qualifier: _expression ["<-" _expression] ["&&" qualifier],
    case_expression: "case" _expression "of" case_clauses "end",
    case_clauses: case_clause (";" case_clause)*,
    case_clause: _expression [guard] "->" body,
    if_expression: "if" case_clauses "end",
    fun_expression: "fun" fun_form,
    fun_form: &(fun_type_body) fun_type_body | &(fun_ref_body) fun_ref_body | [VARIABLE] anonymous_clauses "end",
    fun_type_body: "(" fun_inner ")",
    fun_inner: parameter_group "->" _expression,
    fun_ref_body: _primary [module_call] "/" _expression,
    anonymous_clauses: anonymous_clause (";" anonymous_clause)*,
    anonymous_clause: parameter_group [guard] "->" body,
    begin_expression: "begin" body "end",
    receive_expression: "receive" [case_clauses] [after_clause] "end",
    after_clause: "after" _expression "->" body,
    try_expression: "try" body ["of" case_clauses] [catch_clause] ["after" body] "end",
    catch_clause: "catch" catch_clauses,
    catch_clauses: catch_item (";" catch_item)*,
    catch_item: _expression [":" _expression] [":" _expression] [guard] "->" body,
    map_literal: "#" map_body,
    map_update: "#" map_body,
    /// A record expression is a body or a field access, never a bare name:
    /// `#rec.method_type` has no body, and leaving the dot optional let the
    /// form terminator take it (`.method_type, Ms` became a new form).
    record_ref: "#" record_name (record_body | "." record_field_name),
    record_suffix: "#" record_name (record_body | "." record_field_name),
    record_name: ATOM | VARIABLE | QUOTED_ATOM,
    record_field_name: ATOM | VARIABLE | QUOTED_ATOM,
    record_body: "{" [(record_field %? ",")] "}",
    record_field: _expression,
    map_body: "{" [(map_field %? ",")] "}",
    map_field: _expression [map_assoc],
    map_assoc: ("=>" | ":=") _expression,
    binary_literal: "<<" [(binary_item %? ",")] ">>",
    binary_item: binary_value [":" binary_value] [binary_type],
    binary_value: _primary binary_postfix*,
    binary_postfix: call_arguments | record_suffix | map_update,
    binary_type: "/" binary_type_value [":" _expression],
    binary_type_value: binary_value ("-" binary_value)*,
    maybe_expression: "maybe" maybe_body ["else" case_clauses] "end",
    maybe_body: maybe_item ("," maybe_item)*,
    maybe_item: _expression ["?=" _expression],
    macro_reference: "?" "?"? (ATOM | VARIABLE | NAME),
} }

pub fn lex_erlang(c: &mut Cursor) -> Kind {
    use crate::deep::syntax::{COMMENT, UNKNOWN, WHITESPACE};
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'%' => { lex::line_comment(c); COMMENT }
        b'"' if c.peek_at(1) == b'"' && c.peek_at(2) == b'"' => {
            // `"""` doc strings (OTP 27): the closing quotes may be lines away.
            c.bump_n(3);
            while !c.at_end() {
                if c.peek() == b'"' && c.peek_at(1) == b'"' && c.peek_at(2) == b'"' {
                    c.bump_n(3);
                    break;
                }
                c.bump_char();
            }
            STRING
        }
        b'"' => if lex::quoted(c, b'"') { STRING } else { BAD_STRING },
        b'\'' => if lex::quoted(c, b'\'') { QUOTED_ATOM } else { BAD_STRING },

        b'0'..=b'9' => {
            lex::number(c);
            // `16#FF`: Erlang writes a base as `Base#Digits`.
            if c.peek() == b'#' {
                c.bump();
                c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            }
            NUMBER
        }
        b'a'..=b'z' => {
            let start = c.rest();
            let length = c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'@'));
            // `-module`, `-export`, `-spec`: after `-` the word is a form name
            // whatever it spells elsewhere.
            if c.previous() == MINUS {
                return ATOM;
            }
            keyword(&start[..length])
        }
        b'A'..=b'Z' | b'_' => {
            c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'@'));
            VARIABLE
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' => { c.bump_n(3); ELLIPSIS }
        b'.' if c.peek_at(1) == b'.' => { c.bump_n(2); RANGE }
        b'.' => { c.bump(); DOT }
        b':' if c.peek_at(1) == b':' => { c.bump_n(2); DOUBLE_COLON }
        b':' if c.peek_at(1) == b'=' => { c.bump_n(2); UPDATE }
        b':' => { c.bump(); COLON }
        b'#' => { c.bump(); HASH }
        b'?' if c.peek_at(1) == b'=' => { c.bump_n(2); MATCH_OP }
        b'?' => { c.bump(); QUESTION }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); ZIPPED }
        // `$a`, `$\n`, `$\\`, `$\x{1F600}`: a character literal, one Erlang
        // value. The byte after `$` is the value, or an escape that runs on.
        b'$' => {
            c.bump();
            if c.peek() == b'\\' {
                c.bump();
                if c.peek() == b'x' { c.bump(); }
                if c.peek() == b'{' {
                    while c.peek() != 0 && c.peek() != b'}' { c.bump(); }
                    c.eat(b'}');
                } else {
                    c.eat_while(|b| b.is_ascii_alphanumeric());
                }
            } else {
                c.bump_char();
            }
            CHAR
        }
        b'=' if c.peek_at(1) == b':' && c.peek_at(2) == b'=' => { c.bump_n(3); EXACTLY }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' if c.peek_at(1) == b'/' && c.peek_at(2) == b'=' => { c.bump_n(3); NOT_EXACTLY }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); ASSOC }
        b'=' if c.peek_at(1) == b'<' => { c.bump_n(2); LE }
        b'=' => { c.bump(); ASSIGN }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'/' => { c.bump(); SLASH }
        b'<' if c.peek_at(1) == b'<' => { c.bump_n(2); BIN_OPEN }
        b'<' if c.peek_at(1) == b'-' => { c.bump_n(2); GENERATOR }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.peek_at(1) == b'>' => { c.bump_n(2); BIN_CLOSE }
        b'>' => { c.bump(); GT }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); PLUS_PLUS }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); MINUS_MINUS }
        b'-' => { c.bump(); MINUS }
        b'*' => { c.bump(); STAR }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); LIST_SEP }
        b'|' => { c.bump(); PIPE }
        b'!' => { c.bump(); SEND }
        _ => UNKNOWN,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        b"export" => KW_EXPORT,
        b"import" => KW_IMPORT,
        b"behaviour" => KW_BEHAVIOUR,
        b"include" => KW_INCLUDE,
        b"define" => KW_DEFINE,
        b"ifdef" => KW_IFDEF,
        b"endif" => KW_ENDIF,
        b"spec" => KW_SPEC,
        b"type" => KW_TYPE,
        b"record" => KW_RECORD,
        b"when" => KW_WHEN,
        b"of" => KW_OF,
        b"end" => KW_END,
        b"case" => KW_CASE,
        b"if" => KW_IF,
        b"receive" => KW_RECEIVE,
        b"after" => KW_AFTER,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"fun" => KW_FUN,
        b"begin" => KW_BEGIN,
        b"maybe" => KW_MAYBE,
        b"else" => KW_ELSE,
        b"andalso" => KW_ANDALSO,
        b"orelse" => KW_ORELSE,
        b"true" => KW_TRUE,
        b"false" => KW_FALSE,
        b"div" => DIV,
        b"rem" => REM,
        b"and" => AND,
        b"or" => OR,
        b"band" => BAND,
        b"bor" => BOR,
        b"bxor" => BXOR,
        b"bsl" => BSL,
        b"bsr" => BSR,
        b"not" => NOT,
        _ => ATOM,
    }
}
