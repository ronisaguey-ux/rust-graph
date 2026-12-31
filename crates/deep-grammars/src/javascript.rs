//! JavaScript, TypeScript and TSX through one `grammar!`: Slice 4. TypeScript is
//! a superset of JavaScript, so the grammar is TypeScript's, and the three
//! languages differ only in the lexer: JavaScript and TSX read `<` where an
//! operand starts as a JSX element, TypeScript as a type assertion `<T>x`.
//! Node names follow Tree-sitter's TypeScript (a superset of its JavaScript)
//! where that costs nothing; the tree is not the same tree.
//!
//! Choices that make it LL(3):
//!
//! - Semicolons are optional everywhere a statement may end, and an expression
//!   takes every operator that can continue it, across lines. That is automatic
//!   semicolon insertion for real code, where `a\n(b)` is a call too. A
//!   restricted production (`return` and a value on the next line) reads as one
//!   statement here, not two.
//! - A template literal's `${...}` and a JSX element's `{...}` are code again:
//!   the mode stack hands a template's text to one frame and each substitution
//!   back to code, and the lexer's own JSX frames do the same for a tag, its
//!   children and an attribute or child expression (see below), so a call
//!   written in either is parsed. A regular expression is a token where an
//!   operand may start: after anything that cannot end an operand
//!   ([`Cursor::previous`]).
//! - `>` right before `>` is `GT_JOINED`, so `Map<K, Set<V>>` closes two lists
//!   and `a >> b` is `GT_JOINED ">"`, as in the Rust grammar.
//! - What only a longer look tells apart is decided by predicates: an arrow
//!   function's head `(a, b) =>`, a generic call `f<T>(x)`, `for (x of y)`,
//!   statements that start with a contextual keyword (`type X = ...`), and a
//!   member's modifiers (`get x() {}` against a method named `get`).
//! - Statements use `_expression_st`, whose first operand is not `{`,
//!   `function` or `class`: those start a block or a declaration there.
//!
//! What the DSL cannot express, and how it is handled here instead:
//!
//! - **Context-sensitive tokens.** Whether `/` starts a regular expression or
//!   is division, and whether `<` starts JSX or is an operator, depends on the
//!   tokens before it. The DSL has no lexer-state hook for that, so the step
//!   lexer decides from [`Cursor::previous`] and from the dialect flag its
//!   language's entry point sets, and the three languages differ only in that
//!   flag.
//! - **A template literal's `${...}` is code again.** `modes { TEMPLATE_BODY =
//!   ..., TEMPLATE_CODE = ... }` gives the mode stack the frames a template
//!   needs: the backtick is `TEMPLATE_START`, which pushes `TEMPLATE_BODY` (the
//!   bytes are text), `${` is `TEMPLATE_SUBSTITUTION_OPEN`, which pushes
//!   `TEMPLATE_CODE` (ordinary expressions, whose `}` at the substitution's own
//!   bracket depth is `TEMPLATE_SUBSTITUTION_CLOSE` and pops back to text), and
//!   the closing backtick is `TEMPLATE_END`, which pops. `lex_template_code`
//!   keeps one frame per open substitution, so `${ {'a': 1}['a'] }` closes at
//!   its own brace and a template inside a substitution pushes its own frames
//!   above the outer ones. The expression between the braces is therefore
//!   ordinary grammar nodes: a call written in it is a `call_expression`.
//! - **A JSX element is parsed, not one token.** The grammar's mode stack can
//!   only make one switch per token, and a JSX element needs a state an outer
//!   template may already be inside. So the lexer keeps its own stack of
//!   [`JsxFrame`]s — a tag, an element's children, a closing tag, an expression
//!   — and [`lex_dialect`] dispatches to the one on top before it falls back to
//!   `lex`. `{` pushes an `Expression` frame, whose step is ordinary code with
//!   its own `}` as `JSX_EXPR_CLOSE`; `<` pushes a tag, whose `>` moves to the
//!   children and whose `/>` pops the element. A template opened inside a JSX
//!   expression still uses the mode stack, and a JSX element inside a template
//!   substitution pushes its frames above the substitution's, so all three
//!   stacks can be open at once. Which `}` closes which is decided by the
//!   order the frames were entered ([`SERIAL`]), not by depth alone.
//! - **`>>` in a type.** Closing two type argument lists with `>>` would read
//!   as one shift token, and the DSL cannot split a token. `>` directly before
//!   `>` is therefore lexed as `GT_JOINED` followed by `>`, and both the type
//!   list and the shift operator accept that pair. This is a lexer
//!   workaround the DSL's token model forces, not a language rule.
//! - **A decision sees three tokens.** `(a, b) =>`, `f<T>(x)` and `for (x of
//!   y)` need more context than that, so they are entered through `&(...)`
//!   predicates; there is no arbitrary lookahead and no priority between
//!   alternatives beyond their order.
//! - **One kind per rule**, so a node that can be several things is several
//!   rules rather than a labelled alternative.
//! - **No grammar-level "empty statement" sugar**: an optional item is `[x]`
//!   or `x?`, and an empty alternative is a DSL error by design.

