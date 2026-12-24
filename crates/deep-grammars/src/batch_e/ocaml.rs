//! OCaml: structure items (modules, types, `let` bindings, `external`,
//! exceptions, classes), expressions with one precedence table, patterns and
//! types with a table each, and the lexer for its comments, strings, character
//! literals, type variables and numeric forms.
//!
//! The shape is Tree-sitter's OCaml where that costs nothing; the tree is not
//! the same tree.
//!
//! # What is modelled
//!
//! - **Structure items.** `open`, `include`, `module`/`module type` with a
//!   `struct ... end` or `sig ... end`, `type` with records, variants and `and`
//!   groups, `external`, `exception`, `class ... object ... end`, `let` (with
//!   or without `rec`), and `val` - an interface is a signature, and its
//!   specifications sit at the top level of an `.mli` with no `sig` wrapper.
//! - **Expressions.** One precedence table from `:=` down to application;
//!   `let ... in`, `if`/`then`/`else`, `match`/`with`, `function`, `fun`,
//!   `try`/`with`, `while`/`do`/`done`, `for ... to ... do ... done`,
//!   `begin ... end`, `;` sequences, literals, lists, arrays, records.
//! - **Juxtaposition.** Application is a row of the precedence table whose
//!   "operator" is a simple atom. That is what makes `f x.y` parse as
//!   `f (x.y)` and not `(f x).y`: the right operand of that row is parsed at a
//!   tighter level, where the projection row still applies.
//! - **Patterns and types** have their own tables, so `Some x :: rest` and
//!   `int -> string list` come out as trees rather than flat token runs.
//!
//! # What is missing, named here rather than accepted silently
//!
//! - **`let` inside an expression is not a statement prefix.** `let x = 1 in
//!   ...` is an atom; a bare `let x = 1` after another expression on the same
//!   line is not, so `e; let x = 1 in ...` is only accepted inside `begin`,
//!   parentheses or a `let` body. OCaml's own rules are the same.
//! - **A class body and a class type share one form.** Both are `object ...
//!   end`; whether a `method` may lack its body is not checked.
//! - **Labels and optional arguments** (`~f`, `?f`) are `~`/`?` plus a name,
//!   not one token, so `~f:(fun x -> x)` is an application of three atoms.
//! - **`match` arms are not or-patterns.** `| A | B -> e` reads as two arms,
//!   the first of which has an empty body; the `|` separator is the arm
//!   delimiter.
//! - **Extension nodes** (`[%expr ...]`) and attributes (`[@warning ...]`) are
//!   not modelled.

