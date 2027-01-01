//! Fortran, fixed and free form.
//!
//! The line rules live in [`super::fortran_lines`]: comments by their first
//! column, continuations by column 6 or a trailing `&`. A line break is a
//! `newline` token when the next line of code starts a statement and
//! whitespace when it continues one; `;` is a `newline` too.
//!
//! Fortran reserves no word, so a keyword is one by where it stands: a word is
//! read as a keyword at the start of a statement that does not assign to it,
//! and after the few tokens that ask for one (`END`, `GO`, `ELSE`, `)`).
//! Everywhere else it is a name, so `REAL( X )` is a call and `IF = 1` an
//! assignment. The one-word spellings (`ENDIF`, `ELSEIF`, `GOTO`) are lexed as
//! the two words they are.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Columns 73 and beyond are not dropped**: a comment there is read as code.
//! - **Blanks inside words** (`CONT INUE`, `DO10I=1,5`) are not modelled.
//! - **Hollerith constants** (`4HTEXT`), `ASSIGN`, `ENUM` and coarrays.
//! - **A labeled loop is flat**: `DO 10 I = 1, N` is one statement, and its
//!   body ends at the statement whose `label` it names, not at a node's end.

use super::fortran_lines as lines;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { FORTRAN {
    name = "fortran";
    lex = lex_fortran;

    tokens {
        NEWLINE = "newline",
        LABEL = "label",
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LARRAY = "(/" open arrays,
        RARRAY = "/)" close arrays,
        COMMA = ",",
        COLON = ":",
        DOUBLE_COLON = "::",
        ASSIGN = "=",
        ARROW = "=>",
        EQ = "==",
        NE = "/=",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        STARSTAR = "**",
        SLASHSLASH = "//",
        PERCENT = "%",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        DOT_AND = ".and.",
        DOT_OR = ".or.",
        DOT_NOT = ".not.",
        DOT_EQV = ".eqv.",
        DOT_COMPARE = ".eq.",
        DOT_USER = "dotted_operator",

        PREFIX = "procedure_prefix",
        ATTR = "attribute_name",
        FORMAT = "format",
        KW_PROGRAM = "program",
        KW_MODULE = "module",
        KW_BLOCK = "block",
        KW_SUBROUTINE = "subroutine",
        KW_FUNCTION = "function",
        KW_ENTRY = "entry",
        KW_INTERFACE = "interface",
        KW_ABSTRACT = "abstract",
        KW_END = "end",
        KW_USE = "use",
        KW_ONLY = "only",
        KW_INCLUDE = "include",
        KW_IMPLICIT = "implicit",
        KW_NONE = "none",
        KW_INTEGER = "integer",
        KW_REAL = "real",
        KW_DOUBLE = "double",
        KW_PRECISION = "precision",
        KW_CHARACTER = "character",
        KW_LOGICAL = "logical",
        KW_COMPLEX = "complex",
        KW_TYPE = "type",
        KW_CLASS = "class",
        KW_PARAMETER = "parameter",
        KW_SAVE = "save",
        KW_EXTERNAL = "external",
        KW_INTRINSIC = "intrinsic",
        KW_COMMON = "common",
        KW_EQUIVALENCE = "equivalence",
        KW_DATA = "data",
        KW_CALL = "call",
        KW_PRINT = "print",
        KW_WRITE = "write",
        KW_READ = "read",
        KW_REWIND = "rewind",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_DO = "do",
        KW_WHILE = "while",
        KW_SELECT = "select",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_WHERE = "where",
        KW_ELSEWHERE = "elsewhere",
        KW_ASSOCIATE = "associate",
        KW_RETURN = "return",
        KW_ERROR = "error",
        KW_STOP = "stop",
        KW_CONTINUE = "continue",
        KW_CONTAINS = "contains",
        KW_RESULT = "result",
        KW_BIND = "bind",
        KW_GO = "go",
        KW_TO = "to",
        KW_CYCLE = "cycle",
        KW_EXIT = "exit",
        KW_TRUE = ".true.",
        KW_FALSE = ".false.",
        KW_PROCEDURE = "procedure",
    }

    program: _item*,

    _item: NEWLINE | LABEL | construct_name | _statement_kind | end_statement,
    /// The items of a block's body: an `END` there closes the block, so it is
    /// not one of them.
    _body_item: NEWLINE | LABEL | construct_name | _statement_kind,
    /// `OUTER: DO I = 1, N`.
    construct_name: _name ":",

    _statement_kind:
        program_statement
        | module_statement
        | block_data_statement
        | subroutine_statement
        | function_statement
        | entry_statement
        | interface_statement
        | procedure_statement
        | type_statement
        | use_statement
        | include_statement
        | implicit_statement
        | declaration
        | attribute_statement
        | call_statement
        | io_statement
        | rewind_statement
        | if_statement
        | do_statement
        | labeled_do_statement
        | select_statement
        | where_statement
        | block_statement
        | associate_statement
        | return_statement
        | stop_statement
        | continue_statement
        | cycle_statement
        | exit_statement
        | external_statement
        | intrinsic_statement
        | parameter_statement
        | common_statement
        | equivalence_statement
        | go_statement
        | contains_statement
        | data_statement
        | save_statement
        | format_statement
        | assignment_statement,

    program_statement: "program" _name,
    module_statement: "module" _name,
    block_data_statement: "block" "data" [_name],
    /// What stands before the word is one token: `PURE`, `RECURSIVE`, and the
    /// type of a function (`DOUBLE PRECISION`, `REAL( WP )`), which is part of
    /// the definition and not a declaration in front of it.
    subroutine_statement: [PREFIX] "subroutine" _name [parameter_list] _procedure_suffix*,
    function_statement: [PREFIX] "function" _name [parameter_list] _procedure_suffix*,
    _procedure_suffix: "result" paren_name | "bind" argument_list,
    entry_statement: "entry" _name [parameter_list] _procedure_suffix*,
    interface_statement: ["abstract"] "interface" [_name],
    procedure_statement: ["module"] "procedure" [attribute_clause] ["::"] _use_item ("," _use_item)*,
    type_statement: "type" [attribute_clause] ["::"] _name,
    end_statement: "end" [end_kind] [_name],
    end_kind:
        "program" | "module" | "subroutine" | "function" | "procedure" | "interface" | "type" | "block" ["data"]
        | "do" | "if" | "select" | "where" | "associate",

    use_statement: "use" [attribute_clause] ["::"] _name ["," _use_list],
    _use_list: "only" ":" [_use_item ("," _use_item)*] | _use_item ("," _use_item)*,
    _use_item: use_rename | _name,
    use_rename: _name "=>" _name,
    include_statement: "include" STRING,

    implicit_statement: "implicit" ("none" | implicit_item ("," implicit_item)*),
    implicit_item: _type_name [type_length] paren_expression [paren_expression],

    declaration: type_spec [attribute_clause] [declaration_separator] entity_list,
    attribute_clause: "," attribute ("," attribute)*,
    attribute: ATTR [paren_expression],
    /// `DIMENSION A( 3 )`, `INTENT( IN ) :: X`, `PRIVATE`: an attribute given
    /// by a statement of its own.
    attribute_statement: ATTR [paren_expression] ["::"] [entity_list],
    type_spec:
        _type_name [type_length] [paren_expression]
        | "type" paren_expression
        | "class" paren_expression
        // `PROCEDURE(NAME) :: P`: a procedure pointer or dummy procedure.
        | "procedure" paren_expression,
    _type_name: "integer" | "real" | "character" | "logical" | "complex" | "double" ("precision" | "complex"),
    /// `COMPLEX*16`, `REAL*8`, `CHARACTER*(*)`: the byte length after the type.
    type_length: "*" (NUMBER | paren_expression),
    declaration_separator: "," | "::",
    entity_list: entity ("," entity)*,
    entity: _name [paren_expression] [type_length] [_initial_value],
    _initial_value: "=" _expression | "=>" _expression | "/" _data_values "/",
    paren_name: "(" _name ")",

    parameter_list: "(" [_parameter ("," _parameter)*] ")",
    /// A `*` stands for an alternate return.
    _parameter: _name | "*",

    call_statement: "call" _expression,
    io_statement:
        "print" _expression_list
        | "read" io_control_list [","] [_expression_list]
        | "read" _read_format ["," _expression_list]
        | "write" io_control_list [","] [_expression_list],
    _read_format: "*" | NUMBER | STRING | _name,
    io_control_list: "(" _expression ("," _expression)* ")",
    rewind_statement: "rewind" _expression,

    if_statement: "if" paren_expression _if_rest,
    /// After the condition: a block `THEN ... END IF`, the one-line form
    /// (`IF (x) RETURN`) that has neither, or the three labels of an
    /// arithmetic `IF`.
    _if_rest:
        "then" NEWLINE _body_item* else_clause* "end" "if" [_name]
        | arithmetic_labels
        | _statement_kind,
    arithmetic_labels: NUMBER "," NUMBER "," NUMBER,
    /// `ELSE` and `ELSE IF (...) THEN` continue the same `END IF`, so each is
    /// one clause of the open if, not a nested if.
    else_clause: "else" [if_then] [_name] NEWLINE _body_item*,
    if_then: "if" paren_expression "then",
    do_statement: "do" [do_header] NEWLINE _body_item* "end" "do" [_name],
    /// The label of a labeled loop may be followed by a comma (`DO 40, J = 1, N`).
    labeled_do_statement: "do" NUMBER [","] do_header,
    do_header: _name "=" _expression "," _expression ["," _expression] | "while" paren_expression,

    /// `SELECT CASE ( X )` and `SELECT TYPE ( X )`.
    select_statement: "select" ("case" | "type") paren_expression NEWLINE _select_item* "end" "select" [_name],
    _select_item: case_clause | NEWLINE,
    case_clause: "case" ("default" | argument_list) [_name] NEWLINE _body_item*,

    where_statement: "where" paren_expression _where_rest,
    _where_rest: NEWLINE _body_item* elsewhere_clause* "end" "where" [_name] | _statement_kind,
    elsewhere_clause: "elsewhere" [paren_expression] [_name] NEWLINE _body_item*,
    block_statement: "block" NEWLINE _body_item* "end" "block" [_name],
    associate_statement: "associate" argument_list NEWLINE _body_item* "end" "associate" [_name],

    return_statement: "return" [_expression],
    stop_statement: ["error"] "stop" [_expression],
    continue_statement: "continue",
    cycle_statement: "cycle" [_name],
    exit_statement: "exit" [_name],
    /// `EXTERNAL`/`INTRINSIC` name procedures the linker resolves; they are
    /// specification statements with no type spec in front of them.
    external_statement: "external" ["::"] _name ("," _name)*,
    intrinsic_statement: "intrinsic" ["::"] _name ("," _name)*,
    /// `PARAMETER ( NAME = value, ... )`: the type-less form. Each item is an
    /// expression, so `NAME = value` reads as its assignment.
    parameter_statement: "parameter" parameter_block,
    parameter_block: "(" _expression ("," _expression)* ")",
    /// `COMMON / NAME / A, B( 3 ), / OTHER / C`, and `NAMELIST` the same way.
    common_statement: "common" _common_group (","? _common_group)*,
    _common_group: common_name entity | entity,
    common_name: "/" [_name] "/" | "//",
    equivalence_statement: "equivalence" argument_list ("," argument_list)*,
    /// `GO TO n`, computed `GO TO ( n, ... ), i`, and assigned `GO TO i, ( n, ... )`.
    go_statement: "go" "to" _go_target,
    _go_target: label_ref ["," label_group] | label_group [","] _expression,
    label_group: "(" label_ref ("," label_ref)* ")",
    label_ref: NUMBER | _name,
    contains_statement: "contains",
    /// `DATA nlist / clist / [[,] nlist / clist /]...`: names (with implied-do
    /// lists) and constant values between slashes. The slash is the delimiter,
    /// and neither list may eat it.
    data_statement: "data" _data_group (","? _data_group)*,
    _data_group: _data_names "/" _data_values "/",
    _data_names: _data_target ("," _data_target)*,
    _data_target: _name [paren_expression] | paren_expression,
    _data_values: _data_value ("," _data_value)*,
    /// A value is a constant, not an expression: a sign, an optional repeat
    /// count, and no slash that the closing delimiter could be mistaken for.
    _data_value: [MINUS | PLUS] _data_atom ["*" [MINUS | PLUS] _data_atom],
    _data_atom: NUMBER | STRING | ".true." | ".false." | _name | parenthesized_expression,
    save_statement: "save" ["::"] [_save_list],
    _save_list: _save_item ("," _save_item)*,
    _save_item: "/" _name "/" | _name,
    /// The edit descriptors are not code: the whole statement is one token.
    format_statement: FORMAT,

    assignment_statement: _expression,

    argument_list: "(" [_argument ("," _argument)*] ")",
    _argument: alternate_return | _expression [subscript_range] | subscript_range,
    /// `CALL F( X, *10 )`: the label to return to.
    alternate_return: "*" NUMBER,
    /// `A( 2:N )`, `A( : )`, `A( ::2 )`: what follows the lower bound.
    subscript_range: ":" [_expression] [":" _expression] | "::" _expression,
    _expression_list: _expression ("," _expression)*,

    _expression: precedence _primary {
        right "=" | "=>" => assignment,
        left "dotted_operator" => user_operation,
        left ".eqv." => equivalence,
        left ".or." => logical_or,
        left ".and." => logical_and,
        left "==" | "/=" | "<" | ">" | "<=" | ">=" | ".eq." => comparison,
        left "//" => concatenation,
        left "+" | "-" => additive,
        left "*" | "/" => multiplicative,
        right "**" => power,
        prefix "-" | "+" | ".not." | "dotted_operator" => unary,
        postfix argument_list => call,
        postfix "%" _name => member_access,
    },

    _primary:
        _name
        | NUMBER
        | STRING
        | ".true."
        | ".false."
        // `A( LDA, * )`, `WORK( * )`: an assumed-size dimension is a `*`
        // where an expression is expected, and a declaration is the only
        // place the language lets it stand alone.
        | "*"
        | array_constructor
        | bracket_constructor
        | parenthesized_expression,

    array_constructor: "(/" [_constructor_items] "/)",
    bracket_constructor: "[" [_constructor_items] "]",
    /// `[ character(len=3) :: 'a', 'b' ]`: the type comes first.
    _constructor_items: _expression ["::" _expression] ("," _expression)*,

    _name: IDENT,
    /// A parenthesised list: `A( LDA, 0:M )` is one dimension list, and an
    /// attribute like `DIMENSION(3,3)` or a type like `INTEGER(KIND=4)` reads
    /// the same way.
    paren_expression: "(" _argument ("," _argument)* ")",
    /// Also the complex constant `( real, imaginary )` and an implied loop
    /// `( A( I ), I = 1, N )`.
    parenthesized_expression: "(" _expression ("," _expression)* ")",
} }