use std::cell::{Cell, RefCell};

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { TYPESCRIPT {
    name = "typescript";
    lex = lex_dialect;

    /// After a template's opening backtick the step lexer runs in
    /// `TEMPLATE_BODY`: the bytes are text, not code, until the closing
    /// backtick. `TEMPLATE_START` pushes the frame and `TEMPLATE_END` (or a
    /// template that cannot close) pops it.
    ///
    /// `TEMPLATE_CODE` is the opposite frame: the lexer pushed it at a
    /// substitution's `${`, so the bytes are ordinary expressions again until
    /// the `}` that matches that brace at its own bracket depth pops it. One
    /// switch token per transition is all the mode stack needs; the depth and
    /// the nesting live in `lex_template_code`'s own state.
    modes {
        TEMPLATE_BODY = lex_template_text,
        TEMPLATE_CODE = lex_template_code,
    }
    switch TEMPLATE_START => push TEMPLATE_BODY;
    switch TEMPLATE_END => pop;
    switch TEMPLATE_SUBSTITUTION_OPEN => push TEMPLATE_CODE;
    switch TEMPLATE_SUBSTITUTION_CLOSE => pop;
    switch TEMPLATE_BAD => pop TEMPLATE_BODY;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        PRIVATE = "private_property_identifier",
        NUMBER = "number",
        STRING = "string",
        /// The backtick that opens a template literal; the bytes after it are
        /// text until the substitution's `${` or the closing backtick.
        TEMPLATE_START = "template_start",
        /// The bytes between a template's substitutions.
        TEMPLATE_TEXT = "string_fragment",
        /// `${`: the substitution's expression is ordinary code again.
        TEMPLATE_SUBSTITUTION_OPEN = "template_substitution_open" open field,
        /// The `}` that closes a substitution at its own bracket depth.
        TEMPLATE_SUBSTITUTION_CLOSE = "template_substitution_close" close field,
        /// The backtick that closes a template literal.
        TEMPLATE_END = "template_end",
        /// A template literal that cannot close.
        TEMPLATE_BAD = "bad_template" bad,
        REGEX = "regex",
        /// `<` that opens a JSX element, in JavaScript and TSX.
        JSX_TAG_OPEN = "jsx_tag_open",
        /// `</` that opens a closing tag.
        JSX_TAG_CLOSE_OPEN = "jsx_tag_close_open",
        /// The `>` that ends an opening or closing tag.
        JSX_TAG_END = "jsx_tag_end",
        /// `/>`, which ends a self-closing element.
        JSX_SELF_CLOSING = "jsx_self_closing",
        /// `<>`, which opens a fragment.
        JSX_FRAGMENT_OPEN = "jsx_fragment_open",
        /// `</>`, which closes a fragment.
        JSX_FRAGMENT_CLOSE = "jsx_fragment_close",
        /// A tag or attribute name: one segment of `A.B` or `a:b`, `-` allowed.
        JSX_IDENT = "jsx_identifier",
        /// A quoted attribute value. Entities are not decoded.
        JSX_STRING = "jsx_string",
        /// Text between elements. Entities are not decoded.
        JSX_TEXT = "jsx_text",
        /// `{` that opens an attribute value, a spread or a child expression.
        JSX_EXPR_OPEN = "jsx_expr_open",
        /// The `}` that closes it at its own bracket depth.
        JSX_EXPR_CLOSE = "jsx_expr_close",
        /// A line break that ends a statement: after `break`, `continue`, `return`
        /// or `yield`, and after an operand when the next line starts with `[`,
        /// `++` or `--`. Elsewhere a line break is whitespace.
        LINE_END = "line_end",
        /// A string, template, regular expression or JSX element with no end.
        BAD_LITERAL = "bad_literal" bad,

        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CLASS = "class",
        KW_CONST = "const",
        KW_CONTINUE = "continue",
        KW_DEBUGGER = "debugger",
        KW_DEFAULT = "default",
        KW_DELETE = "delete",
        KW_DO = "do",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXPORT = "export",
        KW_EXTENDS = "extends",
        KW_FALSE = "false",
        KW_FINALLY = "finally",
        KW_FOR = "for",
        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_IMPORT = "import",
        KW_IN = "in",
        KW_INSTANCEOF = "instanceof",
        KW_NEW = "new",
        KW_NULL = "null",
        KW_RETURN = "return",
        KW_SUPER = "super",
        KW_SWITCH = "switch",
        KW_THIS = "this",
        KW_THROW = "throw",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_TYPEOF = "typeof",
        KW_VAR = "var",
        KW_VOID = "void",
        KW_WHILE = "while",
        KW_WITH = "with",
        KW_LET = "let",
        KW_YIELD = "yield",
        KW_AWAIT = "await",
        /// Contextual keywords: names everywhere but where they mean something.
        KW_ASYNC = "async",
        KW_GET = "get",
        KW_SET = "set",
        KW_STATIC = "static",
        KW_OF = "of",
        KW_FROM = "from",
        KW_AS = "as",
        KW_TYPE = "type",
        KW_INTERFACE = "interface",
        KW_NAMESPACE = "namespace",
        KW_MODULE = "module",
        KW_DECLARE = "declare",
        KW_ABSTRACT = "abstract",
        KW_READONLY = "readonly",
        KW_PUBLIC = "public",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_IMPLEMENTS = "implements",
        KW_KEYOF = "keyof",
        KW_INFER = "infer",
        KW_IS = "is",
        KW_ASSERTS = "asserts",
        KW_UNIQUE = "unique",
        KW_SATISFIES = "satisfies",
        KW_OVERRIDE = "override",
        KW_ACCESSOR = "accessor",
        KW_GLOBAL = "global",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        ELLIPSIS = "...",
        OPTIONAL_CHAIN = "?.",
        QUESTION = "?",
        NULLISH = "??",
        COLON = ":",
        ARROW = "=>",
        AT = "@",
        ASSIGN = "=",
        EQ = "==",
        STRICT_EQ = "===",
        NE = "!=",
        STRICT_NE = "!==",
        LT = "<",
        LE = "<=",
        SHL = "<<",
        GT = ">",
        GE = ">=",
        /// A `>` right before another `>`: the first half of `>>`, `>>>`, `>>=`,
        /// or a type argument list closing right before another.
        GT_JOINED = ">joined",
        /// A `>` no operand can follow, so it closes a type argument list:
        /// `expectTypeOf(fn<T>)`, `fn<T>.prop`, `const x = fn<T>;`.
        GT_END = ">end",
        BANG = "!",
        TILDE = "~",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        STARSTAR = "**",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        ANDAND = "&&",
        OROR = "||",
        INCREMENT = "++",
        DECREMENT = "--",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        STARSTAR_EQ = "**=",
        SLASH_EQ = "/=",
        PERCENT_EQ = "%=",
        AMP_EQ = "&=",
        PIPE_EQ = "|=",
        CARET_EQ = "^=",
        SHL_EQ = "<<=",
        ANDAND_EQ = "&&=",
        OROR_EQ = "||=",
        NULLISH_EQ = "??=",
    }

    program: _statement*,

    // ---- statements ----

    _statement:
        &_declaration_start _declaration
        | export_statement
        | import_statement
        | statement_block
        | if_statement
        | for_statement
        | while_statement
        | do_statement
        | try_statement
        | switch_statement
        | return_statement
        | break_statement
        | continue_statement
        | throw_statement
        | debugger_statement
        | with_statement
        | empty_statement
        | LINE_END
        | labeled_statement
        | expression_statement,

    /// What starts a declaration and nothing else: tried as a predicate.
    _declaration_start:
        "function" | "class" | "var" | "const" | "enum"
        | decorator+ ["abstract"] "class"
        | "let" (_name | array_pattern | object_pattern)
        | "async" "function"
        | "abstract" "class"
        | "type" _name
        | "interface" _name
        | ("namespace" | "module") (_name | STRING)
        | "declare" ("function" | "class" | "var" | "let" | "const" | "enum" | "type" | "interface" | "namespace" | "module" | "global" | "abstract" | "async"),

    _declaration:
        function_declaration
        | &("const" "enum") enum_declaration
        | &(decorator* ["abstract"] "class") class_declaration
        | lexical_declaration
        | variable_declaration
        | &("enum") enum_declaration
        | type_alias_declaration
        | interface_declaration
        | internal_module
        | ambient_declaration,

    expression_statement: _expressions_st [_semi],
    /// A statement's end: `;`, or a line break where it matters.
    _semi: ";" | LINE_END,
    empty_statement: ";",
    statement_block: "{" _statement* "}",
    labeled_statement: _name ":" _statement,
    if_statement: "if" parenthesized_expression LINE_END* _statement [else_clause],
    else_clause: "else" LINE_END* _statement,
    while_statement: "while" parenthesized_expression LINE_END* _statement,
    do_statement: "do" LINE_END* _statement "while" parenthesized_expression [_semi],
    with_statement: "with" parenthesized_expression LINE_END* _statement,
    debugger_statement: "debugger" [_semi],
    return_statement: "return" [_expressions] [_semi],
    throw_statement: "throw" _expressions [_semi],
    break_statement: "break" [_name] [_semi],
    continue_statement: "continue" [_name] [_semi],

    for_statement: "for" ["await"] for_header LINE_END* _statement,
    for_header: "(" (&(_for_left ("in" | "of")) _for_in_of | _for_classic) ")",
    _for_left: ("var" | "let" | "const") _pattern | _expression@shift,
    _for_in_of: _for_left ("in" | "of") _expressions,
    _for_classic: [_for_init] ";" [_expressions] ";" [_expressions],
    _for_init: ("var" | "let" | "const") (variable_declarator % ",") | _expressions,

    try_statement: "try" statement_block [catch_clause] [finally_clause],
    catch_clause: "catch" [catch_parameter] statement_block,
    catch_parameter: "(" _pattern [type_annotation] ")",
    finally_clause: "finally" statement_block,

    switch_statement: "switch" parenthesized_expression switch_body,
    switch_body: "{" (switch_case | switch_default)* "}",
    switch_case: "case" _expressions ":" _statement*,
    switch_default: "default" ":" _statement*,

    variable_declaration: "var" (variable_declarator % ",") [_semi],
    lexical_declaration: ("let" | "const") (variable_declarator % ",") [_semi],
    variable_declarator: _pattern ["!"] [type_annotation] ["=" _expression@assign],

    // ---- modules ----

    import_statement: "import" ["type"] (STRING | &(_name "=") import_alias | import_clause "from" STRING) [import_attribute] [_semi],
    import_clause: namespace_import | named_imports | _name ["," (namespace_import | named_imports)],
    namespace_import: "*" "as" _name,
    named_imports: "{" (import_specifier %? ",") "}",
    import_specifier: &("type" _module_export_name) "type" _module_export_name ["as" _name] | _module_export_name ["as" _name],
    import_alias: _name "=" (&(_name arguments) import_require_clause | _entity_name),
    import_require_clause: _name arguments,
    import_attribute: "with" object,
    _module_export_name: _property_name | STRING,

    export_statement: decorator* "export" (
        "*" ["as" _module_export_name] "from" STRING [import_attribute] [_semi]
        | export_clause ["from" STRING [import_attribute]] [_semi]
        | "default" (
            &("interface" | "abstract" | "enum") _declaration
            | &(["async"] "function" ["*"] _name) function_declaration
            | &(["async"] "function" ["*"] _signature) default_function_declaration
            | _expression [_semi]
        )
        | &("type" "*") "type" "*" ["as" _module_export_name] "from" STRING [import_attribute] [_semi]
        | &("type" export_clause) "type" export_clause ["from" STRING] [_semi]
        | "=" _expression [_semi]
        | "as" "namespace" _name [_semi]
        | "import" import_alias [_semi]
        | _declaration
    ),
    export_clause: "{" (export_specifier %? ",") "}",
    export_specifier: &("type" _module_export_name) "type" _module_export_name ["as" _module_export_name] | _module_export_name ["as" _module_export_name],

    // ---- declarations ----

    function_declaration: ["async"] "function" ["*"] _name _signature [statement_block | ";"],
    /// A default-exported function with no name. Only this position allows it, and
    /// in a declaration file it has no body: `export default function (): T;`. A
    /// bare `function () {}` statement is not a declaration, so the rule stays
    /// out of `_declaration`.
    default_function_declaration: ["async"] "function" ["*"] _signature [statement_block | ";"],
    class_declaration: decorator* ["abstract"] "class" _name [variance_type_parameters] [LINE_END] [class_heritage] class_body,
    class_heritage: "extends" _expression@member [type_arguments] [implements_clause] | implements_clause,
    implements_clause: "implements" (_type % ","),
    class_body: "{" _class_member* "}",
    _class_member:
        &_method_head method_definition
        | &("static" statement_block) class_static_block
        | _semi
        | &(decorator* _modifier* index_signature_key) index_signature
        | public_field_definition,
    class_static_block: "static" statement_block,
    /// What a method starts with, up to its parameters.
    _method_head: decorator* _member_key_modded ["?" | "!"] (type_parameters | formal_parameters),
    method_definition: decorator* _member_key_modded ["?" | "!"] _signature [statement_block] [_semi],
    public_field_definition: decorator* _member_key_modded ["?" | "!"] [type_annotation] ["=" _expression@assign] [_semi],
    /// A member's name after its modifiers. A word is a modifier only if a name
    /// follows: `static get x() {}` has two, `get() {}` is a method named `get`.
    _member_key_modded: &(_modifier (_member_key | "*")) _modifier _member_key_modded | _member_key,
    _modifier:
        "static" | "async" | "get" | "set" | "*" | "public" | "private" | "protected" | "readonly"
        | "abstract" | "override" | "declare" | "accessor",
    _member_key: _property_name | PRIVATE | STRING | NUMBER | computed_property_name,
    computed_property_name: "[" _expression "]",
    decorator: "@" (_decorator_path | parenthesized_expression),
    _decorator_path: precedence _name {
        postfix "." _property_name => member_expression,
        postfix arguments => call_expression,
        postfix &(type_arguments arguments) type_arguments arguments => call_expression,
    },

    _signature: [type_parameters] formal_parameters [type_annotation_return],
    formal_parameters: "(" (_formal_parameter %? ",") ")",
    _formal_parameter: decorator* (rest_parameter | required_parameter),
    rest_parameter: "..." _pattern [type_annotation],
    required_parameter: _param_modded ["?"] [type_annotation] ["=" _expression@assign],
    _param_modded: &(_param_modifier (_pattern | _param_modifier)) _param_modifier _param_modded | _pattern | "this",
    _param_modifier: "public" | "private" | "protected" | "readonly" | "override",

    enum_declaration: ["const"] "enum" _name enum_body,
    enum_body: "{" (enum_assignment %? ",") "}",
    enum_assignment: (_property_name | STRING | NUMBER | computed_property_name) ["=" _expression@assign],

    type_alias_declaration: "type" _name [variance_type_parameters] "=" _type [_semi],
    interface_declaration: "interface" _name [variance_type_parameters] [LINE_END] [extends_type_clause] object_type,
    extends_type_clause: "extends" (_type % ","),
    internal_module: ("namespace" | "module") (_entity_name | STRING) [statement_block] [_semi],
    ambient_declaration: "declare" ("global" statement_block | _declaration),

    // ---- patterns ----

    _pattern: _name | object_pattern | array_pattern,
    object_pattern: "{" (_object_pattern_member %? ",") "}",
    _object_pattern_member:
        rest_pattern
        | &(_member_key ":") pair_pattern
        | object_assignment_pattern
        | _name,
    pair_pattern: _member_key ":" _binding_element,
    object_assignment_pattern: _name "=" _expression@assign,
    array_pattern: "[" (_array_pattern_item [","] | ",")* "]",
    _array_pattern_item: rest_pattern | _binding_element,
    _binding_element: precedence _pattern {
        postfix "=" _expression@assign => assignment_pattern,
    },
    rest_pattern: "..." _pattern,

    // ---- expressions ----

    _expressions: precedence _expression {
        left "," => sequence_expression,
    },
    _expressions_st: precedence _expression_st {
        postfix "," _expression@assign => sequence_expression,
    },

    _expression: precedence _primary {
        assign: right "=" => assignment_expression,
        right "+=" | "-=" | "*=" | "**=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" | GT_JOINED GT_JOINED ">=" | "&&=" | "||=" | "??=" => augmented_assignment_expression,
        postfix "=>" _arrow_body => arrow_function,
        postfix "?" _expression@assign ":" _expression@assign => ternary_expression,
        nullish: left "??" => binary_expression,
        or: left "||" => binary_expression,
        and: left "&&" => binary_expression,
        bor: left "|" => binary_expression,
        xor: left "^" => binary_expression,
        band: left "&" => binary_expression,
        eq: left "==" | "!=" | "===" | "!==" => binary_expression,
        rel: left "<" | ">" | "<=" | ">=" | "instanceof" | "in" => binary_expression,
        postfix "as" ("const" | _type) => as_expression,
        postfix "satisfies" _type => satisfies_expression,
        shift: left "<<" | GT_JOINED ">" | GT_JOINED GT_JOINED ">" => binary_expression,
        add: left "+" | "-" => binary_expression,
        mul: left "*" | "/" | "%" => binary_expression,
        exp: right "**" => binary_expression,
        unary: prefix "await" => await_expression,
        prefix "++" | "--" => update_expression,
        postfix "++" | "--" => update_expression,
        member: postfix "!" => non_null_expression,
        postfix arguments => call_expression,
        postfix template_string => call_expression,
        postfix &(type_arguments (arguments | template_string)) type_arguments (arguments | template_string) => call_expression,
        postfix &(_ended_type_arguments) type_arguments => instantiation_expression,
        postfix "." (_property_name | PRIVATE) => member_expression,
        postfix "?." (_property_name | PRIVATE) => member_expression,
        postfix "?." arguments => call_expression,
        postfix "?." subscript => subscript_expression,
        postfix subscript => subscript_expression,
    },

    /// `_expression` where a statement starts: no `{`, `function` or `class`
    /// first. Right operands are full expressions.
    _expression_st: precedence _primary_st {
        postfix "=" _expression@assign => assignment_expression,
        postfix ("+=" | "-=" | "*=" | "**=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" | GT_JOINED GT_JOINED ">=" | "&&=" | "||=" | "??=") _expression@assign => augmented_assignment_expression,
        postfix "=>" _arrow_body => arrow_function,
        postfix "?" _expression@assign ":" _expression@assign => ternary_expression,
        postfix "??" _expression@or => binary_expression,
        postfix "||" _expression@and => binary_expression,
        postfix "&&" _expression@bor => binary_expression,
        postfix "|" _expression@xor => binary_expression,
        postfix "^" _expression@band => binary_expression,
        postfix "&" _expression@eq => binary_expression,
        postfix ("==" | "!=" | "===" | "!==") _expression@rel => binary_expression,
        postfix ("<" | ">" | "<=" | ">=" | "instanceof" | "in") _expression@shift => binary_expression,
        postfix "as" ("const" | _type) => as_expression,
        postfix "satisfies" _type => satisfies_expression,
        postfix ("<<" | GT_JOINED ">" | GT_JOINED GT_JOINED ">") _expression@add => binary_expression,
        postfix ("+" | "-") _expression@mul => binary_expression,
        postfix ("*" | "/" | "%") _expression@exp => binary_expression,
        postfix "**" _expression@exp => binary_expression,
        prefix "await" => await_expression,
        prefix "++" | "--" => update_expression,
        postfix "++" | "--" => update_expression,
        postfix "!" => non_null_expression,
        postfix arguments => call_expression,
        postfix template_string => call_expression,
        postfix &(type_arguments (arguments | template_string)) type_arguments (arguments | template_string) => call_expression,
        postfix &(_ended_type_arguments) type_arguments => instantiation_expression,
        postfix "." (_property_name | PRIVATE) => member_expression,
        postfix "?." (_property_name | PRIVATE) => member_expression,
        postfix "?." arguments => call_expression,
        postfix "?." subscript => subscript_expression,
        postfix subscript => subscript_expression,
    },

    _primary: &("async" "function") function_expression | &("function") function_expression | _primary_st | object | class,
    _primary_st:
        &_arrow_head _arrow_parameters
        | _name
        | PRIVATE
        | NUMBER
        | STRING
        | template_string
        | REGEX
        | jsx_element
        | BAD_LITERAL
        | "this"
        | "super"
        | "true"
        | "false"
        | "null"
        | parenthesized_expression
        | array
        | new_expression
        | meta_property
        | yield_expression
        | type_assertion
        | unary_expression
        | _dynamic_import,
    /// A unary operator's operand is a full expression at the unary level:
    /// only a statement's first token may not be `function`, `class` or `{`,
    /// so the UMD/minified `!function () { ... }();` is a statement. As prefix
    /// rows of `_expression_st` the operand came from `_primary_st` and that
    /// statement was three error nodes.
    unary_expression: ("!" | "~" | "-" | "+" | "typeof" | "void" | "delete") _expression@unary,
    /// `<T>x`, in TypeScript; JavaScript and TSX read `<T>` as JSX.
    type_assertion: type_arguments _expression@unary,
    _dynamic_import: "import" arguments,
    /// An arrow function's head, up to `=>`: its parameters are an operand,
    /// and the `=>` row of the expression tables makes the `arrow_function`.
    /// A lone name before `=>` is an operand already.
    _arrow_head: "async" (_name | _signature) "=>" | _signature "=>",
    _arrow_parameters: "async" (_name | _signature) | _signature,
    /// A `{` after `=>` opens a block: the expression form starts with no `{`.
    _arrow_body: statement_block | &("async" "function") function_expression | &("function") function_expression | class | _expression_st,
    function_expression: ["async"] "function" ["*"] [_name] _signature statement_block,
    class: decorator* "class" [_class_name] [variance_type_parameters] [LINE_END] [class_heritage] class_body,
    parenthesized_expression: "(" _expressions ")",
    /// A template literal: its opening backtick, its text and one node per
    /// substitution, then the closing backtick. `` `plain` `` is this node with
    /// one `string_fragment` inside and no substitution.
    template_string: TEMPLATE_START (_template_part)* TEMPLATE_END,
    _template_part: string_fragment | template_substitution,
    string_fragment: TEMPLATE_TEXT,
    /// `${f(x)}`: the braces keep their own tokens and what is between them is
    /// an ordinary expression, so a call written in a substitution is a
    /// `call_expression` like any other. JavaScript has no empty substitution,
    /// so `${}` is an error node, not a substitution.
    template_substitution: TEMPLATE_SUBSTITUTION_OPEN _expressions TEMPLATE_SUBSTITUTION_CLOSE,
    /// A template literal type: the same tokens as a template literal, but
    /// each substitution holds a type (`Capitalize<K>`, `infer P`), not an
    /// expression. Parsing it as an expression read `Capitalize<K>` as `<`.
    template_literal_type: TEMPLATE_START (_template_type_part)* TEMPLATE_END,
    _template_type_part: string_fragment | template_type_substitution,
    template_type_substitution: TEMPLATE_SUBSTITUTION_OPEN _type TEMPLATE_SUBSTITUTION_CLOSE,
    /// A JSX element or fragment. Its tags are tokens, but every `{...}` part
    /// is ordinary code again (the lexer leaves the JSX state for it), so an
    /// attribute value and a child expression are expressions: a call written
    /// in one is a `call_expression` like any other. The opening tag's name,
    /// its attributes and the closing tag are nodes, so `<A.B/>` and `<a:b/>`
    /// keep their shape.
    jsx_element:
        JSX_TAG_OPEN jsx_element_name [type_arguments] (jsx_attribute | jsx_spread_attribute)* (JSX_TAG_END _jsx_child* jsx_closing_element | JSX_SELF_CLOSING)
        | jsx_fragment,
    jsx_fragment: JSX_FRAGMENT_OPEN _jsx_child* JSX_FRAGMENT_CLOSE,
    jsx_closing_element: JSX_TAG_CLOSE_OPEN jsx_element_name JSX_TAG_END,
    /// `<A.B/>` is a `nested_identifier`, `<a:b/>` a `jsx_namespace_name`, and
    /// either may nest (`<A.B.C/>`).
    jsx_element_name: &(JSX_IDENT ":" JSX_IDENT) jsx_namespace_name | &(JSX_IDENT ".") nested_identifier | JSX_IDENT,
    nested_identifier: JSX_IDENT ("." JSX_IDENT)+,
    jsx_namespace_name: JSX_IDENT ":" JSX_IDENT,
    jsx_attribute: jsx_attribute_name ["=" jsx_attribute_value],
    jsx_attribute_name: &(JSX_IDENT ":" JSX_IDENT) jsx_namespace_name | JSX_IDENT,
    jsx_attribute_value: JSX_STRING | jsx_expression | jsx_element,
    /// `{...props}`: the ellipsis is a token, the expression is code.
    jsx_spread_attribute: JSX_EXPR_OPEN "..." _expression JSX_EXPR_CLOSE,
    /// `{expr}`, in an attribute or between children; `{}` is empty.
    jsx_expression: JSX_EXPR_OPEN [_expressions] JSX_EXPR_CLOSE,
    _jsx_child: jsx_expression | jsx_element | JSX_TEXT,
    array: "[" (_array_item [","] | ",")* "]",
    _array_item: spread_element | _expression@assign,
    spread_element: "..." _expression@assign,
    object: "{" (_object_member %? ",") "}",
    _object_member:
        spread_element
        | &_method_head method_definition
        | _pair_like,
    _pair_like: precedence _member_key {
        postfix ":" _expression@assign => pair,
        postfix "=" _expression@assign => assignment_pattern,
    },
    arguments: "(" (_argument %? ",") ")",
    _argument: spread_element | _expression@assign,
    subscript: "[" _expressions "]",
    new_expression: "new" _new_callee [type_arguments] [arguments],
    _new_callee: precedence _new_target {
        postfix "." (_property_name | PRIVATE) => member_expression,
        postfix subscript => subscript_expression,
    },
    _new_target: &("function") function_expression | _name | "this" | "super" | parenthesized_expression | new_expression | class | array | _dynamic_import,
    meta_property: "new" "." _name | "import" "." _name,
    yield_expression: "yield" ["*"] [_expression@assign],

    // ---- types ----

    type_annotation: ":" _type,
    type_annotation_return: ":" _return_type,
    _return_type: &("asserts" (_name | "this")) asserts | &((_name | "this") "is") type_predicate | _type,
    asserts: "asserts" (_name | "this") ["is" _type],
    type_predicate: (_name | "this") "is" _type,

    type_parameters: "<" (type_parameter %? ",") _gt,
    /// TypeScript allows a variance modifier on the parameters of a declared
    /// type and nowhere else: `interface F<out A, in out B>`. `in` and `out`
    /// are contextual words - `interface F<out>` names its parameter `out` -
    /// so a modifier is only read when the parameter's own name follows it.
    variance_type_parameters: "<" (variance_type_parameter %? ",") _gt,
    variance_type_parameter:
        &("in" _name _name) "in" _name _name ["extends" _type] ["=" _type]
        | &("in" _name) "in" _name ["extends" _type] ["=" _type]
        | &(_name _name) _name _name ["extends" _type] ["=" _type]
        | type_parameter,
    type_parameter: ["const"] ["in"] _name ["extends" _type] ["=" _type],
    type_arguments: "<" (_type %? ",") _gt,
    _ended_type_arguments: "<" (_type %? ",") GT_END,
    _gt: ">" | GT_END | GT_JOINED,

    _type: precedence _primary_type {
        cond: postfix "extends" _type@union "?" _type ":" _type => conditional_type,
        union: left "|" => union_type,
        prefix "|" => union_type,
        inter: left "&" => intersection_type,
        prefix "&" => intersection_type,
        prefix "keyof" => index_type_query,
        prefix "readonly" => readonly_type,
        prefix "unique" => unique_type,
        postfix type_subscript => lookup_type,
        postfix "." _property_name => nested_type_identifier,
        postfix type_arguments => generic_type,
    },
    type_subscript: "[" [_type] "]",
    _primary_type:
        &([type_parameters] formal_parameters "=>") function_type
        | &(["abstract"] "new") constructor_type
        | _type_path
        | parenthesized_type
        | object_type
        | tuple_type
        | type_query
        | infer_type
        | literal_type
        | template_literal_type
        | "this"
        | "void"
        | "null"
        | "true"
        | "false"
        | _dynamic_import,
    function_type: [type_parameters] formal_parameters "=>" _return_type,
    constructor_type: ["abstract"] "new" [type_parameters] formal_parameters "=>" _type,
    parenthesized_type: "(" _type ")",
    tuple_type: "[" (_tuple_element %? ",") "]",
    _tuple_element: &(["..."] _name ["?"] ":") named_tuple_member | rest_type | _type ["?"],
    named_tuple_member: ["..."] _name ["?"] ":" _type,
    rest_type: "..." _type,
    type_query: "typeof" (("this" ("." _property_name)*) | _entity_name | _dynamic_import) [type_arguments],
    infer_type: "infer" _name,
    literal_type: STRING | NUMBER | "-" NUMBER,
    _type_path: precedence _type_name {
        postfix "." _property_name => nested_type_identifier,
        postfix type_arguments => generic_type,
    },
    _entity_name: _name ("." _property_name)*,

    object_type: "{" (_type_member [";" | "," | LINE_END])* "}",
    _type_member:
        &(["-" | "+"] _modifier* index_signature_key) index_signature
        | &(_member_key_modded ["?"] (type_parameters | formal_parameters)) method_signature
        | &("new" (type_parameters | formal_parameters)) construct_signature
        | call_signature
        | property_signature,
    index_signature: ["-" | "+"] _modifier* index_signature_key ["-" | "+"] ["?"] [type_annotation],
    index_signature_key: "[" _name (":" _type | "in" _type ["as" _type]) "]",
    method_signature: _member_key_modded ["?"] _signature,
    call_signature: [type_parameters] formal_parameters [type_annotation_return],
    construct_signature: "new" [type_parameters] formal_parameters [type_annotation],
    property_signature: _member_key_modded ["?"] [type_annotation],

    // ---- names ----

    /// A name that can be bound: identifiers and contextual keywords.
    _name:
        IDENT | "async" | "get" | "set" | "static" | "of" | "from" | "as" | "type" | "interface"
        | "namespace" | "module" | "declare" | "abstract" | "readonly" | "public" | "private"
        | "protected" | "implements" | "keyof" | "infer" | "is" | "asserts" | "unique"
        | "satisfies" | "override" | "accessor" | "global",
    /// A class expression's optional name: omits `"implements"` so
    /// `class implements Foo { ... }` parses as an anonymous class with an
    /// implements clause instead of consuming `"implements"` as the class name.
    _class_name:
        IDENT | "async" | "get" | "set" | "static" | "of" | "from" | "as" | "type" | "interface"
        | "namespace" | "module" | "declare" | "abstract" | "readonly" | "public" | "private"
        | "protected" | "keyof" | "infer" | "is" | "asserts" | "unique"
        | "satisfies" | "override" | "accessor" | "global",
    /// A type's name: not the words that start a type operator.
    _type_name:
        IDENT | "async" | "get" | "set" | "static" | "of" | "from" | "as" | "type" | "interface"
        | "namespace" | "module" | "declare" | "public" | "private" | "protected" | "implements"
        | "satisfies" | "override" | "accessor" | "global",
    /// After `.` and as a key, every word is a name.
    _property_name:
        _name | "break" | "case" | "catch" | "class" | "const" | "continue" | "debugger" | "default"
        | "delete" | "do" | "else" | "enum" | "export" | "extends" | "false" | "finally" | "for"
        | "function" | "if" | "import" | "in" | "instanceof" | "new" | "null" | "return" | "super"
        | "switch" | "this" | "throw" | "true" | "try" | "typeof" | "var" | "void" | "while"
        | "with" | "let" | "yield" | "await",
} }

