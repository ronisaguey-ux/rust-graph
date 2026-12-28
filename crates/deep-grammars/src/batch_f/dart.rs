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
        // After the expression reading, so `a ? b : c;` stays a conditional:
        // only then is `T? name` a declaration and not a ternary.
        | &(_head_token "?" IDENT) nullable_local_declaration
        | ";",

    _head_token: IDENT | "void" | "dynamic" | "int" | "double" | "num" | "bool",
    nullable_local_declaration: _type IDENT ["=" _expression] ("," IDENT ["=" _expression])* ";",
    getter_declaration: _type "get" IDENT (block | "=>" _expression ";" | ";"),
    block: "{" _statement* "}",
    if_statement: "if" paren_expression _statement ["else" _statement],
    await_for_statement: "await" for_statement,
    for_statement: "for" for_header _statement,
    for_header: "(" for_body ")",
    for_body:
        &(IDENT "in") for_in
        | &("var" IDENT "in") for_in
        | &("final" IDENT "in") for_in
        | &("late" IDENT "in") for_in
        | for_c_style,
    for_in: [("var" | "final" | "const" | "late")] _name "in" _expression,
    for_c_style: [for_init] ";" [_expression] ";" [_expression_list],
    /// The declaration forms are tried as a whole: `x ? y : z` opens like a
    /// nullable type `x?` but is not a declaration, and the trial sees the
    /// closing `;`.
    for_init: &(variable_head) variable_head | &(local_declaration) local_declaration | _expression,
    local_declaration: _type IDENT ["=" _expression] ("," IDENT ["=" _expression])* ";",
    while_statement: "while" paren_expression _statement,
    do_statement: "do" _statement "while" paren_expression ";",
    switch_statement: "switch" paren_expression switch_body,
    switch_body: "{" switch_clause* "}",
    switch_clause: ("case" _expression | "default") ":" _statement*,
    try_statement: "try" block catch_clause* [finally_clause],
    catch_clause: "on" _type [catch_parameters] block | "catch" exception_parameter block,
    catch_parameters: "catch" exception_parameter,
    exception_parameter: "(" IDENT ["," IDENT] ")",
    finally_clause: "finally" block,
    return_statement: "return" [_expression] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    throw_statement: "throw" _expression ";",
    expression_statement: _expression ";",

    _expression_list: _expression ("," _expression)*,

    _expression: precedence _primary {
        right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=" => assignment,
        cond: right "?" _expression ":" => conditional,
        left "??" => logical_or,
        left "||" => logical_or,
        left "&&" => logical_and,
        left "==" | "!=" => equality,
        left "<" | ">" | "<=" | ">=" => relational,
        left "is" ["!"] _type => is_expression,
        left "as" _type => as_expression,
        left "|" => bitwise_or,
        left "^" => bitwise_xor,
        left "&" => bitwise_and,
        left "<<" | GT_JOINED ">" => shift,
        left "+" | "-" => additive,
        left "*" | "/" | "%" | "~/" => multiplicative,
        prefix "!" | "-" | "~" => unary,
        prefix "await" | "new" => await_expression,
        postfix "++" | "--" => update,
        prefix "++" | "--" => update,
        // AlwaysStoppedAnimation<Color?>(x) and Future<void>.value(): type
        // arguments then a call or a member. The trials tell them from
        // a < b > c, which is a comparison.
        postfix &(generic_member) generic_member => member,
        postfix &(generic_call) generic_call => call,
        postfix argument_list => call,
        postfix "." _member_name => member_access,
        postfix ".." _member_name => member_access,
        postfix "?." _member_name => null_aware_member,
        postfix index_expression => index,
        postfix "!" => null_assertion,
    },

    argument_list: "(" [_argument %? ","] ")",
    generic_call: "<" _type ("," _type)* ">" argument_list,
    generic_member: "<" _type ("," _type)* ">" "." _member_name,
    index_expression: "[" _expression "]",
    _argument: &(IDENT ":") named_argument | _expression,
    named_argument: _name ":" _expression,
    _name: IDENT,
    _member_name: IDENT | "of" | "on" | "get" | "set" | "show" | "hide" | "part" | "library" | "export" | "import" | "factory" | "external" | "late" | "required" | "async" | "mixin" | "extension" | "typedef" | "operator" | "covariant" | "abstract" | "interface",

    _primary:
        IDENT
        | "Function"
        | NUMBER
        | string_literal
        | "true"
        | "false"
        | "null"
        | "this"
        | "super"
        | parenthesized_expression
        | list_literal
        | typed_literal
        | dot_shorthand
        | const_object_expression,

    string_literal: (STRING | BAD_STRING)+,
    parenthesized_expression: paren_group [closure_tail],
    paren_group: "(" [_paren_item %? ","] ")",
    _paren_item:
        &(IDENT IDENT) typed_parameter
        | &("int" IDENT) typed_parameter
        | &("double" IDENT) typed_parameter
        | &("num" IDENT) typed_parameter
        | &("bool" IDENT) typed_parameter
        | &("dynamic" IDENT) typed_parameter
        | &("void" IDENT) typed_parameter
        | _expression,
    closure_tail: [method_effect] (block | "=>" _expression),
    paren_expression: "(" _expression ")",
    list_literal: "[" [_list_item %? ","] "]",
    _list_item: ("..." | "...?") _expression | _expression,
    /// <Widget>[...], <String, int>{...}: a collection literal with its
    /// element type.
    typed_literal: "<" _type ("," _type)* ">" (list_literal | map_expression),
    /// A map literal where the grammar knows one is meant: after a type.
    map_expression: "{" [(map_entry %? ",")] "}",
    map_entry: ("..." | "...?") _expression | _expression [":" _expression],
    /// .expand, .cover: Dart 3's shorthand for a known enum member.
    dot_shorthand: "." IDENT,
    const_object_expression: "const" (list_literal | typed_literal | IDENT ("." _member_name)* [type_arguments] argument_list),
} }