pub fn lex_fortran(c: &mut Cursor) -> Kind {
    let src = c.source();
    let at = c.pos();
    if at == 0 || c.behind(1) == b'\n' {
        if lines::comment_line(src, at) {
            c.eat_while(|byte| byte != b'\n');
            return COMMENT;
        }
        let prefix = lines::continuation(src, at);
        if prefix > 0 {
            c.bump_n(prefix);
            return WHITESPACE;
        }
    }
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\x0c'));
            WHITESPACE
        }
        b'\n' => {
            // One break ends the statement, and only where another follows.
            let ends = c.previous() != NEWLINE && lines::joined(src, at).is_none() && lines::code_follows(src, at);
            c.bump();
            if ends { NEWLINE } else { WHITESPACE }
        }
        b'!' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'&' => {
            let next = lines::resumed(src, at).unwrap_or(at + 1);
            c.bump_n(next - at);
            WHITESPACE
        }
        b'"' | b'\'' => string(c),
        b'0'..=b'9' => {
            c.bump_n(lines::number_len(src, at));
            if matches!(c.previous(), NEWLINE | UNKNOWN) { LABEL } else { NUMBER }
        }
        b'.' if c.peek_at(1).is_ascii_digit() => { c.bump_n(lines::number_len(src, at)); NUMBER }
        b'.' => dotted_word(c),
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => word(c),
        b';' => { c.bump(); NEWLINE }
        // `(/` opens an array, but not in `OPERATOR( /= )` or `( // )`.
        b'(' if c.peek_at(1) == b'/' && !matches!(c.peek_at(2), b'/' | b'=') => { c.bump_n(2); LARRAY }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b',' => { c.bump(); COMMA }
        b':' if c.peek_at(1) == b':' => { c.bump_n(2); DOUBLE_COLON }
        b':' => { c.bump(); COLON }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'=' => { c.bump(); ASSIGN }
        b'/' if c.peek_at(1) == b')' => { c.bump_n(2); RARRAY }
        b'/' if c.peek_at(1) == b'/' => { c.bump_n(2); SLASHSLASH }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'/' => { c.bump(); SLASH }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' => { c.bump(); GT }
        b'*' if c.peek_at(1) == b'*' => { c.bump_n(2); STARSTAR }
        b'*' => { c.bump(); STAR }
        b'+' => { c.bump(); PLUS }
        b'-' => { c.bump(); MINUS }
        b'%' => { c.bump(); PERCENT }
        _ => UNKNOWN,
    }
}