/// JavaScript: [`TYPESCRIPT`]'s grammar, with JSX.
pub static JAVASCRIPT: Language = Language::new("javascript", PROGRAM, KINDS, lex_jsx, parse_program);
/// TSX: [`TYPESCRIPT`]'s grammar, with JSX.
pub static TSX: Language = Language::new("tsx", PROGRAM, KINDS, lex_jsx, parse_program);

use crate::deep::syntax::Language;

thread_local! {
    /// Whether the file being lexed reads `<` as a JSX element (JavaScript and
    /// TSX) or as the start of a type assertion (TypeScript). A `Language`
    /// carries one step function and the mode wrapper dispatches mode 0 to the
    /// grammar's single `lex`, so the dialect is a flag the language's own
    /// entry point sets for the length of one token. Mode frames read it too,
    /// which is why a substitution's `<div>` is still JSX in a `.jsx` file.
    static JSX_DIALECT: Cell<bool> = const { Cell::new(false) };
}

/// One token at the cursor, for TypeScript: `<` is always an operator.
pub fn lex_typescript(c: &mut Cursor) -> Kind {
    lex(c, false)
}

/// The grammar's step function, for the mode wrapper: the dialect the entry
/// point that called it set, and the JSX construct that is open, if any.
fn lex_dialect(c: &mut Cursor) -> Kind {
    jsx_step(c, JSX_DIALECT.with(|jsx| jsx.get()))
}

