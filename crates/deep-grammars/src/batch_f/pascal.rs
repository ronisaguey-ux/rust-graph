//! Pascal (and the Object Pascal dialect Free Pascal accepts): a program or
//! unit file made of declarations followed by a `begin ... end.` main block.
//!
//! Pascal is case-insensitive and separated by `;`, so the lexer folds words to
//! upper case for keyword lookup and the grammar is the familiar
//! declaration/statement split. Both comment forms — `{ ... }` and `(* ... *)` —
//! and the Free Pascal `//` are modelled, as are `'...'` strings with `''`.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Units are flat.** `interface` and `implementation` are section markers in
//!   the item list, not nodes with their own bodies, because where one section
//!   ends is the next marker, and the DSL has no "until a token of this set".
//! - **Nested routines** (a `procedure` inside another) parse as items of the
//!   enclosing body only when the body is a routine this grammar already
//!   recognises; a nested `begin ... end` inside a statement list is a block.
//! - **Generics, properties, class bodies and operator overloads** are not
//!   modelled: `class` is lexed as a name, so an Object Pascal class declaration
//!   falls into the `var`/`type` path and is reported as an error rather than
//!   half-parsed.
//! - **A `case` label range** (`1..10`) parses as two constants and `..`.
//! - **Assembler blocks** (`asm ... end`) are not modelled.

