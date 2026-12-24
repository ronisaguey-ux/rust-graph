//! Ruby: modules, classes, methods, blocks and patterns, with the precedence
//! table of Ruby's own parser.
//!
//! `ruby_tokens` decides what each token is where it stands: whether a space
//! hands arguments to a method, `{` opens a block or a hash, `if` ends a
//! statement or starts a block. The lexer-side reader cuts with the same file,
//! and the grammar is left with no choice that depends on a blank.
//!
//! The shapes are those of the Crystal grammar, so that one reader takes both:
//!
//! - **Everything is an expression**, as Ruby has it: `x = if a ... end`,
//!   `private def f`.
//! - **A header is an expression**: `class A < B` is a comparison, `def f(x)` a
//!   call and `def f x, y` a command.
//! - **The items of a bracket are flat**: elements and separators are siblings.
//! - **A pattern is an expression** too: `in {name: String => name}`.
//! - **The body of a heredoc** is trivia when it is only text. With code in it,
//!   it stands where the line after its opener begins: after a complete value,
//!   between two items, or before the value that is still to come.

use std::cell::RefCell;

use super::crystal_scan::Level;
use super::crystal_tokens::{Bracket, Class};
use super::ruby_tokens::Cutter;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { RUBY {
    name = "ruby";
    lex = lex_ruby;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        LBRACE = "{" open hashes,
        RBRACE = "}" close hashes,
        BLOCK_OPEN = "block_open" open blocks,
        BLOCK_CLOSE = "block_close" close blocks,
        BODY_OPEN = "body_open" open bodies,
        BODY_CLOSE = "body_close" close bodies,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        FIELD_OPEN = "#{" open fields,
        FIELD_CLOSE = "field_close" close fields,

        NEWLINE = "newline",
        /// The space before the first argument of a call without parentheses.
        ARGUMENT = "argument_space",
        COMMA = ",",
        BARE_COMMA = "bare_comma",
        SEMI = ";",
        DOT = ".",
        GLOBAL = "global_path",

        WORDS = "word_operator",
        ASSIGN = "assignment_operator",
        PAIR = "=>",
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
        /// The line break before a heredoc with code in it.
        HEREDOC_OPEN = "heredoc_open",
        LEAD_OPEN = "lead_open",
        STRING_TEXT = "string_text",
        STRING_CLOSE = "string_close",
        LABEL = "label",
        /// `name:` with no value after it.
        OMITTED = "omitted_label",

        KW_MODULE = "module",
        KW_CLASS = "class",
        KW_DEF = "def",
        /// The `def` of a method that is one expression.
        DECLARE_DEF = "declare_def",
        KW_ALIAS = "alias",
        KW_UNDEF = "undef",
        KW_END = "end",
        KW_IF = "if",
        KW_UNLESS = "unless",
        KW_ELSIF = "elsif",
        KW_ELSE = "else",
        KW_THEN = "then",
        KW_WHILE = "while",
        KW_UNTIL = "until",
        KW_FOR = "for",
        LOOP_DO = "loop_do",
        KW_CASE = "case",
        KW_WHEN = "when",
        KW_IN = "in",
        KW_BEGIN = "begin",
        KW_RESCUE = "rescue",
        KW_ENSURE = "ensure",
        KW_DO = "do",
        KW_RETURN = "return",
        KW_BREAK = "break",
        KW_NEXT = "next",
        KW_NOT = "not",
        MODIFIER = "modifier",
    }

    program: _line*,
    _line: NEWLINE | ";" | "then" | LOOP_DO | heredoc_body | _statement,
    /// `def f ... end if a`: what a definition is in stands on its own.
    _statement: &_definition_word _definition modifier_clause* | expression_statement,
    _definition_word: "module" | "class" | "def" | DECLARE_DEF | "alias" | "undef",
    expression_statement: _expression,

    _definition:
        module_definition
        | class_definition
        | method_definition
        | method_declaration
        | alias_declaration
        | undef_declaration,

    module_definition: "module" _expression _body "end",
    class_definition: "class" _expression _body "end",
    method_definition: "def" _expression@argument _body "end",
    method_declaration: DECLARE_DEF _expression@argument ASSIGN _value,
    alias_declaration: "alias" _alias_name _alias_name,
    _alias_name: IDENT | SYMBOL | CONSTANT | interpolated_string,
    undef_declaration: "undef" _expression@sequence,

    _body: _line* rescue_clause* [else_clause] [ensure_clause],
    rescue_clause: "rescue" _line*,
    ensure_clause: "ensure" _line*,
    else_clause: "else" _line*,

    if_statement: "if" _expression _line* elsif_clause* [else_clause] "end",
    unless_statement: "unless" _expression _line* elsif_clause* [else_clause] "end",
    elsif_clause: "elsif" _expression _line*,
    while_statement: "while" _expression _line* "end",
    until_statement: "until" _expression _line* "end",
    for_statement: "for" _expression@sequence "in" _expression _line* "end",
    case_statement: "case" [_expression] _line* when_clause* [else_clause] "end",
    when_clause: ("when" | "in") _expression _line*,
    begin_statement: "begin" _body "end",
    do_block: "do" [block_parameters] _body "end",
    brace_block: BLOCK_OPEN [block_parameters] _line* BLOCK_CLOSE,
    block_parameters: PARAMS_OPEN _items PARAMS_CLOSE,

    return_statement: "return" [_expression@sequence],
    break_statement: "break" [_expression@sequence],
    next_statement: "next" [_expression@sequence],
    not_expression: "not" _value,

    _expression: precedence _primary {
        postfix modifier_clause => modified,
        left WORDS => binary,
        right ASSIGN => assignment,
        sequence: left BARE_COMMA => sequence,
        block: postfix do_block => do_call,
        argument: right NAMED => named_argument,
        prefix LABEL => label_argument,
        right "=>" => key_value,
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
        postfix POSTFIX => marked,
        postfix "." _field => member,
        postfix call_arguments => call,
        postfix index_arguments => element_reference,
        postfix command_arguments => command_call,
        postfix brace_block => call_with_block,
        postfix STRING => joined,
        postfix interpolated_string => joined,
        postfix heredoc_body => joined,
    },

    modifier_clause: MODIFIER _condition (WORDS _condition)*,
    _condition: _expression@block [ASSIGN _condition],
    /// What may assign and is never a list without brackets.
    _value: _expression@argument [ASSIGN _value],
    ternary_branches: "?" _value OTHERWISE _value,
    command_arguments: ARGUMENT _value ((BARE_COMMA | ",") [_value])*,

    _field: IDENT | parenthesized_expression,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" _items ")",
    array: "[" _items "]",
    hash: "{" _items "}",
    _items: (_expression | "," | NEWLINE | ";" | heredoc_body)*,

    proc_literal: PROC [proc_parameters] (proc_body | do_block),
    /// `(a, b)` or `a, b`.
    proc_parameters: _value ((BARE_COMMA | ",") [_value])*,
    proc_body: BODY_OPEN _line* BODY_CLOSE,
    global_name: GLOBAL _field,

    interpolated_string: STRING_OPEN (STRING_TEXT | interpolation)* STRING_CLOSE,
    heredoc_body: HEREDOC_OPEN (STRING_TEXT | interpolation)* STRING_CLOSE,
    leading_body: LEAD_OPEN (STRING_TEXT | interpolation)* STRING_CLOSE,
    leaded_value: leading_body _primary,
    interpolation: FIELD_OPEN _items FIELD_CLOSE,

    _primary:
        IDENT
        | CONSTANT
        | NUMBER
        | INSTANCE
        | SHARED
        | SYMBOL
        | STRING
        | REGEX
        | OMITTED
        | interpolated_string
        | leaded_value
        | global_name
        | parenthesized_expression
        | array
        | hash
        | proc_literal
        | if_statement
        | unless_statement
        | while_statement
        | until_statement
        | for_statement
        | case_statement
        | begin_statement
        | return_statement
        | break_statement
        | next_statement
        | not_expression
        | _definition,
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_ruby(c: &mut Cursor) -> Kind {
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
        Class::Omitted => OMITTED,
        Class::Named => NAMED,
        Class::Keyword => keyword(text),
        Class::Declare => DECLARE_DEF,
        Class::LoopDo => LOOP_DO,
        Class::Not => KW_NOT,
        Class::Modifier => MODIFIER,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::BareComma => BARE_COMMA,
        Class::Semicolon => SEMI,
        Class::Dot => DOT,
        Class::Global => GLOBAL,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Proc => PROC,
        Class::Question => QUESTION,
        Class::Otherwise => OTHERWISE,
        Class::StringOpen => STRING_OPEN,
        Class::HeredocOpen => HEREDOC_OPEN,
        Class::LeadOpen => LEAD_OPEN,
        Class::StringText => STRING_TEXT,
        Class::StringClose => STRING_CLOSE,
        // Only Crystal has the others.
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
        Bracket::Field => (FIELD_OPEN, FIELD_CLOSE),
        _ => (UNKNOWN, UNKNOWN),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Words => WORDS,
        Level::Assign => ASSIGN,
        Level::Pair => PAIR,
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
        Level::Arrow => UNKNOWN,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        b"class" => KW_CLASS,
        b"def" => KW_DEF,
        b"alias" => KW_ALIAS,
        b"undef" => KW_UNDEF,
        b"end" => KW_END,
        b"if" => KW_IF,
        b"unless" => KW_UNLESS,
        b"elsif" => KW_ELSIF,
        b"else" => KW_ELSE,
        b"then" => KW_THEN,
        b"while" => KW_WHILE,
        b"until" => KW_UNTIL,
        b"for" => KW_FOR,
        b"case" => KW_CASE,
        b"when" => KW_WHEN,
        b"in" => KW_IN,
        b"begin" => KW_BEGIN,
        b"rescue" => KW_RESCUE,
        b"ensure" => KW_ENSURE,
        b"return" => KW_RETURN,
        b"break" => KW_BREAK,
        b"next" => KW_NEXT,
        _ => KW_DO,
    }
}