/// One token at the cursor, for JavaScript and TSX: `<` where an operand
/// starts opens a JSX element. This is the language's entry point, so it is
/// where the dialect meets the mode stack: the generated wrapper (the one
/// TypeScript uses) dispatches `${...}` to [`lex_template_code`] and the
/// bytes between substitutions to [`lex_template_text`], and the flag tells
/// both which language they are lexing.
pub fn lex_jsx(c: &mut Cursor) -> Kind {
    JSX_DIALECT.with(|jsx| jsx.set(true));
    let kind = __deep_lex_TYPESCRIPT(c);
    JSX_DIALECT.with(|jsx| jsx.set(false));
    kind
}

fn lex(c: &mut Cursor, jsx: bool) -> Kind {
    if c.pos() == 0 {
        // A new file starts outside every template and JSX construct, and
        // whatever state a parse that stopped inside one left behind is not
        // this file's.
        TEMPLATES.with(|depth| depth.set(0));
        SUBSTITUTIONS.with(|stack| stack.borrow_mut().clear());
        JSX.with(|stack| stack.borrow_mut().clear());
        SERIAL.with(|serial| serial.set(0));
    }
    match c.peek() {
        b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c' => {
            let mut line_break = false;
            c.eat_while(|byte| {
                line_break |= byte == b'\n';
                matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c')
            });
            if line_break && ends_statement(c) { LINE_END } else { WHITESPACE }
        }
        // No-break space, byte order mark, line and paragraph separators.
        0xc2 if c.peek_at(1) == 0xa0 => {
            c.bump_n(2);
            WHITESPACE
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        0xe2 if c.peek_at(1) == 0x80 && matches!(c.peek_at(2), 0xa8 | 0xa9) => {
            c.bump_n(3);
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            block_comment(c);
            COMMENT
        }
        b'#' if c.pos() == 0 && c.peek_at(1) == b'!' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'#' if is_word_start(c.peek_at(1)) => {
            c.bump();
            c.eat_while(is_word_byte);
            PRIVATE
        }
        b'"' | b'\'' => {
            let quote = c.peek();
            c.bump();
            if c.quoted(quote, true) { STRING } else { BAD_LITERAL }
        }
        b'`' => template_start(c),
        b'/' if !ends_operand(c.previous()) => {
            if regex(c) { REGEX } else { BAD_LITERAL }
        }
        b'<' if jsx && !ends_operand(c.previous()) && c.previous() != KW_FUNCTION && (is_word_start(c.peek_at(1)) || c.peek_at(1) == b'>') && !generic_arrow(c.rest()) => {
            jsx_open(c)
        }
        b'0'..=b'9' => number(c),
        b'.' if c.peek_at(1).is_ascii_digit() => number(c),
        byte if is_word_start(byte) => word(c),
        b'\\' if c.peek_at(1) == b'u' => word(c),
        _ => operator(c),
    }
}

