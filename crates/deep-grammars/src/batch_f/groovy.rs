//! Groovy: scripts and classes. A script is a run of statements at file level;
//! a class has a head with `extends`/`implements` and a braced body of members.
//!
//! Groovy lets a statement end at a newline or at `;`, so the lexer treats both
//! as trivia and a statement ends where the next token cannot continue the one
//! being parsed — the same choice the AWK grammar makes, and the reason
//! `x = 1` then `println x` on the next line are two statements.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **A GString is one token.** `"Hello ${name}"` never exposes `name` as an
//!   expression; interpolation is opaque.
//! - **A map literal is told from a list by a predicate.** `[a: 1]` and `[:]`
//!   are checked for the `:` after the first key before the list rule runs;
//!   `[1, 2]` is still a list.
//! - **`def` heads one rule for both a method and a variable.** `def f(a) {}`
//!   and `def x = 1` differ only in the token after the name, so the shared
//!   `definition` node has a `parameter_list` (a callable) or an initializer (a
//!   variable) inside it instead of two kinds.
//! - **Command syntax** (`println "hi"`, no parentheses) is one statement,
//!   `name arg, arg`, entered only when the token after the name starts an
//!   argument; a trailing closure is part of the command.
//! - **Annotations** are lexed as `@` and a name and accepted as a statement
//!   or a class member of their own, not attached to the declaration that
//!   follows.