fn string(c: &mut Cursor) -> Kind {
    let (end, kind) = match lines::string_end(c.source(), c.pos()) {
        Ok(end) => (end, STRING),
        Err(end) => (end, BAD_STRING),
    };
    c.bump_n(end - c.pos());
    kind
}

/// `.and.`, `.true.` and the rest: a dot, letters, a dot, with blanks allowed
/// inside (`.AND .`). A kind may follow a logical constant (`.true._lk`).
fn dotted_word(c: &mut Cursor) -> Kind {
    let Some((width, text)) = lines::dotted(c.source(), c.pos()) else { return UNKNOWN };
    c.bump_n(width);
    match &text[..] {
        b"AND" => DOT_AND,
        b"OR" => DOT_OR,
        b"NOT" => DOT_NOT,
        b"EQV" | b"NEQV" => DOT_EQV,
        b"EQ" | b"NE" | b"LT" | b"GT" | b"LE" | b"GE" => DOT_COMPARE,
        b"TRUE" | b"FALSE" => {
            if c.peek() == b'_' {
                c.eat_while(lines::is_word);
            }
            if &text[..] == b"TRUE" { KW_TRUE } else { KW_FALSE }
        }
        _ => DOT_USER,
    }
}

/// The attributes of a declaration, which are also statements of their own.
const ATTRIBUTES: &[&[u8]] = &[
    b"ABSTRACT", b"ALLOCATABLE", b"ASYNCHRONOUS", b"BIND", b"CONTIGUOUS", b"DEFERRED", b"DIMENSION", b"EXTENDS",
    b"EXTERNAL", b"INTENT", b"INTRINSIC", b"NON_INTRINSIC", b"NOPASS", b"NON_OVERRIDABLE", b"OPTIONAL", b"PARAMETER",
    b"PASS", b"POINTER", b"PRIVATE", b"PROTECTED", b"PUBLIC", b"SAVE", b"SEQUENCE", b"TARGET", b"VALUE", b"VOLATILE",
];

