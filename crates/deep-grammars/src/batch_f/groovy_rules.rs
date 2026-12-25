//! Groovy: classes, closures, statements and expressions, for programs and for
//! build scripts.
//!
//! `groovy_tokens` decides what each token is where it stands: whether the end of
//! a line ends a statement, whether `a b` calls or declares, and what a `{`
//! opens. The lexer-side reader cuts with the same file, and the grammar is left
//! with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A string with code in it is a `gstring`**: pieces, references and
//!   `interpolation`s. Any other string is one token.
//! - **A type is one token with its arguments**, as are a cast, `as T`,
//!   `throws A, B`, a label and an import.
//! - **`a b, c` is a `command`**: a call without brackets. `a b c d` is
//!   `a(b).c(d)`, and each such method is a `command_link`.
//! - **What stands before a statement is a sibling of it**: modifiers, labels,
//!   annotations and the `case` of a `switch`.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::groovy_scan::Level;
use super::groovy_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { GROOVY {
    name = "groovy";
    lex = lex_groovy;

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
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        CLOSURE_OPEN = "closure_open" open closures,
        CLOSURE_CLOSE = "closure_close" close closures,
        /// The brackets of a closure that names its parameters.
        TAKING_OPEN = "taking_open" open takings,
        TAKING_CLOSE = "taking_close" close takings,
        CODE_OPEN = "${" open codes,
        CODE_CLOSE = "code_close" close codes,
        QUOTE_OPEN = "quote_open" open quotes,
        QUOTE_CLOSE = "quote_close" close quotes,

        COMMA = ",",
        LINE_END = "line_end",
        COLON = ":",
        PAIR_COLON = "pair_colon",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ARROW = "->",
        ASSIGN = "assignment_operator",
        ELVIS = "?:",
        EITHER = "||",
        BOTH = "&&",
        OR = "|",
        XOR = "^",
        AND = "&",
        COMPARE = "comparison_operator",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "**",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = ".",

        IDENT = "identifier",
        KEY = "key",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PIECE = "string_content",
        REFERENCE = "reference",
        MODIFIER = "modifier",
        LABEL = "label",
        MARK = "annotation_name",
        TYPE = "type",
        DECLARED = "declared_name",
        ROUTINE = "method_name",
        ITEM = "constant_name",
        CALLER = "command_name",
        LINK = "link_name",
        CHAIN = "chain_name",
        PARAMETER = "parameter_name",

        KW_PACKAGE = "package",
        KW_IMPORT = "import",
        KW_CLASS = "class",
        KW_INTERFACE = "interface",
        KW_TRAIT = "trait",
        KW_ENUM = "enum",
        KW_RECORD = "record",
        KW_ANNOTATION = "@interface",
        KW_EXTENDS = "extends",
        KW_IMPLEMENTS = "implements",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_SYNCHRONIZED = "synchronized",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_RETURN = "return",
        KW_THROW = "throw",
        KW_ASSERT = "assert",
        KW_NEW = "new",
    }

    program: _lines,
    _lines: (_statement | _before | "line_end" | ",")*,
    block: LBRACE _lines RBRACE,
    class_body: MEMBERS_OPEN _lines MEMBERS_CLOSE,
    /// What a clause holds: `if (a) b`, `else { ... }`.
    _body: _before+ [_bodied] | _bodied,
    _bodied: _statement | "line_end",

    /// What stands before a statement and is none.
    _before: MODIFIER | LABEL | annotation | case_label | default_label,
    annotation: MARK [given_arguments],
    given_arguments: GIVEN_OPEN _items GIVEN_CLOSE,

    _statement:
        block
        | package_declaration
        | import_declaration
        | class_declaration
        | enum_constant
        | &(ROUTINE | TYPE ROUTINE) method_declaration
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | synchronized_statement
        | try_statement
        | return_statement
        | throw_statement
        | assert_statement
        | expression_statement,

    package_declaration: "package",
    import_declaration: "import",
    class_declaration: _kind [DECLARED] _header* [class_body],
    _kind: "class" | "interface" | "trait" | "enum" | "record" | "@interface",
    _header: MODIFIER | parameters | bases,
    bases: _extends (TYPE | ",")*,
    _extends: "extends" | "implements",
    method_declaration: [TYPE] ROUTINE [parameters] MODIFIER* [block],
    enum_constant: ITEM [call_arguments] [class_body],

    if_statement: "if" [head] [_body] [else_clause],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head] [_body],
    synchronized_statement: "synchronized" [head] [_body],
    case_label: "case" _listed [":"],
    default_label: "default" [":"],
    try_statement: "try" [head] [_body] catch_clause* [finally_clause],
    catch_clause: "catch" [head] [_body],
    finally_clause: "finally" [_body],
    return_statement: "return" [_listed],
    throw_statement: "throw" [_expression],
    assert_statement: "assert" [_expression] [":" [_expression]],
    expression_statement: _listed,
    _listed: _expression ("," [_expression])*,

    head: HEAD_OPEN (_declarations | "line_end" | ":")* HEAD_CLOSE,
    parameters: PARAMS_OPEN _declarations* PARAMS_CLOSE,
    _declarations: _expression | MODIFIER | annotation | ",",

    _expression: precedence _primary {
        left PAIR_COLON => pair,
        value: right ASSIGN => assignment,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        right ELVIS => binary,
        left EITHER => binary,
        left BOTH => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left COMPARE => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        right POWER => binary,
        postfix POSTFIX => update,
        postfix DOT _selected => member,
        postfix call_arguments => call,
        postfix _function => call,
        postfix index_arguments => index,
        postfix linked => linked_call,
    },

    _selected: IDENT | gstring | command,
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" (_declarations | "line_end")* ")",
    list: "[" _items "]",
    _items: (_expression | annotation | ",")*,

    /// `a b, c d e`: the arguments of `a`, then the methods called on that.
    command: CALLER _commanded,
    _commanded: command_arguments command_link*,
    command_arguments: _expression ("," [_expression])*,
    command_link: CHAIN [_given],
    _given: call_arguments [_function] | command_arguments,
    /// `a(b) c d`: a link that no command around it could take.
    linked: LINK [_given] command_link*,

    _function: closure | closure_with_parameters,
    closure: CLOSURE_OPEN _lines CLOSURE_CLOSE,
    closure_with_parameters: TAKING_OPEN _declarations* ARROW _lines TAKING_CLOSE,
    lambda: _taken ARROW [_expression@value],
    _taken: PARAMETER | parameters,

    declaration: TYPE DECLARED,
    creation: "new" [TYPE] [call_arguments | list] [class_body],
    switch_statement: "switch" [head] [block],
    gstring: QUOTE_OPEN (PIECE | REFERENCE | interpolation)* QUOTE_CLOSE,
    interpolation: CODE_OPEN _lines CODE_CLOSE,

    _primary:
        IDENT
        | KEY
        | CONSTANT
        | STRING
        | DECLARED
        | gstring
        | &(TYPE DECLARED) declaration
        | command
        | creation
        | lambda
        | _function
        | switch_statement
        | parenthesized_expression
        | list,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