use super::super::batch_d::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { OCAML {
    name = "ocaml";
    lex = lex;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        ARRAY_OPEN = "[|" open arrays,
        ARRAY_CLOSE = "|]" close arrays,

        IDENT = "identifier",
        UIDENT = "value_name",
        TYPE_VAR = "type_variable",
        POLY_VARIANT = "polymorphic_variant",
        NUMBER = "number",
        STRING = "string",
        CHAR = "char",
        BAD_LITERAL = "bad_literal" bad,
        // `[@...]`, `[@@...]`, `[@@@...]`, `[%%...]` and the `%name` of
        // `let%lwt`: annotations and item-level extensions no reader here
        // interprets, so the parser never sees them.
        ATTRIBUTE = "attribute" trivia,
        // `[%name payload]`, which stands where an expression, pattern or type would.
        EXTENSION = "extension",

        KW_AND = "and",
        KW_AS = "as",
        KW_ASSERT = "assert",
        KW_BEGIN = "begin",
        KW_CLASS = "class",
        KW_CONSTRAINT = "constraint",
        KW_DO = "do",
        KW_DONE = "done",
        KW_DOWNTO = "downto",
        KW_ELSE = "else",
        KW_END = "end",
        KW_EXCEPTION = "exception",
        KW_EXTERNAL = "external",
        KW_FALSE = "false",
        KW_FOR = "for",
        KW_FUN = "fun",
        KW_FUNCTION = "function",
        KW_FUNCTOR = "functor",
        KW_IF = "if",
        KW_IN = "in",
        KW_INCLUDE = "include",
        KW_INHERIT = "inherit",
        KW_INITIALIZER = "initializer",
        KW_LAZY = "lazy",
        KW_LET = "let",
        KW_LAND = "land",
        KW_LOR = "lor",
        KW_LXOR = "lxor",
        KW_LSL = "lsl",
        KW_LSR = "lsr",
        KW_ASR = "asr",
        KW_MATCH = "match",
        KW_METHOD = "method",
        KW_MOD = "mod",
        KW_MODULE = "module",
        KW_MUTABLE = "mutable",
        KW_NEW = "new",
        KW_NONREC = "nonrec",
        KW_NOT = "not",
        KW_OBJECT = "object",
        KW_OF = "of",
        KW_OPEN = "open",
        KW_OR = "or",
        KW_PRIVATE = "private",
        KW_REC = "rec",
        KW_SIG = "sig",
        KW_STRUCT = "struct",
        KW_THEN = "then",
        KW_TO = "to",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_TYPE = "type",
        KW_VAL = "val",
        KW_VIRTUAL = "virtual",
        KW_WHEN = "when",
        KW_WHILE = "while",
        KW_WITH = "with",

        SEMI = ";",
        SEMISEMI = ";;",
        COMMA = ",",
        DOT = ".",
        COLON = ":",
        COLON_EQ = ":=",
        COLONCOLON = "::",
        ARROW = "->",
        LARROW = "<-",
        BAR = "|",
        OROR = "||",
        AMP = "&",
        ANDAND = "&&",
        EQ = "=",
        NE = "<>",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        EQEQ = "==",
        BANGEQ = "!=",
        PLUS = "+",
        PLUSDOT = "+.",
        MINUS = "-",
        MINUSDOT = "-.",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AT = "@",
        CARET = "^",
        BANG = "!",
        QUESTION = "?",
        TILDE = "~",
        HASH = "#",
        UNDERSCORE = "_",
        BACKTICK = "`",
        STARSTAR = "**",
        DOTDOT = "..",
        COLON_GT = ":>",
        PLUSEQ = "+=",
        // Operator runs by the class their first byte gives them.
        PREFIX_OP = "prefix_operator",
        POWER_OP = "power_operator",
        MUL_OP = "multiplicative_operator",
        ADD_OP = "additive_operator",
        CONCAT_OP = "concat_operator",
        COMPARE_OP = "infix_operator",
        // `~name:` and `?name:`, one token as in OCaml's own lexer.
        LABEL = "label",
        OPTLABEL = "optional_label",
    }

    program: _structure_item*,

    _structure_item:
        &(_expression) expression_statement
        | let_definition
        | open_statement
        | include_statement
        | module_definition
        | module_type_definition
        | type_definition
        | exception_definition
        | external_definition
        | class_definition
        | val_specification
        | ";;",

    // ---- structure ----

    open_statement: "open" ["!"] module_expression,
    include_statement: "include" module_expression,
    module_path: UIDENT ("." UIDENT)*,

    // `=` is optional so an interface's `module X : S` reads as the same item.
    module_definition: "module" ["rec"] _module_binding ("and" _module_binding)*,
    _module_binding: (UIDENT | "_") module_parameter* [":" module_expression] ["=" module_expression],
    // `(X : S)`, or `()` for a generative functor.
    module_parameter: "(" [(UIDENT | "_") ":" module_expression] ")",
    // Module expressions and module types share one form: the reader needs
    // only the names, and `S with type t = u` and `F (X)` read alike in both.
    module_expression: _module_atom module_argument* [module_constraints],
    _module_atom:
        structure
        | signature
        | module_path
        | module_type_of
        | functor_expression
        | module_argument
        | EXTENSION,
    // `F (X)`, `F (struct ... end)`, `(val m : S)`, `(X : S)`, `F ()`.
    module_argument: "(" [("val" _expression | module_expression) [(":" | ":>") module_expression]] ")",
    module_type_of: "module" "type" "of" module_expression,
    functor_expression: "functor" module_parameter+ "->" module_expression,
    module_constraints: "with" module_constraint ("and" module_constraint)*,
    module_constraint:
        "type" [_type_params] (IDENT | type_path) ("=" | ":=") _type_body
        | "module" module_path ("=" | ":=") module_expression,
    structure: "struct" _structure_item* "end",
    module_type_definition: "module" "type" UIDENT ["=" module_expression],
    signature: "sig" _structure_item* "end",
    val_specification: "val" _value_name ":" _type,
    _value_name: IDENT | operator_name,

    type_definition: "type" ["nonrec"] type_declarator ("and" type_declarator)*,
    // `type t = M.t = A | B`, `type t = ..`, `type M.t += A`, `type t = private int`.
    type_declarator: [_type_params] (IDENT | type_path) [("=" | "+=") _type_body ["=" _type_body]] type_constraint*,
    _type_params: type_parameter | type_parameters,
    type_parameters: "(" type_parameter ("," type_parameter)* ")",
    // `'a`, `+'a`, `!-'a`, `_`.
    type_parameter: ["+" | "-" | "!" | PREFIX_OP | ADD_OP] (TYPE_VAR | "_"),
    _type_body: ["private"] (".." | [BAR] _type),
    type_constraint: "constraint" _type "=" _type,
    record_type: "{" [_field_declaration %? ";"] "}",
    _field_declaration: ["mutable"] IDENT ":" _type,

    exception_definition: "exception" UIDENT [("of" | ":") _type | "=" module_path],
    external_definition: "external" _value_name ":" _type "=" STRING STRING*,

    // `class c x = object ... end`, `class c = d ()`, and in an interface
    // `class c : t -> object ... end`.
    class_definition: "class" (class_type_definition | _class_binding ("and" _class_binding)*),
    class_type_definition: "type" _class_type_binding ("and" _class_type_binding)*,
    _class_type_binding: ["virtual"] [class_parameters] IDENT "=" _type,
    _class_binding: ["virtual"] [class_parameters] IDENT [binding] [":" _type] ["=" _expression],
    class_parameters: "[" type_parameter ("," type_parameter)* "]",
    // The body of a class and of a class type.
    class_expression: "object" [self_pattern] _class_member* "end",
    self_pattern: "(" _pattern [":" _type] ")",
    _class_member:
        method_definition
        | initializer_member
        | value_member
        | inherit_member
        | type_constraint,
    // A class type and a virtual method state a type and no body.
    method_definition: "method" ["!"] ("private" | "virtual")* IDENT [binding] [":" _type] ["=" sequence],
    initializer_member: "initializer" sequence,
    value_member: "val" ["!"] ("mutable" | "virtual")* IDENT [":" _type] ["=" sequence],
    inherit_member: "inherit" ["!"] _expression ["as" IDENT],

    let_definition: "let" ["rec"] _let_binding ["=" sequence] ("and" _let_binding "=" sequence)*,
    // `let f : type a. a t -> a = ...` names its locally abstract types.
    _let_binding: binding [":" [locally_abstract_types] _type],
    locally_abstract_types: "type" IDENT+ ".",
    // `let f x y`, `let a, b`, `let x :: rest`, `let (a, b) as p`.
    binding: _pattern_atom+ [("," | "::" | "|" | "as") _pattern],

    expression_statement: _expression [";;"],

    // ---- expressions ----

    _expression: precedence _operand {
        assign: right ":=" | "<-" => assignment_expression,
        tuple: left "," => tuple_expression,
        word_or: right "or" | "||" => binary_expression,
        word_and: right "&" | "&&" => binary_expression,
        compare: left "=" | "<>" | "<" | ">" | "<=" | ">=" | "==" | "!=" | COMPARE_OP => comparison_expression,
        concat: right "@" | "^" | CONCAT_OP => binary_expression,
        cons: right "::" => cons_expression,
        add: left "+" | "+." | "-" | "-." | "+=" | ADD_OP => binary_expression,
        mul: left "*" | "/" | "%" | "mod" | "land" | "lor" | "lxor" | MUL_OP => binary_expression,
        power: right "**" | "lsl" | "lsr" | "asr" | POWER_OP => binary_expression,
        unary: prefix "not" | "-" | "-." | "+" | "+." => unary_expression,
        apply: postfix _application_argument => application_expression,
        index: postfix _dot_index => index_expression,
        // `r.x`, and `M.N.x` through each module of the path.
        field: postfix "." (IDENT | UIDENT) => field_expression,
        method: postfix "#" IDENT => method_call,
    },

    // `a.(i)`, `s.[i]`, `b.{i}`, and the local opens `M.(e)`, `M.[e]`, `M.{r with ..}`.
    _dot_index: "." (parenthesized_expression | list_expression | record_expression),
    _application_argument: _simple_atom _postfix_tail* | labeled_argument,
    // `~f`, `?f`, `~f:e`, `?f:e`.
    labeled_argument: ("~" | "?") IDENT | (LABEL | OPTLABEL) _simple_atom _postfix_tail*,
    _postfix_tail: "." (IDENT | UIDENT) | _dot_index,

    _operand: _let_atom | _simple_atom,
    _let_atom:
        &("let" ("open" | "module" | "exception")) _let_local
        | let_expression
        | if_expression
        | match_expression
        | try_expression
        | function_expression
        | fun_expression
        | while_expression
        | for_expression
        | new_expression
        | lazy_expression
        | assert_expression,

    _simple_atom:
        // `( let* )` and `(let* x = e in e)` share three tokens.
        &(operator_name) operator_name
        | _name
        | UIDENT
        | POLY_VARIANT
        | NUMBER
        | STRING
        | CHAR
        | BAD_LITERAL
        | EXTENSION
        | "false"
        | "true"
        | prefix_expression
        | parenthesized_expression
        // `lazy begin ... end`, `f x begin fun () -> ... end`
        | begin_expression
        | list_expression
        | array_expression
        | record_expression
        | class_expression,
    _name: IDENT | UNDERSCORE,
    // `!r`, `~-x`: a prefix operator binds tighter than application and `.`.
    prefix_expression: ("!" | PREFIX_OP) _simple_atom,
    // `( >>= )`, `( mod )`, `( let* )`: an operator used as a value.
    operator_name: "(" _operator ")",
    _operator:
        "!" | PREFIX_OP | ":=" | "<-" | "or" | "||" | "&" | "&&" | "=" | "<>" | "<" | ">" | "<=" | ">=" | "=="
        | "!=" | COMPARE_OP | "@" | "^" | CONCAT_OP | "::" | "+" | "+." | "-" | "-." | "+=" | ADD_OP | "*"
        | "/" | "%" | "mod" | "land" | "lor" | "lxor" | MUL_OP | "**" | "lsl" | "lsr" | "asr" | POWER_OP
        | ("let" | "and") _binding_operator,
    // `let*`, `let+`: the operator that makes a `let` a binding operator.
    _binding_operator: "*" | "+" | MUL_OP | ADD_OP | POWER_OP,

    let_expression:
        "let" [_binding_operator] ["rec"] _let_binding "=" sequence
        ("and" [_binding_operator] _let_binding "=" sequence)* "in" sequence,
    _let_local: let_open_expression | let_module_expression | let_exception_expression,
    let_open_expression: "let" "open" ["!"] module_expression "in" sequence,
    let_module_expression: "let" "module" _module_binding "in" sequence,
    let_exception_expression: "let" "exception" UIDENT ["of" _type] "in" sequence,
    new_expression: "new" module_path_or_name,
    module_path_or_name: (UIDENT ".")* IDENT,
    if_expression: "if" sequence "then" sequence ["else" sequence],
    match_expression: "match" sequence "with" [BAR] match_arm (BAR match_arm)*,
    match_arm: _pattern ["when" sequence] "->" sequence,
    try_expression: "try" sequence "with" [BAR] match_arm (BAR match_arm)*,
    function_expression: "function" [BAR] match_arm (BAR match_arm)*,
    fun_expression: "fun" _pattern_atom+ "->" sequence,
    while_expression: "while" sequence "do" sequence "done",
    for_expression: "for" IDENT "=" sequence ("to" | "downto") sequence "do" sequence "done",
    begin_expression: "begin" [sequence] "end",
    lazy_expression: "lazy" _simple_atom,
    assert_expression: "assert" _simple_atom,

    // A `;` may close the sequence: `done;` before `end` or `)`.
    sequence: _expression (";" [_expression])*,

    // `(e)`, `(e : t)`, `(e :> t)`, `(e : t :> u)`, `(module M : S)`.
    parenthesized_expression: "(" [
        "module" module_expression [":" module_expression]
        | sequence [":" _type] [":>" _type]
    ] ")",
    list_expression: "[" [(sequence %? ";")] "]",
    array_expression: ARRAY_OPEN [(sequence %? ";")] ARRAY_CLOSE,
    // `{ r with x = e }`; a field reads as a comparison, `x = e`, and the
    // fields as a sequence, which is all the reader needs of them.
    record_expression: "{" [_record_body] "}",
    _record_body: &(_simple_atom _postfix_tail* "with") record_update | sequence,
    record_update: _simple_atom _postfix_tail* "with" sequence,

    // ---- patterns ----

    // Lowest to highest as in OCaml: `as`, `|`, `,`, then `exception`/`lazy`.
    _pattern: precedence _pattern_atom {
        alias: left "as" => alias_pattern,
        or: left "|" => or_pattern,
        tuple: left "," => tuple_pattern,
        guard: prefix "exception" | "lazy" => prefixed_pattern,
        cons: right "::" => cons_pattern,
        range: left ".." => range_pattern,
        negative: prefix "-" | "-." | "+" | "+." => signed_pattern,
        apply: postfix _pattern_atom => constructor_pattern,
    },
    _pattern_atom:
        IDENT
        | module_path
        | UNDERSCORE
        | NUMBER
        | STRING
        | CHAR
        | "true"
        | "false"
        | POLY_VARIANT
        | EXTENSION
        | operator_name
        | labeled_pattern
        | parenthesized_pattern
        | pattern_list
        | pattern_record
        | pattern_array,
    // `(type a)` names a locally abstract type.
    // `(module M : S)` unpacks a first-class module.
    parenthesized_pattern: "(" ["type" IDENT+ | module_pattern | _pattern [":" _type]] ")",
    module_pattern: "module" (UIDENT | UNDERSCORE) [":" module_expression],
    // `~x`, `~(x : t)`, `~x:p`, `?x`, `?(x = d)`, `?x:(p : t = d)`.
    labeled_pattern:
        "~" (IDENT | parenthesized_pattern)
        | LABEL _pattern_atom
        | "?" (IDENT | optional_default)
        | OPTLABEL (IDENT | UNDERSCORE | optional_default),
    optional_default: "(" _pattern [":" _type] ["=" sequence] ")",
    pattern_list: "[" [(_pattern_item %? ";")] "]",
    pattern_array: ARRAY_OPEN [(_pattern_item %? ";")] ARRAY_CLOSE,
    pattern_record: "{" [_pattern_field %? ";"] "}",
    _pattern_item: _pattern,
    // `x`, `x = p`, `M.x = p`, `x : t = p`, and `_` for the fields left out.
    _pattern_field: (IDENT | module_path "." IDENT) [":" _type] ["=" _pattern] | UNDERSCORE,

    // ---- types ----

    _type: precedence _type_atom {
        variant: left "|" => variant_type,
        // `A : t -> u`, a constructor that names its result type.
        gadt: right ":" => constructor_signature,
        alias: left "as" => alias_type,
        payload: left "of" => constructor_declaration,
        arrow: right "->" => function_type,
        product: right "*" => tuple_type,
        constructor: postfix _type_atom => type_constructor,
    },
    _type_atom:
        // `f:int -> t`: a label reads as a name until its `:`.
        &(IDENT ":") labeled_type
        | &(OPTLABEL) labeled_type
        | &("?" IDENT ":") labeled_type
        | type_path
        | IDENT
        | &(TYPE_VAR+ ".") polymorphic_type
        | TYPE_VAR
        | UNDERSCORE
        | POLY_VARIANT
        | EXTENSION
        | &(operator_name) operator_name
        | parenthesized_type
        | bracketed_type
        | object_type
        | class_type_path
        | class_expression
        // `type bool = false | true`
        | "false"
        | "true"
        | record_type,
    // A comment between the name and its `:` splits the label: `?random (* c *) :bool`.
    labeled_type: (IDENT ":" | OPTLABEL | "?" IDENT ":") _type_atom,
    // `Map.Make(Ord).t` names a type through a functor's result.
    type_path: UIDENT [functor_argument] ("." (UIDENT [functor_argument] | IDENT))*,
    functor_argument: "(" type_path ")",
    // `'a 'b. 'a -> 'b`: the variables a field or method type is polymorphic in.
    polymorphic_type: TYPE_VAR+ "." _type,
    parenthesized_type: "(" ["module" module_expression | _type ("," _type)*] ")",
    // `[]`, `[ `A | `B of t ]`, `[< `A ]`, `[> `A ]`.
    bracketed_type: "[" ["<" | ">"] [BAR] [_type] "]",
    // `< .. >`, `< get : int; .. >`.
    object_type: "<" [_object_fields] ">",
    _object_fields: ".." | method_type [";" [_object_fields]],
    method_type: IDENT ":" _type,
    class_type_path: "#" (IDENT | type_path),
} }

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | 0x0b => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | 0x0b));
            WHITESPACE
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        b'(' if c.peek_at(1) == b'*' => {
            // A comment runs to `*)`, nesting like OCaml's own.
            lex::block_comment(c, b"(*", b"*)", true);
            COMMENT
        }
        b'[' if matches!(c.peek_at(1), b'@' | b'%') => attribute_or_extension(c),
        // `let%lwt`, `match%ext`: the extension name glued to a keyword.
        b'%' if is_extensible_keyword(c.previous()) && is_word_byte(c.behind(1)) && is_word_start(c.peek_at(1)) => {
            c.bump();
            c.eat_while(|byte| is_word_byte(byte) || byte == b'.');
            ATTRIBUTE
        }
        b'"' => if string(c) { STRING } else { BAD_LITERAL },
        b'\'' => character_or_variable(c),
        b'`' => {
            c.bump();
            c.eat_while(is_word_byte);
            POLY_VARIANT
        }
        b'0'..=b'9' => {
            number(c);
            NUMBER
        }
        b'{' if quoted_string_start(c) => {
            quoted_string(c);
            STRING
        }
        b'a'..=b'z' => word(c),
        b'_' if !is_word_byte(c.peek_at(1)) => {
            c.bump();
            UNDERSCORE
        }
        b'A'..=b'Z' => uword(c),
        byte if byte == b'_' || byte >= 0x80 => word(c),
        b'~' | b'?' => label_or_operator(c),
        _ => operator(c),
    }
}

