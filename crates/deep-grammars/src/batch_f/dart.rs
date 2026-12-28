//! Dart: types, functions, statements, expressions and patterns.
//!
//! `dart_tokens` decides what each token is where it stands: whether `a b`
//! declares, what a `{` opens and whether a `<` compares. The lexer-side reader
//! cuts with the same file, and the grammar is left with no choice that takes
//! more than one token.
//!
//! Shapes worth knowing:
//!
//! - **A string with code in it is a `gstring`**: pieces, references and
//!   `interpolation`s. Any other string is one token, and those that stand side
//!   by side are one `strings`.
//! - **A type is one token with its arguments**, as are `as T`, `is T`, a label,
//!   an import and a `typedef`.
//! - **A cascade is a value and its `section`s**, whose steps are siblings.
//! - **A pattern is an expression** in which names are declared.
//! - **What stands before a statement is a sibling of it**: modifiers, labels,
//!   annotations and the `case` of a `switch`.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::dart_scan::Level;
use super::dart_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { DART {
    name = "dart";
    lex = lex_dart;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        GIVEN_OPEN = "given_open" open givens,
        GIVEN_CLOSE = "given_close" close givens,
        FIELDS_OPEN = "fields_open" open fields,
        FIELDS_CLOSE = "fields_close" close fields,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        TABLE_OPEN = "table_open" open tables,
        TABLE_CLOSE = "table_close" close tables,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        NAMED_OPEN = "named_open" open nameds,
        NAMED_CLOSE = "named_close" close nameds,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        CLOSURE_OPEN = "closure_open" open closures,
        CLOSURE_CLOSE = "closure_close" close closures,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        CASES_OPEN = "cases_open" open arms,
        CASES_CLOSE = "cases_close" close arms,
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
        ARROW = "=>",
        ASSIGN = "assignment_operator",
        MATCH = "match_operator",
        NULL = "??",
        EITHER = "||",
        BOTH = "&&",
        EQUAL = "equality_operator",
        COMPARE = "comparison_operator",
        OR = "|",
        XOR = "^",
        AND = "&",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = ".",
        CASCADE = "..",
        IMPLIED = "implied_member",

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
        ROUTINE = "function_name",
        ITEM = "constant_name",

        KW_IMPORT = "import",
        KW_PART = "part",
        KW_LIBRARY = "library",
        KW_CLASS = "class",
        KW_MIXIN = "mixin",
        KW_ENUM = "enum",
        KW_EXTENSION = "extension",
        /// Also `implements`, `with`, `on` and the `=` of `class A = B with C`.
        KW_EXTENDS = "extends",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_SWITCH = "switch",
        /// The `switch` that has a value.
        KW_SELECT = "select",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_TRY = "try",
        /// `on A`
        KW_ON = "on",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_RETURN = "return",
        KW_YIELD = "yield",
        KW_THROW = "throw",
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
        | import_directive
        | part_directive
        | library_directive
        | class_declaration
        | mixin_declaration
        | enum_declaration
        | extension_declaration
        | enum_constant
        | &(ROUTINE | TYPE ROUTINE | TYPE MODIFIER ROUTINE) function_declaration
        | &(DECLARED | TYPE DECLARED) variable_declaration
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | switch_statement
        | try_statement
        | return_statement
        | yield_statement
        | expression_statement,

    import_directive: "import",
    part_directive: "part",
    library_directive: "library",
    class_declaration: "class" _typed,
    mixin_declaration: "mixin" _typed,
    enum_declaration: "enum" _typed,
    extension_declaration: "extension" _typed,
    _typed: [DECLARED] _header* [class_body],
    _header: MODIFIER | parameters | bases,
    bases: "extends" (TYPE | ",")*,
    enum_constant: ITEM _named* [call_arguments],
    _named: POSTFIX | DOT IDENT,
    function_declaration: [_returned] ROUTINE MODIFIER* [parameters] MODIFIER* [initializers] [block | _value],
    _returned: TYPE [MODIFIER],
    initializers: COLON _listed,
    _value: ARROW [_expression],
    variable_declaration: _listed,

    if_statement: "if" [head] [_body] [else_clause],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head] [_body],
    switch_statement: "switch" [head] [block],
    case_label: "case" [_expression] [":"],
    default_label: "default" [":"],
    try_statement: "try" [block] catch_clause* [finally_clause],
    catch_clause: _caught [block],
    _caught: "on" ["catch" [head]] | "catch" [head],
    finally_clause: "finally" [block],
    return_statement: "return" [_expression],
    yield_statement: "yield" [_expression],
    expression_statement: _listed,
    _listed: _expression ("," [_expression])*,

    head: HEAD_OPEN (_declarations | "line_end" | ":")* HEAD_CLOSE,
    parameters: PARAMS_OPEN _taken* PARAMS_CLOSE,
    optional_parameters: NAMED_OPEN _taken* NAMED_CLOSE,
    _taken: _declarations | optional_parameters,
    _declarations: _expression | MODIFIER | annotation | ",",

    _expression: precedence _primary {
        left MATCH => binary,
        left PAIR_COLON => pair,
        value: right ASSIGN => assignment,
        postfix section => cascade_expression,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        right NULL => binary,
        left EITHER => binary,
        left BOTH => binary,
        left EQUAL => binary,
        left COMPARE => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        postfix POSTFIX => update,
        postfix DOT IDENT => member,
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix field_patterns => object_pattern,
    },

    /// `..a.b(c)[d] = e`
    section: _implied _step* [ASSIGN [_expression@choice]],
    _implied: IMPLIED | CASCADE,
    _step: call_arguments | index_arguments | POSTFIX | DOT IDENT,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    field_patterns: FIELDS_OPEN _items FIELDS_CLOSE,
    parenthesized_expression: "(" _declarations* ")",
    list: "[" _items "]",
    table: TABLE_OPEN _items TABLE_CLOSE,
    _items: (_element | annotation | ",")*,
    _element: _expression | collection_if | collection_for,
    collection_if: "if" [head] [_element] ["else" [_element]],
    collection_for: "for" [head] [_element],

    function_expression: parameters MODIFIER* [closure | _short],
    closure: CLOSURE_OPEN _lines CLOSURE_CLOSE,
    _short: ARROW [_expression@value],
    throw_expression: "throw" [_expression@value],
    switch_expression: "select" [head] [cases],
    cases: CASES_OPEN (switch_case | ",")* CASES_CLOSE,
    switch_case: _expression [_value],

    declaration: TYPE DECLARED,
    strings: _string+,
    _string: STRING | gstring,
    gstring: QUOTE_OPEN (PIECE | REFERENCE | interpolation)* QUOTE_CLOSE,
    interpolation: CODE_OPEN _lines CODE_CLOSE,

    _primary:
        IDENT
        | KEY
        | CONSTANT
        | DECLARED
        | strings
        | &(TYPE DECLARED) declaration
        | function_expression
        | throw_expression
        | switch_expression
        | parenthesized_expression
        | list
        | table,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_dart(c: &mut Cursor) -> Kind {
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
        Class::Keyword | Class::Directive => keyword(text),
        Class::Select => KW_SELECT,
        Class::Modifier => MODIFIER,
        Class::Label => LABEL,
        Class::Annotation => MARK,
        Class::Type => TYPE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Item => ITEM,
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
        Class::Implied => IMPLIED,
        Class::Cascade => CASCADE,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Given => (GIVEN_OPEN, GIVEN_CLOSE),
        Bracket::Fields => (FIELDS_OPEN, FIELDS_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Table => (TABLE_OPEN, TABLE_CLOSE),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Named => (NAMED_OPEN, NAMED_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Closure => (CLOSURE_OPEN, CLOSURE_CLOSE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Cases => (CASES_OPEN, CASES_CLOSE),
        Bracket::Code => (CODE_OPEN, CODE_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Match => MATCH,
        Level::Null => NULL,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Equal => EQUAL,
        Level::Compare => COMPARE,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
fn keyword(text: &[u8]) -> Kind {
    match text {
        b"import" => KW_IMPORT,
        b"export" => KW_EXPORT,
        b"library" => KW_LIBRARY,
        b"part" => KW_PART,
        b"class" => KW_CLASS,
        b"abstract" => KW_ABSTRACT,
        b"sealed" => KW_SEALED,
        b"Function" => KW_FUNCTION,
        b"deferred" => KW_DEFERRED,
        b"interface" => KW_INTERFACE,
        b"mixin" => KW_MIXIN,
        b"enum" => KW_ENUM,
        b"extension" => KW_EXTENSION,
        b"extends" => KW_EXTENDS,
        b"implements" => KW_IMPLEMENTS,
        b"with" => KW_WITH,
        b"on" => KW_ON,
        b"of" => KW_OF,
        b"typedef" => KW_TYPEDEF,
        b"static" => KW_STATIC,
        b"final" => KW_FINAL,
        b"const" => KW_CONST,
        b"var" => KW_VAR,
        b"late" => KW_LATE,
        b"void" => KW_VOID,
        b"dynamic" => KW_DYNAMIC,
        b"int" => KW_INT,
        b"double" => KW_DOUBLE,
        b"num" => KW_NUM,
        b"bool" => KW_BOOL,
        b"new" => KW_NEW,
        b"this" => KW_THIS,
        b"super" => KW_SUPER,
        b"return" => KW_RETURN,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"for" => KW_FOR,
        b"in" => KW_IN,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"throw" => KW_THROW,
        b"rethrow" => KW_RETHROW,
        b"async" => KW_ASYNC,
        b"await" => KW_AWAIT,
        b"yield" => KW_YIELD,
        b"get" => KW_GET,
        b"set" => KW_SET,
        b"factory" => KW_FACTORY,
        b"external" => KW_EXTERNAL,
        b"covariant" => KW_COVARIANT,
        b"required" => KW_REQUIRED,
        b"operator" => KW_OPERATOR,
        b"as" => KW_AS,
        b"is" => KW_IS,
        b"true" => KW_TRUE,
        b"false" => KW_FALSE,
        b"null" => KW_NULL,
        b"show" => KW_SHOW,
        b"hide" => KW_HIDE,
        _ => IDENT,
    }
}

/// A string from its opening quote: one line, or triple-quoted to the closing
/// three quotes. `r` prefixes are handled by the caller.
fn string(c: &mut Cursor) -> Kind {
    let quote = c.peek();
    let triple = c.peek_at(1) == quote && c.peek_at(2) == quote;
    if triple {
        c.bump_n(3);
        loop {
            if c.at_end() {
                return BAD_STRING;
            }
            if c.peek() == b'\\' {
                c.bump_n(2);
            } else if c.peek() == quote && c.peek_at(1) == quote && c.peek_at(2) == quote {
                c.bump_n(3);
                return STRING;
            } else {
                c.bump_char();
            }
        }
    }
    c.bump();
    if c.quoted(quote, true) {
        STRING
    } else {
        BAD_STRING
    }
}

fn number(c: &mut Cursor) {
    if c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X' | b'b' | b'B') {
        c.bump_n(2);
        c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        return;
    }
    c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    if c.peek() == b'.' && c.peek_at(1).is_ascii_digit() {
        c.bump();
        c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    }
    if matches!(c.peek(), b'e' | b'E') {
        let sign = usize::from(matches!(c.peek_at(1), b'+' | b'-'));
        if c.peek_at(1 + sign).is_ascii_digit() {
            c.bump_n(1 + sign);
            c.eat_while(|byte| byte.is_ascii_digit());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        (
            "mixins.dart",
            &["mixin_declaration", "class_declaration", "class_declaration", "function_declaration"],
        ),
        (
            "main.dart",
            &[
                "import_directive",
                "import_directive",
                "part_directive",
                "class_declaration",
                "function_declaration",
            ],
        ),
        (
            "models.dart",
            &["library_directive", "enum_declaration", "class_declaration", "class_declaration"],
        ),
        (
            "pipeline.dart",
            &[
                "import_directive",
                "variable_declaration",
                "variable_declaration",
                "variable_declaration",
                "function_declaration",
                "function_declaration",
                "function_declaration",
            ],
        ),
        ("extension.dart", &["extension_declaration", "function_declaration"]),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("dart", &DART, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "dart_broken.dart",
            &DART,
            &["import_directive", "class_declaration"],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("dart", &DART);
        harness::dump("malformed", &DART);
    }

    #[test]
    fn lexes_strings_and_comments() {
        use crate::deep::lexer::{lex, Tokens};
        let src = br#"// c
var s = "a ${b} c";
var t = '''x
y''';
"#;
        let mut tokens = Tokens::default();
        lex(src, &DART, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len()).map(|i| DART.name(tokens.kind[i])).collect();
        assert!(kinds.contains(&"string"), "{kinds:?}");
        assert_eq!(kinds.iter().filter(|kind| **kind == "string").count(), 2, "{kinds:?}");
        assert!(kinds.contains(&"comment"), "{kinds:?}");
    }
}