use super::super::batch_d::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { PASCAL {
    name = "pascal";
    lex = lex_pascal;

    /// An asm ... end block is assembly, not Pascal: the lexer hands the
    /// parser one run of bytes at a time until the terminating end.
    modes {
        ASM = lex_pascal_asm,
    }
    switch KW_ASM => push ASM;
    switch ASM_END => pop;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        COMMA = ",",
        SEMI = ";",
        COLON = ":",
        DOT = ".",
        DOTDOT = "..",
        ASSIGN = ":=",
        EQ = "=",
        NE = "<>",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        AT = "@",
        CARET = "^",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,

        KW_PROGRAM = "program",
        KW_UNIT = "unit",
        KW_INTERFACE = "interface",
        KW_IMPLEMENTATION = "implementation",
        KW_INITIALIZATION = "initialization",
        KW_FINALIZATION = "finalization",
        KW_USES = "uses",
        KW_CONST = "const",
        KW_RESOURCESTRING = "resourcestring",
        KW_TYPE = "type",
        KW_VAR = "var",
        KW_BEGIN = "begin",
        KW_END = "end",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_FOR = "for",
        KW_TO = "to",
        KW_DOWNTO = "downto",
        KW_REPEAT = "repeat",
        KW_UNTIL = "until",
        KW_CASE = "case",
        KW_OF = "of",
        KW_SET = "set",
        KW_WITH = "with",
        KW_RECORD = "record",
        KW_ARRAY = "array",
        KW_PROCEDURE = "procedure",
        KW_FUNCTION = "function",
        KW_FORWARD = "forward",
        KW_OUT = "out",
        KW_IN = "in",
        KW_NIL = "nil",
        KW_AND = "and",
        KW_OR = "or",
        KW_NOT = "not",
        KW_DIV = "div",
        KW_MOD = "mod",
        KW_SHL = "shl",
        KW_SHR = "shr",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_CLASS = "class",
        KW_PROPERTY = "property",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_PUBLIC = "public",
        KW_PUBLISHED = "published",
        KW_AUTOMATED = "automated",
        KW_STRICT = "strict",
        KW_OPERATOR = "operator",
        KW_CONSTRUCTOR = "constructor",
        KW_DESTRUCTOR = "destructor",
        KW_TRY = "try",
        KW_EXCEPT = "except",
        KW_FINALLY = "finally",
        KW_RAISE = "raise",
        KW_INHERITED = "inherited",
        KW_ON = "on",
        KW_IS = "is",
        KW_AS = "as",
        KW_XOR = "xor",
        KW_THREADVAR = "threadvar",
        KW_PACKED = "packed",
        KW_ABSOLUTE = "absolute",
        KW_LABEL = "label",
        KW_GOTO = "goto",
        KW_ASM = "asm",
        KW_GENERIC = "generic",
        KW_SPECIALIZE = "specialize",
        KW_REFERENCE = "reference",

        /// The bytes of an asm ... end block: assembly text, not Pascal.
        ASM_TEXT = "asm_text",
        /// The end that closes an asm block, kept apart from the block
        /// keyword so it cannot close the enclosing begin by mistake.
        ASM_END = "asm_end",
    }

    file: _item*,

    _item: _declaration | block | unit_end | ".",

    /// Everything a routine body may hold before its own `begin`. A `block` is
    /// deliberately absent: the repetition would swallow the routine's body.
    _declaration:
        program_header
        | unit_header
        | section_marker
        | init_section
        | uses_clause
        | const_section
        | type_section
        | var_section
        | label_section
        | routine_declaration,

    program_header: "program" _name [program_parameters] ";",
    program_parameters: "(" identifier_list ")",
    unit_header: "unit" dotted_name ";",
    section_marker: ("interface" | "implementation"),
    init_section: ("initialization" | "finalization") _statements,
    uses_clause: "uses" dotted_name ["in" STRING] ("," dotted_name ["in" STRING])* ";",
    label_section: "label" label_name ("," label_name)* ";",
    label_name: _name | NUMBER,
    dotted_name: _name ("." _name)*,
    identifier_list: _name ("," _name)*,

    const_section: ("const" | "resourcestring") const_declaration+,
    const_declaration: identifier_list [":" _type] ["=" _expression] ";",
    type_section: "type" type_declaration+,
    type_declaration: ["generic"] _name [generic_parameters] "=" _type ";",
    generic_parameters: "<" _name ("," _name)* ">",
    generic_arguments: "<" _type ("," _type)* ">",
    var_section: ("var" | "threadvar") variable_declaration+,
    variable_declaration: identifier_list ":" _type ["=" _expression] ["absolute" _expression] ";",

    _type:
        "packed" _type
        | "record" field_list "end"
        | class_type
        | interface_type
        | array_type
        | enumeration_type
        | "set" "of" _type
        | "^" _type
        | procedural_type
        | "specialize" _type [generic_arguments]
        | _name [shortstring_index] [generic_arguments],
    shortstring_index: "[" _expression "]",

    // Object Pascal class types: a declaration with a member body, a class
    // reference (class of T) or a forward class. The body is optional so a
    // forward declaration does not leave a MISSING end behind.
    class_type: "class" [class_of] [class_parents] [class_body] ["end"],
    class_of: "of" _type,
    interface_type: "interface" [class_parents] [interface_guid] [class_body "end"],
    interface_guid: "[" STRING "]",
    class_parents: "(" class_parent ("," class_parent)* ")",
    class_parent: _name [generic_arguments],
    class_body: class_member*,
    class_member:
        class_visibility
        | class_operator
        | class_prefixed
        | routine_declaration
        | property_declaration
        | const_section
        | type_section
        | var_section
        | class_field
        | class_directive,
    class_visibility: ["strict"] ("private" | "protected" | "public" | "published" | "automated"),
    class_operator: "class" ("operator" | "procedure" | "function" | "constructor" | "destructor") operator_name [parameters] [":" _type] ";",
    class_prefixed: "class" (var_section | const_section | type_section | property_declaration | class_field),
    class_field: identifier_list ":" _type ["=" _expression] ["absolute" _expression] [";"],
    property_declaration: "property" _name [":" _type] property_specifier* ";",
    property_specifier: _name [_expression] | property_parameters,
    property_parameters: "[" [_parameter %? ";"] "]",
    // virtual;, override;, overload;, cdecl; and the other method directives.
    class_directive: _name ";",

    field_list: (record_field | variant_case | record_member)*,
    record_field: identifier_list ":" _type ["=" _expression] ["absolute" _expression] [";"],
    record_member:
        class_visibility
        | class_operator
        | class_prefixed
        | routine_declaration
        | property_declaration
        | const_section
        | type_section
        | var_section
        | class_directive,
    variant_case: "case" [_name ":"] _type "of" variant_part* ["else" variant_fields ";"],
    variant_fields: "(" field_list ")",
    variant_part: case_label ("," case_label)* ":" variant_fields [";"],
    parameters: "(" [_parameter %? ";"] ")",
    procedural_type: ["reference" "to"] ("procedure" | "function") [parameters] [":" _type] ["of" _name],
    _parameter: [("const" | "var" | "out")] identifier_list ":" _type ["=" _expression],
    routine_declaration:
        ("procedure" | "function" | "constructor" | "destructor") _routine_name [generic_parameters] [parameters] [":" _type] ";" (routine_directive | _declaration)* [body]
        | "operator" operator_name [parameters] [":" _type] ";" (routine_directive | _declaration)* [body],
    /// TChild.Run: the method's class is a node of its own so the method stays
    /// the first identifier the record readers see.
    _routine_name: &(_name ".") receiver _name | _name,
    receiver: _name ".",
    operator_name:
        _name
        | "+" | "-" | "*" | "/" | "=" | "<" | ">" | "<=" | ">=" | "<>" | ":="
        | "in" | "not" | "and" | "or" | "xor" | "div" | "mod" | "shl" | "shr",
    routine_directive: _name (_name | STRING | NUMBER | ",")* ";",

    body: "begin" _statements "end" ";" | asm_body ";" | "forward" ";",
    asm_body: "asm" ASM_TEXT* "asm_end",
    unit_end: "end" ".",

    block: "begin" _statements "end",
    /// Every statement ends with `;`, including the last before `end`: the
    /// separator is that uniform, and a repetition that may stop on a token it
    /// has already committed to would report the trailing one as an error.
    _statements: (_statement ";")*,
    _statement:
        block
        | if_statement
        | while_statement
        | for_statement
        | repeat_statement
        | case_statement
        | with_statement
        | try_statement
        | raise_statement
        | inherited_statement
        | asm_statement
        | goto_statement
        | labeled_statement
        | expression_statement,

    if_statement: "if" _expression "then" _statement ["else" _statement],
    while_statement: "while" _expression "do" _statement,
    for_statement:
        "for" _name ":=" _expression ("to" | "downto") _expression "do" _statement
        | "for" _name "in" _expression "do" _statement,
    repeat_statement: "repeat" _statements "until" _expression,
    case_statement: "case" _expression "of" case_branch* ["else" _statements] "end",
    case_branch: case_label ("," case_label)* ":" _statement [";"],
    case_label: _expression [".." _expression],
    with_statement: "with" _expression ("," _expression)* "do" _statement,
    try_statement: "try" _statements try_tail,
    try_tail:
        "finally" _statements "end"
        | "except" except_handlers "end",
    except_handlers: (exception_handler | _statement ";")* ["else" _statements],
    exception_handler: "on" _name [":" _type] "do" [_statement] [";"],
    raise_statement: "raise" [_expression],
    inherited_statement: "inherited" [_expression],
    asm_statement: "asm" ASM_TEXT* "asm_end",
    goto_statement: "goto" _expression,
    labeled_statement: (NUMBER | _name) ":" _statement,
    expression_statement: _expression,

    _expression: precedence _primary {
        right ":=" => assignment,
        left "=" | "<>" | "<" | ">" | "<=" | ">=" | "in" | "is" | "as" => comparison,
        left "or" => logical,
        left "and" | "xor" => logical,
        left "+" | "-" => additive,
        left "*" | "/" | "div" | "mod" | "shl" | "shr" => multiplicative,
        prefix "not" | "-" | "+" | "@" => unary,
        postfix index_expression => index,
        postfix call_arguments => call,
        postfix "." _name => member,
        postfix "^" => dereference,
    },

    _argument: &(_name ":") _name ":" _expression | _expression,
    array_type: "array" [array_indices] "of" (_type | "const"),
    array_indices: "[" _expression (".." _expression)? ("," _expression (".." _expression)?)* "]",
    enumeration_type: "(" _name ["=" _expression] ("," _name ["=" _expression])* ")",
    index_expression: "[" _expression ("," _expression)* "]",
    call_arguments: "(" [_argument %? ","] ")",
    _primary:
        _name
        | NUMBER
        | STRING
        | "nil"
        | "true"
        | "false"
        | set_constructor
        | parenthesized_expression,
    _name: IDENT,
    set_constructor: "[" [set_element %? ","] "]",
    set_element: _expression [".." _expression],
    parenthesized_expression: "(" [paren_item (paren_separator paren_item)* [paren_separator]] ")",
    paren_separator: "," | ";",
    paren_item: _argument,
} }