/// `[@...]`, `[@@...]`, `[@@@...]` and `[%%...]` are trivia; `[%...]` is one
/// `EXTENSION` token. Either runs to the `]` that closes it, past nested
/// brackets, strings, character literals and comments in the payload, or to
/// the end of the input if nothing closes it.
fn attribute_or_extension(c: &mut Cursor) -> Kind {
    let kind = if c.peek_at(1) == b'%' && c.peek_at(2) != b'%' { EXTENSION } else { ATTRIBUTE };
    let mut depth = 0usize;
    while !c.at_end() {
        match c.peek() {
            b'[' => {
                depth += 1;
                c.bump();
            }
            b']' => {
                c.bump();
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b'"' => {
                string(c);
            }
            b'\'' => {
                character_or_variable(c);
            }
            b'(' if c.peek_at(1) == b'*' => {
                lex::block_comment(c, b"(*", b"*)", true);
            }
            b'{' if quoted_string_start(c) => quoted_string(c),
            _ => c.bump_char(),
        }
    }
    kind
}

/// The keywords that take an extension name with no space: `let%lwt`,
/// `match%lwt`, `begin%ext`, `type%ext`, `module%ext`.
fn is_extensible_keyword(kind: Kind) -> bool {
    matches!(
        kind,
        KW_LET | KW_AND | KW_MATCH | KW_TRY | KW_FUN | KW_FUNCTION | KW_IF | KW_WHILE | KW_FOR | KW_BEGIN | KW_LAZY
            | KW_ASSERT | KW_TYPE | KW_MODULE | KW_OPEN | KW_INCLUDE | KW_EXTERNAL | KW_EXCEPTION | KW_CLASS | KW_VAL
            | KW_NEW | KW_OBJECT | KW_METHOD | KW_STRUCT | KW_SIG
    )
}

#[inline]
fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[inline]
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// `~name:` and `?name:` are labels; a bare `~name` or `?name` is the sigil
/// alone, so the name lexes on its own; anything else is an operator run.
fn label_or_operator(c: &mut Cursor) -> Kind {
    if !matches!(c.peek_at(1), b'a'..=b'z' | b'_') {
        return operator(c);
    }
    let sigil = c.peek();
    let rest = c.rest();
    let mut length = 1;
    while length < rest.len() && (is_word_byte(rest[length]) || rest[length] == b'\'') {
        length += 1;
    }
    if rest.get(length) == Some(&b':') {
        c.bump_n(length + 1);
        return if sigil == b'~' { LABEL } else { OPTLABEL };
    }
    c.bump();
    if sigil == b'~' { TILDE } else { QUESTION }
}

/// A lower-case identifier, which may carry primes (`x'`, `fold''`).
fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let length = c.eat_while(is_word_byte);
    eat_primes(c);
    keyword(&start[..length])
}

