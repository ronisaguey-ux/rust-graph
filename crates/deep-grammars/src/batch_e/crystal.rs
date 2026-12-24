//! Crystal: modules, types, methods, blocks, C libraries and macros, with the
//! precedence table of Crystal's own parser.
//!
//! `crystal_tokens` decides what each token is where it stands: whether a space
//! hands arguments to a method, `{` opens a block or a tuple, `if` ends a
//! statement or starts a block. The lexer-side reader cuts with the same file,
//! and the grammar is left with no choice that depends on a blank.
//!
//! Shapes worth knowing:
//!
//! - **Everything is an expression**, as Crystal has it: `x = if a ... end`,
//!   `memoize def f`.
//! - **A header is an expression**: `class A(T) < B(T)` is a comparison and
//!   `def f(x : T) : R` a declaration whose left side is a call.
//! - **The items of a bracket are flat**: elements, separators and macro tags
//!   are siblings.
//! - **A macro tag is an item of its own**: what stands between `{% if %}` and
//!   `{% end %}` need not be one construct, so the tags do not nest. Where a
//!   value stands they do: `x = {% if a %} 1 {% else %} 2 {% end %}`.
//! - **The body of a macro is code**, read like any other.

use std::cell::RefCell;

use super::crystal_scan::Level;
use super::crystal_tokens::{Bracket, Class, Cutter};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { CRYSTAL {
    name = "crystal";
    lex = lex_crystal;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        LBRACE = "{" open tuples,
        RBRACE = "}" close tuples,
        BLOCK_OPEN = "block_open" open blocks,
        BLOCK_CLOSE = "block_close" close blocks,
        BODY_OPEN = "body_open" open bodies,
        BODY_CLOSE = "body_close" close bodies,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        NOTE_OPEN = "@[" open notes,
        NOTE_CLOSE = "note_close" close notes,
        FIELD_OPEN = "#{" open fields,
        FIELD_CLOSE = "field_close" close fields,
        MACRO_OPEN = "{{" open macros,
        MACRO_CLOSE = "}}" close macros,
        GLUED_OPEN = "glued_open" open glues,
        GLUED_CLOSE = "glued_close" close glues,
        TAG_OPEN = "{%" open tags,
        TAG_CLOSE = "%}" close tags,
        CHOICE_OPEN = "choice_open" open choices,
        CHOICE_CLOSE = "choice_close" close choices,
        CHOSEN_OPEN = "chosen_open" open ends,
        CHOSEN_CLOSE = "chosen_close" close ends,
        INNER_OPEN = "inner_open" open inners,
        INNER_CLOSE = "inner_close" close inners,

        NEWLINE = "newline",
        /// The space before the first argument of a call without parentheses.
        ARGUMENT = "argument_space",
        COMMA = ",",
        BARE_COMMA = "bare_comma",
        SEMI = ";",
        DOT = ".",
        IMPLICIT = "implicit_dot",
        GLOBAL = "global_path",

        ASSIGN = "assignment_operator",
        PAIR = "=>",
        ARROW = "->",
        RANGE = "range_operator",
        OR = "||",
        AND = "&&",
        EQUAL = "equality_operator",
        COMPARE = "comparison_operator",
        EITHER = "|",
        BOTH = "&",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "**",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        PROC = "proc_arrow",
        TYPED = ":",
        NAMED = "label_colon",
        QUESTION = "?",
        OTHERWISE = "ternary_colon",

        IDENT = "identifier",
        CONSTANT = "constant",
        NUMBER = "number",
        INSTANCE = "instance_variable",
        SHARED = "class_variable",
        SYMBOL = "symbol",
        STRING = "string",
        REGEX = "regex",
        BAD_STRING = "bad_string" bad,
        STRING_OPEN = "string_open",
        STRING_TEXT = "string_text",
        STRING_CLOSE = "string_close",
        LABEL = "label",
        STEM = "name_stem",
        TAIL = "name_tail",

        KW_REQUIRE = "require",
        KW_MODULE = "module",
        KW_CLASS = "class",
        KW_STRUCT = "struct",
        KW_UNION = "union",
        KW_ENUM = "enum",
        KW_LIB = "lib",
        KW_ANNOTATION = "annotation",
        KW_ALIAS = "alias",
        KW_TYPE = "type",
        KW_DEF = "def",
        KW_MACRO = "macro",
        KW_FUN = "fun",
        /// A `def` or a `fun` with no body.
        DECLARE_DEF = "declare_def",
        DECLARE_FUN = "declare_fun",
        VISIBILITY = "visibility",
        KW_END = "end",
        KW_IF = "if",
        KW_UNLESS = "unless",
        KW_ELSIF = "elsif",
        KW_ELSE = "else",
        KW_THEN = "then",
        KW_WHILE = "while",
        KW_UNTIL = "until",
        KW_CASE = "case",
        KW_SELECT = "select",
        KW_WHEN = "when",
        KW_IN = "in",
        KW_BEGIN = "begin",
        KW_RESCUE = "rescue",
        KW_ENSURE = "ensure",
        KW_DO = "do",
        KW_RETURN = "return",
        KW_BREAK = "break",
        KW_NEXT = "next",
        KW_WITH = "with",
        KW_YIELD = "yield",
        KW_OF = "of",
        KW_FORALL = "forall",
        MODIFIER = "modifier",
        CONTROL = "macro_control",
    }

    program: _line*,
    _line: NEWLINE | ";" | "then" | macro_tag | annotation_use | _statement,
    _statement: &_definition_word _definition | expression_statement,
    _definition_word:
        "require"
        | "module"
        | "class"
        | "struct"
        | "union"
        | "enum"
        | "lib"
        | "annotation"
        | "alias"
        | "type"
        | "def"
        | "macro"
        | "fun"
        | DECLARE_DEF
        | DECLARE_FUN
        | VISIBILITY,
    expression_statement: _expression,

    _definition:
        require_statement
        | module_definition
        | class_definition
        | struct_definition
        | union_definition
        | enum_definition
        | lib_definition
        | annotation_definition
        | alias_declaration
        | type_declaration
        | method_definition
        | method_declaration
        | macro_definition
        | fun_definition
        | fun_declaration
        | visible_definition,

    require_statement: "require" _expression,
    module_definition: "module" _expression _line* "end",
    class_definition: "class" _expression _line* "end",
    struct_definition: "struct" _expression _line* "end",
    union_definition: "union" _expression _line* "end",
    enum_definition: "enum" _expression _line* "end",
    lib_definition: "lib" _expression _line* "end",
    annotation_definition: "annotation" _expression _line* "end",
    alias_declaration: "alias" _expression,
    type_declaration: "type" _expression,

    method_definition: "def" _signature _body "end",
    method_declaration: DECLARE_DEF _signature,
    macro_definition: "macro" _signature _body "end",
    fun_definition: "fun" _signature _body "end",
    fun_declaration: DECLARE_FUN _expression,
    visible_definition: VISIBILITY _expression,
    _signature: _expression@argument [bounds],
    bounds: "forall" _expression@argument ((BARE_COMMA | ",") _expression@argument)*,

    _body: _line* rescue_clause* [else_clause] [ensure_clause],
    rescue_clause: "rescue" _line*,
    ensure_clause: "ensure" _line*,
    else_clause: "else" _line*,

    if_statement: "if" _expression _line* elsif_clause* [else_clause] "end",
    unless_statement: "unless" _expression _line* [else_clause] "end",
    elsif_clause: "elsif" _expression _line*,
    while_statement: "while" _expression _line* "end",
    until_statement: "until" _expression _line* "end",
    case_statement: "case" [_expression] _line* when_clause* [else_clause] "end",
    select_statement: "select" _line* when_clause* [else_clause] "end",
    when_clause: ("when" | "in") _expression _line*,
    begin_statement: "begin" _body "end",
    do_block: "do" [block_parameters] _body "end",
    brace_block: BLOCK_OPEN [block_parameters] _line* BLOCK_CLOSE,
    block_parameters: PARAMS_OPEN _items PARAMS_CLOSE,

    return_statement: "return" [_expression@sequence],
    break_statement: "break" [_expression@sequence],
    next_statement: "next" [_expression@sequence],
    with_expression: "with" _expression@argument "yield" [_expression@sequence],

    _expression: precedence _primary {
        postfix modifier_clause => modified,
        right ASSIGN => assignment,
        sequence: left BARE_COMMA => sequence,
        postfix do_block => do_call,
        argument: right NAMED => named_argument,
        prefix LABEL => label_argument,
        right "=>" => key_value,
        left ":" => declaration,
        value: right "->" => proc_type,
        postfix ternary_branches => conditional,
        left RANGE => binary,
        left "||" => binary,
        left "&&" => binary,
        left EQUAL => binary,
        left COMPARE => binary,
        left "|" => binary,
        left "&" => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        right "**" => binary,
        postfix element_type => typed_literal,
        postfix POSTFIX => marked,
        postfix "." _field => member,
        postfix call_arguments => call,
        postfix index_arguments => element_reference,
        postfix command_arguments => command_call,
        postfix brace_block => call_with_block,
        postfix STRING => joined,
        postfix interpolated_string => joined,
        postfix tuple => typed_literal,
        postfix glued_expression => joined,
        postfix inner_tag => tagged,
    },

    modifier_clause: MODIFIER _value,
    /// What may assign and is never a list without brackets.
    _value: _expression@argument [ASSIGN _value],
    ternary_branches: "?" _value OTHERWISE _value,
    element_type: "of" _expression@value ["=>" _expression@value],
    command_arguments: ARGUMENT _value ((BARE_COMMA | ",") [_value])*,

    _field: IDENT | INSTANCE | written_name | index_arguments | parenthesized_expression,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" _items ")",
    array: "[" _items "]",
    tuple: "{" _items "}",
    annotation_use: NOTE_OPEN _items NOTE_CLOSE,
    _items: (_expression | "," | NEWLINE | ";" | macro_tag | annotation_use)*,

    proc_literal: PROC [parenthesized_expression] [":" _expression@value] (proc_body | do_block),
    proc_body: BODY_OPEN _line* BODY_CLOSE,
    implicit_call: IMPLICIT _field,
    global_name: GLOBAL _field,

    interpolated_string: STRING_OPEN (STRING_TEXT | string_field | macro_expression)* STRING_CLOSE,
    string_field: FIELD_OPEN _items FIELD_CLOSE,

    macro_expression: MACRO_OPEN _items MACRO_CLOSE,
    glued_expression: GLUED_OPEN _items GLUED_CLOSE,
    written_name: (STEM | macro_expression) (glued_expression | TAIL)*,
    macro_tag: "{%" _tag "%}",
    _tag: (CONTROL | "in" | _expression | "," | NEWLINE | ";")*,
    macro_choice: choice_tag (_line | "," | BARE_COMMA)* chosen_tag,
    choice_tag: CHOICE_OPEN _tag CHOICE_CLOSE,
    chosen_tag: CHOSEN_OPEN _tag CHOSEN_CLOSE,
    inner_tag: INNER_OPEN _tag INNER_CLOSE,
    tagged_value: inner_tag _primary,

    _primary:
        IDENT
        | CONSTANT
        | NUMBER
        | INSTANCE
        | SHARED
        | SYMBOL
        | STRING
        | REGEX
        | interpolated_string
        | written_name
        | macro_choice
        | tagged_value
        | implicit_call
        | global_name
        | parenthesized_expression
        | array
        | tuple
        | proc_literal
        | if_statement
        | unless_statement
        | while_statement
        | until_statement
        | case_statement
        | select_statement
        | begin_statement
        | return_statement
        | break_statement
        | next_statement
        | with_expression
        | _definition,
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_crystal(c: &mut Cursor) -> Kind {
    let (class, end) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if c.pos() == 0 {
            *cutter = Cutter::default();
        }
        cutter.next(c.source(), c.pos())
    });
    let text = &c.source()[c.pos()..end];
    c.bump_n(end - c.pos());
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Newline => NEWLINE,
        Class::Argument => ARGUMENT,
        Class::Name => IDENT,
        Class::Constant => CONSTANT,
        Class::Number => NUMBER,
        Class::Instance => INSTANCE,
        Class::Shared => SHARED,
        Class::Symbol => SYMBOL,
        Class::Text => STRING,
        Class::Regex => REGEX,
        Class::Broken => BAD_STRING,
        Class::Label => LABEL,
        Class::Named => NAMED,
        Class::Keyword => keyword(text),
        Class::Declare if text == b"def" => DECLARE_DEF,
        Class::Declare => DECLARE_FUN,
        Class::Modifier => MODIFIER,
        Class::Control => CONTROL,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::BareComma => BARE_COMMA,
        Class::Semicolon => SEMI,
        Class::Dot => DOT,
        Class::Implicit => IMPLICIT,
        Class::Global => GLOBAL,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Proc => PROC,
        Class::Typed => TYPED,
        Class::Question => QUESTION,
        Class::Otherwise => OTHERWISE,
        Class::StringOpen => STRING_OPEN,
        Class::StringText => STRING_TEXT,
        Class::StringClose => STRING_CLOSE,
        Class::Stem => STEM,
        Class::Tail => TAIL,
        // Only Ruby has the others.
        _ => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Array => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Tuple => (LBRACE, RBRACE),
        Bracket::Block => (BLOCK_OPEN, BLOCK_CLOSE),
        Bracket::Body => (BODY_OPEN, BODY_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Annotation => (NOTE_OPEN, NOTE_CLOSE),
        Bracket::Field => (FIELD_OPEN, FIELD_CLOSE),
        Bracket::Macro => (MACRO_OPEN, MACRO_CLOSE),
        Bracket::Glued => (GLUED_OPEN, GLUED_CLOSE),
        Bracket::Tag => (TAG_OPEN, TAG_CLOSE),
        Bracket::Choice => (CHOICE_OPEN, CHOICE_CLOSE),
        Bracket::Chosen => (CHOSEN_OPEN, CHOSEN_CLOSE),
        Bracket::Inner => (INNER_OPEN, INNER_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Assign => ASSIGN,
        Level::Pair => PAIR,
        Level::Arrow => ARROW,
        Level::Range => RANGE,
        Level::Or => OR,
        Level::And => AND,
        Level::Equal => EQUAL,
        Level::Compare => COMPARE,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
        // Only Ruby has the other.
        _ => UNKNOWN,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"require" => KW_REQUIRE,
        b"module" => KW_MODULE,
        b"class" => KW_CLASS,
        b"struct" => KW_STRUCT,
        b"union" => KW_UNION,
        b"enum" => KW_ENUM,
        b"lib" => KW_LIB,
        b"annotation" => KW_ANNOTATION,
        b"alias" => KW_ALIAS,
        b"type" => KW_TYPE,
        b"def" => KW_DEF,
        b"macro" => KW_MACRO,
        b"fun" => KW_FUN,
        b"private" | b"protected" | b"abstract" => VISIBILITY,
        b"end" => KW_END,
        b"if" => KW_IF,
        b"unless" => KW_UNLESS,
        b"elsif" => KW_ELSIF,
        b"else" => KW_ELSE,
        b"then" => KW_THEN,
        b"while" => KW_WHILE,
        b"until" => KW_UNTIL,
        b"case" => KW_CASE,
        b"select" => KW_SELECT,
        b"when" => KW_WHEN,
        b"in" => KW_IN,
        b"begin" => KW_BEGIN,
        b"rescue" => KW_RESCUE,
        b"ensure" => KW_ENSURE,
        b"return" => KW_RETURN,
        b"break" => KW_BREAK,
        b"next" => KW_NEXT,
        b"with" => KW_WITH,
        b"yield" => KW_YIELD,
        b"of" => KW_OF,
        b"forall" => KW_FORALL,
        _ => KW_DO,
    }
}
