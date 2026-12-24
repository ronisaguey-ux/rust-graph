//! Nim: routines, types, sections, statements that are values and calls that
//! take a body, with the precedence levels of the Nim manual.
//!
//! `nim_tokens` decides what each token is where it stands: where a block opens
//! and closes and a statement ends, also in a bracket, whether a space hands
//! arguments to a call, what a `:` and a `=` open. The lexer-side reader cuts
//! with the same file, and the grammar is left with no choice that depends on a
//! blank.
//!
//! Shapes worth knowing:
//!
//! - **A statement is also a value**: `let x = if a: b else: c`, and the last
//!   line of a block is what the block results in.
//! - **A declaration is an expression**: `a*, b: int = 3` is a list whose last
//!   item assigns to a `:` pair. So are a parameter, a field and a named argument.
//! - **A procedure, its type and an anonymous one are one shape**, a
//!   `routine_definition`: only the first has a name and only a type no body.
//! - **The items of a bracket are flat**: elements and separators are siblings.
//! - **A pragma follows what it is about**: `x {.a.}` is `annotated`. One that
//!   stands alone is a value, and may take a body as a call does.

use std::cell::RefCell;

use super::nim_scan::Level;
use super::nim_tokens::{Bracket, Class, Cutter};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { NIM {
    name = "nim";
    lex = lex_nim;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        LBRACE = "{" open tables,
        RBRACE = "}" close tables,
        LOOKUP_OPEN = "lookup_open" open lookups,
        LOOKUP_CLOSE = "lookup_close" close lookups,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        PRAGMA_OPEN = "{." open pragmas,
        PRAGMA_CLOSE = ".}" close pragmas,
        INDENT = "indent" open blocks,
        DEDENT = "dedent" close blocks,

        NEWLINE = "newline",
        /// The space before the arguments of a call without parentheses.
        ARGUMENT = "argument_space",
        SINGLE = "single_space",
        COMMA = ",",
        LIST_COMMA = "list_comma",
        ARGUMENT_COMMA = "argument_comma",
        SEMI = ";",
        ALSO = "also",
        DOT = ".",

        THEN = "then_colon",
        DO_COLON = "do_colon",
        BODY = "body_equals",
        COLON = ":",
        ASSIGN = "=",
        EXPORT = "export_mark",

        ARROW = "arrow_operator",
        UPDATE = "update_operator",
        OTHER = "other_operator",
        OR = "or_operator",
        AND = "and",
        COMPARE = "comparison_operator",
        RANGE = "range_operator",
        JOIN = "join_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "power_operator",
        PREFIX = "prefix_operator",

        IDENT = "identifier",
        CONSTANT = "constant",
        STRING = "string",
        RAW = "raw_string",
        BAD_STRING = "bad_string" bad,

        KW_ROUTINE = "routine",
        KW_IMPORT = "import",
        KW_FROM = "from",
        KW_INCLUDE = "include",
        KW_EXPORT = "export",
        KW_MIXIN = "mixin",
        KW_BIND = "bind",
        KW_TYPE = "type",
        KW_CONST = "const",
        KW_LET = "let",
        KW_VAR = "var",
        KW_USING = "using",
        KW_IF = "if",
        KW_WHEN = "when",
        KW_ELIF = "elif",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_IN = "in",
        KW_CASE = "case",
        KW_OF = "of",
        KW_TRY = "try",
        KW_EXCEPT = "except",
        KW_FINALLY = "finally",
        KW_BLOCK = "block",
        KW_DEFER = "defer",
        KW_STATIC = "static",
        KW_DO = "do",
        KW_DISCARD = "discard",
        KW_RETURN = "return",
        KW_RAISE = "raise",
        KW_YIELD = "yield",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_ASM = "asm",
        KW_CAST = "cast",
        KW_OBJECT = "object",
        KW_ENUM = "enum",
        KW_TUPLE = "tuple",
        KW_CONCEPT = "concept",
        INHERIT = "inherit",
    }

    module: _lines,
    _lines: [_statement] (NEWLINE [_statement])*,
    _statement: &_statement_word _keyworded | expression_statement,
    _statement_word:
        KW_ROUTINE
        | "import"
        | "from"
        | "include"
        | "export"
        | "mixin"
        | "bind"
        | "type"
        | "const"
        | "let"
        | "var"
        | "using"
        | "if"
        | "when"
        | "while"
        | "for"
        | "case"
        | "try"
        | "block"
        | "defer"
        | "static"
        | "discard"
        | "return"
        | "raise"
        | "yield"
        | "break"
        | "continue"
        | "asm",
    expression_statement: _list,
    _list: _expression (LIST_COMMA [_expression])*,

    /// What only a statement starts with. All of it is a value too.
    _keyworded:
        routine_definition
        | import_statement
        | from_statement
        | include_statement
        | export_statement
        | mixin_statement
        | bind_statement
        | type_section
        | const_section
        | let_section
        | var_section
        | using_section
        | if_statement
        | when_statement
        | while_statement
        | for_statement
        | case_statement
        | try_statement
        | block_statement
        | defer_statement
        | static_statement
        | discard_statement
        | return_statement
        | raise_statement
        | yield_statement
        | break_statement
        | continue_statement
        | asm_statement,

    suite: INDENT _lines DEDENT,
    /// The statements that share a line with what they are the body of.
    inline_body: _statement (ALSO [_statement])*,
    _body: suite | inline_body,

    routine_definition: KW_ROUTINE [IDENT] _header* [BODY [_body]],
    _header: EXPORT | index_arguments | lookup_arguments | table | parameters | pragma | result_type,
    result_type: ":" _expression@value,
    parameters: PARAMS_OPEN _items PARAMS_CLOSE,

    import_statement: "import" _list ["except" _list],
    from_statement: "from" _expression "import" _list,
    include_statement: "include" _list,
    export_statement: "export" _list ["except" _list],
    mixin_statement: "mixin" _list,
    bind_statement: "bind" _list,

    type_section: "type" [suite | _list],
    const_section: "const" [suite | _list],
    let_section: "let" [suite | _list],
    var_section: "var" [suite | _list],
    using_section: "using" [suite | _list],

    if_statement: "if" _expression THEN [_body] elif_clause* [else_clause],
    when_statement: "when" _expression THEN [_body] elif_clause* [else_clause],
    elif_clause: "elif" _expression THEN [_body],
    else_clause: "else" THEN [_body],
    while_statement: "while" _expression THEN [_body],
    for_statement: "for" _list "in" _expression THEN [_body],
    case_statement: "case" _expression [THEN] of_clause* elif_clause* [else_clause],
    of_clause: "of" _list THEN [_body],
    try_statement: "try" THEN [_body] except_clause* [finally_clause],
    except_clause: "except" [_list] THEN [_body],
    finally_clause: "finally" THEN [_body],
    block_statement: "block" [_expression] THEN [_body],
    defer_statement: "defer" THEN [_body],
    static_statement: "static" THEN [_body],

    discard_statement: "discard" [_expression@value],
    return_statement: "return" [_expression@value],
    raise_statement: "raise" [_expression@value],
    yield_statement: "yield" [_expression@value],
    break_statement: "break" [_expression@value],
    continue_statement: "continue",
    asm_statement: "asm" [pragma] STRING,

    _expression: precedence _primary {
        right "=" => assignment,
        right UPDATE => assignment,
        left ":" => pair,
        value: postfix colon_block => call_with_block,
        postfix do_block => call_with_block,
        argument: left ARROW => binary,
        left OTHER => binary,
        left OR => binary,
        left "and" => binary,
        left COMPARE => binary,
        left RANGE => binary,
        left JOIN => binary,
        left PLUS => binary,
        left TIMES => binary,
        right POWER => binary,
        prefix PREFIX => unary,
        postfix EXPORT => exported,
        postfix pragma => annotated,
        postfix "." IDENT => member,
        postfix call_arguments => call,
        postfix index_arguments => element_reference,
        postfix lookup_arguments => element_reference,
        postfix RAW => prefixed_string,
        postfix command_arguments => command_call,
    },

    /// `withLock a: ...`, and the arms a macro takes after its body.
    colon_block: DO_COLON [_body] _arm*,
    do_block: "do" [parameters] [result_arrow] THEN [_body],
    result_arrow: ARROW _expression@argument,
    _arm: of_clause | elif_clause | else_clause | except_clause | finally_clause,

    command_arguments: ARGUMENT _expression@argument (ARGUMENT_COMMA [_expression@argument])* | SINGLE _expression@argument,
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    lookup_arguments: LOOKUP_OPEN _items LOOKUP_CLOSE,
    parenthesized_expression: "(" _items ")",
    array: "[" _items "]",
    table: "{" _items "}",
    pragma: PRAGMA_OPEN _items PRAGMA_CLOSE,
    _items: (_expression | "," | LIST_COMMA | ";")*,

    cast_expression: "cast" [index_arguments] [call_arguments],
    object_type: "object" [pragma] [INHERIT _expression@value] [suite],
    enum_type: "enum" [pragma] [suite | _list],
    tuple_type: "tuple" [index_arguments | suite],
    concept_type: "concept" [_list] [suite],

    _primary:
        IDENT
        | CONSTANT
        | STRING
        | parenthesized_expression
        | array
        | table
        | pragma
        | cast_expression
        | object_type
        | enum_type
        | tuple_type
        | concept_type
        | _keyworded,
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_nim(c: &mut Cursor) -> Kind {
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
        Class::Newline => NEWLINE,
        Class::Argument => ARGUMENT,
        Class::Single => SINGLE,
        Class::Name => IDENT,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Raw => RAW,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Inherit => INHERIT,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::ListComma => LIST_COMMA,
        Class::ArgumentComma => ARGUMENT_COMMA,
        Class::Semicolon => SEMI,
        Class::Also => ALSO,
        Class::Then => THEN,
        Class::Do => DO_COLON,
        Class::Body => BODY,
        Class::Colon => COLON,
        Class::Assign => ASSIGN,
        Class::Export => EXPORT,
        Class::Dot => DOT,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Array => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Table => (LBRACE, RBRACE),
        Bracket::Lookup => (LOOKUP_OPEN, LOOKUP_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Pragma => (PRAGMA_OPEN, PRAGMA_CLOSE),
        Bracket::Block => (INDENT, DEDENT),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Arrow => ARROW,
        Level::Update => UPDATE,
        Level::Other => OTHER,
        Level::Or => OR,
        Level::And => AND,
        Level::Compare => COMPARE,
        Level::Range => RANGE,
        Level::Join => JOIN,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"import" => KW_IMPORT,
        b"from" => KW_FROM,
        b"include" => KW_INCLUDE,
        b"export" => KW_EXPORT,
        b"mixin" => KW_MIXIN,
        b"bind" => KW_BIND,
        b"type" => KW_TYPE,
        b"const" => KW_CONST,
        b"let" => KW_LET,
        b"var" => KW_VAR,
        b"using" => KW_USING,
        b"if" => KW_IF,
        b"when" => KW_WHEN,
        b"elif" => KW_ELIF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"for" => KW_FOR,
        b"in" => KW_IN,
        b"case" => KW_CASE,
        b"of" => KW_OF,
        b"try" => KW_TRY,
        b"except" => KW_EXCEPT,
        b"finally" => KW_FINALLY,
        b"block" => KW_BLOCK,
        b"defer" => KW_DEFER,
        b"static" => KW_STATIC,
        b"do" => KW_DO,
        b"discard" => KW_DISCARD,
        b"return" => KW_RETURN,
        b"raise" => KW_RAISE,
        b"yield" => KW_YIELD,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"asm" => KW_ASM,
        b"cast" => KW_CAST,
        b"object" => KW_OBJECT,
        b"enum" => KW_ENUM,
        b"tuple" => KW_TUPLE,
        b"concept" => KW_CONCEPT,
        _ => KW_ROUTINE,
    }
}
