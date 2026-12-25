//! Go through `grammar!`: Slice 4. Node names follow Tree-sitter's Go where
//! that costs nothing; the tree is not the same tree.
//!
//! Choices that make Go LL(3):
//!
//! - Semicolons are inserted by the lexer exactly as the Go specification
//!   says: a line break after an identifier, a literal, `break`, `continue`,
//!   `fallthrough`, `return`, `++`, `--`, `)`, `]` or `}` is a `;` token (its
//!   text the whitespace), so statements and declarations are lists over `;`.
//! - Header expressions (`if`, `for`, `switch`) come from `_expression_nb`,
//!   where a `{` opens the body. A composite literal is taken there only after
//!   a literal type (`range []int{1, 2} {`), never after a name, as in Go.
//! - What only a longer look tells apart is decided by predicates: a simple
//!   statement before `;` in a header, a `range` clause, a label, a named
//!   parameter or field (`a []int` against the type `[]int`), and a type
//!   parameter list (`type A[T any] ...` against `type A [N]int`).
//! - Simple statements are one table over an expression list, so `a, b := f()`
//!   reads the list once and becomes a `short_var_declaration` at the `:=`.

use super::lexer::Cursor;
use super::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { GO {
    name = "go";
    lex = lex;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        INT = "int_literal",
        FLOAT = "float_literal",
        IMAGINARY = "imaginary_literal",
        RUNE = "rune_literal",
        STRING = "interpreted_string_literal",
        RAW_STRING = "raw_string_literal",
        /// A string, rune or raw string with no end.
        BAD_LITERAL = "bad_literal" bad,

        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CHAN = "chan",
        KW_CONST = "const",
        KW_CONTINUE = "continue",
        KW_DEFAULT = "default",
        KW_DEFER = "defer",
        KW_ELSE = "else",
        KW_FALLTHROUGH = "fallthrough",
        KW_FOR = "for",
        KW_FUNC = "func",
        KW_GO = "go",
        KW_GOTO = "goto",
        KW_IF = "if",
        KW_IMPORT = "import",
        KW_INTERFACE = "interface",
        KW_MAP = "map",
        KW_PACKAGE = "package",
        KW_RANGE = "range",
        KW_RETURN = "return",
        KW_SELECT = "select",
        KW_STRUCT = "struct",
        KW_SWITCH = "switch",
        KW_TYPE = "type",
        KW_VAR = "var",

        /// Written, or a line break where Go inserts one.
        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        ELLIPSIS = "...",
        COLON = ":",
        DEFINE = ":=",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        BANG = "!",
        TILDE = "~",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        AND_NOT = "&^",
        SHL = "<<",
        SHR = ">>",
        ANDAND = "&&",
        OROR = "||",
        ARROW = "<-",
        INCREMENT = "++",
        DECREMENT = "--",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        PERCENT_EQ = "%=",
        AMP_EQ = "&=",
        PIPE_EQ = "|=",
        CARET_EQ = "^=",
        AND_NOT_EQ = "&^=",
        SHL_EQ = "<<=",
        SHR_EQ = ">>=",
    }

    source_file: (_top_level %? ";"),
    _top_level:
        package_clause
        | import_declaration
        | &("func" _name) function_declaration
        | method_declaration
        | _declaration,

    package_clause: "package" _name,
    import_declaration: "import" (import_spec | import_spec_list),
    import_spec_list: "(" (import_spec %? ";") ")",
    import_spec: [_name | "."] _string,
    _string: STRING | RAW_STRING,

    // ---- declarations ----

    _declaration: const_declaration | var_declaration | type_declaration,
    const_declaration: "const" (const_spec | const_spec_list),
    const_spec_list: "(" (const_spec %? ";") ")",
    const_spec: _name ("," _name)* [_type] ["=" _expression_list],
    var_declaration: "var" (var_spec | var_spec_list),
    var_spec_list: "(" (var_spec %? ";") ")",
    var_spec: _name ("," _name)* (_type ["=" _expression_list] | "=" _expression_list),
    type_declaration: "type" (type_spec | type_spec_list),
    type_spec_list: "(" (type_spec %? ";") ")",
    type_spec: _name _type_spec_rest,
    _type_spec_rest: &type_parameter_list type_parameter_list ["="] _type | ["="] _type,

    function_declaration: "func" _name [type_parameter_list] parameter_list [_result] [block],
    method_declaration: "func" parameter_list _name parameter_list [_result] [block],
    type_parameter_list: "[" (type_parameter_declaration %? ",") "]",
    type_parameter_declaration: _name ("," _name)* _constraint,
    _constraint: _constraint_term ("|" _constraint_term)*,
    _constraint_term: "~" _type | _type,
    parameter_list: "(" (_parameter %? ",") ")",
    _parameter:
        &(_name ["..."] _type) parameter_declaration
        | variadic_parameter_declaration
        | _type,
    parameter_declaration: _name ["..."] _type,
    variadic_parameter_declaration: "..." _type,
    _result: parameter_list | _type_np,

    // ---- types ----

    _type: _type_np | parenthesized_type,
    _type_np:
        _type_path
        | pointer_type
        | array_type
        | map_type
        | channel_type
        | receive_channel_type
        | function_type
        | struct_type
        | interface_type,
    parenthesized_type: "(" _type ")",
    _type_path: precedence _name {
        postfix "." _name => qualified_type,
        postfix type_arguments => generic_type,
    },
    type_arguments: "[" (_type %? ",") "]",
    pointer_type: "*" _type,
    array_type: array_length _type,
    array_length: "[" [_expression | "..."] "]",
    map_type: "map" map_key _type,
    map_key: "[" _type "]",
    channel_type: "chan" ["<-"] _type,
    /// `<-chan T`. Not an expression's operand: there `<-` receives, and the
    /// operand is `chan T`.
    receive_channel_type: "<-" "chan" _type,
    function_type: "func" parameter_list [_result],
    struct_type: "struct" field_declaration_list,
    field_declaration_list: "{" (field_declaration %? ";") "}",
    field_declaration: _field_head [_string],
    _field_head: &(_name ("," _name)* _type) _name ("," _name)* _type | _type,
    interface_type: "interface" interface_body,
    interface_body: "{" (_interface_element %? ";") "}",
    _interface_element: &(_name parameter_list) method_elem | type_elem,
    method_elem: _name parameter_list [_result],
    type_elem: _constraint,

    // ---- statements ----

    block: "{" (_statement %? ";") "}",
    _statement:
        _declaration
        | &(_name ":") labeled_statement
        | _simple
        | go_statement
        | defer_statement
        | return_statement
        | break_statement
        | continue_statement
        | goto_statement
        | fallthrough_statement
        | block
        | if_statement
        | for_statement
        | switch_statement
        | select_statement,
    labeled_statement: _name ":" [_statement],
    go_statement: "go" _expression,
    defer_statement: "defer" _expression,
    return_statement: "return" [_expression_list],
    break_statement: "break" [_name],
    continue_statement: "continue" [_name],
    goto_statement: "goto" _name,
    fallthrough_statement: "fallthrough",

    _simple: precedence _expression_list {
        postfix ":=" _expression_list => short_var_declaration,
        postfix ("=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "&^=" | "<<=" | ">>=") _expression_list => assignment_statement,
        postfix "++" => inc_statement,
        postfix "--" => dec_statement,
        postfix "<-" _expression => send_statement,
    },
    _simple_nb: precedence _expression_list_nb {
        postfix ":=" _expression_list_nb => short_var_declaration,
        postfix ("=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "&^=" | "<<=" | ">>=") _expression_list_nb => assignment_statement,
        postfix "++" => inc_statement,
        postfix "--" => dec_statement,
        postfix "<-" _expression_nb => send_statement,
    },
    _expression_list: _expression ("," _expression)*,
    _expression_list_nb: _expression_nb ("," _expression_nb)*,

    if_statement: "if" _if_header block ["else" (if_statement | block)],
    _if_header: &(_simple_nb ";") _simple_nb ";" _expression_nb | _expression_nb,
    for_statement: "for" [_for_header] block,
    _for_header:
        &([_expression_list_nb ("=" | ":=")] "range") range_clause
        | &([_simple_nb] ";") for_clause
        | _expression_nb,
    range_clause: [_expression_list_nb ("=" | ":=")] "range" _expression_nb,
    for_clause: [_simple_nb] ";" [_expression_nb] ";" [_simple_nb],
    switch_statement: "switch" [_switch_header] switch_body,
    _switch_header: &([_simple_nb] ";") [_simple_nb] ";" [_simple_nb] | _simple_nb,
    switch_body: "{" (expression_case | default_case)* "}",
    expression_case: "case" _expression_list ":" (_statement %? ";"),
    default_case: "default" ":" (_statement %? ";"),
    select_statement: "select" select_body,
    select_body: "{" (communication_case | default_case)* "}",
    communication_case: "case" _simple ":" (_statement %? ";"),

    // ---- expressions ----

    _expression: precedence _primary {
        or: left "||" => binary_expression,
        and: left "&&" => binary_expression,
        cmp: left "==" | "!=" | "<" | "<=" | ">" | ">=" => binary_expression,
        add: left "+" | "-" | "|" | "^" => binary_expression,
        mul: left "*" | "/" | "%" | "<<" | ">>" | "&" | "&^" => binary_expression,
        prefix "+" | "-" | "!" | "^" | "*" | "&" | "<-" => unary_expression,
        postfix arguments => call_expression,
        postfix index => index_expression,
        postfix "." _name => selector_expression,
        postfix "." asserted_type => type_assertion_expression,
        postfix literal_value => composite_literal,
    },
    /// `_expression` in a header, where a `{` opens the body.
    _expression_nb: precedence _primary_nb {
        or_nb: left "||" => binary_expression,
        and_nb: left "&&" => binary_expression,
        cmp_nb: left "==" | "!=" | "<" | "<=" | ">" | ">=" => binary_expression,
        add_nb: left "+" | "-" | "|" | "^" => binary_expression,
        mul_nb: left "*" | "/" | "%" | "<<" | ">>" | "&" | "&^" => binary_expression,
        prefix "+" | "-" | "!" | "^" | "*" | "&" | "<-" => unary_expression,
        postfix arguments => call_expression,
        postfix index => index_expression,
        postfix "." _name => selector_expression,
        postfix "." asserted_type => type_assertion_expression,
    },
    /// A header's operands: a composite literal only after a literal type, as
    /// in `range []int{1, 2} {`; after a name, `{` opens the body.
    _primary_nb:
        _name
        | INT
        | FLOAT
        | IMAGINARY
        | RUNE
        | _string
        | func_literal
        | parenthesized_expression
        | _typed_literal
        | channel_type
        | interface_type,
    _typed_literal: precedence _literal_type {
        once literal_value => composite_literal,
    },
    _literal_type: array_type | map_type | struct_type,
    _primary:
        _name
        | INT
        | FLOAT
        | IMAGINARY
        | RUNE
        | _string
        | func_literal
        | parenthesized_expression
        | array_type
        | map_type
        | channel_type
        | struct_type
        | interface_type,
    func_literal: "func" parameter_list [_result] [block],
    parenthesized_expression: "(" _expression ")",
    arguments: "(" (_argument %? ",") ")",
    _argument: _expression ["..."],
    index: "[" (_expression %? ",") (":" [_expression])* "]",
    asserted_type: "(" (_type | "type") ")",
    literal_value: "{" (_element %? ",") "}",
    _element: precedence _element_value {
        postfix ":" _element_value => keyed_element,
    },
    _element_value: _expression | literal_value,

    _name: IDENT,
} }

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    match c.peek() {
        b' ' | b'\t' | b'\n' | b'\r' => {
            let mut line_break = false;
            c.eat_while(|byte| {
                line_break |= byte == b'\n';
                matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
            });
            if line_break && ends_line(c.previous()) { SEMI } else { WHITESPACE }
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            // A general comment with a line break acts like a line break.
            let start = c.pos();
            c.bump_n(2);
            while !c.at_end() && !c.starts_with(b"*/") {
                c.bump();
            }
            c.bump_n(2);
            if c.since(start).contains(&b'\n') && ends_line(c.previous()) { SEMI } else { COMMENT }
        }
        b'"' => {
            c.bump();
            if c.quoted(b'"', true) { STRING } else { BAD_LITERAL }
        }
        b'\'' => {
            c.bump();
            if c.quoted(b'\'', true) { RUNE } else { BAD_LITERAL }
