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
