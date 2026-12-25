//! Elm: the head of a module, types, ports, equations, and the expressions and
//! patterns in them.
//!
//! `elm_tokens` decides what each token is where it stands, and where the
//! blocks after `let` and `of` open and close. The lexer-side reader cuts with
//! the same file, and the grammar is left with no choice that depends on a
//! column.
//!
//! Shapes worth knowing:
//!
//! - **An expression is flat**: values and operators are siblings, since a
//!   package can declare operators of its own. A call is two values next to
//!   each other.
//! - **A pattern is an expression**: `->` or `=` after it makes it one.
//! - **The items of a bracket are flat** as well, with what separates them. A
//!   record, its type and its pattern are one shape.
//! - **`else if` stays on one level**, so a long chain of them is not deep.

use std::cell::RefCell;

use super::elm_tokens::{Bracket, Class, Cutter};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { ELM {
    name = "elm";
    lex = lex_elm;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        LBRACE = "{" open records,
        RBRACE = "}" close records,
        /// The columns that open and close a block.
        INDENT = "indent" open blocks,
        DEDENT = "dedent" close blocks,

        SEMI = ";",
        COMMA = ",",
        ASSIGN = "=",
        BAR = "|",
        ARROW = "->",
        COLON = ":",
        BACKSLASH = "\\",
        DOTS = "..",

        OPERATOR = "operator",
        MINUS = "minus",
        FIELD = "field",
        NAME = "variable",
        CONSTRUCTOR = "constructor",
        CONSTANT = "constant",
        BAD_LITERAL = "bad_literal" bad,

        /// `effect` or `port` before `module`.
        MODIFIER = "modifier",
        KW_MODULE = "module",
        KW_WHERE = "where",
        KW_EXPOSING = "exposing",
        KW_IMPORT = "import",
        KW_AS = "as",
        KW_TYPE = "type",
        KW_ALIAS = "alias",
        KW_PORT = "port",
        KW_INFIX = "infix",
        KW_LET = "let",
        KW_IN = "in",
        KW_CASE = "case",
        KW_OF = "of",
        KW_IF = "if",
        KW_ELSE_IF = "else_if",
        KW_THEN = "then",
        KW_ELSE = "else",
    }

    program: _lines,
    _lines: [_line] (";" [_line])*,
    _line:
        module_header
        | import_declaration
        | type_declaration
        | port_declaration
        | infix_declaration
        | equation,

    module_header: [MODIFIER] "module" CONSTRUCTOR ["where" record] [exposing],
    import_declaration: "import" CONSTRUCTOR ["as" CONSTRUCTOR] [exposing],
    exposing: "exposing" group,

    type_declaration: "type" ["alias"] type_expression ["=" type_expression ("|" type_expression)*],
    port_declaration: "port" expression [type_annotation] [assigned],
    /// `infix left 5 (|=) = keeper`, and the older `infixl 5 |=`
    infix_declaration: "infix" (NAME | CONSTANT | OPERATOR)* [group] [assigned],
    equation: expression [type_annotation] [assigned],
    assigned: "=" expression,
    type_annotation: ":" type_expression,

    /// Values and what stands between them, with no level to it.
    expression: _piece+,
    _piece:
        NAME
        | CONSTRUCTOR
        | CONSTANT
        | OPERATOR
        | MINUS
        | FIELD
        | alias_pattern
        | group
        | list
        | record
        | lambda_expression
        | let_expression
        | if_expression
        | case_expression,
    alias_pattern: "as" NAME,

    lambda_expression: "\\" expression "->" expression,
    let_expression: "let" declarations "in" expression,
    declarations: INDENT _lines DEDENT,
    if_expression: "if" _branch ("else" "else_if" _branch)* "else" expression,
    _branch: expression "then" expression,
    case_expression: "case" expression "of" alternatives,
    alternatives: INDENT [alternative] (";" [alternative])* DEDENT,
    alternative: expression "->" expression,

    group: "(" _item* ")",
    list: "[" _item* "]",
    record: "{" _item* "}",
    _item: expression | "," | "|" | "=" | ":" | "->" | "..",

    type_expression: (NAME | CONSTRUCTOR | "->" | group | record)+,
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

/// One token at the cursor.
pub fn lex_elm(c: &mut Cursor) -> Kind {
    let (class, end, owes) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if c.pos() == 0 {
            *cutter = Cutter::default();
        }
        let (class, end) = cutter.next(c.source(), c.pos());
        (class, end, cutter.owes())
    });
    let text = &c.source()[c.pos()..end];
    c.bump_n(end - c.pos());
    c.owe(owes);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Semicolon => SEMI,
        Class::Name => NAME,
        Class::Constructor => CONSTRUCTOR,
        Class::Constant => CONSTANT,
        Class::Broken => BAD_LITERAL,
        Class::Keyword => keyword(text),
        Class::ElseIf => KW_ELSE_IF,
        Class::Modifier => MODIFIER,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Operator => OPERATOR,
        Class::Minus => MINUS,
        Class::Field => FIELD,
        Class::Comma => COMMA,
        Class::Equals => ASSIGN,
        Class::Bar => BAR,
        Class::Arrow => ARROW,
        Class::Colon => COLON,
        Class::Lambda => BACKSLASH,
        Class::Dots => DOTS,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Record => (LBRACE, RBRACE),
        Bracket::Block => (INDENT, DEDENT),
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        b"where" => KW_WHERE,
        b"exposing" => KW_EXPOSING,
        b"import" => KW_IMPORT,
        b"as" => KW_AS,
        b"type" => KW_TYPE,
        b"alias" => KW_ALIAS,
        b"port" => KW_PORT,
        b"let" => KW_LET,
        b"in" => KW_IN,
        b"case" => KW_CASE,
        b"of" => KW_OF,
        b"if" => KW_IF,
        b"then" => KW_THEN,
        b"else" => KW_ELSE,
        _ => KW_INFIX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch_f::harness;

    fn assert_reads(src: &str) {
        let parsed = harness::parse(&ELM, src.as_bytes());
        assert_eq!(parsed.errors, 0, "{src}\n{}", harness::sexp(&ELM, src.as_bytes()));
    }

    #[test]
    fn heads_of_modules() {
        assert_reads("module A.B exposing\n  ( Msg(..)\n  , (|=), view\n  )\n\nimport Html.Attributes as At exposing (class, type_)\nimport Dict\n");
        assert_reads("effect module Http where { command = MyCmd, subscription = MySub } exposing (..)\n");
        assert_reads("port module Main exposing (..)\n\nport save : String -> Cmd msg\n\ninfix left 5 (|=) = keeper\ninfixl 5 =>\n");
    }

    #[test]
    fn types() {
        assert_reads("type alias Model a = { a | user : { name : String }, f : (Int -> a, ()) }\n");
        assert_reads("type Msg\n    = Got (Result Http.Error String)\n    | Moved { x : Int }\n    | Never\n");
    }

    #[test]
    fn expressions() {
        for src in [
            "f { x, y } (( a, _ ) as pair) = { pair | x = -x, y = \\_ -> .name pair }\n",
            "f x =\n    if x then\n        1\n    else if y then\n        2\n    else\n        3\n",
            "f =\n    case x of\n        Just { y } ->\n            let\n                z : Int\n                z = y\n            in\n            z\n\n        a :: _ as all ->\n            all\n",
            "f =\n    xs\n        |> List.map (\\x -> case x of\n            A -> 1\n            B -> 2)\n        |> g [ .a, (+) 1, [glsl| void main () {} |] ]\n",
        ] {
            assert_reads(src);
        }
    }
}