/// After a line break: whether it ends the statement, as automatic semicolon
/// insertion has it for the restricted productions (`return` and a value on
/// the next line are two statements), and as TypeScript has it for a type
/// followed by a line that starts with `[` (an interface's next member) or
/// `extends` (a member named `extends`, not a conditional type).
fn ends_statement(c: &Cursor) -> bool {
    let previous = c.previous();
    if matches!(previous, KW_BREAK | KW_CONTINUE | KW_RETURN | KW_YIELD) {
        return true;
    }
    ends_operand(previous)
        && (c.peek() == b'[' || c.starts_with(b"++") || c.starts_with(b"--") || (c.starts_with(b"extends") && !is_word_byte(c.peek_at(7))))
}

/// Whether a token of this kind can end an operand, so that a `/` after it
/// divides and a `<` after it compares.
fn ends_operand(kind: Kind) -> bool {
    matches!(kind, IDENT | PRIVATE | NUMBER | STRING | TEMPLATE_END | REGEX | BAD_LITERAL | JSX_TAG_END | JSX_SELF_CLOSING | JSX_FRAGMENT_CLOSE | JSX_EXPR_CLOSE | RPAREN | RBRACKET | RBRACE | KW_THIS | KW_SUPER | KW_TRUE | KW_FALSE | KW_NULL | INCREMENT | DECREMENT)
        || (KW_ASYNC..=KW_GLOBAL).contains(&kind)
}