use super::super::batch_d::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { GROOVY {
    name = "groovy";
    lex = lex_groovy;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        COMMA = ",",
        SEMI = ";",
        COLON = ":",
        DOT = ".",
        ARROW = "->",
        ELLIPSIS = "...",
        /// `?.` and `?:` are single tokens, so safe navigation and Elvis are
        /// one operator each and `x ? a : b` keeps its plain `?`.
        SAFE_DOT = "?.",
        ELVIS = "?:",
        /// A `>` directly before another: the first of a template closer pair,
        /// so `Map<String, List<X>>` closes two lists and `a >> b` shifts.
        GT_JOINED = ">joined",
        QUESTION = "?",
        ASSIGN = "=",
        PLUS_ASSIGN = "+=",
        MINUS_ASSIGN = "-=",
        STAR_ASSIGN = "*=",
        SLASH_ASSIGN = "/=",
        EQ = "==",
        NE = "!=",
        /// `x =~ /re/`, `x ==~ /re/`: Groovy's regex match operators, one token
        /// so the slashy string after them can be read as a string.
        FIND_OP = "=~",
        MATCH_OP = "==~",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        AND = "&&",
        OR = "||",
        BANG = "!",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        STARSTAR = "**",
        INCR = "++",
        DECR = "--",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        TILDE = "~",
        SHL = "<<",
        SHR = ">>",
        SPREAD = "..",
        SPREAD_DOT = "..<",
        AT = "@",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,

        KW_PACKAGE = "package",
        KW_IMPORT = "import",
        KW_AS = "as",
        KW_DEF = "def",
        KW_CLASS = "class",
        KW_INTERFACE = "interface",
        KW_TRAIT = "trait",
        KW_ENUM = "enum",
        KW_EXTENDS = "extends",
        KW_IMPLEMENTS = "implements",
        KW_STATIC = "static",
        KW_FINAL = "final",
        KW_PRIVATE = "private",
        KW_PUBLIC = "public",
        KW_PROTECTED = "protected",
        KW_ABSTRACT = "abstract",
        KW_RETURN = "return",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_IN = "in",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_THROW = "throw",
        KW_NEW = "new",
        KW_THIS = "this",
        KW_SUPER = "super",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_NULL = "null",
        KW_VOID = "void",
        KW_INT = "int",
        KW_LONG = "long",
        KW_DOUBLE = "double",
        KW_BOOLEAN = "boolean",
        KW_STRING = "String",
        KW_ASSERT = "assert",
        KW_THROWS = "throws",
        KW_INSTANCEOF = "instanceof",
    }

    program: _statement*,

    _statement:
        package_declaration
        | import_declaration
        | &(modifier+ ("class" | "interface" | "trait" | "enum")) modified_type_declaration
        | class_declaration
        | interface_declaration
        | trait_declaration
        | enum_declaration
        | &("@" "interface") annotation_type_declaration
        | annotation
        | &(modifier* "def" (IDENT | STRING)) definition
        | &("final" _name) definition
        | &(_name ":") labeled_statement
        | &(_name _command_start) command_statement
        | assert_statement
        | if_statement
        | for_statement
        | while_statement
        | do_statement
        | switch_statement
        | try_statement
        | return_statement
        | throw_statement
        | break_statement
        | continue_statement
        | empty_statement
        | expression_statement,

    package_declaration: "package" dotted_name,
    import_declaration: "import" ["static"] dotted_name ["." "*"] ["as" _name],
    dotted_name: _name ("." _name)*,
    annotation: "@" _name ("." _name)* [argument_list],
    /// `@interface Foo { ... }`: an annotation declaration, told from the
    /// annotation use above by the `interface` keyword.
    annotation_type_declaration: "@" "interface" _name class_body,

    class_declaration: "class" _name [type_parameters] [class_heritage] class_body,
    interface_declaration: "interface" _name [type_parameters] [class_heritage] class_body,
    trait_declaration: "trait" _name [type_parameters] [class_heritage] class_body,
    enum_declaration: "enum" _name ["implements" _type ("," _type)*] enum_body,
    class_heritage: _heritage_clause*,
    _heritage_clause: "extends" _type | "implements" _type ("," _type)*,
    /// `abstract class A`, `static class Inner`: a modifier in front of a
    /// type declaration, which the bare declaration rules do not take.
    modified_type_declaration: modifier+ (class_declaration | interface_declaration | trait_declaration | enum_declaration),
    class_body: "{" _member* "}",
    enum_body: "{" [enum_item ("," enum_item)*] "}",
    enum_item: _name [argument_list],

    /// What may follow a dot: a name, or a keyword Groovy allows there
    /// (`String.class`). Not `_member`: that is a class-body member, and a
    /// `(` after `a.b` must be a call's arguments, not a method's parameters.
    _member_name: _name | "class",
    _member:
        annotation
        | &(modifier+ ("class" | "interface" | "trait" | "enum")) modified_type_declaration
        | &(modifier* "def" (IDENT | STRING)) definition
        | field_or_method
        | empty_statement,
    /// `def f(...)`, `def x = 1`, `String name = 'x'` and `int size()` all have
    /// the shape `[def] type? name` and are told apart by their tail.
    definition: (modifier | "def")* [type_parameters] _declaration_type [_declaration_type] [_definition_tail],
    /// A field, a method or a constructor: `type? name` then a parameter list,
    /// an initializer, or neither. The head is shared because a constructor
    /// (`Foo(`) and a typed field (`String name =`) differ only after the name.
    field_or_method: modifier* [type_parameters] _declaration_type [_declaration_type] [_definition_tail],
    modifier: "static" | "final" | "private" | "public" | "protected" | "abstract",
    /// A type where a declaration names one: a keyword or a name, generic
    /// arguments and array suffixes after it. The second one of a pair is the
    /// declared name, so `List<File> included` is one optional each.
    _declaration_type: _head_type [type_arguments] array_suffix*,
    _head_type: IDENT | STRING | "void" | "int" | "long" | "double" | "boolean" | "String",
    _definition_tail: parameter_list [throws_clause] [block] | initializer,
    throws_clause: "throws" _type ("," _type)*,
    initializer: "=" _expression,

    parameter_list: "(" [_parameter %? ","] ")",
    _parameter: ["final"] parameter_body,
    /// A parameter is a type and a name, told apart from a bare name by what
    /// follows the first token: a second word, a `<`, a `...` or a `[`.
    parameter_body:
        &("def" IDENT) def_parameter
        | &(_head_type "...") typed_parameter
        | &(_head_type "<") typed_parameter
        | &(_head_type array_suffix) typed_parameter
        | &(_head_type IDENT) typed_parameter
        | plain_parameter,
    typed_parameter: _type ["..."] _name ["=" _expression],
    def_parameter: "def" _name ["=" _expression],
    plain_parameter: _name ["=" _expression],

    block: "{" _statement* "}",
    /// A body is one statement, and a block is a statement too (a closure
    /// expression): `if (x) return`, `if (x) { … }`, `for (…) x++`.
    if_statement: "if" paren_expression _statement [else_clause],
    else_clause: "else" _statement,
    for_statement: "for" for_header _statement,
    for_header: "(" for_body ")",
    for_body: &(IDENT "in") for_in_body | &("def" IDENT "in") for_in_body | &(_type IDENT ":") java_for_body | classic_for_body,
    /// `for (String arg : arguments)`: the Java form, told from the classic
    /// header by the `:` after a type and a name.
    java_for_body: _type _name ":" _expression,
    classic_for_body: [for_init] ";" [_expression] ";" [_expression_list],
    for_in_body: ["def"] _name "in" _expression,
    for_init: &(_head_type _name "=") _for_typed_init | ("def" | "final") _name ["=" _expression] | _expression,
    /// `for (int i = 0; …)`: a typed loop variable, which the header had no
    /// rule for.
    _for_typed_init: _head_type _name "=" _expression,
    while_statement: "while" paren_expression _statement,
    do_statement: "do" _statement "while" paren_expression,
    switch_statement: "switch" paren_expression switch_body,
    switch_body: "{" switch_clause* "}",
    switch_clause: ("case" _expression | "default") ":" _statement*,
    try_statement: "try" block catch_clause* [finally_clause],
    catch_clause: "catch" catch_parameter block,
    catch_parameter: "(" _type _name ")",
    finally_clause: "finally" block,
    return_statement: "return" [_expression],
    throw_statement: "throw" _expression,
    break_statement: "break",
    continue_statement: "continue",
    empty_statement: ";",
    /// `when:`, `then:`: a label is a name and a colon, with the statements
    /// after it parsed as ordinary statements (a label needs no body: Spock
    /// writes `when:` with nothing under it).
    labeled_statement: _name ":" _statement?,
    /// `run "help", "-q"`, `implementation project(":x")`: a call without
    /// parentheses. The predicate only enters when the token after the name can
    /// start an argument, so `x = 1`, `x + y` and `x[0]` stay expressions.
    command_statement: _name _command_argument ("," _command_argument)* [closure],
    _command_argument: _argument,
    /// A brace is not here: `dependencies { … }` is a call through the
    /// closure postfix operator, so a command's first argument never has to
    /// start with one.
    _command_start:
        IDENT | STRING | NUMBER | "new" | "true" | "false" | "null" | "this" | "super",
    assert_statement: "assert" _expression [":" _expression],
    expression_statement: _expression,
    paren_expression: "(" _expression ")",

    type_parameters: "<" (type_parameter %? ",") _type_gt,
    type_parameter: _name ["extends" _type ("&" _type)*],
    type_arguments: "<" (_type_argument %? ",") _type_gt,
    _type_argument: &("?") wildcard | _type,
    wildcard: "?" [("extends" | "super") _type],
    /// A template may close against another one: `>>` is two closers, so the
    /// lexer emits the first `>` alone (GT_JOINED) and this takes either.
    _type_gt: ">" | GT_JOINED,
    _type: _head_path [type_arguments] array_suffix*,
    _head_path: _head_type ("." _head_type)*,
    array_suffix: "[" "]",
    _name: IDENT,
    _expression_list: _expression ("," _expression)*,

    _expression: precedence _primary {
        right "=" | "+=" | "-=" | "*=" | "/=" | GT_JOINED ">=" => assignment,
        cond: right "?" _expression ":" => conditional,
        left "?:" => elvis_expression,
        left "||" => logical_or,
        left "&&" => logical_and,
        left "|" => bitwise_or,
        left "^" => bitwise_xor,
        left "&" => bitwise_and,
        left "==" | "!=" | "=~" | "==~" => equality,
        // `x instanceof T`, `x as T`: the type is the operator's whole right
        // side, so these are postfix rows - a left row would expect one more
        // operand after the type and write an ERROR for it.
        postfix "instanceof" _type => instanceof_test,
        postfix "as" _type => as_cast,
        left "<" | ">" | "<=" | ">=" | "in" => comparison,
        left "<<" | GT_JOINED ">" => shift,
        left "+" | "-" => additive,
        left "*" | "/" | "%" => multiplicative,
        right "**" => power,
        unary: prefix "!" | "-" | "+" | "~" => unary,
        postfix "++" | "--" => update,
        prefix "++" | "--" => update,
        postfix argument_list => call,
        postfix closure => call,
        postfix "." _member_name => member_access,
        postfix "?." _member_name => member_access,
        postfix index_expression => index,
        prefix "new" => constructor_call,
    },

    argument_list: "(" [_argument %? ","] ")",
    _argument: &(IDENT ":") named_argument | _expression,
    named_argument: _name ":" _expression,

    _primary:
        &(map_literal) map_literal
        | &(cast_type _cast_operand) cast_expression
        | _name
        | NUMBER
        | STRING
        | "true"
        | "false"
        | "null"
        | "this"
        | "super"
        // `String.class`, `int.class`: a type keyword is an operand when a
        // member follows it, and a class literal is the only reading there.
        | "String"
        | "int"
        | "long"
        | "double"
        | "boolean"
        | "void"
        | parenthesized_expression
        | list_literal
        | closure,

    parenthesized_expression: "(" _expression ")",
    index_expression: "[" _expression "]",
    /// `[a: 1, b: 2]` and `[:]`: a map literal is told from a list by the
    /// `:` after its first key, which the predicate checks before entering.
    map_literal: "[" (":" | _map_entry ("," _map_entry)*) "]",
    _map_entry: _map_key ":" _expression,
    _map_key: _name | STRING | NUMBER,
    list_literal: "[" [_expression %? ","] "]",
    /// `(String) w`, `(int) 5`: a cast is taken only when what follows the
    /// `)` starts an operand and is not a binary operator, so `(a) * b` stays
    /// a multiplication.
    cast_expression: cast_type _expression@unary,
    cast_type: "(" _type ")",
    _cast_operand:
        IDENT | NUMBER | STRING | "new" | "!" | "~" | "true" | "false" | "null" | "this",
    /// `{ it * 2 }`: the parameter list is tried by a predicate first, because
    /// the optional form committed to `it` and then failed on the missing
    /// `->`, so every closure whose body starts with a name was an error.
    closure: "{" [closure_body] "}",
    closure_body: &(closure_parameters) closure_parameters _statement* | _statement+,
    closure_parameters: closure_parameter ("," closure_parameter)* "->",
    closure_parameter: &(_type IDENT) typed_closure_parameter | _name ["=" _expression],
    typed_closure_parameter: _type _name,
} }