/// A word: a keyword where the statement asks for one, a name elsewhere.
fn word(c: &mut Cursor) -> Kind {
    let src = c.source();
    let start = c.pos();
    let text = lines::word(src, start);
    let end = start + text.len();
    // `Z'FF'`: a constant in another base.
    if matches!(text.as_upper(), b"B" | b"O" | b"Z" | b"X") && matches!(c.peek_at(1), b'"' | b'\'') {
        c.bump();
        return if string(c) == STRING { NUMBER } else { BAD_STRING };
    }
    let next = lines::next_code(src, end);
    // `OPERATOR( + )`, `ASSIGNMENT( = )`: the name of a generic.
    if matches!(text.as_upper(), b"OPERATOR" | b"ASSIGNMENT") && src.get(next) == Some(&b'(') {
        if let Some(close) = lines::closing(src, next) {
            if !src[next..close].iter().any(|byte| lines::is_word(*byte)) || src[next..close].contains(&b'.') {
                c.bump_n(close + 1 - start);
                return IDENT;
            }
        }
    }
    if c.previous() == RPAREN && text.as_upper() == b"THEN" && lines::ends(src, end) {
        c.bump_n(text.len());
        return KW_THEN;
    }
    let opens = match c.previous() {
        UNKNOWN | NEWLINE | LABEL => true,
        RPAREN => lines::after_condition(src, start),
        COLON => matches!(text.as_upper(), b"DO" | b"IF" | b"SELECT" | b"WHERE" | b"BLOCK" | b"ASSOCIATE" | b"FORALL") && {
            let first = lines::statement_start(src, start);
            let colon = lines::next_code(src, first + lines::word_len(src, first));
            src.get(colon) == Some(&b':') && lines::next_code(src, colon + 1) == start
        },
        _ => false,
    };
    let (width, kind) = if !opens {
        (text.len(), inner_word(c, text.as_upper(), next))
    } else if lines::assigned(src, end) {
        (text.len(), IDENT)
    } else {
        opening_word(c, &text, next)
    };
    c.bump_n(width);
    kind
}

