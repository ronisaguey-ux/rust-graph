//! Solidity: contracts, their members, and the statements a scanner walks.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Types are expressions.** `uint256`, `mapping(address => uint256)` and
//!   `address payable` are modelled as names with optional type arguments, so a
//!   state variable's type is a `type_expression` with the right tokens but not
//!   a resolved type.
//! - **`assembly { ... }`** is a block of Yul, not of Solidity; the grammar
//!   accepts it as a statement block, so Yul's own grammar is not modelled.
//! - **NatSpec comments** are comments; a doc comment is not a node.
//! - **Modifiers, `using ... for`, `event`, `error`, `struct`, `enum`** each have
//!   a member rule; their bodies are a parameter list or a block.
//! - **Overloads and inheritance** are names and lists, not resolved.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { SOLIDITY {
    name = "solidity";
    lex = lex_solidity;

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
        QUESTION = "?",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        TILDE = "~",
        BANG = "!",
        LSHIFT = "<<",
        RSHIFT = ">>",
        FAT_ARROW = "=>",
        AND = "&&",
        OR = "||",
        ARROW = "->",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        HEX_STRING = "hex_string",
        BAD_STRING = "bad_string" bad,

        KW_PRAGMA = "pragma",
        KW_IMPORT = "import",
        KW_CONTRACT = "contract",
        KW_INTERFACE = "interface",
        KW_LIBRARY = "library",
        KW_ABSTRACT = "abstract",
        KW_IS = "is",
        KW_AS = "as",
        KW_FUNCTION = "function",
        KW_CONSTRUCTOR = "constructor",
        KW_MODIFIER = "modifier",
        KW_EVENT = "event",
        KW_ERROR = "error",
        KW_STRUCT = "struct",
        KW_ENUM = "enum",
        KW_MAPPING = "mapping",
        KW_RETURNS = "returns",
        KW_RETURN = "return",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_EMIT = "emit",
        KW_NEW = "new",
        KW_DELETE = "delete",
        KW_USING = "using",
        KW_PUBLIC = "public",
        KW_PRIVATE = "private",
        KW_INTERNAL = "internal",
        KW_EXTERNAL = "external",
        KW_PURE = "pure",
        KW_VIEW = "view",
        KW_PAYABLE = "payable",
        KW_MEMORY = "memory",
        KW_STORAGE = "storage",
        KW_CALLDATA = "calldata",
        KW_CONSTANT = "constant",
        KW_IMMUTABLE = "immutable",
        KW_OVERRIDE = "override",
        KW_VIRTUAL = "virtual",
        KW_ANONYMOUS = "anonymous",
        KW_INDEXED = "indexed",
        KW_RECEIVE = "receive",
        KW_FALLBACK = "fallback",
        KW_UNCHECKED = "unchecked",
        KW_ASSEMBLY = "assembly",
        KW_LET = "let",
        KW_SWITCH = "switch",
        KW_TRY = "try",
        KW_CATCH = "catch",
        INC = "++",
        DEC = "--",
        KW_TRUE = "true",
        KW_FALSE = "false",
    }

    source_unit: _item*,

    _item: pragma_directive | import_directive | contract_definition | free_function,

    pragma_directive: "pragma" IDENT (_pragma_token)* ";",
    _pragma_token: IDENT | NUMBER | "." | "^" | ">" | "<" | "=" | "-" | "/" | "*" | STRING | ">=" | "<=" | "==" | "!=" | "||",

    import_directive: "import" _import_body ";",
    _import_body: STRING | ident_path | "*" "as" IDENT | import_list,
    import_list: braces_names IDENT STRING,
    braces_names: "{" (_import_name %? ",") "}",
    _import_name: IDENT ["as" IDENT],
    ident_path: IDENT ("." IDENT)*,

    contract_definition: ["abstract"] ("contract" | "interface" | "library") IDENT [inheritance] contract_body,
    inheritance: "is" (inheritance_specifier % ","),
    inheritance_specifier: ident_path [call_arguments],
    contract_body: "{" _member* "}",

    _member:
        function_definition
        | constructor_definition
        | receive_fallback_definition
        | modifier_definition
        | using_directive
        | user_type_definition
        | state_variable
        | struct_definition
        | enum_definition
        | event_definition
        | error_definition,

    function_definition: "function" IDENT parameter_list _function_attributes (block | ";"),
    free_function: "function" IDENT parameter_list _function_attributes (block | ";"),
    constructor_definition: "constructor" parameter_list _function_attributes block,
    receive_fallback_definition: ("receive" | "fallback") parameter_list _function_attributes (block | ";"),
    modifier_definition: "modifier" IDENT [parameter_list] _function_attributes (block | ";"),
    _function_attributes: (_function_attribute)*,
    _function_attribute:
        "public" | "private" | "internal" | "external" | "pure" | "view" | "payable" | "virtual" | function_override | returns_clause | modifier_invocation,
    function_override: "override" [override_list],
    override_list: "(" (ident_path %? ",") ")",
    returns_clause: "returns" parameter_list,
    modifier_invocation: IDENT [call_arguments],

    parameter_list: "(" [(parameter %? ",")] ")",
    parameter: state_type ["indexed"] [storage_location] [IDENT],
    storage_location: "memory" | "storage" | "calldata",

    type_expression: function_type | ident_path [type_expression_suffix] array_suffix*,
    function_type: "function" parameter_list _function_type_attribute*,
    _function_type_attribute: "internal" | "external" | "pure" | "view" | "payable" | returns_clause,
    state_type: mapping_type | type_expression,
    type_expression_suffix: "payable",
    array_suffix: "[" [_expression] "]",
    mapping_type: "mapping" mapping_body,
    mapping_body: "(" type_expression [IDENT] "=>" mapping_value [IDENT] ")",
    mapping_value: mapping_type | type_expression,

    state_variable: state_type _state_attribute* IDENT ["=" _expression] ";",
    _state_attribute: "public" | "private" | "internal" | "constant" | "immutable" | "override",

    struct_definition: "struct" IDENT struct_body,
    struct_body: "{" (struct_field %? ";") "}",
    struct_field: type_expression IDENT,

    enum_definition: "enum" IDENT enum_body,
    enum_body: "{" (IDENT %? ",") "}",

    event_definition: "event" IDENT parameter_list ["anonymous"] ";",
    error_definition: "error" IDENT parameter_list ";",
    using_directive: "using" ident_path "for" (state_type | "*") ";",
    user_type_definition: IDENT IDENT "is" type_expression ";",

    block: "{" _statement* "}",
    unchecked_block: "unchecked" block,

    // Inline assembly is Yul, a different language with its own statements and
    // no semicolons: a statement ends where its expression does. The subset
    // here is what a contract's assembly blocks use; an unmodelled Yul shape
    // still recovers inside the block.
    assembly_statement: "assembly" [assembly_flags] yul_block,
    assembly_flags: "(" STRING ")",
    yul_block: "{" _yul_item* "}",
    _yul_item:
        yul_block
        | yul_if
        | yul_for
        | yul_switch
        | yul_function_definition
        | yul_let
        | yul_expression
        | "break"
        | "continue",
    yul_if: "if" _expression yul_block,
    yul_for: "for" yul_block _expression yul_block yul_block,
    yul_switch: "switch" _expression (yul_case)* [yul_default],
    yul_case: IDENT _expression yul_block,
    yul_default: IDENT yul_block,
    yul_function_definition: "function" IDENT yul_parameters ["->" (IDENT %? ",")] yul_block,
    yul_parameters: "(" [(IDENT %? ",")] ")",
    yul_let: "let" (IDENT %? ",") [":" "=" _expression],
    yul_expression: _expression [yul_assignment_tail],