#[inline]
fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' || byte >= 0x80
}

#[inline]
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

/// `/* ... */`. An unclosed one runs to the end of the file.
fn block_comment(c: &mut Cursor) {
    c.bump_n(2);
    while !c.at_end() && !c.starts_with(b"*/") {
        c.bump();
    }
    c.bump_n(2);
}

fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let mut length = 0;
    loop {
        let taken = c.eat_while(is_word_byte);
        length += taken;
        // `abc`: an escape in a name.
        if c.peek() == b'\\' && c.peek_at(1) == b'u' {
            c.bump_n(2);
            length += 2;
        } else {
            break;
        }
    }
    keyword(&start[..length])
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"break" => KW_BREAK,
        b"case" => KW_CASE,
        b"catch" => KW_CATCH,
        b"class" => KW_CLASS,
        b"const" => KW_CONST,
        b"continue" => KW_CONTINUE,
        b"debugger" => KW_DEBUGGER,
        b"default" => KW_DEFAULT,
        b"delete" => KW_DELETE,
        b"do" => KW_DO,
        b"else" => KW_ELSE,
        b"enum" => KW_ENUM,
        b"export" => KW_EXPORT,
        b"extends" => KW_EXTENDS,
        b"false" => KW_FALSE,
        b"finally" => KW_FINALLY,
        b"for" => KW_FOR,
        b"function" => KW_FUNCTION,
        b"if" => KW_IF,
        b"import" => KW_IMPORT,
        b"in" => KW_IN,
        b"instanceof" => KW_INSTANCEOF,
        b"new" => KW_NEW,
        b"null" => KW_NULL,
        b"return" => KW_RETURN,
        b"super" => KW_SUPER,
        b"switch" => KW_SWITCH,
        b"this" => KW_THIS,
        b"throw" => KW_THROW,
        b"true" => KW_TRUE,
        b"try" => KW_TRY,
        b"typeof" => KW_TYPEOF,
        b"var" => KW_VAR,
        b"void" => KW_VOID,
        b"while" => KW_WHILE,
        b"with" => KW_WITH,
        b"let" => KW_LET,
        b"yield" => KW_YIELD,
        b"await" => KW_AWAIT,
        b"async" => KW_ASYNC,
        b"get" => KW_GET,
        b"set" => KW_SET,
        b"static" => KW_STATIC,
        b"of" => KW_OF,
        b"from" => KW_FROM,
        b"as" => KW_AS,
        b"type" => KW_TYPE,
        b"interface" => KW_INTERFACE,
        b"namespace" => KW_NAMESPACE,
        b"module" => KW_MODULE,
        b"declare" => KW_DECLARE,
        b"abstract" => KW_ABSTRACT,
        b"readonly" => KW_READONLY,
        b"public" => KW_PUBLIC,
        b"private" => KW_PRIVATE,
        b"protected" => KW_PROTECTED,
        b"implements" => KW_IMPLEMENTS,
        b"keyof" => KW_KEYOF,
        b"infer" => KW_INFER,
        b"is" => KW_IS,
        b"asserts" => KW_ASSERTS,
        b"unique" => KW_UNIQUE,
        b"satisfies" => KW_SATISFIES,
        b"override" => KW_OVERRIDE,
        b"accessor" => KW_ACCESSOR,
        b"global" => KW_GLOBAL,
        _ => IDENT,
    }
}

/// Decimal, hex, octal and binary numbers, with `_` separators, fractions,
/// exponents and the BigInt `n`.
fn number(c: &mut Cursor) -> Kind {
    if c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
        c.bump_n(2);
        c.eat_while(|byte| byte.is_ascii_hexdigit() || byte == b'_');
        c.eat(b'n');
        return NUMBER;
    }
    c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    if c.peek() == b'.' {
        c.bump();
        c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    }
    if matches!(c.peek(), b'e' | b'E') && (c.peek_at(1).is_ascii_digit() || (matches!(c.peek_at(1), b'+' | b'-') && c.peek_at(2).is_ascii_digit())) {
        c.bump_n(2);
        c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    }
    c.eat(b'n');
    NUMBER
}

thread_local! {
    /// How many template literals the `TEMPLATE_BODY` frame is inside,
    /// innermost last: a substitution's frame belongs to the template that
    /// opened it, so a broken inner template abandons only its own.
    static TEMPLATES: Cell<usize> = const { Cell::new(0) };
    /// One frame per open substitution: the brackets opened inside it and the
    /// template that opened it. Pushed when the lexer emits
    /// `TEMPLATE_SUBSTITUTION_OPEN` and popped on the matching close, so
    /// `${ {'a': 1}['a'] }` closes at its own brace.
    static SUBSTITUTIONS: RefCell<Vec<Substitution>> = const { RefCell::new(Vec::new()) };
    /// One frame per JSX construct that is open, innermost last: the element
    /// (its tag, its children, or its closing tag) or an expression `{...}`.
    /// Pushed at `<`, `<>` and `{`, popped where the construct ends. The frame
    /// is what makes `<div>{<span/>}</div>` work: while an expression frame is
    /// on top, the step is ordinary code again, and an element opened in it
    /// pushes its frames above it.
    static JSX: RefCell<Vec<JsxFrame>> = const { RefCell::new(Vec::new()) };
    /// The order in which the open constructs were entered, so the `}` that
    /// two of them could close goes to the inner one: a substitution opened in
    /// a JSX expression closes before the expression does, and the reverse
    /// after the template's body. One counter for both stacks.
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

fn next_serial() -> u64 {
    SERIAL.with(|serial| {
        let next = serial.get() + 1;
        serial.set(next);
        next
    })
}

/// What the innermost open JSX construct expects next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JsxState {
    /// An opening tag: its name, attributes and `>` or `/>`.
    Tag,
    /// `</name>`: the name and the `>` that pops the element.
    ClosingTag,
    /// Between an element's tags: text, `{...}` or a nested element.
    Children,
    /// A `{...}` part: ordinary code up to the brace that matches it.
    Expression,
}

/// One open JSX construct.
#[derive(Clone, Copy)]
struct JsxFrame {
    state: JsxState,
    /// Openers minus closers inside an `Expression` frame, so its own `}`
    /// closes it and a dict's or a block's brace does not.
    depth: u32,
    /// Open type-argument lists in a tag: `<Select<T | false> />` has one, and
    /// the `>` that closes it is not the tag's own end.
    angles: u32,
    /// When the construct was entered, against a substitution's stamp.
    serial: u64,
}

/// The state of the innermost open JSX construct, or `None` in ordinary code.
fn jsx_state() -> Option<JsxState> {
    JSX.with(|stack| stack.borrow().last().map(|frame| frame.state))
}

fn jsx_push(state: JsxState) {
    JSX.with(|stack| stack.borrow_mut().push(JsxFrame { state, depth: 0, angles: 0, serial: next_serial() }));
}

/// The innermost frame's open type-argument lists, and the stamp of the frame
/// the count belongs to: the callee may push a frame of its own.
fn jsx_angles() -> (u32, usize) {
    JSX.with(|stack| {
        let stack = stack.borrow();
        (stack.last().map_or(0, |frame| frame.angles), stack.len().saturating_sub(1))
    })
}

/// The innermost frame's stamp, for deciding which open construct a `}` closes.
fn jsx_serial() -> Option<u64> {
    JSX.with(|stack| stack.borrow().last().map(|frame| frame.serial))
}

fn jsx_pop() {
    JSX.with(|stack| {
        stack.borrow_mut().pop();
    });
}

/// The innermost frame's state, which a tag's `>` or `/>` changes.
fn jsx_set(state: JsxState) {
    JSX.with(|stack| {
        if let Some(frame) = stack.borrow_mut().last_mut() {
            frame.state = state;
        }
    });
}

/// Change the innermost frame at `index`, which is the one that was on top
/// before the step: the step may have pushed a frame above it.
fn jsx_update(index: usize, change: impl FnOnce(&mut JsxFrame)) {
    JSX.with(|stack| {
        if let Some(frame) = stack.borrow_mut().get_mut(index) {
            change(frame);
        }
    });
}