/// The word that opens a statement, with the bytes it takes: the one-word
/// spellings give up their first half and leave the rest to [`inner_word`].
fn opening_word(c: &Cursor, word: &lines::UpperWord, next: usize) -> (usize, Kind) {
    let text = word.as_upper();
    let src = c.source();
    if let Some(end) = lines::procedure_prefix(src, c.pos()) {
        return (end - c.pos(), PREFIX);
    }
    let paren = src.get(next) == Some(&b'(');
    let kind = match text {
        b"PROGRAM" => KW_PROGRAM,
        b"MODULE" => KW_MODULE,
        b"BLOCK" => KW_BLOCK,
        b"BLOCKDATA" => return (5, KW_BLOCK),
        b"SUBROUTINE" => KW_SUBROUTINE,
        b"FUNCTION" => KW_FUNCTION,
        b"ENTRY" => KW_ENTRY,
        b"INTERFACE" => KW_INTERFACE,
        b"ABSTRACT" => KW_ABSTRACT,
        b"PROCEDURE" | b"GENERIC" | b"FINAL" => KW_PROCEDURE,
        b"USE" => KW_USE,
        b"INCLUDE" => KW_INCLUDE,
        b"IMPLICIT" => KW_IMPLICIT,
        b"DOUBLEPRECISION" => return (6, KW_DOUBLE),
        b"TYPE" | b"CLASS" if matches!(lines::word(src, next).as_upper(), b"IS" | b"DEFAULT") => {
            let is = lines::word(src, next).len();
            return if is == 2 { (next + is - c.pos(), KW_CASE) } else { (word.len(), KW_CASE) };
        }
        b"TYPE" => KW_TYPE,
        b"CLASS" if paren => KW_CLASS,
        b"PARAMETER" => KW_PARAMETER,
        b"SAVE" => KW_SAVE,
        b"EXTERNAL" => KW_EXTERNAL,
        b"INTRINSIC" => KW_INTRINSIC,
        b"COMMON" | b"NAMELIST" => KW_COMMON,
        b"EQUIVALENCE" if paren => KW_EQUIVALENCE,
        b"DATA" => KW_DATA,
        b"CALL" => KW_CALL,
        b"PRINT" => KW_PRINT,
        b"WRITE" if paren => KW_WRITE,
        b"READ" => KW_READ,
        b"REWIND" | b"BACKSPACE" | b"ENDFILE" if !paren => KW_REWIND,
        b"IF" if paren => KW_IF,
        b"ELSE" => KW_ELSE,
        b"ELSEIF" => return (4, KW_ELSE),
        b"DO" => KW_DO,
        b"SELECT" => KW_SELECT,
        b"SELECTCASE" => return (6, KW_SELECT),
        b"CASE" => KW_CASE,
        b"WHERE" | b"FORALL" if paren => KW_WHERE,
        b"ELSEWHERE" => KW_ELSEWHERE,
        b"ASSOCIATE" if paren => KW_ASSOCIATE,
        b"RETURN" => KW_RETURN,
        b"ERROR" => KW_ERROR,
        b"STOP" => KW_STOP,
        b"CONTINUE" => KW_CONTINUE,
        b"CONTAINS" => KW_CONTAINS,
        b"GO" => KW_GO,
        b"GOTO" => return (2, KW_GO),
        b"CYCLE" => KW_CYCLE,
        b"EXIT" => KW_EXIT,
        b"END" => KW_END,
        b"FORMAT" if paren && c.previous() == LABEL => {
            // An edit descriptor list is not tokens: `2F10.3` is no number.
            let end = lines::closing(src, next).map_or(next, |close| close + 1);
            return (end - c.pos(), FORMAT);
        }
        _ if text.starts_with(b"END") && end_word(&text[3..]) != IDENT => return (3, KW_END),
        _ if ATTRIBUTES.contains(&text) => ATTR,
        _ => type_kind(text),
    };
    (word.len(), kind)
}