/// One token at the cursor.
pub fn lex_dart(c: &mut Cursor) -> Kind {
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n' && byte != b'\r');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            if super::super::batch_d::lex::block_comment(c, b"/*", b"*/", true) {
                COMMENT
            } else {
                COMMENT
            }
        }
        b'\'' | b'"' => string(c),
        b'r' | b'R' if matches!(c.peek_at(1), b'\'' | b'"') => {
            c.bump();
            string(c)
        }
        b'0'..=b'9' => { number(c); NUMBER }
        b'.' if c.peek_at(1).is_ascii_digit() => { number(c); NUMBER }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' && c.peek_at(3) == b'?' => { c.bump_n(4); SPREAD_QM }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' => { c.bump_n(3); SPREAD }
        b'.' if c.peek_at(1) == b'.' => { c.bump_n(2); DOTDOT }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => word(c),
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b':' => { c.bump(); COLON }
        b'.' => { c.bump(); DOT }
        b'?' if c.peek_at(1) == b'.' => { c.bump_n(2); QUESTION_DOT }
        b'?' if c.peek_at(1) == b'?' && c.peek_at(2) == b'=' => { c.bump_n(3); QQ_ASSIGN }
        b'?' if c.peek_at(1) == b'?' => { c.bump_n(2); QQ }
        b'?' => { c.bump(); QUESTION }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' => { c.bump(); ASSIGN }
        b'!' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'!' => { c.bump(); BANG }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'<' => { c.bump_n(2); SHL }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        // A '>' right before another '>' is one half of a joined pair: the
        // first closes a type argument list, the second closes the next one
        // (or finishes a shift). Consuming both would lose the outer close.
        b'>' if c.peek_at(1) == b'>' => { c.bump(); GT_JOINED }
        b'>' => { c.bump(); GT }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); AND }
        b'&' => { c.bump(); AMP }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); OR }
        b'|' => { c.bump(); PIPE }
        b'^' => { c.bump(); CARET }
        b'~' if c.peek_at(1) == b'/' => { c.bump_n(2); TILDE_SLASH }
        b'~' => { c.bump(); TILDE }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); INCR }
        b'+' if c.peek_at(1) == b'=' => { c.bump_n(2); PLUS_ASSIGN }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); DECR }
        b'-' if c.peek_at(1) == b'=' => { c.bump_n(2); MINUS_ASSIGN }
        b'-' => { c.bump(); MINUS }
        b'*' if c.peek_at(1) == b'=' => { c.bump_n(2); STAR_ASSIGN }
        b'*' => { c.bump(); STAR }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); SLASH_ASSIGN }
        b'/' => { c.bump(); SLASH }
        b'%' if c.peek_at(1) == b'=' => { c.bump_n(2); PERCENT_ASSIGN }
        b'%' => { c.bump(); PERCENT }
        b'@' => { c.bump(); AT }
        _ => UNKNOWN,
    }
}

/// The prefix `async*`/`sync*` cannot be a word because `*` is an operator, so
/// the two are recognised here rather than in `word`.
fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let length = c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$');
    let text = &start[..length];
    if text == b"async" && c.peek() == b'*' {
        c.bump();
        return KW_ASYNC_STAR;
    }
    if text == b"sync" && c.peek() == b'*' {
        c.bump();
        return KW_SYNC_STAR;
    }
    keyword(text)
}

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
