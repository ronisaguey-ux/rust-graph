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
        PLUS_ASSIGN = "+=",
        MINUS_ASSIGN = "-=",
        STAR_ASSIGN = "*=",
        SLASH_ASSIGN = "/=",
        POW = "**",
        SHL_OP = "<<",
        SHR_OP = ">>",
        SYM_DIFF = "><",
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
        KW_LIBRARY = "library",
        KW_UNIT = "unit",
        KW_INTERFACE = "interface",
        KW_IMPLEMENTATION = "implementation",
        KW_INITIALIZATION = "initialization",
        KW_FINALIZATION = "finalization",
        KW_USES = "uses",
        KW_EXPORTS = "exports",
        KW_CONST = "const",
        KW_RESOURCESTRING = "resourcestring",
        KW_TYPE = "type",
        KW_VAR = "var",
        KW_BEGIN = "begin",
        KW_END = "end",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_OTHERWISE = "otherwise",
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
        KW_FILE = "file",
        KW_WITH = "with",
        KW_RECORD = "record",
        KW_ARRAY = "array",
        KW_PROCEDURE = "procedure",
        KW_FUNCTION = "function",
        KW_FORWARD = "forward",
        KW_EXTERNAL = "external",
        KW_OUT = "out",
        KW_CONSTREF = "constref",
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
        KW_OBJCCLASS = "objcclass",
        KW_OBJCPROTOCOL = "objcprotocol",
        KW_OBJCCATEGORY = "objccategory",
        KW_OBJECT = "object",
        KW_DISPINTERFACE = "dispinterface",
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
        KW_BITPACKED = "bitpacked",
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

    file: (_item | ";")*,

    _item: _declaration | block | unit_end | ".",

    _declaration:
        program_header
        | unit_header
        | _section_clause
        | init_section
        | uses_clause
        | exports_clause
        | const_section
        | type_section
        | var_section
        | label_section
        | property_declaration
        | public_directive
        | routine_declaration,

    /// An `interface` or `implementation` section marker, optionally followed by
    /// bare `const` declarations continuing a section opened by an `{$I ...}`
    /// include file. Kept under `_section_clause` with `_name` (`IDENT`) heads
    /// so neither `IDENT` nor contextual keywords (`generic`, `operator`) enter
    /// `FIRST(_item)` or collide with routine declarations after a marker.
    _section_clause:
        section_marker (&(_name ("," _field_name)* [":" _type] "=") section_const_declaration | ";")*,
    section_const_declaration:
        _name ("," _field_name)* [":" _type] "=" _expression [hint_directive*] ";",

    /// Everything a routine body may hold before its own `begin`. Unit-level
    /// sections (`implementation`, `initialization`, `uses`, `exports`) are
    /// excluded so `interface` routine headers close before `implementation`
    /// instead of swallowing the rest of the unit and its final `begin..end.`.
    _routine_local:
        const_section
        | type_section
        | var_section
        | label_section
        | property_declaration
        | public_directive
        | routine_declaration,

    program_header: ("program" | "library") dotted_name [program_parameters] ";",
    program_parameters: "(" identifier_list ")",
    unit_header: "unit" dotted_name [hint_directive*] ";",
    section_marker: ("interface" | "implementation"),
    init_section: ("initialization" | "finalization") _statements,
    uses_clause: "uses" uses_item ([","] uses_item)* ";",
    uses_item: dotted_name ["in" STRING],
    exports_clause: "exports" export_item ("," export_item)* ";",
    export_item: _name [parameters] (_name STRING | _name NUMBER | _name)*,
    label_section: "label" label_name ("," label_name)* ";",
    label_name: _name | NUMBER,
    dotted_name: _field_name ("." _field_name)*,
    identifier_list: _field_name ("," _field_name)*,
    hint_directive: (_name | "forward" | "external") (STRING | NUMBER | _name | "external")*,
    bracket_directive: bracket_group [";"],
    bracket_group: "[" bracket_item ("," bracket_item)* "]",
    bracket_item: (_name | "public" | "private" | "protected" | "published") [":" _expression],
    class_directive:
        bracket_directive
        | (_name | "forward" | "external") (_name | "in" | "out" | "external" | STRING | NUMBER | "," | directive_arg_group)* ";",

    const_section: ("const" | "resourcestring") [inline_visibility] (&(identifier_list (":" | "=")) const_declaration | post_directive | ";")*,
    const_declaration: identifier_list [":" _type] ["=" _expression] [hint_directive*] ";",
    public_directive: "public" (_name | STRING | NUMBER | ",")* ";",
    post_directive:
        bracket_directive
        | (_name | "forward" | "external") (_name | "in" | "out" | "external" | STRING | NUMBER | "," | directive_arg_group)* ";",
    type_section: "type" [inline_visibility] (&(["generic"] _field_name [generic_parameters] "=") type_declaration | post_directive | ";")*,
    type_declaration: ["generic"] _field_name [generic_parameters] "=" type_rhs [hint_directive*] ";",
    type_rhs:
        &("type" _name [class_parents] "for") type_helper
        | ["type"] _type,
    generic_parameters: "<" generic_param ( ("," | ";") generic_param )* ">",
    generic_param: ["const"] _field_name ("," _field_name)* [":" _type ("," _type)*],
    generic_arguments: "<" _type ("," _type)* ">",
    var_section: ("var" | "threadvar") (&(identifier_list ":") variable_declaration | public_directive | var_post_directive | ";")*,
    class_var_section: ("var" | "threadvar") [inline_visibility] (&(identifier_list ":") variable_declaration | var_post_directive | ";")*,
    variable_declaration: identifier_list ":" _type ["=" _expression] ["absolute" _expression] [hint_directive*] ";",
    var_post_directive:
        bracket_directive
        | "=" _expression ";"
        | (_name | "forward" | "external") (_name | "in" | "out" | "external" | STRING | NUMBER | "," | directive_arg_group)* ["=" _expression] ";",

    _type:
        ("packed" | "bitpacked") _type
        | record_type
        | class_type
        | interface_type
        | type_helper
        | array_type
        | enumeration_type
        | "set" "of" _type
        | "file" ["of" _type]
        | "^" _type
        | procedural_type
        | "specialize" dotted_type
        | subrange_type
        | dotted_type,
    dotted_type: _primary_name [generic_arguments] ("." ["specialize"] _field_name [generic_arguments])* [shortstring_index] [".." _expression],
    subrange_type:
        (NUMBER | STRING) [".." _expression]
        | ("-" | "+") (NUMBER | _name) [("-" | "+") NUMBER] [".." _expression],
    shortstring_index: "[" _expression "]",
    record_type: "record" (&(_name [class_parents] "for") helper_for field_list "end" | field_list "end"),
    type_helper: "type" helper_for class_body "end",
    helper_for: _name [class_parents] "for" _type,

    // Object Pascal class/object types: a declaration with a member body, a
    // class reference (class of T), a class helper, an external class, or a
    // forward class.
    class_type: ("class" | "object" | "objcclass" | "objccategory") [class_after],
    class_after:
        class_of
        | &(_name [class_parents] "for") helper_for [class_body] ["end"]
        | &((_name | "external") (STRING | _name STRING)) class_ext [class_parents] [class_body] ["end"]
        | &((_name | "external") (class_parents | "end" | "private" | "protected" | "public" | "published" | "automated" | "strict" | "procedure" | "function" | "constructor" | "destructor" | "class" | "property" | "const" | "type" | "var" | _name)) (_name | "external") [class_parents] [class_body] ["end"]
        | class_parents [class_body] ["end"]
        | class_member+ ["end"]
        | "end",
    class_ext: (_name | "external") (STRING [_name STRING] | _name STRING),
    class_of: "of" _type,
    interface_type: ("interface" | "dispinterface" | "objcprotocol") [interface_after],
    interface_after:
        &((_name | "external") (STRING | _name STRING)) class_ext [class_parents] [interface_guid] [class_body] ["end"]
        | &("external" (class_parents | interface_guid | "end" | "private" | "protected" | "public" | "published" | "automated" | "strict" | "procedure" | "function" | "constructor" | "destructor" | "class" | "property" | "const" | "type" | "var" | _name)) "external" [class_parents] [interface_guid] [class_body] ["end"]
        | STRING [class_parents] [interface_guid] [class_body] ["end"]
        | class_parents [interface_guid] [class_body] ["end"]
        | &(interface_guid) interface_guid [class_body] ["end"]
        | class_member+ ["end"]
        | "end",
    interface_guid: "[" _expression "]",
    class_parents: "(" class_parent ("," class_parent)* ")",
    class_parent: ["specialize"] dotted_type,
    class_body: class_member*,
    class_member:
        class_visibility
        | class_prefixed
        | class_method
        | property_declaration
        | const_section
        | type_section
        | class_var_section
        | &(identifier_list ":") class_field
        | class_directive,
    class_visibility: ["strict"] ("private" | "protected" | "public" | "published" | "automated"),
    inline_visibility: "private" | "protected" | "public" | "published" | "automated",
    class_prefixed: "class" (class_var_section | const_section | type_section | property_declaration | class_field),
    class_method:
        [("class" ["generic"] | "generic" ["class"])] ("procedure" | "function" | "constructor" | "destructor") _routine_name [generic_parameters] [parameters] [":" _type] ["=" _field_name] ";"
        | ["class"] "operator" _operator_target [parameters] [_name] [":" _type] ";",
    class_field: identifier_list ":" _type ["=" _expression] ["absolute" _expression] [hint_directive*] [";"],
    property_declaration: "property" _field_name [property_parameters] [":" _type] property_specifier* ";",
    property_specifier: _field_name [_expression] | property_parameters,
    property_parameters: "[" [_parameter %? ";"] "]",

    field_list: (&(identifier_list ":") record_field | variant_case | record_member)*,
    record_field: identifier_list ":" _type ["=" _expression] ["absolute" _expression] [hint_directive*] [";"],
    record_member:
        class_visibility
        | class_prefixed
        | class_method
        | property_declaration
        | const_section
        | type_section
        | class_var_section
        | class_directive,
    variant_case: "case" (&(_field_name ":") _field_name ":" _type | _type) "of" variant_part* ["else" variant_fields [";"]],
    variant_fields: "(" field_list ")",
    variant_part: case_label ("," case_label)* ":" variant_fields [";"],
    parameters: "(" [_parameter %? ";"] ")",
    procedural_type: ["reference" "to"] ("procedure" | "function") [parameters] [":" _type] (proc_clause)*,
    proc_clause: "of" ("object" | _name) | "is" _name | _name [STRING],
    _parameter:
        ("const" | "var" | "out" | "constref") identifier_list [":" _type ["=" _expression]]
        | identifier_list ":" _type ["=" _expression],
    routine_declaration:
        [("class" ["generic"] | "generic" ["class"])] ("procedure" | "function" | "constructor" | "destructor") _routine_name [generic_parameters] [parameters] [":" _type] ";" routine_tail
        | ["class"] "operator" _operator_target [parameters] [_name] [":" _type] ";" routine_tail,
    routine_tail:
        routine_directive* [
            routine_terminating_directive routine_directive*
            | _routine_local+ [body]
            | body
        ],
    routine_terminating_directive:
        ("forward" | "external") (_name | "public" | "in" | "out" | "external" | "forward" | STRING | NUMBER | "," | directive_arg_group)* ";",
    /// TChild.Run: the method's class is a node of its own so the method stays
    /// the first identifier the record readers see.
    _routine_name: &(_field_name [generic_arguments] ".") receiver _routine_name_tail | _field_name,
    _routine_name_tail: &(_field_name [generic_arguments] ".") receiver _routine_name_tail | _field_name,
    receiver: _field_name [generic_arguments] ".",
    _operator_target: &(_field_name [generic_arguments] ".") receiver _operator_target | operator_name,
    operator_name:
        _field_name
        | "+" | "-" | "*" | "/" | "**" | "=" | "<" | ">" | "<=" | ">=" | "<>" | ":="
        | "<<" | ">>" | "><" | "+=" | "-=" | "*=" | "/="
        | "in" | "not" | "and" | "or" | "xor" | "div" | "mod" | "shl" | "shr",
    routine_directive:
        bracket_directive
        | public_directive
        | _name (_name | "public" | "in" | "out" | STRING | NUMBER | "," | directive_arg_group)* ";",
    directive_arg_group: "(" _expression ")",

    body: "begin" _statements "end" ";" | asm_body ";",
    asm_body: "asm" ASM_TEXT* "asm_end",
    unit_end: "end" ".",

    block: "begin" _statements "end",
    /// Semicolon is a statement separator in Pascal: optional before a closing
    /// keyword (`end`, `else`, `until`, `except`, `finally`, `otherwise`), and
    /// empty `;` statements are legal.
    _statements: (_statement [";"] | ";")*,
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
        | asm_statement
        | goto_statement
        | labeled_statement
        | expression_statement,

    if_statement: "if" _expression "then" [_statement] ["else" [_statement]],
    while_statement: "while" _expression "do" [_statement],
    for_statement:
        "for" _field_name ":=" _expression ("to" | "downto") _expression "do" [_statement]
        | "for" _field_name "in" _expression "do" [_statement],
    repeat_statement: "repeat" _statements "until" _expression,
    case_statement: "case" _expression "of" case_branch* [("else" | "otherwise") _statements] "end",
    case_branch: case_label ("," case_label)* ":" [_statement] [";"],
    case_label: _expression [".." _expression],
    with_statement: "with" _expression ("," _expression)* "do" [_statement],
    try_statement: "try" _statements try_tail,
    try_tail:
        "finally" _statements "end"
        | "except" except_handlers "end",
    except_handlers: (exception_handler | _statement [";"] | ";")* ["else" _statements],
    exception_handler: "on" (&(_field_name ":") _field_name ":" _type | _type) "do" [_statement] [";"],
    raise_statement: "raise" [_expression] [_name _expression ("," _expression)*],
    asm_statement: "asm" ASM_TEXT* "asm_end",
    goto_statement: "goto" _expression,
    labeled_statement: (NUMBER | _name) ":" [_statement],
    expression_statement: _expression,

    _expression: precedence _primary {
        right ":=" | "+=" | "-=" | "*=" | "/=" => assignment,
        left "=" | "<>" | "<" | ">" | "<=" | ">=" | "in" | "is" | "as" => comparison,
        left "or" => logical,
        left "and" | "xor" => logical,
        left "+" | "-" | "><" => additive,
        left "*" | "/" | "**" | "div" | "mod" | "shl" | "shr" | "<<" | ">>" => multiplicative,
        prefix "not" | "-" | "+" | "@" => unary,
        postfix index_expression => index,
        postfix &(generic_arguments ("." | call_arguments | ";")) generic_arguments => generic_instantiation,
        postfix call_arguments => call,
        postfix "." (&("specialize" _field_name) "specialize" _field_name [generic_arguments] | _field_name) => member,
        postfix "^" => dereference,
    },

    _argument: &(_field_name ":") _field_name ":" _expression | _expression,
    array_type: "array" [array_indices] "of" (_type | "const"),
    array_indices: "[" _expression (".." _expression)? ("," _expression (".." _expression)?)* "]",
    enumeration_type: "(" _field_name [("=" | ":=") _expression] ("," _field_name [("=" | ":=") _expression])* ")",
    index_expression: "[" _expression [".." _expression] ("," _expression [".." _expression])* "]",
    call_arguments: "(" [_argument %? ","] ")",
    _primary:
        "specialize" dotted_type
        | "inherited" [_expression]
        | _primary_name
        | NUMBER
        | STRING
        | "nil"
        | "true"
        | "false"
        | set_constructor
        | parenthesized_expression,
    _name: IDENT,
    _primary_name:
        IDENT | "out" | "forward" | "external" | "constref" | "strict"
        | "reference" | "absolute" | "generic" | "operator",
    _field_name:
        IDENT | "out" | "is" | "on" | "reference" | "strict" | "forward" | "external"
        | "constref" | "otherwise" | "generic" | "specialize" | "absolute"
        | "object" | "file" | "operator",
    set_constructor: "[" [set_element %? ","] "]",
    set_element: _expression [".." _expression],
    parenthesized_expression: "(" (paren_item [paren_separator])* ")",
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
            if let Some(skip) = skip_else_directive_branch(c.rest()) {
                c.bump_n(skip);
                return COMMENT;
            }
            c.eat_while(|byte| byte != b'}');
            c.eat(b'}');
            COMMENT
        }
        b'(' if c.peek_at(1) == b'*' => {
            if let Some(skip) = skip_else_directive_branch(c.rest()) {
                c.bump_n(skip);
                return COMMENT;
            }
            lex::block_comment(c, b"(*", b"*)", false);
            COMMENT
        }
        b'/' if c.peek_at(1) == b'/' => {
            lex::line_comment(c);
            COMMENT
        }
        b'\'' => lex_pascal_string(c),
        b'#' if c.peek_at(1).is_ascii_digit() || c.peek_at(1) == b'$' => lex_pascal_string(c),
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
        b'%' if matches!(c.peek_at(1), b'0' | b'1') => {
            c.bump();
            c.eat_while(|byte| matches!(byte, b'0' | b'1' | b'_'));
            NUMBER
        }
        b'&' => {
            if c.peek_at(1).is_ascii_alphabetic() || c.peek_at(1) == b'_' {
                c.bump();
                c.eat_while(lex::is_word_byte);
                IDENT
            } else {
                c.bump();
                c.eat_while(|byte| byte.is_ascii_digit());
                NUMBER
            }
        }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            if !(2..=14).contains(&length) {
                return IDENT;
            }
            let mut buf = [0u8; 14];
            for (dst, &byte) in buf[..length].iter_mut().zip(&start[..length]) {
                *dst = byte.to_ascii_uppercase();
            }
            keyword(&buf[..length])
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
        b'<' if c.peek_at(1) == b'<' => { c.bump_n(2); SHL_OP }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.peek_at(1) == b'>' => { c.bump_n(2); SHR_OP }
        b'>' if c.peek_at(1) == b'<' => { c.bump_n(2); SYM_DIFF }
        b'>' => { c.bump(); GT }
        b'+' if c.peek_at(1) == b'=' => { c.bump_n(2); PLUS_ASSIGN }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'=' => { c.bump_n(2); MINUS_ASSIGN }
        b'-' => { c.bump(); MINUS }
        b'*' if c.peek_at(1) == b'=' => { c.bump_n(2); STAR_ASSIGN }
        b'*' if c.peek_at(1) == b'*' => { c.bump_n(2); POW }
        b'*' => { c.bump(); STAR }
        b'/' if c.peek_at(1) == b'=' => { c.bump_n(2); SLASH_ASSIGN }
        b'/' => { c.bump(); SLASH }
        b'@' => { c.bump(); AT }
        b'^' => { c.bump(); CARET }
        _ => UNKNOWN,
    }
}