/// An upper-case name: a constructor or a module.
fn uword(c: &mut Cursor) -> Kind {
    c.eat_while(is_word_byte);
    eat_primes(c);
    UIDENT
}

/// After its first byte a name takes every `'`: `x'`, `p''`, `f'a`.
fn eat_primes(c: &mut Cursor) {
    c.eat_while(|byte| is_word_byte(byte) || byte == b'\'');
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"and" => KW_AND,
        b"as" => KW_AS,
        b"assert" => KW_ASSERT,
        b"begin" => KW_BEGIN,
        b"class" => KW_CLASS,
        b"constraint" => KW_CONSTRAINT,
        b"do" => KW_DO,
        b"done" => KW_DONE,
        b"downto" => KW_DOWNTO,
        b"else" => KW_ELSE,
        b"end" => KW_END,
        b"exception" => KW_EXCEPTION,
        b"external" => KW_EXTERNAL,
        b"false" => KW_FALSE,
        b"for" => KW_FOR,
        b"fun" => KW_FUN,
        b"function" => KW_FUNCTION,
        b"functor" => KW_FUNCTOR,
        b"if" => KW_IF,
        b"in" => KW_IN,
        b"include" => KW_INCLUDE,
        b"inherit" => KW_INHERIT,
        b"initializer" => KW_INITIALIZER,
        b"lazy" => KW_LAZY,
        b"let" => KW_LET,
        b"land" => KW_LAND,
        b"lor" => KW_LOR,
        b"lxor" => KW_LXOR,
        b"lsl" => KW_LSL,
        b"lsr" => KW_LSR,
        b"asr" => KW_ASR,
        b"match" => KW_MATCH,
        b"method" => KW_METHOD,
        b"mod" => KW_MOD,
        b"module" => KW_MODULE,
        b"mutable" => KW_MUTABLE,
        b"new" => KW_NEW,
        b"nonrec" => KW_NONREC,
        b"object" => KW_OBJECT,
        b"of" => KW_OF,
        b"open" => KW_OPEN,
        b"or" => KW_OR,
        b"private" => KW_PRIVATE,
        b"rec" => KW_REC,
        b"sig" => KW_SIG,
        b"struct" => KW_STRUCT,
        b"then" => KW_THEN,
        b"to" => KW_TO,
        b"true" => KW_TRUE,
        b"try" => KW_TRY,
        b"type" => KW_TYPE,
        b"val" => KW_VAL,
        b"virtual" => KW_VIRTUAL,
        b"when" => KW_WHEN,
        b"while" => KW_WHILE,
        b"with" => KW_WITH,
        _ => IDENT,
    }
}