/// A word inside a statement: a keyword only after the token that asks for it.
fn inner_word(c: &Cursor, text: &[u8], next: usize) -> Kind {
    let src = c.source();
    let paren = src.get(next) == Some(&b'(');
    match (c.previous(), text) {
        (KW_END, _) => end_word(text),
        (PREFIX, b"FUNCTION") => KW_FUNCTION,
        (PREFIX, b"SUBROUTINE") => KW_SUBROUTINE,
        (KW_MODULE, b"PROCEDURE") => KW_PROCEDURE,
        (KW_BLOCK, b"DATA") => KW_DATA,
        (KW_ABSTRACT, b"INTERFACE") => KW_INTERFACE,
        (KW_DOUBLE, b"PRECISION") => KW_PRECISION,
        (KW_DOUBLE, b"COMPLEX") => KW_COMPLEX,
        (KW_IMPLICIT, b"NONE") => KW_NONE,
        (KW_IMPLICIT, _) => type_kind(text),
        (KW_ELSE, b"IF") if paren => KW_IF,
        (KW_SELECT, b"CASE") => KW_CASE,
        (KW_SELECT, b"TYPE") => KW_TYPE,
        (KW_CASE, b"DEFAULT") => KW_DEFAULT,
        (KW_ERROR, b"STOP") => KW_STOP,
        (KW_GO, b"TO") => KW_TO,
        (KW_DO | NUMBER | COMMA, b"WHILE") if paren => KW_WHILE,
        (RPAREN, b"RESULT") if paren => KW_RESULT,
        (RPAREN | IDENT, b"BIND") if paren => KW_BIND,
        (COMMA, b"ONLY") if src.get(next) == Some(&b':') && src.get(next + 1) != Some(&b':') => KW_ONLY,
        (COMMA, _) if ATTRIBUTES.contains(&text) && lines::declares(src, c.pos()) => ATTR,
        (COMMA, _) if lines::type_word(text) && paren => {
            let first = lines::statement_start(src, c.pos());
            if lines::word(src, first).as_upper() == b"IMPLICIT" { type_kind(text) } else { IDENT }
        }
        _ => IDENT,
    }
}