pub fn lex_pascal(c: &mut Cursor) -> Kind {
    // A UTF-8 BOM opens seven files of the corpus; the one-pass lexer skips it
    // and an UNKNOWN token here would put an error before the program header.
    if c.pos() == 0 && c.starts_with(&[0xEF, 0xBB, 0xBF]) {
        c.bump_n(3);
        return WHITESPACE;
    }
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'{' => {
            c.eat_while(|byte| byte != b'}');
            c.eat(b'}');
            COMMENT
        }
        b'(' if c.peek_at(1) == b'*' => {
            lex::block_comment(c, b"(*", b"*)", false);
            COMMENT
        }
        b'/' if c.peek_at(1) == b'/' => {
            lex::line_comment(c);
            COMMENT
        }
        b'\'' => {
            c.bump();
            loop {
                if c.at_end() || c.peek() == b'\n' {
                    return BAD_STRING;
                }
                if c.peek() == b'\'' {
                    c.bump();
                    if c.peek() == b'\'' {
                        c.bump();
                        continue;
                    }
                    return STRING;
                }
                c.bump_char();
            }
        }
        b'0'..=b'9' => {
            c.eat_while(|byte| byte.is_ascii_digit());
            if c.peek() == b'.' && c.peek_at(1) != b'.' {
                c.bump();
                c.eat_while(|byte| byte.is_ascii_digit());
            }
            if matches!(c.peek(), b'e' | b'E') {
                let sign = usize::from(matches!(c.peek_at(1), b'+' | b'-'));
                if c.peek_at(1 + sign).is_ascii_digit() {
                    c.bump_n(1 + sign);
                    c.eat_while(|byte| byte.is_ascii_digit());
                }
            }
            NUMBER
        }
        b'#' => {
            c.bump();
            c.eat_while(|byte| byte.is_ascii_digit());
            NUMBER
        }
        b'$' => {
            c.bump();
            c.eat_while(|byte| byte.is_ascii_hexdigit());
            NUMBER
        }
        b'&' => {
            c.bump();
            c.eat_while(|byte| byte.is_ascii_digit());
            NUMBER
        }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            keyword(&lex::upper(&start[..length]))
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b':' if c.peek_at(1) == b'=' => { c.bump_n(2); ASSIGN }
        b':' => { c.bump(); COLON }
        b'.' if c.peek_at(1) == b'.' => { c.bump_n(2); DOTDOT }
        b'.' => { c.bump(); DOT }
        b'=' => { c.bump(); EQ }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'>' => { c.bump_n(2); NE }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' => { c.bump(); GT }
        b'+' => { c.bump(); PLUS }
        b'-' => { c.bump(); MINUS }
        b'*' => { c.bump(); STAR }
        b'/' => { c.bump(); SLASH }
        b'@' => { c.bump(); AT }
        b'^' => { c.bump(); CARET }
        _ => UNKNOWN,
    }
}

