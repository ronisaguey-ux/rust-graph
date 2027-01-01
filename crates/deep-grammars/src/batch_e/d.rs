//! D: modules, types, templates, functions with their contracts, statements and
//! expressions, with the precedence levels of the D specification.
//!
//! `d_tokens` decides what each token is where it stands: whether a name is
//! declared, a `*` multiplies or points, a `{` opens statements, fields or a
//! function without a name. The lexer-side reader cuts with the same file, and
//! the grammar is left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A type is an expression**, and so is a declaration: `Foo!int* a = b` is an
//!   assignment to `declaration`, the type and the name after it. A function is
//!   a `function_definition`: what it returns, and a `signature` with its body.
//! - **Attributes are siblings of what they are about**, also `private:` and
//!   `private { ... }`. An attribute is one token with its arguments, as are
//!   `is(...)`, `typeof(...)`, `__traits(...)`, `cast(...)` and an `asm` block.
//! - **A `case` is a label**: the statements after it are its siblings.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::d_scan::Level;
use super::d_tokens::{cut_into, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { D {
    name = "d";
    lex = lex_d;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        TEMPLATE_OPEN = "template_open" open templates,
        TEMPLATE_CLOSE = "template_close" close templates,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        LAMBDA_OPEN = "lambda_open" open lambdas,
        LAMBDA_CLOSE = "lambda_close" close lambdas,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        BODY_OPEN = "body_open" open bodies,
        BODY_CLOSE = "body_close" close bodies,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        CONTRACT_OPEN = "contract_open" open contracts,
        CONTRACT_CLOSE = "contract_close" close contracts,
        FIELDS_OPEN = "fields_open" open fields,
        FIELDS_CLOSE = "fields_close" close fields,

        COMMA = ",",
        SEMI = ";",
        COLON = ":",
        PAIR_COLON = "pair_colon",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ARROW = "=>",
        ASSIGN = "assignment_operator",
        RANGE = "..",
        EITHER = "||",
        BOTH = "&&",
        OR = "|",
        XOR = "^",
        AND = "&",
        COMPARE = "comparison_operator",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "^^",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = ".",
        BANG = "!",

        IDENT = "identifier",
        DECLARED = "declared_name",
        TYPED = "typed_name",
        ROUTINE = "routine_name",
        TYPED_ROUTINE = "typed_routine_name",
        PARAMETER = "parameter_name",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        ATTRIBUTE = "attribute",
        CONDITION = "condition",
        FUNCTION_TYPE = "function_type",

        KW_MODULE = "module",
        KW_IMPORT = "import",
        KW_STRUCT = "struct",
        KW_CLASS = "class",
        KW_INTERFACE = "interface",
        KW_UNION = "union",
        KW_TEMPLATE = "template",
        KW_ENUM = "enum",
        KW_MIXIN = "mixin",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_FOR = "for",
        KW_FOREACH = "foreach",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_WITH = "with",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_RETURN = "return",
        KW_THROW = "throw",
        KW_NEW = "new",
        NEW_CLASS = "new_class",
        KW_IN = "in",
        KW_OUT = "out",
    }

    module: _lines,
    _lines: (_statement | _before | ":" | ";")*,
    block: LBRACE _lines RBRACE,
    /// What a clause holds: `if (a) b;`, `else { ... }`, `version (A):`.
    _body: _before+ [_bodied] | _bodied,
    _bodied: _statement [";"] | ":" | ";",

    /// What stands before a statement and is none.
    _before: ATTRIBUTE | case_label | default_label,

    _statement:
        block
        | module_declaration
        | import_declaration
        | aggregate_definition
        | enum_definition
        | mixin_statement
        | conditional_statement
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | foreach_statement
        | switch_statement
        | with_statement
        | try_statement
        | return_statement
        | expression_statement,

    module_declaration: "module" [_expression],
    import_declaration: "import" _list [":" _list],
    aggregate_definition: _aggregate [DECLARED] _header* [block],
    _aggregate: "struct" | "class" | "interface" | "union" | "template",
    _header: parameters | constraint | bases,
    constraint: "if" head,
    bases: ":" _list,
    enum_definition: "enum" [DECLARED] [bases] [members],
    members: MEMBERS_OPEN _declarations MEMBERS_CLOSE,
    mixin_statement: "mixin" [_expression],

    conditional_statement: CONDITION [_body] [else_clause],
    if_statement: "if" head [_body] [else_clause],
    else_clause: "else" [_body],
    while_statement: "while" head [_body],
    do_statement: "do" [_body] ["while" head],
    for_statement: "for" head [_body],
    foreach_statement: "foreach" head [_body],
    switch_statement: "switch" head [_body],
    with_statement: "with" head [_body],
    case_label: "case" _list [":"],
    default_label: "default" [":"],
    try_statement: "try" [_body] catch_clause* [finally_clause],
    catch_clause: "catch" [head] [_body],
    finally_clause: "finally" [_body],
    return_statement: "return" [_list],
    expression_statement: _list,
    _list: _expression ("," [_expression])*,

    head: HEAD_OPEN _declarations HEAD_CLOSE,
    parameters: PARAMS_OPEN _declarations PARAMS_CLOSE,
    lambda_parameters: LAMBDA_OPEN _declarations LAMBDA_CLOSE,
    _declarations: (_expression | ATTRIBUTE | "," | ";")*,

    signature: ROUTINE _clause* [_definition],
    typed_signature: TYPED_ROUTINE _clause* [_definition],
    _clause: parameters | constraint | contract | ATTRIBUTE,
    contract: _contracts [head] [checks],
    checks: CONTRACT_OPEN _lines CONTRACT_CLOSE,
    _contracts: "in" | "out",
    _definition: block | result,
    result: _begins _expression@value,
    _begins: ARROW | ASSIGN,

    _expression: precedence _primary {
        left PAIR_COLON => pair,
        left RANGE => binary,
        value: right ASSIGN => assignment,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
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
        prefix KW_NEW => new_expression,
        postfix POSTFIX => update,
        postfix TYPED => declaration,
        postfix typed_signature => function_definition,
        postfix DOT IDENT => member,
        postfix BANG _given => instance,
        postfix call_arguments => call,
        postfix index_arguments => element_reference,
        postfix FUNCTION_TYPE parameters attributes => function_type_expression,
    },

    attributes: ATTRIBUTE*,
    _given: template_arguments | IDENT | CONSTANT | STRING,
    template_arguments: TEMPLATE_OPEN _items TEMPLATE_CLOSE,
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" _items ")",
    array: "[" _items "]",
    fields: FIELDS_OPEN _items FIELDS_CLOSE,
    _items: (_expression | ",")*,

    lambda: _taken _gives,
    _taken: PARAMETER | lambda_parameters ATTRIBUTE*,
    _gives: result | function_body,
    function_body: BODY_OPEN _lines BODY_CLOSE,
    throw_expression: "throw" [_expression@value],
    nested_class: NEW_CLASS [call_arguments] [_list] [block],
    strings: STRING+,

    _primary:
        IDENT
        | CONSTANT
        | DECLARED
        | strings
        | signature
        | lambda
        | function_body
        | parenthesized_expression
        | array
        | fields
        | throw_expression
        | nested_class,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_d(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            cut_into(c.source(), tokens);
            *at = 0;
        }
        let next = tokens.get(*at).copied();
        *at += 1;
        if *at >= tokens.len() && tokens.capacity() > 65_536 {
            tokens.clear();
            tokens.shrink_to(65_536);
        }
        next
    });
    let Some(Token { class, start, end }) = token else { return UNKNOWN };
    let (start, end) = (start as usize, end as usize);
    let text = &c.source()[start..end];
    c.bump_n(end - start);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Name => IDENT,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Attribute => ATTRIBUTE,
        Class::Condition => CONDITION,
        Class::Declared => DECLARED,
        Class::Typed => TYPED,
        Class::Routine => ROUTINE,
        Class::TypedRoutine => TYPED_ROUTINE,
        Class::Parameter => PARAMETER,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semicolon => SEMI,
        Class::Colon => COLON,
        Class::Pair => PAIR_COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Arrow => ARROW,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::New => KW_NEW,
        Class::NewClass => NEW_CLASS,
        Class::Postfix => POSTFIX,
        Class::Dot => DOT,
        Class::Bang => BANG,
        Class::FunctionType => FUNCTION_TYPE,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Template => (TEMPLATE_OPEN, TEMPLATE_CLOSE),
        Bracket::Array => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Lambda => (LAMBDA_OPEN, LAMBDA_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Body => (BODY_OPEN, BODY_CLOSE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Contract => (CONTRACT_OPEN, CONTRACT_CLOSE),
        Bracket::Fields => (FIELDS_OPEN, FIELDS_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Range => RANGE,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
        Level::Compare => COMPARE,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        // `public import` is one token.
        word if word.ends_with(b"import") => KW_IMPORT,
        b"struct" => KW_STRUCT,
        b"class" => KW_CLASS,
        b"interface" => KW_INTERFACE,
        b"union" => KW_UNION,
        b"template" => KW_TEMPLATE,
        b"enum" => KW_ENUM,
        b"mixin" => KW_MIXIN,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"for" => KW_FOR,
        b"foreach" | b"foreach_reverse" => KW_FOREACH,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"with" | b"synchronized" => KW_WITH,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"return" => KW_RETURN,
        b"throw" => KW_THROW,
        b"in" => KW_IN,
        _ => KW_OUT,
    }
}
