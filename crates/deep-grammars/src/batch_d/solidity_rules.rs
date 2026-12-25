//! Solidity: contracts, functions, modifiers, statements, expressions with the
//! precedence of the Solidity documentation, and the Yul of `assembly` blocks.
//!
//! `solidity_tokens` decides what each token is where it stands: whether a name
//! is declared, a `{` opens statements or the options of a call, a word is one
//! of Yul. The lexer-side reader cuts with the same file, and the grammar is
//! left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A type is one token**, `mapping(A => B[])` too, and with the name after
//!   it a `declaration`, which is an expression: `A b = c;` is an assignment.
//!   So are a `pragma`, an `import` and a `using` without their `;`.
//! - **Attributes are siblings of what they are about**: `public`, `memory` and
//!   `override(A, B)`, also the `unchecked` and the `assembly` before a block and
//!   the `let` before a declaration of Yul.
//! - **`new`, `delete`, `emit` and `revert`** before a value are prefix operators,
//!   as are the functions of Yul that stand for operators: `add(a, b)`.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::solidity_scan::Level;
use super::solidity_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { SOLIDITY {
    name = "solidity";
    lex = lex_solidity;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        ITEMS_OPEN = "items_open" open items,
        ITEMS_CLOSE = "items_close" close items,
        OPTIONS_OPEN = "options_open" open options,
        OPTIONS_CLOSE = "options_close" close options,
        FIELDS_OPEN = "fields_open" open fields,
        FIELDS_CLOSE = "fields_close" close fields,

        COMMA = ",",
        SEMI = ";",
        PAIR_COLON = ":",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ARROW = "->",
        ASSIGN = "assignment_operator",
        EITHER = "||",
        BOTH = "&&",
        EQUALS = "equality_operator",
        COMPARE = "comparison_operator",
        OR = "|",
        XOR = "^",
        AND = "&",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "**",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = ".",

        IDENT = "identifier",
        KEY = "key",
        TYPE = "type_name",
        DECLARED = "declared_name",
        ROUTINE = "routine_name",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        ATTRIBUTE = "attribute",
        PRAGMA = "pragma",
        IMPORT = "import",
        USING = "using",

        KW_CONTRACT = "contract",
        KW_INTERFACE = "interface",
        KW_LIBRARY = "library",
        KW_STRUCT = "struct",
        KW_ENUM = "enum",
        KW_EVENT = "event",
        KW_ERROR = "error",
        KW_TYPE = "type",
        KW_FUNCTION = "function",
        KW_MODIFIER = "modifier",
        KW_IS = "is",
        KW_RETURNS = "returns",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_FOR = "for",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_RETURN = "return",
    }

    source_file: _lines,
    _lines: (_statement | ATTRIBUTE | ";")*,
    block: LBRACE _lines RBRACE,
    members: MEMBERS_OPEN _lines MEMBERS_CLOSE,
    /// What a clause holds: `if (a) b;`, `else { ... }`.
    _body: ATTRIBUTE+ [_bodied] | _bodied,
    _bodied: _statement [";"] | ";",

    _statement:
        block
        | pragma_directive
        | import_directive
        | using_directive
        | contract_definition
        | struct_definition
        | enum_definition
        | event_definition
        | error_definition
        | type_definition
        | function_definition
        | modifier_definition
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | switch_statement
        | try_statement
        | return_statement
        | expression_statement,

    pragma_directive: PRAGMA [";"],
    import_directive: IMPORT [";"],
    using_directive: USING [";"],

    contract_definition: _contract [DECLARED] _heading* [members],
    _contract: "contract" | "interface" | "library",
    _heading: bases | ATTRIBUTE,
    bases: "is" _list,
    struct_definition: "struct" [DECLARED] [members],
    enum_definition: "enum" [DECLARED] [enumerators],
    enumerators: ITEMS_OPEN _items ITEMS_CLOSE,
    event_definition: "event" [DECLARED] [parameters] ATTRIBUTE*,
    error_definition: "error" [DECLARED] [parameters],
    type_definition: "type" [DECLARED] ["is" _expression],

    function_definition: _named _clause* [block],
    _named: "function" [ROUTINE] | ROUTINE,
    modifier_definition: "modifier" [ROUTINE] _clause* [block],
    _clause: parameters | returns | results | ATTRIBUTE | _expression,
    returns: "returns" [parameters],
    results: ARROW (DECLARED | ",")*,

    if_statement: "if" [_tested] [else_clause],
    _tested: head [_body] | _expression [block],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body],
    do_statement: "do" [_body] ["while" head],
    for_statement: "for" [_counted],
    _counted: head [_body] | block [_expression] [block] [block],
    switch_statement: "switch" [_expression] case_clause*,
    case_clause: _case [block],
    _case: "case" [_expression] | "default",
    try_statement: "try" [_expression] [returns] [block] catch_clause*,
    catch_clause: "catch" [ATTRIBUTE] [parameters] [block],
    return_statement: "return" [_expression],
    expression_statement: _list,
    _list: _expression ("," [_expression])*,

    head: HEAD_OPEN _declarations HEAD_CLOSE,
    parameters: PARAMS_OPEN _declarations PARAMS_CLOSE,
    _declarations: (_expression | ATTRIBUTE | "," | ";")*,
    declaration: TYPE ATTRIBUTE* [DECLARED],

    _expression: precedence _primary {
        left PAIR_COLON => pair,
        right ASSIGN => assignment,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        left EITHER => binary,
        left BOTH => binary,
        left EQUALS => binary,
        left COMPARE => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        right POWER => binary,
        prefix PREFIX => unary,
        postfix POSTFIX => update,
        postfix DOT IDENT => member,
        postfix call_options => call_with_options,
        postfix call_arguments => call,
        postfix index_arguments => element_reference,
    },

    call_options: OPTIONS_OPEN _items OPTIONS_CLOSE,
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    named_arguments: FIELDS_OPEN _items FIELDS_CLOSE,
    parenthesized_expression: "(" _items ")",
    array: "[" _items "]",
    _items: (_expression | ",")*,
    strings: STRING+,

    _primary:
        IDENT
        | KEY
        | CONSTANT
        | DECLARED
        | strings
        | declaration
        | named_arguments
        | parenthesized_expression
        | array,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_solidity(c: &mut Cursor) -> Kind {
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
        Class::Pragma => PRAGMA,
        Class::Import => IMPORT,
        Class::Using => USING,
        Class::Name => IDENT,
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Attribute => ATTRIBUTE,
        Class::Type => TYPE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semicolon => SEMI,
        Class::Pair => PAIR_COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Arrow => ARROW,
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
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Array => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Items => (ITEMS_OPEN, ITEMS_CLOSE),
        Bracket::Options => (OPTIONS_OPEN, OPTIONS_CLOSE),
        Bracket::Fields => (FIELDS_OPEN, FIELDS_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Equals => EQUALS,
        Level::Compare => COMPARE,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"contract" => KW_CONTRACT,
        b"interface" => KW_INTERFACE,
        b"library" => KW_LIBRARY,
        b"struct" => KW_STRUCT,
        b"enum" => KW_ENUM,
        b"event" => KW_EVENT,
        b"error" => KW_ERROR,
        b"type" => KW_TYPE,
        b"function" => KW_FUNCTION,
        b"modifier" => KW_MODIFIER,
        b"is" => KW_IS,
        b"returns" => KW_RETURNS,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"for" => KW_FOR,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        _ => KW_RETURN,
    }
}