/// The step lexer for the inside of an asm ... end block.
///
/// Assembly is not Pascal: the bytes between the two words are opaque. This
/// mode returns them as ASM_TEXT runs and the one word end, outside a
/// string or comment, as ASM_END so the block closes on its own token.
/// Trivia is skipped exactly as in code so a directive or comment inside the
/// block cannot hide the terminator.
pub fn lex_pascal_asm(c: &mut Cursor) -> Kind {
    loop {
        if c.at_end() {
            return ASM_END;
        }
        match c.peek() {
            b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
                c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            }
            b'{' => {
                c.eat_while(|byte| byte != b'}');
                c.eat(b'}');
            }
            b'(' if c.peek_at(1) == b'*' => {
                lex::block_comment(c, b"(*", b"*)", false);
            }
            b'/' if c.peek_at(1) == b'/' => {
                lex::line_comment(c);
            }
            _ => break,
        }
    }
    if c.at_end() {
        return ASM_END;
    }
    if c.peek() == b'\'' {
        c.bump();
        loop {
            if c.at_end() {
                return ASM_TEXT;
            }
            if c.peek() == b'\'' {
                c.bump();
                if c.peek() == b'\'' {
                    c.bump();
                    continue;
                }
                return ASM_TEXT;
            }
            c.bump_char();
        }
    }
    if asm_end_word(c) {
        c.bump_n(3);
        return ASM_END;
    }
    let mut previous = 0u8;
    let mut consumed = 0usize;
    loop {
        if c.at_end() {
            break;
        }
        let byte = c.peek();
        if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\'') {
            break;
        }
        if byte == b'{' || (byte == b'(' && c.peek_at(1) == b'*') || (byte == b'/' && c.peek_at(1) == b'/') {
            break;
        }
        if consumed > 0
            && asm_end_word(c)
            && !previous.is_ascii_alphanumeric()
            && previous != b'_'
        {
            break;
        }
        previous = byte;
        c.bump_char();
        consumed += 1;
    }
    ASM_TEXT
}

