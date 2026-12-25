//! Swift: declarations, statements, closures and expressions.
//!
//! `swift_tokens` decides what each token is where it stands: whether the end of
//! a line ends a statement, what a `{` opens, and whether a word is a name, a
//! label or the start of a declaration. The lexer-side reader cuts with the same
//! file, and the grammar is left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A string with code in it is a `string_literal`**: pieces and
//!   `interpolation`s, whose items are arguments. Any other string is one token.
//! - **A type is one token with its arguments**, as are `: T`, `-> T`, `as T`,
//!   the bounds of a generic, an import and a `typealias`.
//! - **What stands before a statement is a sibling of it**: modifiers,
//!   attributes, labels and the `case` of a `switch`.
//! - **A name that is declared is a `declared_name`** and no `identifier`, in a
//!   pattern too.
//! - **The conditions of a statement are flat**, and so are the items of a
//!   bracket: elements and separators are siblings.

use std::cell::RefCell;

use super::swift_scan::Level;
use super::swift_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { SWIFT {
    name = "swift";
    lex = lex_swift;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        GIVEN_OPEN = "given_open" open givens,
        GIVEN_CLOSE = "given_close" close givens,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        ACCESSORS_OPEN = "accessors_open" open accesses,
        ACCESSORS_CLOSE = "accessors_close" close accesses,
        CLOSURE_OPEN = "closure_open" open closures,
        CLOSURE_CLOSE = "closure_close" close closures,
        /// The brackets of a closure that names what it captures or takes.
        TAKING_OPEN = "taking_open" open takings,
        TAKING_CLOSE = "taking_close" close takings,
        CAPTURES_OPEN = "captures_open" open captured,
        CAPTURES_CLOSE = "captures_close" close captured,
        CODE_OPEN = "interpolation_open" open codes,
        CODE_CLOSE = "interpolation_close" close codes,
        QUOTE_OPEN = "quote_open" open quotes,
        QUOTE_CLOSE = "quote_close" close quotes,

        COMMA = ",",
        LINE_END = "line_end",
        COLON = ":",
        PAIR_COLON = "pair_colon",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ASSIGN = "assignment_operator",
        OWN = "custom_operator",
        EITHER = "||",
        BOTH = "&&",
        COMPARE = "comparison_operator",
        FALLBACK = "??",
        RANGE = "range_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        SHIFT = "shift_operator",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = ".",

        IDENT = "identifier",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PIECE = "string_content",
        MODIFIER = "modifier",
        MARK = "attribute_name",
        LABEL = "argument_label",
        TYPE = "type",
        TYPE_ANNOTATION = "type_annotation",
        RESULT = "result_type",
        BOUNDS = "type_bounds",
        DECLARED = "declared_name",
        ROUTINE = "function_name",
        ITEM = "case_name",
        ACCESSOR_NAME = "accessor_name",
        IMPLICIT = "implicit_member",
        KEY_PATH = "key_path",
        SELECTOR = "selector",
        ALIAS = "alias",

        KW_IMPORT = "import",
        KW_CLASS = "class",
        KW_STRUCT = "struct",
        KW_ENUM = "enum",
        KW_PROTOCOL = "protocol",
        KW_EXTENSION = "extension",
        KW_ACTOR = "actor",
        KW_FUNC = "func",
        KW_LET = "let",
        KW_VAR = "var",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_GUARD = "guard",
        KW_WHILE = "while",
        KW_REPEAT = "repeat",
        KW_FOR = "for",
        KW_IN = "in",
        KW_WHERE = "where",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_DO = "do",
        KW_CATCH = "catch",
        KW_DEFER = "defer",
        KW_RETURN = "return",
        KW_THROW = "throw",
        /// The words of a statement where they begin a value.
        IF_VALUE = "if_value",
        SWITCH_VALUE = "switch_value",
        DO_VALUE = "do_value",
    }

    program: _lines,
    _lines: (_statement | _before | "line_end" | ",")*,
    block: LBRACE _lines RBRACE,
    class_body: MEMBERS_OPEN _lines MEMBERS_CLOSE,
    accessors: ACCESSORS_OPEN _lines ACCESSORS_CLOSE,

    /// What stands before a statement and is none.
    _before: MODIFIER | attribute | case_label | default_label,
    attribute: MARK [given_arguments],
    given_arguments: GIVEN_OPEN _items GIVEN_CLOSE,

    _statement:
        import_declaration
        | alias_declaration
        | class_declaration
        | struct_declaration
        | enum_declaration
        | protocol_declaration
        | extension_declaration
        | actor_declaration
        | function_declaration
        | enum_case
        | accessor
        | property_declaration
        | if_statement
        | guard_statement
        | while_statement
        | repeat_statement
        | for_statement
        | switch_statement
        | do_statement
        | defer_statement
        | return_statement
        | throw_statement
        | expression_statement,

    import_declaration: "import",
    alias_declaration: ALIAS,
    class_declaration: "class" _header,
    struct_declaration: "struct" _header,
    enum_declaration: "enum" _header,
    protocol_declaration: "protocol" _header,
    extension_declaration: "extension" _header,
    actor_declaration: "actor" _header,
    _header: [DECLARED] (BOUNDS | bases)* [class_body],
    bases: ":" (TYPE | ",")*,
    function_declaration: _named _signature* [ASSIGN [_expression]] [_bodied],
    _named: "func" [ROUTINE] | ROUTINE,
    _signature: BOUNDS | parameters | MODIFIER | RESULT,
    _bodied: block | accessors,
    enum_case: ITEM [parameters] [ASSIGN [_expression]],
    accessor: ACCESSOR_NAME [parameters] MODIFIER* [block],
    property_declaration: _storage _binding ("," [_binding])*,
    _storage: "let" | "var",
    _binding: _expression [_bodied],

    if_statement: "if" _branches,
    _branches: _condition* [block] [else_clause],
    _condition: _expression | "," | MODIFIER,
    else_clause: "else" [_other],
    _other: block | if_statement | if_expression,
    guard_statement: "guard" _condition* [else_clause],
    while_statement: "while" _condition* [block],
    repeat_statement: "repeat" [block] ["while" [_expression]],
    for_statement: "for" _condition* ["in" [_expression]] [where_clause] [block],
    where_clause: "where" [_expression],
    switch_statement: "switch" [_expression] [block],
    case_label: "case" (_condition | where_clause)* [":"],
    default_label: "default" [":"],
    do_statement: "do" _attempt,
    _attempt: MODIFIER* [block] catch_clause*,
    catch_clause: "catch" (_condition | where_clause)* [block],
    defer_statement: "defer" [block],
    return_statement: "return" [_expression],
    throw_statement: "throw" [_expression],
    expression_statement: _expression,

    _expression: precedence _primary {
        left PAIR_COLON => pair,
        value: right ASSIGN => assignment,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        left OWN => binary,
        left EITHER => binary,
        left BOTH => binary,
        left COMPARE => binary,
        right FALLBACK => binary,
        left RANGE => binary,
        left PLUS => binary,
        left TIMES => binary,
        left SHIFT => binary,
        prefix PREFIX => unary,
        postfix POSTFIX => suffixed,
        postfix TYPE_ANNOTATION => typed,
        postfix DOT IDENT => navigation_expression,
        postfix call_arguments => call_expression,
        postfix _function => call_expression,
        postfix labelled_closure => call_expression,
        postfix index_arguments => index_expression,
    },

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    _items: (_expression | argument | MODIFIER | ",")*,
    argument: LABEL [_expression],
    labelled_closure: LABEL _function,
    parameters: PARAMS_OPEN (_expression | attribute | MODIFIER | ",")* PARAMS_CLOSE,
    tuple: "(" _items ")",
    collection_literal: "[" _items "]",

    _function: closure | closure_with_parameters,
    closure: CLOSURE_OPEN _lines CLOSURE_CLOSE,
    closure_with_parameters: TAKING_OPEN _taken* "in" _lines TAKING_CLOSE,
    _taken: captures | parameters | attribute | DECLARED | CONSTANT | MODIFIER | RESULT | ",",
    captures: CAPTURES_OPEN (_expression | MODIFIER | ",")* CAPTURES_CLOSE,

    if_expression: IF_VALUE _branches,
    switch_expression: SWITCH_VALUE [_expression] [block],
    do_expression: DO_VALUE _attempt,
    string_literal: QUOTE_OPEN (PIECE | interpolation)* QUOTE_CLOSE,
    interpolation: CODE_OPEN _items CODE_CLOSE,

    _primary:
        IDENT
        | CONSTANT
        | STRING
        | BAD_STRING
        | DECLARED
        | TYPE
        | IMPLICIT
        | KEY_PATH
        | SELECTOR
        | string_literal
        | _function
        | tuple
        | collection_literal
        | if_expression
        | switch_expression
        | do_expression,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_swift(c: &mut Cursor) -> Kind {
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
        Class::End => LINE_END,
        Class::Name => IDENT,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Quote => QUOTE_OPEN,
        Class::Unquote => QUOTE_CLOSE,
        Class::Piece => PIECE,
        Class::Keyword => keyword(text),
        Class::Inline => match text {
            b"if" => IF_VALUE,
            b"switch" => SWITCH_VALUE,
            _ => DO_VALUE,
        },
        Class::Import => KW_IMPORT,
        Class::Alias => ALIAS,
        Class::Modifier => MODIFIER,
        Class::Attribute => MARK,
        Class::Label => LABEL,
        Class::Type => TYPE,
        Class::Kind => TYPE_ANNOTATION,
        Class::Result => RESULT,
        Class::Bounds => BOUNDS,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Item => ITEM,
        Class::Accessor => ACCESSOR_NAME,
        Class::Implicit => IMPLICIT,
        Class::KeyPath => KEY_PATH,
        Class::Selector => SELECTOR,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Colon => COLON,
        Class::Pair => PAIR_COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::In => KW_IN,
        Class::Where => KW_WHERE,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Dot => DOT,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Given => (GIVEN_OPEN, GIVEN_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Accessors => (ACCESSORS_OPEN, ACCESSORS_CLOSE),
        Bracket::Closure => (CLOSURE_OPEN, CLOSURE_CLOSE),
        Bracket::Taking => (TAKING_OPEN, TAKING_CLOSE),
        Bracket::Captures => (CAPTURES_OPEN, CAPTURES_CLOSE),
        Bracket::Code => (CODE_OPEN, CODE_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Own => OWN,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Compare => COMPARE,
        Level::Fallback => FALLBACK,
        Level::Range => RANGE,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Shift => SHIFT,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"class" => KW_CLASS,
        b"struct" => KW_STRUCT,
        b"enum" => KW_ENUM,
        b"protocol" => KW_PROTOCOL,
        b"extension" => KW_EXTENSION,
        b"actor" => KW_ACTOR,
        b"let" => KW_LET,
        b"var" => KW_VAR,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"guard" => KW_GUARD,
        b"while" => KW_WHILE,
        b"repeat" => KW_REPEAT,
        b"for" => KW_FOR,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"do" => KW_DO,
        b"catch" => KW_CATCH,
        b"defer" => KW_DEFER,
        b"return" => KW_RETURN,
        b"throw" => KW_THROW,
        _ => KW_FUNC,
    }
}
