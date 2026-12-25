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

pub fn lex_groovy(c: &mut Cursor) -> Kind {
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
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Quote => QUOTE_OPEN,
        Class::Unquote => QUOTE_CLOSE,
        Class::Piece => PIECE,
        Class::Reference => REFERENCE,
        Class::Keyword => keyword(text),
        Class::Package => KW_PACKAGE,
        Class::Import => KW_IMPORT,
        Class::Modifier => MODIFIER,
        Class::Label => LABEL,
        Class::Annotation => MARK,
        Class::Type => TYPE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Item => ITEM,
        Class::Caller => CALLER,
        Class::Link => LINK,
        Class::Chain => CHAIN,
        Class::Parameter => PARAMETER,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Colon => COLON,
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
        Bracket::Given => (GIVEN_OPEN, GIVEN_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Members | Bracket::Nested => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Closure => (CLOSURE_OPEN, CLOSURE_CLOSE),
        Bracket::Taking => (TAKING_OPEN, TAKING_CLOSE),
        Bracket::Code => (CODE_OPEN, CODE_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Elvis => ELVIS,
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
        b"class" => KW_CLASS,
        b"interface" => KW_INTERFACE,
        b"trait" => KW_TRAIT,
        b"enum" => KW_ENUM,
        b"record" => KW_RECORD,
        b"extends" => KW_EXTENDS,
        b"implements" | b"permits" => KW_IMPLEMENTS,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"for" => KW_FOR,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"synchronized" => KW_SYNCHRONIZED,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"return" => KW_RETURN,
        b"throw" => KW_THROW,
        b"assert" => KW_ASSERT,
        b"new" => KW_NEW,
        _ => KW_ANNOTATION,
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;
    use super::*;

    const VALID: &[(&str, &[&str])] = &[
        (
            "Build.groovy",
            &[
                "package_declaration",
                "import_declaration",
                "import_declaration",
                "class_declaration",
                "expression_statement",
                "expression_statement",
                "expression_statement",
                "if_statement",
            ],
        ),
        (
            "Report.groovy",
            &[
                "package_declaration",
                "import_declaration",
                "expression_statement",
                "expression_statement",
                "expression_statement",
                "for_statement",
                "for_statement",
                "while_statement",
                "expression_statement",
            ],
        ),
        ("Pipeline.groovy", &["package_declaration", "import_declaration", "annotation", "class_declaration"]),
        ("Traits.groovy", &["class_declaration", "class_declaration", "expression_statement", "expression_statement"]),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("groovy", &GROOVY, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed("malformed", "groovy_broken.groovy", &GROOVY, &["package_declaration", "class_declaration"]);
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("groovy", &GROOVY);
        harness::dump("malformed", &GROOVY);
    }

    /// The tokens of `text` that are not blank.
    fn tokens(text: &str) -> Vec<(Class, &str)> {
        let found = cut(text.as_bytes()).into_iter().filter(|token| token.class != Class::Blank);
        found.map(|token| (token.class, &text[token.start..token.end])).collect()
    }

    fn classes(text: &str) -> Vec<Class> {
        tokens(text).into_iter().map(|(class, _)| class).collect()
    }

    #[test]
    fn every_byte_is_in_one_token() {
        for text in ["def x = \"a ${b {c}} $d.e\"", "\"${", "a = /b", "''' c", "f(\n{ a ->", ")]}", "$/ $$ /$ /* x", "\u{e9} = '\u{e9}'"] {
            let mut at = 0;
            for token in cut(text.as_bytes()) {
                assert!(token.start == at && token.end > at, "{text:?} at {at}");
                at = token.end;
            }
            assert_eq!(at, text.len(), "{text:?}");
        }
    }

    #[test]
    fn code_in_a_string_is_cut() {
        let found = tokens("\"hi ${name}, $a.b!\"");
        let code = [(Class::Open(Bracket::Code), "${"), (Class::Name, "name"), (Class::Close(Bracket::Code), "}")];
        assert_eq!(found[2..5], code);
        assert_eq!(found[6..], [(Class::Reference, "$a.b"), (Class::Piece, "!"), (Class::Unquote, "\"")]);
        assert_eq!(classes("'$a ${b}'"), [Class::Text]);
    }

    #[test]
    fn two_words_call_or_declare() {
        assert_eq!(classes("println x"), [Class::Caller, Class::Name]);
        assert_eq!(tokens("List<A> x"), [(Class::Type, "List<A>"), (Class::Declared, "x")]);
        assert_eq!(classes("def x"), [Class::Modifier, Class::Declared]);
        assert_eq!(classes("send a to b"), [Class::Caller, Class::Name, Class::Chain, Class::Name]);
    }

    #[test]
    fn a_slash_opens_a_string_only_where_a_value_starts() {
        let over = Class::Infix(Level::Times);
        assert_eq!(classes("a / b / c"), [Class::Name, over, Class::Name, over, Class::Name]);
        assert_eq!(classes("a = /b c/"), [Class::Name, Class::Assign, Class::Text]);
    }

    #[test]
    fn a_brace_opens_what_stands_before_it_asks_for() {
        let opened = |text| {
            let brackets = classes(text).into_iter().filter_map(|class| match class {
                Class::Open(bracket) => Some(bracket),
                _ => None,
            });
            brackets.collect::<Vec<Bracket>>()
        };
        assert_eq!(opened("if (a) { }"), [Bracket::Head, Bracket::Block]);
        assert_eq!(opened("a { }"), [Bracket::Closure]);
        assert_eq!(opened("a { b, c -> }"), [Bracket::Taking]);
        assert_eq!(opened("class A { def b() { } }"), [Bracket::Members, Bracket::Params, Bracket::Block]);
        assert_eq!(opened("new A() { }"), [Bracket::Call, Bracket::Nested]);
    }

    #[test]
    fn a_line_goes_on_before_a_dot_and_after_an_operator() {
        let ends = |text| classes(text).iter().filter(|class| **class == Class::End).count();
        assert_eq!(ends("a\n  .b()\nc"), 1);
        assert_eq!(ends("a = b +\n  c\nd"), 1);
        assert_eq!(ends("f(a,\n  b\n)\nc"), 1);
        assert_eq!(ends("a = b\nc = d\ne"), 2);
    }
}