/// Classifies a Pascal compiler directive opening at `bytes` (`{$...}` or `(*$...*)`).
/// Returns `(delta, end_offset)` where `delta` is `+1` for `{$IF...}`, `-1` for
/// `{$ENDIF}`/`{$IFEND}`/`{$ENDC}`, `2` for `{$ELSE}`/`{$ELSEIF}`/`{$ELSEC}`, or `0`
/// for any other directive/comment.
fn classify_cond_directive(bytes: &[u8]) -> Option<(i8, usize)> {
    let (prefix_len, is_brace) = if bytes.len() >= 2 && bytes[0] == b'{' && bytes[1] == b'$' {
        (2usize, true)
    } else if bytes.len() >= 3 && bytes[0] == b'(' && bytes[1] == b'*' && bytes[2] == b'$' {
        (3usize, false)
    } else {
        return None;
    };
    let mut i = prefix_len;
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let name_len = i - start;
    if !(2..=6).contains(&name_len) {
        return None;
    }
    let mut buf = [0u8; 6];
    for (dst, &b) in buf[..name_len].iter_mut().zip(&bytes[start..i]) {
        *dst = b.to_ascii_uppercase();
    }
    let delta = match &buf[..name_len] {
        b"IF" | b"IFDEF" | b"IFNDEF" | b"IFOPT" | b"IFC" => 1i8,
        b"ENDIF" | b"IFEND" | b"ENDC" => -1i8,
        b"ELSE" | b"ELSEIF" | b"ELSEC" => 2i8,
        _ => return None,
    };
    // Find end of this directive comment.
    let mut end = i;
    if is_brace {
        while end < bytes.len() && bytes[end] != b'}' {
            end += 1;
        }
        if end < bytes.len() {
            end += 1;
        }
    } else {
        while end + 1 < bytes.len() && !(bytes[end] == b'*' && bytes[end + 1] == b')') {
            end += 1;
        }
        if end + 1 < bytes.len() {
            end += 2;
        } else {
            end = bytes.len();
        }
    }
    Some((delta, end))
}