pub fn lex_groovy(c: &mut Cursor) -> Kind {
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => {
            lex::line_comment(c);
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            lex::block_comment(c, b"/*", b"*/", false);
            COMMENT
        }
        b'\'' | b'"' => string(c),
        b'0'..=b'9' => { number(c); NUMBER }
        b'.' if c.peek_at(1).is_ascii_digit() => { number(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            keyword(&start[..length])
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b':' => { c.bump(); COLON }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' => { c.bump_n(3); ELLIPSIS }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'<' => { c.bump_n(3); SPREAD_DOT }
        b'.' if c.peek_at(1) == b'.' => { c.bump_n(2); SPREAD }
        b'.' => { c.bump(); DOT }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'=' => { c.bump_n(2); MINUS_ASSIGN }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); DECR }
        b'-' => { c.bump(); MINUS }
        b'=' if c.peek_at(1) == b'=' && c.peek_at(2) == b'~' => { c.bump_n(3); MATCH_OP }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' if c.peek_at(1) == b'~' => { c.bump_n(2); FIND_OP }
        b'=' => { c.bump(); ASSIGN }
        b'!' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'!' => { c.bump(); BANG }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'<' => { c.bump_n(2); SHL }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        // One `>` of a `>>`: the next step takes the second, so a template
        // closer and a shift can both use the pair.
        b'>' if c.peek_at(1) == b'>' => { c.bump(); GT_JOINED }
        b'>' => { c.bump(); GT }
        b'+' if c.peek_at(1) == b'=' => { c.bump_n(2); PLUS_ASSIGN }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); INCR }
        b'+' => { c.bump(); PLUS }
        b'*' if c.peek_at(1) == b'=' => { c.bump_n(2); STAR_ASSIGN }
        b'*' if c.peek_at(1) == b'*' => { c.bump_n(2); STARSTAR }
        b'*' => { c.bump(); STAR }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); SLASH_ASSIGN }
        // `x =~ /re/`: where a value is expected a slash opens a slashy
        // string, the same rule the one-pass reader uses for regexes.
        b'/' if regex_position(c) => slashy_string(c),
        b'/' => { c.bump(); SLASH }
        b'%' => { c.bump(); PERCENT }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); AND }
        b'&' => { c.bump(); AMP }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); OR }
        b'|' => { c.bump(); PIPE }
        b'^' => { c.bump(); CARET }
        b'~' => { c.bump(); TILDE }
        b'?' if c.peek_at(1) == b'.' => { c.bump_n(2); SAFE_DOT }
        b'?' if c.peek_at(1) == b':' => { c.bump_n(2); ELVIS }
        b'?' => { c.bump(); QUESTION }
        b'@' => { c.bump(); AT }
        _ => UNKNOWN,
    }
}

