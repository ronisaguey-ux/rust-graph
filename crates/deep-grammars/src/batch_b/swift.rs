//! Swift through `grammar!`: one of Field 6's four languages (Ruby, PHP, Swift,
//! Scala).
//!
//! Swift is brace-delimited and has no statement terminator, so no layout rule
//! is needed: a line break is whitespace and a block ends at its `}`. Node
//! names follow Tree-sitter's Swift where that costs nothing; the tree is not
//! the same tree.
//!
//! What the DSL covers here:
//!
//! - **Declarations carry modifiers and attributes.** `@MainActor public final
//!   class`, `static func` and `private var` share a prefix, so each
//!   declaration alternative is entered through `&([declaration_modifiers]
//!   "keyword")`, the same answer Java's grammar uses.
//! - **`let`/`var` are declarations anywhere.** A local binding and a stored
//!   property are the same rule, because Swift makes them the same construct;
//!   the node is `property_declaration` in both places.
//! - **Closures are the weakest postfix row.** `foo { ... }` is a trailing
//!   closure, and the row sits below assignment so that a statement's
//!   expression takes it while an `if`/`while` condition, entered at
//!   `_expression@assign`, does not: that is what keeps `if x { ... }` a
//!   statement and its body rather than a call.
//! - **Optional chaining is one token.** `a?.b` lexes `?.`, so the ternary `?`
//!   row never sees it.
//! - **`>` before `>` is `GT_JOINED`**, as in the Rust, JavaScript and Java
//!   grammars, so `Foo<Bar<Baz>>` closes two type lists and `a >> b` is
//!   `GT_JOINED ">"`.
//! - **Strings are single tokens.** A string's `\(...)` interpolation is
//!   scanned with its parentheses and inner strings balanced and stays opaque;
//!   a multi-line string and a raw string are one token each.
//!
//! What the DSL cannot express, and how it is handled here instead:
//!
//! - **A string's interpolation is a mode switch.** `\(` returns to code and
//!   the matching `)` returns to the string; the DSL's one-function-per-token
//!   lexer has no mode stack, so the step lexer scans the whole literal and the
//!   fields stay unparsed. This is why `interpolation` is not a node.
//! - **Custom operators cannot be enumerated.** Swift lets a program declare
//!   any operator; a grammar cannot, so this one takes the fixed set the
//!   standard library uses (`+ - * / % == != < > <= >= && || ?? ... ..< =~`)
//!   and every augmentation of `=`. A file that declares its own operator
//!   lexes it as `UNKNOWN`.
//! - **Automatic semicolon insertion does not exist here.** A line break is
//!   whitespace, so `x = 1` followed by `y = 2` is two statements only because
//!   a second expression cannot continue the first without an operator. A file
//!   relying on a following line that begins with an operator (Swift allows
//!   neither) would parse differently; real Swift does not.
//! - **The type grammar is shallow.** `some`/`any`/`inout`, optionals,
//!   generics, tuples, dictionaries, arrays and function arrows are types;
//!   `where` constraints are parsed as types too. Opaque `some P & Q` and
//!   protocol compositions are not modelled.
//! - **A binding's initialiser and a condition's are different rules.** A
//!   `let` in a condition stops before the block (`if let x = foo {`), so its
//!   initialiser enters the expression table above the trailing-closure row;
//!   a stored property's initialiser takes the whole table, which is what lets
//!   `let doubled = numbers.map { ... }` keep its closure.
//! - **A decision sees three tokens.** Declarations sharing a modifier prefix
//!   and a closure's `(x: Int) in` head both need more, so they use `&(...)`
//!   predicates.
//! - **One kind per rule**, so `class`, `struct`, `enum`, `protocol`,
//!   `extension` and `actor` are six rules.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { SWIFT {
    name = "swift";
    lex = lex;

    /// A string's `\(...)` field is code again. `STRING_BODY` is the literal's
    /// text frame; `INTERPOLATION` is pushed by the field's `\(` and popped by
    /// the `)` that matches it at the field's own bracket depth, so a call
    /// written in a field is an ordinary `call_expression` in the tree.
    modes {
        STRING_BODY = lex_string_text,
        INTERPOLATION = lex_interpolation,
    }
    switch STRING_START => push STRING_BODY;
    switch STRING_END => pop;
    switch STRING_BAD => pop;
    switch INTERP_OPEN => push INTERPOLATION;
    switch INTERP_CLOSE => pop;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        NUMBER = "integer",
        FLOAT = "float",
        STRING = "string",
        /// A string or raw string with no end.
        BAD_LITERAL = "bad_literal" bad,
        /// The opening quote (and `#`s) of a literal that has a field.
        STRING_START = "string_start",
        /// The literal's text between fields.
        STRING_TEXT = "string_text",
        /// The closing quote (and `#`s) of a literal with a field.
        STRING_END = "string_end",
        /// A literal that cannot close: its frame pops and the parser reports it.
        STRING_BAD = "bad_string" bad,
        /// `\(` (or `\#(` in a raw string): code again until the matching `)`.
        INTERP_OPEN = "interpolation_open" open interpolation,
        /// The `)` that matches an interpolation's `(`.
        INTERP_CLOSE = "interpolation_close" close interpolation,

        KW_ACTOR = "actor",
        KW_ANY = "any",
        KW_AS = "as",
        KW_ASYNC = "async",
        KW_ASSOCIATEDTYPE = "associatedtype",
        KW_AWAIT = "await",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CLASS = "class",
        KW_CONTINUE = "continue",
        KW_DEFAULT = "default",
        KW_DEFER = "defer",
        /// Build-configuration lines: `#if os(Linux) && $Embedded`.
        KW_HASH_IF = "#if",
        KW_HASH_ELSEIF = "#elseif",
        KW_HASH_ELSE = "#else",
        KW_HASH_ENDIF = "#endif",
        KW_DEINIT = "deinit",
        KW_DO = "do",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXTENSION = "extension",
        KW_FALSE = "false",
        KW_FOR = "for",
        KW_FUNC = "func",
        KW_GUARD = "guard",
        KW_IF = "if",
        KW_IMPORT = "import",
        KW_IN = "in",
        KW_INIT = "init",
        KW_INOUT = "inout",
        KW_IS = "is",
        KW_LET = "let",
        KW_NIL = "nil",
        KW_PROTOCOL = "protocol",
        KW_REPEAT = "repeat",
        KW_RETHROWS = "rethrows",
        KW_RETURN = "return",
        KW_SELF = "self",
        KW_SET = "set",
        KW_SOME = "some",
        KW_STRUCT = "struct",
        KW_SUBSCRIPT = "subscript",
        KW_SUPER = "super",
        KW_SWITCH = "switch",
        KW_THROW = "throw",
        KW_THROWS = "throws",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_UNSAFE = "unsafe",
        KW_TYPEALIAS = "typealias",
        KW_VAR = "var",
        KW_WHERE = "where",
        KW_WHILE = "while",

        /// Declaration modifiers: names everywhere but where a declaration starts.
        KW_PUBLIC = "public",
        KW_PRIVATE = "private",
        KW_FILEPRIVATE = "fileprivate",
        KW_INTERNAL = "internal",
        KW_OPEN = "open",
        KW_FINAL = "final",
        KW_STATIC = "static",
        KW_OVERRIDE = "override",
        KW_MUTATING = "mutating",
        KW_NONMUTATING = "nonmutating",
        KW_LAZY = "lazy",
        KW_WEAK = "weak",
        KW_UNOWNED = "unowned",
        KW_REQUIRED = "required",
        KW_CONVENIENCE = "convenience",
        /// `@convention(c)`: a type attribute that names its convention in
        /// parentheses, so it needs a token of its own in a type position.
        KW_CONVENTION = "convention",
        KW_DYNAMIC = "dynamic",
        KW_INDIRECT = "indirect",

        SEMI = ";",
        /// A line break that ends a statement, written where the next line
        /// opens with `(` or `[`. Swift's own parser refuses both as a call or
        /// subscript suffix when a line break comes first
        /// (`TokenSpec(.leftParen, allowAtStartOfLine: false)`), so
        /// `allocate(capacity: 5)` then `(buf + 0).initialize(…)` is two
        /// statements. Glued instead, the second line's call became an
        /// argument list of the first and its own statement never reached the
        /// record (2 rows in swift/test/stdlib/Builtins.swift).
        LINE_END = "line_end",
        COMMA = ",",
        DOT = ".",
        BACKSLASH = "\\",
        DOTDOT = "..",
        ELLIPSIS = "...",
        RANGE_OPEN = "..<",
        OPTIONAL_CHAIN = "?.",
        COLON = ":",
        QUESTION = "?",
        AT = "@",
        ARROW = "->",
        ASSIGN = "=",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        PERCENT_EQ = "%=",
        AMP_EQ = "&=",
        PIPE_EQ = "|=",
        CARET_EQ = "^=",
        SHL_EQ = "<<=",
        SHR_EQ = ">>=",
        EQ = "==",
        STRICT_EQ = "===",
        NE = "!=",
        STRICT_NE = "!==",
        LE = "<=",
        GE = ">=",
        ANDAND = "&&",
        OROR = "||",
        NULLISH = "??",
        SHL = "<<",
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
        LT = "<",
        GT = ">",
        /// A `>` right before another `>`: the first half of `>>`, `>>=`, or a
        /// generic argument list closing right before another.
        GT_JOINED = ">joined",
        /// A `<` written right against the name before it: `Foo<Bar>`, not
        /// `a < b`. The grammar reads it only where a type list can open.
        GENERIC_LT = "<generic",
    }

    program: _statement*,

    _statement:
        &([declaration_modifiers] "func") function_declaration
        | &([declaration_modifiers] "class") class_declaration
        | &([declaration_modifiers] "struct") struct_declaration
        | &([declaration_modifiers] "enum") enum_declaration
        | &([declaration_modifiers] "protocol") protocol_declaration
        | &([declaration_modifiers] "extension") extension_declaration
        | &([declaration_modifiers] "actor") actor_declaration
        | &([declaration_modifiers] "init") initializer_declaration
        | &([declaration_modifiers] "subscript") subscript_declaration
        | &([declaration_modifiers] ("let" | "var")) property_declaration
        | &("nonmutating" | "mutating") accessor_modifier
        | &("deinit") deinitializer_declaration
        | &([declaration_modifiers] "import") import_declaration
        | &("typealias") typealias_declaration
        | &("associatedtype") associated_type_declaration
        | &(_name ":") labeled_statement
        | if_statement
        | guard_statement
        | while_statement
        | repeat_statement
        | for_statement
        | switch_statement
        | do_statement
        | defer_statement
        | return_statement
        | throw_statement
        | break_statement
        | continue_statement
        | ";"
        | LINE_END
        | expression_statement,

    // ---- declarations ----

    declaration_modifiers: (attribute | modifier)+,
    modifier:
        "public" | "private" | "fileprivate" | "internal" | "open" | "final" | "static"
        | "override" | "mutating" | "nonmutating" | "lazy" | "weak" | "unowned" | "required"
        | "convenience" | "dynamic" | "indirect"
        | "private" setter_arguments
        | "fileprivate" setter_arguments
        | "internal" setter_arguments,
    /// `private(set)` and friends: the setter is narrower than the getter.
    setter_arguments: "(" "set" ")",
    attribute: "@" _name [attribute_arguments],
    /// An attribute's parentheses do not hold an expression list. available
    /// writes a platform beside a bare version and a trailing star
    /// (SwiftStdlib 6.0, star), _specialize writes a where constraint, and
    /// _effects writes notEscaping self.value**. None of those is an
    /// expression, so the argument list is a run of words and signs.
    attribute_arguments: "(" (_attribute_argument %? ",") ")",
    /// `message: "…"` is a labeled argument like any other, so it reuses the
    /// call's own rule: the record reads a keyword there, and a second rule
    /// would have to be taught to.
    _attribute_argument: &(_argument_label ":") labeled_argument | _attribute_word_run,
    _attribute_word_run: _attribute_word+,
    _attribute_word: STAR | COLON | AMP | DOT | ARROW | EQ
        | "self" | "where"
        | IDENT | NUMBER | FLOAT | STRING,

    /// _exported import Foundation and testable import X put an attribute in
    /// front of the import, so the declaration shares the modifier prefix.
    import_declaration: [declaration_modifiers] "import" ["class" | "struct" | "enum" | "protocol" | "func" | "var" | "let" | "typealias"] _name ("." _name)*,
    typealias_declaration: "typealias" _name [generic_parameters] "=" _type,

    class_declaration: [declaration_modifiers] "class" _name [generic_parameters] [inheritance_clause] [where_clause] type_body,
    struct_declaration: [declaration_modifiers] "struct" _name [generic_parameters] [inheritance_clause] [where_clause] type_body,
    enum_declaration: [declaration_modifiers] "enum" _name [generic_parameters] [inheritance_clause] [where_clause] type_body,
    protocol_declaration: [declaration_modifiers] "protocol" _name [inheritance_clause] [where_clause] type_body,
    extension_declaration: [declaration_modifiers] "extension" _name [inheritance_clause] [where_clause] type_body,
    actor_declaration: [declaration_modifiers] "actor" _name [generic_parameters] [inheritance_clause] [where_clause] type_body,
    inheritance_clause: ":" (_type % ","),
    where_clause: "where" (_where_constraint % ","),
    _where_constraint: _type ("==" _type | ":" _type),
    type_body: "{" _type_member* "}",
    _type_member: enum_case_declaration | _statement,
    enum_case_declaration: "case" (_enum_case % ","),
    _enum_case: _name [enum_case_values],
    enum_case_values: "(" (_enum_case_value %? ",") ")",
    _enum_case_value: &(_name ":") labeled_enum_case_value | _type,
    labeled_enum_case_value: _name ":" _type,
    associated_type_declaration: "associatedtype" _name [":" _type] [where_clause],

    function_declaration: [declaration_modifiers] "func" (_name | "set") [generic_parameters] parameter_clause ["async"] [throws_clause] ["->" _type] [where_clause] [(block | ";")],
    initializer_declaration: [declaration_modifiers] "init" ["?" | "!"] parameter_clause ["async"] [throws_clause] [where_clause] (block | ";"),
    /// Swift 6's typed throws, `throws(SomeError)`: the parenthesised type is
    /// the one error the body may throw, part of the effect list. The clause
    /// used to end at the word, so the `(SomeError)` and the `{` that follows
    /// fell outside the declaration and the whole body was read as one
    /// expression value on the signature's line — `Mangling.swift`'s
    /// `demangle` lost every event it wrote for that reason.
    throws_clause: ("throws" | "rethrows") [typed_throws],
    /// The clause's own parenthesised type. The DSL lets a delimiter open and
    /// close a rule only, so the group cannot be written inside the optional.
    typed_throws: "(" _type ")",
    deinitializer_declaration: "deinit" block,
    subscript_declaration: [declaration_modifiers] "subscript" parameter_clause "->" _type (block | ";"),
    parameter_clause: "(" (parameter %? ",") ")",
    parameter: simple_parameter | labeled_parameter,
    simple_parameter: _name ":" _type ["..."] ["=" _expression@assign],
    /// `label name: Type`: the label comes first and shadows nothing.
    labeled_parameter: _argument_label simple_parameter,
    property_declaration: [declaration_modifiers] ("let" | "var") (_binding % ","),
    /// `nonmutating set { … }` inside a computed property: the accessor's own
    /// mutation modifier leads its block, so the accessor is read as one.
    accessor_modifier: ("nonmutating" | "mutating") _statement,
    /// A binding names one value or destructures a tuple: `let (a, b) = pair`.
    _binding: _binding_target [":" _type] [block | "=" _expression@assign],
    _binding_target: _name | parenthesized_expression,

    generic_parameters: _generic_open (generic_parameter %? ",") _gt,
    generic_parameter: _name [":" _type],
    _generic_open: "<" | GENERIC_LT,
    _gt: ">" | GT_JOINED,

    // ---- statements ----

    block: "{" _statement* "}",
    /// A build-configuration line is an expression statement too: its condition
    /// is the value, and `$Embedded` and `os(...)` inside it read as they do
    /// anywhere else.
    expression_statement: _expression | ("#if" | "#elseif") _expression | "#else" | "#endif",

    if_statement: "if" _condition_list block [else_clause],
    else_clause: "else" (if_statement | block),
    guard_statement: "guard" _condition_list "else" block,
    while_statement: "while" _condition_list block,
    repeat_statement: "repeat" block "while" _condition_list,
    for_statement: "for" ["try"] ["await"] _for_binding "in" _expression@nilco ["where" _expression@nilco] block,
    _for_binding: [_for_owner] _binding_target,
    _for_owner: "let" | "var",
    labeled_statement: _name ":" _statement,
    _condition_list: _condition ("," _condition)*,
    _condition: binding_condition | case_condition | _expression@nilco,
    /// `if let x = ...`, `guard var y = ...`: a binding, where the keyword tells
    /// it from a plain condition.
    binding_condition: ("let" | "var") condition_binding,
    /// `if case let text as String = value`, `guard case .success(let x) = r`.
    case_condition: "case" _pattern "=" _expression@nilco,
    /// A condition's binding stops before the block: its initializer is entered
    /// above the trailing-closure row, `if foo {` and `if let x = foo {` alike.
    condition_binding: _binding_target [":" _type] ["=" _expression@nilco],

    switch_statement: "switch" _expression@nilco switch_body,
    switch_body: "{" switch_case* "}",
    switch_case: case_label ["where" _expression@nilco] ":" _statement*,
    case_label: "case" (_pattern % ",") | "default",
    /// A pattern is an expression or a `let`/`var` destructuring; only case
    /// labels and `case` conditions ask for one. A tuple pattern is a
    /// parenthesized expression, which may hold nested `let`s.
    _pattern: readonly_pattern | _expression@assign,
    readonly_pattern: ("let" | "var") ["case"] pattern_binding,
    pattern_binding: _name ["as" _type] | parenthesized_expression ["as" _type],

    do_statement: "do" block catch_clause*,
    /// `catch`, `catch let error`, `catch let error as E`, `catch E.case`.
    /// A bare `{` is the clause's body, so a pattern rule never starts with one.
    catch_clause: "catch" [_catch_binding] block,
    _catch_binding: typed_catch_binding | catch_path,
    typed_catch_binding: ("let" | "var") _name ["as" _type],
    catch_path: _name ("." _name)*,
    defer_statement: "defer" block,
    return_statement: "return" [_expression],
    throw_statement: "throw" _expression,
    break_statement: "break" [_name],
    continue_statement: "continue" [_name],

    // ---- expressions ----

    // Swift reads `x?` at the end of a line and `.member` on the next as
    // optional chaining, so the two are separate tokens there and not the one
    // `?.` the row below takes. Left to the ternary row, the `?` swallowed the
    // rest of the statement: every value after
    // `UnsafeMutableRawPointer(buffer.baseAddress)?` in `ArrayBuffer.swift` was
    // lost with it.
    _expression: precedence _primary {
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" => assignment,
        cond: postfix "?" _expression ":" _expression@assign => ternary,
        closure: postfix closure => trailing_closure,
        nilco: left "??" => nil_coalescing,
        or: left "||" => binary,
        and: left "&&" => binary,
        eq: left "==" | "!=" | "===" | "!==" => binary,
        cmp: left "<" | ">" | "<=" | ">=" => binary,
        cast: left "is" | "as" ["?" | "!"] => cast,
        range: left "..." | "..<" => range,
        bor: left "|" => binary,
        xor: left "^" => binary,
        band: left "&" => binary,
        shift: left "<<" | GT_JOINED ">" => binary,
        add: left "+" | "-" => binary,
        mul: left "*" | "/" | "%" => binary,
        try: prefix "try" ["?" | "!"] => try_expression,
        await: prefix "await" => await_expression,
        unary: prefix "-" | "+" | "!" | "~" | "&" => prefix_expression,
        postfix "!" => force_unwrap,
        postfix "?." _property => optional_chaining_expression,
        postfix &("?" "." _property) "?" "." _property => optional_chaining_expression,
        postfix "." _property => navigation_expression,
        postfix arguments => call_expression,
        postfix subscript => subscript_expression,
    },

    _primary:
        NUMBER | FLOAT | STRING
        | "true" | "false" | "nil" | "self" | "super"
        | &(_name GENERIC_LT) generic_specialization
        | _name
        | string_literal
        | parenthesized_expression
        | collection_literal
        | closure
        | implicit_member_expression
        | key_path_expression
        | unsafe_expression,

    /// `unsafe x = y` marks the whole expression after it, assignment included,
    /// so its operand is read at the assignment level, not as a prefix.
    unsafe_expression: "unsafe" _expression@assign,

    /// `Endpoint<Item>(...)`: a type list written in expression position.
    generic_specialization: _name (_generic_open (_type %? ",") _gt)+,
    /// A literal with a field: its text and its `\(...)` expressions are
    /// children, so a call written inside one is an ordinary `call_expression`.
    string_literal: STRING_START _string_body STRING_END,
    _string_body: (STRING_TEXT | interpolation)*,
    interpolation: INTERP_OPEN _expression INTERP_CLOSE,

    _name: IDENT | KW_CONVENTION,
    _property: IDENT | "self" | "init" | "default" | "class",
    parenthesized_expression: "(" (_paren_item %? ",") ")",
    _paren_item: readonly_item | _expression@assign,
    /// `let value` inside a tuple pattern: a binding with no initialiser.
    readonly_item: ("let" | "var") _name,
    arguments: "(" (_argument %? ",") ")",
    _argument: &(_argument_label ":") labeled_argument | _argument_value,
    /// Swift lets an external argument label be a keyword: `data(for: request)`.
    _argument_label: _name | "for" | "in" | "where" | "case" | "default" | "if" | "else"
        | "switch" | "func" | "class" | "struct" | "enum" | "protocol" | "extension"
        | "import" | "return" | "while" | "do" | "catch" | "defer" | "guard" | "break"
        | "continue" | "throw" | "try" | "as" | "is" | "nil" | "true" | "false" | "self"
        | "super" | "static" | "private" | "public" | "init" | "subscript" | "typealias"
        | "mutating" | "nonmutating" | "override" | "final" | "lazy" | "weak" | "unowned"
        | "required" | "convenience" | "dynamic" | "indirect" | "open" | "fileprivate" | "internal",
    labeled_argument: _argument_label ":" _argument_value,
    _argument_value: ("let" | "var") _name | _expression@assign,
    subscript: "[" (_argument %? ",") "]",
    /// An array or dictionary literal: one node kind, because `[a: b]` and
    /// `[a, b]` are told apart by a `:` inside the brackets, which the DSL's
    /// group rule cannot look for before it opens the group.
    collection_literal: "[" [collection_body] "]",
    collection_body: ":" | _collection_items,
    _collection_items: _collection_item _collection_more*,
    /// A separator and the element after it, or a trailing separator alone.
    /// The bare comma is told from the pair by a predicate, because entering
    /// the pair and finding no element would record a missing one.
    _collection_more: &("," _collection_item) "," _collection_item | ",",
    /// An element, or a `key: value` pair. One rule, because the `:` is one
    /// token past what a three-token predicate can commit on.
    _collection_item: _expression [":" _expression],
    implicit_member_expression: "." _property,
    key_path_expression: "\\" ("." _property | _name ("." _property)*),
    closure: "{" _closure_item* "}",
    /// The head `(a, b) in` is told from the body by a predicate, so a body
    /// that starts with a name (`{ $0 }`) is a statement, not a signature.
    _closure_item: &(_closure_head "in") closure_signature | _statement,
    closure_signature: _closure_head "in",
    _closure_head: _closure_parameter_list | _closure_parameter_names,
    _closure_parameter_list: closure_parameter_group ["->" _type],
    closure_parameter_group: "(" (_name %? ",") ")",
    _closure_parameter_names: _closure_parameter_name ("," _closure_parameter_name)*,
    _closure_parameter_name: _name ["->" _type],

    // ---- types ----

    _type: [_type_attribute] _type_shape ["async"] [throws_clause] ["->" _type],
    /// A type attribute carries no arguments: `@escaping (Data) -> Void`'s
    /// parentheses are the function type, not an argument list. `@convention`
    /// is the one that does name its convention in parentheses — left unread,
    /// `@convention(c) () -> ()` made the group `(c)` the function type's
    /// parameter list, so the binding's value came out as a tuple the source