/// When positioned at `{$ELSE}` / `{$ELSEIF ...}` (or `(*$ELSE*)`), skips the
/// inactive conditional branch through its matching `{$ENDIF}` / `{$IFEND}` so
/// the parser sees one coherent branch instead of two alternatives concatenated.
/// Returns `None` if no matching `{$ENDIF}` exists.
fn skip_else_directive_branch(bytes: &[u8]) -> Option<usize> {
    let (delta, mut pos) = classify_cond_directive(bytes)?;
    if delta != 2 {
        return None;
    }
    let mut depth = 1i32;
    while pos < bytes.len() {
        match bytes[pos] {
            b'\'' => {
                pos += 1;
                while pos < bytes.len() {
                    if bytes[pos] == b'\'' {
                        pos += 1;
                        if pos < bytes.len() && bytes[pos] == b'\'' {
                            pos += 1;
                            continue;
                        }
                        break;
                    }
                    if bytes[pos] == b'\n' {
                        break;
                    }
                    pos += 1;
                }
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'/' => {
                pos += 2;
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
            }
            b'{' => {
                if let Some((d, adv)) = classify_cond_directive(&bytes[pos..]) {
                    pos += adv;
                    if d == 1 {
                        depth += 1;
                    } else if d == -1 {
                        depth -= 1;
                        if depth == 0 {
                            return Some(pos);
                        }
                    }
                } else {
                    pos += 1;
                    while pos < bytes.len() && bytes[pos] != b'}' {
                        pos += 1;
                    }
                    if pos < bytes.len() {
                        pos += 1;
                    }
                }
            }
            b'(' if pos + 1 < bytes.len() && bytes[pos + 1] == b'*' => {
                if let Some((d, adv)) = classify_cond_directive(&bytes[pos..]) {
                    pos += adv;
                    if d == 1 {
                        depth += 1;
                    } else if d == -1 {
                        depth -= 1;
                        if depth == 0 {
                            return Some(pos);
                        }
                    }
                } else {
                    pos += 2;
                    while pos + 1 < bytes.len() && !(bytes[pos] == b'*' && bytes[pos + 1] == b')') {
                        pos += 1;
                    }
                    if pos + 1 < bytes.len() {
                        pos += 2;
                    } else {
                        pos = bytes.len();
                    }
                }
            }
            _ => pos += 1,
        }
    }
    None
}

/// Lexes a Pascal string or character-code literal, including adjacent pieces
/// such as `'line1'#13#10'line2'` or `#$003F#$003F`.
fn lex_pascal_string(c: &mut Cursor) -> Kind {
    loop {
        match c.peek() {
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
                        break;
                    }
                    c.bump_char();
                }
            }
            b'#' if c.peek_at(1) == b'$' => {
                c.bump_n(2);
                c.eat_while(|byte| byte.is_ascii_hexdigit());
            }
            b'#' if c.peek_at(1).is_ascii_digit() => {
                c.bump();
                c.eat_while(|byte| byte.is_ascii_digit());
            }
            b'^' if c.peek_at(1).is_ascii_alphabetic() => {
                c.bump_n(2);
            }
            _ => return STRING,
        }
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
        b"LIBRARY" => KW_LIBRARY,
        b"UNIT" => KW_UNIT,
        b"INTERFACE" => KW_INTERFACE,
        b"IMPLEMENTATION" => KW_IMPLEMENTATION,
        b"INITIALIZATION" => KW_INITIALIZATION,
        b"FINALIZATION" => KW_FINALIZATION,
        b"USES" => KW_USES,
        b"EXPORTS" => KW_EXPORTS,
        b"CONST" => KW_CONST,
        b"RESOURCESTRING" => KW_RESOURCESTRING,
        b"TYPE" => KW_TYPE,
        b"VAR" => KW_VAR,
        b"BEGIN" => KW_BEGIN,
        b"END" => KW_END,
        b"IF" => KW_IF,
        b"THEN" => KW_THEN,
        b"ELSE" => KW_ELSE,
        b"OTHERWISE" => KW_OTHERWISE,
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
        b"EXTERNAL" => KW_EXTERNAL,
        b"IN" => KW_IN,
        b"OUT" => KW_OUT,
        b"CONSTREF" => KW_CONSTREF,
        b"SET" => KW_SET,
        b"FILE" => KW_FILE,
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
        b"OBJCCLASS" => KW_OBJCCLASS,
        b"OBJCPROTOCOL" => KW_OBJCPROTOCOL,
        b"OBJCCATEGORY" => KW_OBJCCATEGORY,
        b"OBJECT" => KW_OBJECT,
        b"DISPINTERFACE" => KW_DISPINTERFACE,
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
        b"BITPACKED" => KW_BITPACKED,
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
                "section_marker",
                "routine_declaration",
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

    /// Free Pascal extensions common in FPC RTL and Lazarus: object types,
    /// class/type helpers, external classes, generics/specialize, class
    /// operators, constref/untyped parameters, indexed properties, escaped
    /// `&keyword` identifiers, `#`/`#$` string chains, binary literals,
    /// compound assignments, and omitted trailing semicolons.
    #[test]
    fn fpc_objects_helpers_generics_and_literals_parse() {
        let src = br#"unit FpcDemo;
interface
uses SysUtils;
const
  Esc = 'a'#13#10#$003F'b';
  Mask = %1010_0101;
type
  TReg = object
    &TYPE: LongWord;
    OUT: Byte;
    IS: Byte;
  end;
  TExt = class external 'java.lang' name 'Object';
  TStrHelper = type helper for string
    function Len: Integer;
  end;
  generic TBox<const N: Integer; T: TObject> = class
  public
    property Items[const Key: string]: T read GetItem write SetItem;
    class operator = (constref A, B: TBox): Boolean;
  end;
procedure Move(const Src; var Dst; Count: Integer); public name '_move';
implementation
class operator TBox.= (constref A, B: TBox): Boolean;
var
  X: specialize TBox<4, TObject>;
begin
  X += 1
end;
end."#;
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }

    /// Contextual keywords (`out`, `external`, `forward`), named `class operator`
    /// methods, inline section visibility (`type public`, `var private`),
    /// `external`/`forward` routines before a main `begin ... end.` block,
    /// Delphi-mode generic expressions, type-only `on E do` handlers, array
    /// slices `a[0..n]`, and `{$IFDEF}...{$ELSE}...{$ENDIF}` conditional branches.
    #[test]
    fn contextual_keywords_operators_slices_and_ifdef_else_parse() {
        let src = br#"program ModernPascalDemo;
uses
{$IFDEF DEMO_ALT}
  SysUtils;
{$ELSE}
  Classes, SysUtils;
{$ENDIF}

const
  Limit = {$IFDEF BIG} 64 {$ELSE} 16 {$ENDIF};

type
  {$IFNDEF DOC}
  generic TBox<T> = class(TObject)
  {$ELSE}
  TBox = class(TObject)
  {$ENDIF}
  type public
    TEntry = record
      Value: T;
      class operator Initialize(var Dest: TEntry);
      class operator Implicit(const A: TEntry): T;
    end;
  var private
    FData: array of T;
  public
    function Slice(Lo, Hi: Integer): T;
  end;
  TExtObj1 = objcclass external (TObject)
  private
  end;
  TExtObj2 = objcclass external
  private
  end;

procedure ExtCall; external name '_ext_call';
procedure AsmEntry; assembler; nostackframe; public name '_ENTRY'; section '.init';
asm
  nop
end;
procedure Helper(var out: Integer); forward;

class operator TBox.TEntry.Initialize(var Dest: TBox.TEntry);
begin
  Dest.Value := Default(T);
end;

class operator TBox.TEntry.Implicit(const A: TBox.TEntry): T;
begin
  Result := A.Value;
end;

function TBox.Slice(Lo, Hi: Integer): T;
var
  Sub: array of T;
begin
  Sub := FData[Lo..Hi - 1];
  Result := Sub[0];
end;

procedure Helper(var out: Integer);
begin
  out := out + 1;
end;

var
  N: Integer;
begin
  try
    N := TBox<Integer>.Create.Slice(0, Limit);
    Helper(N);
  except
    on Exception do
      N := 0;
  end;
end."#;
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }

    /// Units that continue a `const` section opened inside an `{$I ...}`
    /// include file and end with an `implementation` section plus a `begin ... end.`
    /// initialization block parse without nesting `implementation` inside an
    /// `interface` routine header.
    #[test]
    fn include_continued_consts_and_unit_init_block_parse() {
        let src = br#"unit SystemDemo;
interface
{$I systemh.inc}
  MaxExitCode = 255;
  AllowSep : set of AnsiChar = ['\', '/'];
procedure Init;
implementation
procedure Init;
begin
end;
begin
  Init;
end."#;
        let result = harness::parse(&PASCAL, src);
        assert_eq!(result.errors, 0, "{}", harness::sexp(&PASCAL, src));
    }
}