/// A character literal, or a type variable when the quote is followed by a
/// name instead of a character and a closing quote.
fn character_or_variable(c: &mut Cursor) -> Kind {
    if c.peek_at(1) == b'\\' {
        // The escaped character is taken before looking for the closing
        // quote: in `'\''` it is the quote itself.
        c.bump_n(2);
        c.bump_char();
        while !c.at_end() {
            match c.peek() {
                b'\'' => {
                    c.bump();
                    return CHAR;
                }
                b'\n' | b'\r' => return BAD_LITERAL,
                _ => c.bump_char(),
            }
        }
        return BAD_LITERAL;
    }
    if c.peek_at(2) == b'\'' && c.peek_at(1) != b'\'' {
        c.bump_n(3);
        return CHAR;
    }
    // A character outside ASCII is one UTF-8 sequence between the quotes.
    let width = match c.peek_at(1) {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 0,
    };
    if width > 0 && c.peek_at(1 + width) == b'\'' {
        c.bump_n(2 + width);
        return CHAR;
    }
    c.bump();
    c.eat_while(is_word_byte);
    TYPE_VAR
}

/// A string from its opening quote. Newlines are legal inside an OCaml
/// string, so only the end of the input can break one; a backslash escapes the
/// next byte, including a line break.
fn string(c: &mut Cursor) -> bool {
    c.bump();
    while !c.at_end() {
        match c.peek() {
            b'\\' => c.bump_n(2),
            b'"' => {
                c.bump();
                return true;
            }
            _ => c.bump_char(),
        }
    }
    false
}