/// Whether a `/` here opens a value: the byte before it (skipping layout)
/// is an operator or an opener, never a name, a number or a closer. That is
/// the one-pass reader's rule too, so both readers agree on `a / b` and
/// `x =~ /re/`.
fn regex_position(c: &Cursor) -> bool {
    let mut back = 1;
    loop {
        let byte = c.behind(back);
        if byte == 0 {
            return true;
        }
        if matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
            back += 1;
            continue;
        }
        return matches!(
            byte,
            b'(' | b'[' | b'{' | b',' | b';' | b'=' | b':' | b'?' | b'!' | b'&' | b'|'
                | b'+' | b'-' | b'*' | b'%' | b'<' | b'>' | b'~' | b'^'
        );
    }
}

/// `/pattern/` with optional trailing flags: one string token, like the
/// one-pass reader's regex. A newline before the closer ends it as bad.
fn slashy_string(c: &mut Cursor) -> Kind {
    c.bump();
    let mut in_class = false;
    loop {
        if c.at_end() {
            return BAD_STRING;
        }
        match c.peek() {
            b'\n' => return BAD_STRING,
            b'\\' => {
                c.bump();
                if c.peek() != b'\n' {
                    c.bump_char();
                }
            }
            b'[' => {
                in_class = true;
                c.bump();
            }
            b']' => {
                in_class = false;
                c.bump();
            }
            b'/' if !in_class => {
                c.bump();
                while c.peek().is_ascii_alphabetic() {
                    c.bump();
                }
                return STRING;
            }
            _ => {
                c.bump_char();
            }
        }
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"package" => KW_PACKAGE,
        b"import" => KW_IMPORT,
        b"as" => KW_AS,
        b"def" => KW_DEF,
        b"class" => KW_CLASS,
        b"interface" => KW_INTERFACE,
        b"trait" => KW_TRAIT,
        b"enum" => KW_ENUM,
        b"extends" => KW_EXTENDS,
        b"implements" => KW_IMPLEMENTS,
        b"static" => KW_STATIC,
        b"final" => KW_FINAL,
        b"private" => KW_PRIVATE,
        b"public" => KW_PUBLIC,
        b"protected" => KW_PROTECTED,
        b"abstract" => KW_ABSTRACT,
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
        b"new" => KW_NEW,
        b"this" => KW_THIS,
        b"super" => KW_SUPER,
        b"true" => KW_TRUE,
        b"false" => KW_FALSE,
        b"null" => KW_NULL,
        b"void" => KW_VOID,
        b"int" => KW_INT,
        b"long" => KW_LONG,
        b"double" => KW_DOUBLE,
        b"boolean" => KW_BOOLEAN,
        b"String" => KW_STRING,
        b"assert" => KW_ASSERT,
        b"throws" => KW_THROWS,
        b"instanceof" => KW_INSTANCEOF,
        _ => IDENT,
    }
}