/// What one open substitution holds.
#[derive(Clone, Copy)]
struct Substitution {
    /// Openers minus closers inside the substitution.
    depth: u32,
    /// The template the substitution was opened in, as the nesting count. A
    /// broken template abandons every substitution opened in it.
    template: usize,
    /// When the substitution was entered, against a JSX frame's stamp.
    serial: u64,
}

/// The backtick: the bytes after it are text until a substitution's `${` or
/// the closing backtick, so this pushes `TEMPLATE_BODY` through its switch.
fn template_start(c: &mut Cursor) -> Kind {
    c.bump();
    TEMPLATES.with(|depth| depth.set(depth.get() + 1));
    TEMPLATE_START
}

fn pop_template() {
    TEMPLATES.with(|depth| depth.set(depth.get().saturating_sub(1)));
}

fn open_substitution() {
    let template = TEMPLATES.with(|depth| depth.get());
    SUBSTITUTIONS.with(|stack| stack.borrow_mut().push(Substitution { depth: 0, template, serial: next_serial() }));
}

fn close_substitution() {
    SUBSTITUTIONS.with(|stack| {
        stack.borrow_mut().pop();
    });
}

/// A substitution that cannot close ends its whole template: every
/// substitution opened there loses its frame and the template loses its
/// place. The mode stack then pops through `TEMPLATE_BODY` on the one bad
/// token.
fn abandon_template() {
    let template = TEMPLATES.with(|depth| depth.get());
    SUBSTITUTIONS.with(|stack| {
        let mut stack = stack.borrow_mut();
        while stack.last().is_some_and(|frame| frame.template == template) {
            stack.pop();
        }
    });
    pop_template();
}

/// Change the innermost substitution's frame; a no-op when none is open.
fn with_substitution(change: impl FnOnce(&mut Substitution)) {
    SUBSTITUTIONS.with(|stack| {
        if let Some(frame) = stack.borrow_mut().last_mut() {
            change(frame);
        }
    });
}

/// The `TEMPLATE_BODY` mode's step: text between substitutions, one `${` that
/// opens a substitution, or the closing backtick. A template that runs out of
/// file ends badly, so its frames unwind and the parse still produces a tree.
pub fn lex_template_text(c: &mut Cursor) -> Kind {
    if c.at_end() {
        abandon_template();
        return TEMPLATE_BAD;
    }
    match c.peek() {
        b'`' => {
            c.bump();
            pop_template();
            return TEMPLATE_END;
        }
        b'$' if c.peek_at(1) == b'{' => {
            c.bump_n(2);
            // The substitution's expression is code: the mode stack returns to
            // code here and `lex_template_code` closes it at the brace that
            // matches this one.
            open_substitution();
            return TEMPLATE_SUBSTITUTION_OPEN;
        }
        _ => {}
    }
    // Text up to a substitution or the closing backtick. A template literal is
    // one token's worth of bytes whatever lines it spans, so no byte in it ends
    // a statement.
    loop {
        match c.peek() {
            b'`' => break,
            b'\\' => c.bump_n(2),
            b'$' if c.peek_at(1) == b'{' => break,
            0 if c.at_end() => break,
            _ => c.bump(),
        }
    }
    TEMPLATE_TEXT
}

/// The `TEMPLATE_CODE` mode's step: ordinary code, with the one token that
/// only exists inside a substitution. At the substitution's own depth a `}`
/// closes it; deeper, `}` is a dict's or a block's brace and `lex` hands it
/// back as `RBRACE`. A template started here pushes its own frames above this
/// one, so `` `${`inner ${g(y)}`}` `` closes each at its own brace.
pub fn lex_template_code(c: &mut Cursor) -> Kind {
    let Some(frame) = SUBSTITUTIONS.with(|stack| stack.borrow().last().copied()) else {
        // No substitution is open, so this frame and the mode stack disagree:
        // lexing code cannot lose a token, and the parser still gets a tree.
        return jsx_step(c, JSX_DIALECT.with(|jsx| jsx.get()));
    };
    if c.at_end() {
        abandon_template();
        return TEMPLATE_BAD;
    }
    if frame.depth == 0 && c.peek() == b'}' && jsx_serial().map_or(true, |serial| serial < frame.serial) {
        c.bump();
        close_substitution();
        return TEMPLATE_SUBSTITUTION_CLOSE;
    }
    let kind = jsx_step(c, JSX_DIALECT.with(|jsx| jsx.get()));
    match kind {
        LPAREN | LBRACKET | LBRACE => with_substitution(|frame| frame.depth += 1),
        RPAREN | RBRACKET | RBRACE => with_substitution(|frame| frame.depth = frame.depth.saturating_sub(1)),
        _ => {}
    }
    kind
}

/// One token in code that may be JSX: the `<` that opens an element or a
/// fragment is a token of its own, and the frames above say what follows.
fn jsx_open(c: &mut Cursor) -> Kind {
    if c.peek_at(1) == b'>' {
        c.bump_n(2);
        jsx_push(JsxState::Children);
        JSX_FRAGMENT_OPEN
    } else {
        c.bump();
        jsx_push(JsxState::Tag);
        JSX_TAG_OPEN
    }
}

/// The step when a JSX construct is open. While an `Expression` frame is on
/// top the bytes are ordinary code again, with the `}` that matches its brace
/// as the one token only this state has; a tag and its children read their own
/// bytes. Outside every construct it is `lex`, so a mode frame that asks for
/// code in the middle of a JSX expression still gets code.
fn jsx_step(c: &mut Cursor, jsx: bool) -> Kind {
    if c.pos() == 0 {
        JSX.with(|stack| stack.borrow_mut().clear());
        SERIAL.with(|serial| serial.set(0));
    }
    match jsx_state() {
        Some(JsxState::Tag) | Some(JsxState::ClosingTag) => lex_jsx_tag(c),
        Some(JsxState::Children) => lex_jsx_children(c),
        Some(JsxState::Expression) => lex_jsx_expression(c, jsx),
        None => lex(c, jsx),
    }
}

/// A tag: its name and attributes on the way in, just a name on the way out.
/// `>` moves an opening tag to its children and pops a closing tag; `/>` pops
/// the element. A `{` opens an expression and pushes it above the tag.
fn lex_jsx_tag(c: &mut Cursor) -> Kind {
    let closing = jsx_state() == Some(JsxState::ClosingTag);
    let (angles, index) = jsx_angles();
    if angles > 0 {
        // Inside `<Select<T | false>`, the bytes are a TypeScript type: lex
        // them as code, and count the angle brackets so the `>` that closes
        // the list is not read as the tag's own end.
        let kind = lex(c, false);
        match kind {
            LT => jsx_update(index, |frame| frame.angles += 1),
            GT | GT_END | GT_JOINED => jsx_update(index, |frame| frame.angles = frame.angles.saturating_sub(1)),
            LINE_END => return WHITESPACE,
            _ => {}
        }
        return kind;
    }
    match c.peek() {
        b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c'));
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            jsx_pop();
            JSX_SELF_CLOSING
        }
        b'>' => {
            c.bump();
            if closing {
                jsx_pop();
            } else {
                jsx_set(JsxState::Children);
            }
            JSX_TAG_END
        }
        b'"' | b'\'' => {
            jsx_string(c);
            JSX_STRING
        }
        b'{' => {
            c.bump();
            jsx_push(JsxState::Expression);
            JSX_EXPR_OPEN
        }
        b'=' => {
            c.bump();
            ASSIGN
        }
        b'.' => {
            c.bump();
            DOT
        }
        b':' => {
            c.bump();
            COLON
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            block_comment(c);
            COMMENT
        }
        b'/' => {
            c.bump();
            SLASH
        }
        b'<' => {
            // After the tag's name a `<` opens a type-argument list.
            c.bump();
            jsx_update(index, |frame| frame.angles = 1);
            LT
        }
        b if is_word_start(b) => {
            c.bump();
            c.eat_while(jsx_name_byte);
            JSX_IDENT
        }
        _ => {
            c.bump_char();
            UNKNOWN
        }
    }
}

/// A quoted attribute value: the bytes up to the matching quote, newlines
/// allowed and backslashes not special. Entities are not decoded, as JSX
/// leaves them to the reader.
fn jsx_string(c: &mut Cursor) {
    let quote = c.peek();
    c.bump();
    while !c.at_end() && c.peek() != quote {
        c.bump();
    }
    c.bump();
}

/// A tag or attribute name segment. `-` is part of it, so `data-id` is one
/// name; `.` and `:` stay separate tokens so the grammar can name a member or a
/// namespace.
fn jsx_name_byte(byte: u8) -> bool {
    is_word_byte(byte) || byte == b'-'
}