fn type_kind(text: &[u8]) -> Kind {
    match text {
        b"INTEGER" => KW_INTEGER,
        b"REAL" => KW_REAL,
        b"DOUBLE" => KW_DOUBLE,
        b"CHARACTER" => KW_CHARACTER,
        b"LOGICAL" => KW_LOGICAL,
        b"COMPLEX" => KW_COMPLEX,
        _ => IDENT,
    }
}

/// What an `END` ends.
fn end_word(text: &[u8]) -> Kind {
    match text {
        b"PROGRAM" => KW_PROGRAM,
        b"MODULE" | b"SUBMODULE" => KW_MODULE,
        b"SUBROUTINE" => KW_SUBROUTINE,
        b"FUNCTION" => KW_FUNCTION,
        b"PROCEDURE" => KW_PROCEDURE,
        b"INTERFACE" => KW_INTERFACE,
        b"TYPE" => KW_TYPE,
        b"BLOCK" => KW_BLOCK,
        b"DATA" => KW_DATA,
        b"DO" => KW_DO,
        b"IF" => KW_IF,
        b"SELECT" => KW_SELECT,
        b"WHERE" | b"FORALL" => KW_WHERE,
        b"ASSOCIATE" => KW_ASSOCIATE,
        _ => IDENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        (
            "main.f",
            &[
                "program_statement",
                "implicit_statement",
                "declaration",
                "declaration",
                "assignment_statement",
                "assignment_statement",
                "do_statement",
                "if_statement",
                "call_statement",
                "stop_statement",
                "end_statement",
                "subroutine_statement",
                "implicit_statement",
                "declaration",
                "io_statement",
                "return_statement",
                "end_statement",
            ],
        ),
        (
            "geometry.f",
            &[
                "module_statement",
                "implicit_statement",
                "declaration",
                "contains_statement",
                "function_statement",
                "implicit_statement",
                "declaration",
                "assignment_statement",
                "return_statement",
                "end_statement",
                "end_statement",
                "program_statement",
                "use_statement",
                "implicit_statement",
                "declaration",
                "assignment_statement",
                "assignment_statement",
                "io_statement",
                "end_statement",
            ],
        ),
        (
            "doubles.f",
            &["program_statement", "declaration", "assignment_statement", "end_statement"],
        ),
        (
            "kinds.f",
            &[
                "program_statement",
                "declaration",
                "declaration",
                "declaration",
                "declaration",
                "end_statement",
            ],
        ),
        (
            "matrix.f",
            &[
                "program_statement",
                "declaration",
                "declaration",
                "declaration",
                "end_statement",
            ],
        ),
        (
            "goto.f",
            &[
                "program_statement",
                "declaration",
                "assignment_statement",
                "go_statement",
                "go_statement",
                "go_statement",
                "continue_statement",
                "continue_statement",
                "continue_statement",
                "end_statement",
            ],
        ),
        (
            "params.f",
            &[
                "program_statement",
                "parameter_statement",
                "parameter_statement",
                "end_statement",
            ],
        ),
        (
            "dims.f",
            &[
                "program_statement",
                "declaration",
                "declaration",
                "assignment_statement",
                "call_statement",
                "end_statement",
            ],
        ),
        (
            "specs.f",
            &[
                "program_statement",
                "external_statement",
                "intrinsic_statement",
                "call_statement",
                "end_statement",
            ],
        ),
        (
            "loops.f",
            &[
                "program_statement",
                "declaration",
                "assignment_statement",
                "labeled_do_statement",
                "assignment_statement",
                "continue_statement",
                "do_statement",
                "end_statement",
            ],
        ),
        (
            "counter.f",
            &[
                "program_statement",
                "implicit_statement",
                "declaration",
                "declaration",
                "assignment_statement",
                "assignment_statement",
                "do_statement",
                "io_statement",
                // `END PROGRAM COUNTER`: the name is part of the end statement
                // now, not a bare expression after it.
                "end_statement",
            ],
        ),
        (
            "do_while.f",
            &[
                "program_statement",
                "implicit_statement",
                "declaration",
                "assignment_statement",
                "do_statement",
                // `END PROGRAM ...`: its name no longer leaks as a statement.
                "end_statement",
            ],
        ),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("fortran", &FORTRAN, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "fortran_broken.f",
            &FORTRAN,
            &[
                "program_statement",
                "implicit_statement",
                "declaration",
                "assignment_statement",
                "if_statement",
            ],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("fortran", &FORTRAN);
        harness::dump("malformed", &FORTRAN);
    }

    #[test]
    fn an_else_if_continues_the_open_if() {
        // `ELSE IF` and `ELSEIF` are clauses of the same `END IF`, not a nested if.
        let src = b"      PROGRAM P\n      IF( X.LT.0 ) THEN\n         Y = 1\n      ELSE IF( X.EQ.0 ) THEN\n         Y = 2\n      ELSEIF( X.GT.0 ) THEN\n         Y = 3\n      ELSE\n         Y = 4\n      END IF\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(result.top, ["program_statement", "if_statement", "end_statement"]);
    }

    #[test]
    fn a_one_line_if_is_a_statement() {
        // No `THEN`, no `END IF`: the statement after the condition is the body.
        let src = b"      PROGRAM P\n      IF( N.EQ.0 ) RETURN\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(result.top, ["program_statement", "if_statement", "end_statement"]);
    }

    #[test]
    fn a_word_end_closes_the_block() {
        // `ENDIF` and `ENDDO` are the same block ends as `END IF` and `END DO`.
        let src = b"      PROGRAM P\n      IF( X.GT.0 ) THEN\n         Y = 1\n      ENDIF\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(result.top, ["program_statement", "if_statement", "end_statement"]);
        let src = b"      PROGRAM P\n      DO I = 1, 3\n         J = I\n      ENDDO\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(result.top, ["program_statement", "do_statement", "end_statement"]);
    }

    #[test]
    fn a_typed_function_is_a_function_statement() {
        // `DOUBLE PRECISION FUNCTION` defines a function; it is not a
        // declaration of something called `FUNCTION`.
        let src = b"      PROGRAM P\n      DOUBLE PRECISION FUNCTION F( X )\n      DOUBLE PRECISION X\n      F = X\n      END\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(
            result.top,
            ["program_statement", "function_statement", "declaration", "assignment_statement", "end_statement", "end_statement"]
        );
    }

    #[test]
    fn a_data_statement_reads_its_slashes() {
        let src = b"      PROGRAM P\n      INTEGER A( 2 )\n      DATA A / 1, 2 /\n      END\n";
        let result = harness::parse(&FORTRAN, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src));
        assert_eq!(result.top, ["program_statement", "declaration", "data_statement", "end_statement"]);
    }

    fn assert_clean(src: &str, top: &[&str]) {
        let result = harness::parse(&FORTRAN, src.as_bytes());
        assert_eq!(result.errors, 0, "{}", harness::sexp(&FORTRAN, src.as_bytes()));
        assert_eq!(result.top, top);
    }

    #[test]
    fn a_keyword_is_a_name_where_no_statement_starts() {
        assert_clean(
            "      IF = 1\n      X = REAL( N ) + DATA( 2 )\n      DATA( I ) = 0\n      IF( A ) REAL( 1 ) = 2.D0\n      IF( A ) CALL F\n",
            &["assignment_statement", "assignment_statement", "assignment_statement", "if_statement", "if_statement"],
        );
    }

    #[test]
    fn free_form_lines_end_and_continue() {
        assert_clean(
            "subroutine f(x, &\n   & y) ! note\nuse, intrinsic :: iso_c, only: c => d\nreal(wp), intent(in) :: x(0:*)\ncall g(x(1:2), & ! why\n  y); y = [1, 2]\nend subroutine f\n",
            &["subroutine_statement", "use_statement", "declaration", "call_statement", "assignment_statement", "end_statement"],
        );
    }

    #[test]
    fn select_where_and_labeled_loops_are_statements() {
        assert_clean(
            "      SELECT CASE( N )\n      CASE( 1, 3: )\n         Y = 1\n      CASE DEFAULT\n         Y = 2\n      END SELECT\n      WHERE( A > 0 ) A = (/ 1, 2 /)\n      DO 10 I = 1, N\n   10 CONTINUE\n      IF( K ) 10, 20, 30\n  900 FORMAT( 1X, 2F10.3, / )\n",
            &["select_statement", "where_statement", "labeled_do_statement", "continue_statement", "if_statement", "format_statement"],
        );
    }

    #[test]
    fn drops_the_fixed_form_prefix_and_joins_a_continuation() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"C comment line\n      PRINT *\n     1 'HI'\n";
        let mut tokens = Tokens::default();
        lex(src, &FORTRAN, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| FORTRAN.name(tokens.kind[i]))
            .filter(|kind| !matches!(*kind, "whitespace"))
            .collect();
        assert_eq!(kinds, ["comment", "newline", "print", "*", "string"]);
    }
}