/// A string: one line, or triple-quoted across lines. Both quote styles accept
/// the other quote inside, and `$` interpolation stays inside the token.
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
    c.eat_while(|byte| matches!(byte, b'f' | b'F' | b'd' | b'D' | b'g' | b'G' | b'l' | b'L' | b'i' | b'I'));
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        (
            "Build.groovy",
            &[
                "package_declaration",
                "import_declaration",
                "import_declaration",
                "class_declaration",
                "definition",
                "expression_statement",
                "definition",
                "if_statement",
            ],
        ),
        (
            "Report.groovy",
            &[
                "package_declaration",
                "import_declaration",
                "definition",
                "definition",
                "definition",
                "for_statement",
                "for_statement",
                "while_statement",
                "command_statement",
            ],
        ),
        (
            "Pipeline.groovy",
            &["package_declaration", "import_declaration", "annotation", "class_declaration"],
        ),
        (
            "Traits.groovy",
            &["trait_declaration", "class_declaration", "definition", "command_statement"],
        ),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("groovy", &GROOVY, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "groovy_broken.groovy",
            &GROOVY,
            &["package_declaration", "class_declaration"],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("groovy", &GROOVY);
        harness::dump("malformed", &GROOVY);
    }

    #[test]
    fn lexes_a_gstring_and_a_closure() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"def x = \"hi ${name}\"\ndef f = { it -> it }";
        let mut tokens = Tokens::default();
        lex(src, &GROOVY, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| GROOVY.name(tokens.kind[i]))
            .filter(|kind| *kind != "whitespace")
            .collect();
        assert_eq!(kinds, ["def", "identifier", "=", "string", "def", "identifier", "=", "{", "identifier", "->", "identifier", "}"]);
    }
}