/// `{|` or `{id|`, the opening of a quoted string.
fn quoted_string_start(c: &Cursor) -> bool {
    let mut at = 1;
    while matches!(c.peek_at(at), b'a'..=b'z' | b'_') {
        at += 1;
    }
    c.peek_at(at) == b'|'
}

/// `{id|...|id}`: no escapes, and only `|id}` with the same `id` closes it.
fn quoted_string(c: &mut Cursor) {
    let mut at = 1;
    while matches!(c.peek_at(at), b'a'..=b'z' | b'_') {
        at += 1;
    }
    let id = &c.rest()[1..at];
    c.bump_n(at + 1);
    while !c.at_end() {
        let rest = c.rest();
        if rest[0] == b'|' && rest[1..].starts_with(id) && rest.get(1 + id.len()) == Some(&b'}') {
            c.bump_n(id.len() + 2);
            return;
        }
        c.bump_char();
    }
}

/// An OCaml number: decimal, `0x`/`0o`/`0b` with `_` between digits, a float
/// whose fraction may be empty (`1.`, `2.e3`), a hexadecimal float exponent
/// (`0x1p-3`), and one suffix letter (`l`, `L`, `n`, or a ppx's own).
fn number(c: &mut Cursor) {
    let radix = c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X' | b'o' | b'O' | b'b' | b'B');
    let hex = radix && matches!(c.peek_at(1), b'x' | b'X');
    if radix {
        c.bump_n(2);
    }
    let digit = move |byte: u8| byte == b'_' || if hex { byte.is_ascii_hexdigit() } else { byte.is_ascii_digit() };
    c.eat_while(digit);
    if c.peek() == b'.' && c.peek_at(1) != b'.' && (!radix || hex) {
        c.bump();
        c.eat_while(digit);
    }
    let exponent = if hex { matches!(c.peek(), b'p' | b'P') } else { !radix && matches!(c.peek(), b'e' | b'E') };
    if exponent {
        let sign = usize::from(matches!(c.peek_at(1), b'+' | b'-'));
        if c.peek_at(1 + sign).is_ascii_digit() {
            c.bump_n(1 + sign);
            c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
        }
    }
    if c.peek().is_ascii_alphabetic() && !is_word_byte(c.peek_at(1)) {
        c.bump();
    }
}