/// Whether the cursor sits on the word end with a word boundary after it.
fn asm_end_word(c: &mut Cursor) -> bool {
    matches!(c.peek(), b'e' | b'E')
        && matches!(c.peek_at(1), b'n' | b'N')
        && matches!(c.peek_at(2), b'd' | b'D')
        && !c.peek_at(3).is_ascii_alphanumeric()
        && c.peek_at(3) != b'_'
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"PROGRAM" => KW_PROGRAM,
        b"UNIT" => KW_UNIT,
        b"INTERFACE" => KW_INTERFACE,
        b"IMPLEMENTATION" => KW_IMPLEMENTATION,
        b"INITIALIZATION" => KW_INITIALIZATION,
        b"FINALIZATION" => KW_FINALIZATION,
        b"USES" => KW_USES,
        b"CONST" => KW_CONST,
        b"RESOURCESTRING" => KW_RESOURCESTRING,
        b"TYPE" => KW_TYPE,
        b"VAR" => KW_VAR,
        b"BEGIN" => KW_BEGIN,
        b"END" => KW_END,
        b"IF" => KW_IF,
        b"THEN" => KW_THEN,
        b"ELSE" => KW_ELSE,
        b"WHILE" => KW_WHILE,
        b"DO" => KW_DO,
        b"FOR" => KW_FOR,
        b"TO" => KW_TO,
        b"DOWNTO" => KW_DOWNTO,
        b"REPEAT" => KW_REPEAT,
        b"UNTIL" => KW_UNTIL,
        b"CASE" => KW_CASE,
        b"OF" => KW_OF,
        b"WITH" => KW_WITH,
        b"RECORD" => KW_RECORD,
        b"ARRAY" => KW_ARRAY,
        b"PROCEDURE" => KW_PROCEDURE,
        b"FUNCTION" => KW_FUNCTION,
        b"FORWARD" => KW_FORWARD,
        b"IN" => KW_IN,
        b"OUT" => KW_OUT,
        b"SET" => KW_SET,
        b"NIL" => KW_NIL,
        b"AND" => KW_AND,
        b"OR" => KW_OR,
        b"NOT" => KW_NOT,
        b"DIV" => KW_DIV,
        b"MOD" => KW_MOD,
        b"SHL" => KW_SHL,
        b"SHR" => KW_SHR,
        b"TRUE" => KW_TRUE,
        b"FALSE" => KW_FALSE,
        b"CLASS" => KW_CLASS,
        b"PROPERTY" => KW_PROPERTY,
        b"PRIVATE" => KW_PRIVATE,
        b"PROTECTED" => KW_PROTECTED,
        b"PUBLIC" => KW_PUBLIC,
        b"PUBLISHED" => KW_PUBLISHED,
        b"AUTOMATED" => KW_AUTOMATED,
        b"STRICT" => KW_STRICT,
        b"OPERATOR" => KW_OPERATOR,
        b"CONSTRUCTOR" => KW_CONSTRUCTOR,
        b"DESTRUCTOR" => KW_DESTRUCTOR,
        b"TRY" => KW_TRY,
        b"EXCEPT" => KW_EXCEPT,
        b"FINALLY" => KW_FINALLY,
        b"RAISE" => KW_RAISE,
        b"INHERITED" => KW_INHERITED,
        b"ON" => KW_ON,
        b"IS" => KW_IS,
        b"AS" => KW_AS,
        b"XOR" => KW_XOR,
        b"THREADVAR" => KW_THREADVAR,
        b"PACKED" => KW_PACKED,
        b"ABSOLUTE" => KW_ABSOLUTE,
        b"LABEL" => KW_LABEL,
        b"GOTO" => KW_GOTO,
        b"ASM" => KW_ASM,
        b"GENERIC" => KW_GENERIC,
        b"SPECIALIZE" => KW_SPECIALIZE,
        b"REFERENCE" => KW_REFERENCE,
        _ => IDENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        (
            "classes.pas",
            &["program_header", "type_section", "var_section", "block"],
        ),
        (
            "program.pas",
            &[
                "program_header",
                "uses_clause",
                "const_section",
                "var_section",
                "routine_declaration",
                "routine_declaration",
                "block",
            ],
        ),
        (
            "shapes.pas",
            &[
                "program_header",
                "uses_clause",
                "type_section",
                "var_section",
                "routine_declaration",
                "routine_declaration",
                "block",
            ],
        ),
        (
            "unit.pas",
            &[
                "unit_header",
                "section_marker",
                "uses_clause",
                "type_section",
                "var_section",
                "routine_declaration",
                "unit_end",
            ],
        ),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("pascal", &PASCAL, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "pascal_broken.pas",
            &PASCAL,
            &["program_header", "var_section", "block"],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("pascal", &PASCAL);
        harness::dump("malformed", &PASCAL);
    }

    #[test]
    fn lexes_a_case_insensitive_keyword_and_a_string() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"BeGiN s := 'it''s'; EnD";
        let mut tokens = Tokens::default();
        lex(src, &PASCAL, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| PASCAL.name(tokens.kind[i]))
            .filter(|kind| *kind != "whitespace")
            .collect();
        assert_eq!(kinds, ["begin", "identifier", ":=", "string", ";", "end"]);
    }

    /// `array of T` is an open array (a parameter type, and a dynamic array
    /// variable) and carries no index list: the indices are optional, not
    /// required, and demanding them put a MISSING node before every `of`.
    #[test]
    fn open_array_type_has_no_missing_indices() {
        let src = b"procedure p(a: array of integer); begin end;\nvar y: array of string;";
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }

    /// Object Pascal declares types as `class`/`interface` bodies: fields,
    /// method headers with directives, properties, constructors, and the
    /// `class of T` reference. Without a body rule every one of them fell into
    /// `_type = _name` and cascaded to the end of the file.
    #[test]
    fn class_and_interface_type_bodies_parse() {
        let src = b"type\n  IFoo = interface\n    procedure Bar;\n  end;\n  TFoo = class(TObject)\n  private\n    FX: Integer;\n  public\n    procedure Bar; virtual;\n    property X: Integer read FX write FX;\n    constructor Create;\n  end;\n  TForward = class;\n  TRef = class of TFoo;";
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }

    /// The Free Pascal statements and declarations the corpus is made of: an
    /// exception block with an on-handler, inherited and raise inside it, an
    /// asm block whose bytes are not Pascal, and the routine directives
    /// (cdecl, external) that follow a header.
    #[test]
    fn try_inherited_raise_asm_and_directives_parse() {
        let src = br#"function Ext: Integer; cdecl; external 'libc' name 'ext';

procedure TChild.Run;
var
  P: Pointer absolute 0;
begin
  try
    inherited Run;
    raise Exception.Create('x');
  except
    on E: Exception do
      WriteLn(E.Message);
  end;
  try
    asm
      mov eax, [P]
      mov [P], eax
    end;
  finally
    WriteLn('done');
  end;
end;"#;
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }

    /// Records with a variant part, packed layout, enumeration values, a set
    /// constructor and the is/as operators.
    #[test]
    fn variants_sets_and_operators_parse() {
        let src = br#"type
  TKind = (kA = 1, kB, kC);
  TRec = packed record
    A: Integer;
    case Kind: Integer of
      0: (B: Byte);
      1: (C: Char);
  end;

var
  R: TRec;
  S: set of Byte;
  O: TObject;
begin
  S := [1, 2..3];
  S := [];
  if O is TRec then O := O as TRec;
  for I in S do WriteLn(I);
end."#;
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }
}