/// Between an element's tags: text, a `{...}` expression, a nested element, or
/// the tags that close this element. Text runs to the next `<` or `{` and is
/// one token, entities undecoded; no byte in it ends a statement.
fn lex_jsx_children(c: &mut Cursor) -> Kind {
    match c.peek() {
        b'{' => {
            c.bump();
            jsx_push(JsxState::Expression);
            JSX_EXPR_OPEN
        }
        b'<' => match (c.peek_at(1), c.peek_at(2)) {
            (b'>', _) => {
                c.bump_n(2);
                jsx_push(JsxState::Children);
                JSX_FRAGMENT_OPEN
            }
            (b'/', b'>') => {
                c.bump_n(3);
                jsx_pop();
                JSX_FRAGMENT_CLOSE
            }
            (b'/', _) => {
                c.bump_n(2);
                jsx_set(JsxState::ClosingTag);
                JSX_TAG_CLOSE_OPEN
            }
            _ => {
                c.bump();
                jsx_push(JsxState::Tag);
                JSX_TAG_OPEN
            }
        },
        _ => {
            while !c.at_end() && !matches!(c.peek(), b'<' | b'{') {
                c.bump_char();
            }
            JSX_TEXT
        }
    }
}

/// The step inside an attribute value, a spread or a child `{...}`: ordinary
/// code, with the one token that only this state has. At the frame's own depth
/// a `}` closes it; deeper, `}` is a dict's or a block's brace and `lex` hands
/// it back as `RBRACE`. A template started here pushes its own mode frames
/// above it, so the parser-driven modes and the JSX frames interleave.
fn lex_jsx_expression(c: &mut Cursor, jsx: bool) -> Kind {
    let Some(index) = JSX.with(|stack| stack.borrow().len().checked_sub(1)) else {
        return lex(c, jsx);
    };
    let depth = JSX.with(|stack| stack.borrow().get(index).map_or(0, |frame| frame.depth));
    if c.at_end() {
        jsx_pop();
        return BAD_LITERAL;
    }
    if depth == 0 && c.peek() == b'}' {
        c.bump();
        jsx_pop();
        return JSX_EXPR_CLOSE;
    }
    let kind = lex(c, jsx);
    match kind {
        LPAREN | LBRACKET | LBRACE => jsx_update(index, |frame| frame.depth += 1),
        RPAREN | RBRACKET | RBRACE => jsx_update(index, |frame| frame.depth = frame.depth.saturating_sub(1)),
        _ => {}
    }
    kind
}

/// A regular expression from its `/`: false if the line ends first.
fn regex(c: &mut Cursor) -> bool {
    c.bump();
    let mut class = false;
    loop {
        match c.peek() {
            0 if c.at_end() => return false,
            b'\n' | b'\r' => return false,
            b'\\' => c.bump_n(2),
            b'[' => {
                class = true;
                c.bump();
            }
            b']' => {
                class = false;
                c.bump();
            }
            b'/' if !class => {
                c.bump();
                c.eat_while(is_word_byte);
                return true;
            }
            _ => c.bump(),
        }
    }
}

/// `<T,>(` or `<T extends U>(`: a generic arrow function in TSX, not a tag.
fn generic_arrow(rest: &[u8]) -> bool {
    let mut at = 1;
    while at < rest.len() && is_word_byte(rest[at]) {
        at += 1;
    }
    while at < rest.len() && rest[at] == b' ' {
        at += 1;
    }
    rest.get(at) == Some(&b',') || rest[at.min(rest.len())..].starts_with(b"extends ")
}

fn operator(c: &mut Cursor) -> Kind {
    let (a, b, d) = (c.peek(), c.peek_at(1), c.peek_at(2));
    let (kind, width) = match (a, b, d) {
        (b'(', _, _) => (LPAREN, 1),
        (b')', _, _) => (RPAREN, 1),
        (b'[', _, _) => (LBRACKET, 1),
        (b']', _, _) => (RBRACKET, 1),
        (b'{', _, _) => (LBRACE, 1),
        (b'}', _, _) => (RBRACE, 1),
        (b';', _, _) => (SEMI, 1),
        (b',', _, _) => (COMMA, 1),
        (b'.', b'.', b'.') => (ELLIPSIS, 3),
        (b'.', _, _) => (DOT, 1),
        (b'?', b'.', _) if !d.is_ascii_digit() => (OPTIONAL_CHAIN, 2),
        (b'?', b'?', b'=') => (NULLISH_EQ, 3),
        (b'?', b'?', _) => (NULLISH, 2),
        (b'?', _, _) => (QUESTION, 1),
        (b':', _, _) => (COLON, 1),
        (b'@', _, _) => (AT, 1),
        (b'=', b'>', _) => (ARROW, 2),
        (b'=', b'=', b'=') => (STRICT_EQ, 3),
        (b'=', b'=', _) => (EQ, 2),
        (b'=', _, _) => (ASSIGN, 1),
        (b'!', b'=', b'=') => (STRICT_NE, 3),
        (b'!', b'=', _) => (NE, 2),
        (b'!', _, _) => (BANG, 1),
        (b'<', b'<', b'=') => (SHL_EQ, 3),
        (b'<', b'<', _) => (SHL, 2),
        (b'<', b'=', _) => (LE, 2),
        (b'<', _, _) => (LT, 1),
        (b'>', b'>', _) => (GT_JOINED, 1),
        (b'>', b'=', _) => (GE, 2),
        (b'>', _, _) => (greater(c), 1),
        (b'~', _, _) => (TILDE, 1),
        (b'+', b'+', _) => (INCREMENT, 2),
        (b'+', b'=', _) => (PLUS_EQ, 2),
        (b'+', _, _) => (PLUS, 1),
        (b'-', b'-', _) => (DECREMENT, 2),
        (b'-', b'=', _) => (MINUS_EQ, 2),
        (b'-', _, _) => (MINUS, 1),
        (b'*', b'*', b'=') => (STARSTAR_EQ, 3),
        (b'*', b'*', _) => (STARSTAR, 2),
        (b'*', b'=', _) => (STAR_EQ, 2),
        (b'*', _, _) => (STAR, 1),
        (b'/', b'=', _) => (SLASH_EQ, 2),
        (b'/', _, _) => (SLASH, 1),
        (b'%', b'=', _) => (PERCENT_EQ, 2),
        (b'%', _, _) => (PERCENT, 1),
        (b'&', b'&', b'=') => (ANDAND_EQ, 3),
        (b'&', b'&', _) => (ANDAND, 2),
        (b'&', b'=', _) => (AMP_EQ, 2),
        (b'&', _, _) => (AMP, 1),
        (b'|', b'|', b'=') => (OROR_EQ, 3),
        (b'|', b'|', _) => (OROR, 2),
        (b'|', b'=', _) => (PIPE_EQ, 2),
        (b'|', _, _) => (PIPE, 1),
        (b'^', b'=', _) => (CARET_EQ, 2),
        (b'^', _, _) => (CARET, 1),
        _ => {
            c.bump_char();
            return UNKNOWN;
        }
    };
    c.bump_n(width);
    kind
}


/// The kind of a `>` that no `>` or `=` follows: `GT_END` when the next
/// significant byte cannot start an expression operand, so `fn<T>)`, `fn<T>.x`,
/// `fn<T>;`, etc. can be recognized as instantiation expressions even across
/// delimiter-firewall boundaries.
fn greater(c: &Cursor) -> Kind {
    let rest = code_after(c, 1);
    match rest.first().copied().unwrap_or(0) {
        b')' | b',' | b';' | b']' | b'}' | b':' | 0 => GT_END,
        b'.' if !rest.get(1).is_some_and(u8::is_ascii_digit) => GT_END,
        b'?' if rest.get(1) == Some(&b'.') && !rest.get(2).is_some_and(u8::is_ascii_digit) => GT_END,
        _ => GT,
    }
}

/// The source after `ahead`, from the first byte that is code (skipping ASCII
/// whitespace and line/block comments).
fn code_after<'s>(c: &Cursor<'s>, ahead: usize) -> &'s [u8] {
    let mut rest = c.rest().get(ahead..).unwrap_or(&[]).trim_ascii_start();
    loop {
        let close: &[u8] = match rest {
            [b'/', b'/', ..] => b"\n",
            [b'/', b'*', ..] => b"*/",
            _ => return rest,
        };
        let end = rest[2..].windows(close.len()).position(|bytes| bytes == close);
        rest = end.map_or(&[][..], |end| &rest[2 + end + close.len()..]).trim_ascii_start();
    }
}