/// Bytes an OCaml operator is made of, after its first.
#[inline]
fn is_operator_byte(byte: u8) -> bool {
    matches!(byte, b'!' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b'.' | b'/' | b':' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|' | b'~')
}

/// Punctuation, and operators read the way OCaml's lexer reads them: the
/// longest run of operator bytes is one token, and its first byte decides its
/// precedence (`>>=` and `|>` compare, `@@` concatenates, `*.` multiplies,
/// `!` and `~` runs are prefix). A run that is a fixed symbol keeps its own
/// token.
fn operator(c: &mut Cursor) -> Kind {
    let (first, second) = (c.peek(), c.peek_at(1));
    let fixed = match (first, second) {
        (b'(', _) => Some((LPAREN, 1)),
        (b')', _) => Some((RPAREN, 1)),
        (b'[', b'|') => Some((ARRAY_OPEN, 2)),
        (b'[', _) => Some((LBRACKET, 1)),
        (b']', _) => Some((RBRACKET, 1)),
        (b'{', _) => Some((LBRACE, 1)),
        (b'}', _) => Some((RBRACE, 1)),
        (b'|', b']') => Some((ARRAY_CLOSE, 2)),
        (b';', b';') => Some((SEMISEMI, 2)),
        (b';', _) => Some((SEMI, 1)),
        (b',', _) => Some((COMMA, 1)),
        (b'.', b'.') => Some((DOTDOT, 2)),
        (b'.', _) => Some((DOT, 1)),
        (b':', b':') => Some((COLONCOLON, 2)),
        (b':', b'=') => Some((COLON_EQ, 2)),
        (b':', b'>') => Some((COLON_GT, 2)),
        (b':', _) => Some((COLON, 1)),
        (b'#', _) => Some((HASH, 1)),
        (b'!' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|' | b'~', _) => None,
        _ => {
            c.bump_char();
            return UNKNOWN;
        }
    };
    if let Some((kind, width)) = fixed {
        c.bump_n(width);
        return kind;
    }
    let mut width = 1;
    while is_operator_byte(c.peek_at(width)) {
        width += 1;
    }
    let kind = match &c.rest()[..width] {
        b"!" => BANG,
        b"!=" => BANGEQ,
        b"?" => QUESTION,
        b"~" => TILDE,
        b"&" => AMP,
        b"&&" => ANDAND,
        b"|" => BAR,
        b"||" => OROR,
        b"=" => EQ,
        b"==" => EQEQ,
        b"<>" => NE,
        b"<" => LT,
        b">" => GT,
        b"<=" => LE,
        b">=" => GE,
        b"<-" => LARROW,
        b"->" => ARROW,
        b"+" => PLUS,
        b"+." => PLUSDOT,
        b"+=" => PLUSEQ,
        b"-" => MINUS,
        b"-." => MINUSDOT,
        b"*" => STAR,
        b"**" => STARSTAR,
        b"/" => SLASH,
        b"%" => PERCENT,
        b"@" => AT,
        b"^" => CARET,
        _ => match (first, second) {
            (b'!' | b'~' | b'?', _) => PREFIX_OP,
            (b'*', b'*') => POWER_OP,
            (b'*' | b'/' | b'%', _) => MUL_OP,
            (b'+' | b'-', _) => ADD_OP,
            (b'@' | b'^', _) => CONCAT_OP,
            _ => COMPARE_OP,
        },
    };
    c.bump_n(width);
    kind
}
