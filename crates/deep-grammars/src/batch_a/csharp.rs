//! C# through `grammar!`, covering the surface a security scanner needs:
//! files and namespaces, classes/structs/interfaces/records/enums/delegates,
//! members, statements and the full expression precedence table.
//!
//! Node names follow Tree-sitter's C# where that costs nothing; the tree is
//! not the same tree.
//!
//! **Modelled.** File-scoped and block namespaces, `using` directives
//! (aliases, `static`, `global`), global attributes; classes, structs,
//! interfaces, records (positional and nominal), enums, delegates, nested and
//! local types; fields, constants, methods (generic, `async`, expression
//! bodied), constructors with `base`/`this` initialisers, destructors,
//! properties with `get`/`set`/`init` accessors, indexers, events, operators,
//! static constructors; attribute sections; generic type parameters with
//! `where` constraints; nullable, array, pointer and qualified types;
//! statements: blocks, local declarations (including `using` declarations),
//! `if`/`else`, `while`, `do`, classic `for`, `foreach`, `switch` sections
//! with `when` guards, `try`/`catch`/`finally`, `using`, `lock`, `return`,
//! `throw`, `break`, `continue`, `goto`, `yield return`/`yield break`, labels;
//! expressions: assignment and compound assignment, lambda expressions
//! (typed and untyped), conditional `?:`, `??`, `??=`, logical/bitwise/
//! comparison/`is`/`as`/shift/arithmetic operators, unary operators, `await`,
//! casts, object and array creation, collection and object initialisers,
//! anonymous objects, member access, conditional access `?.`, invocation,
//! element access, the null-forgiving `!`, postfix `++`/`--`, `typeof`,
//! `sizeof`, `default`, `nameof`, `new` and target-typed `new()`.
//!
//! Queries (`from x in xs where .. select ..`), switch expressions, tuples,
//! ranges, collection expressions, patterns, local functions, `unsafe` types,
//! `extension` blocks and unions.
//!
//! **Not modelled.** String literals are single tokens: the walk reads the
//! `{...}` holes of an interpolated one. Preprocessor directives are comments,
//! and both sides of an `#if` are read as code, except `#if false`; an `#else`
//! that cuts a construct in half is the token `BRANCH`, which only the rules
//! that name it accept.
//!
//! **DSL gaps.** (1) Nested generic closers `>>` cannot be split by the
//! grammar, so the lexer emits `GT_JOINED` before a second `>` and both type
//! arguments and the shift operators accept that pair. (2) A member's shape
//! (method versus property versus field versus constructor) is decided by
//! syntactic predicates over attributes, modifiers, a type and a name,
//! because alternatives have no other priority mechanism and the DSL has no
//! arbitrary lookahead. (3) `>` in `where T : IComparable<T>` is an ordinary
//! token; there is no per-rule lexer mode, so the joined-token convention
//! has to hold everywhere.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { CSHARP {
    name = "csharp";
    lex = lex;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        INTEGER = "integer_literal",
        FLOAT = "floating_point_literal",
        CHAR = "character_literal",
        STRING = "string_literal",
        VERBATIM_STRING = "verbatim_string_literal",
        INTERPOLATED_STRING = "interpolated_string_literal",
        RAW_STRING = "raw_string_literal",
        /// A string or character literal with no end.
        BAD_LITERAL = "bad_literal" bad,

        KW_ABSTRACT = "abstract",
        KW_ARGLIST = "__arglist",
        KW_AS = "as",
        KW_BASE = "base",
        KW_BOOL = "bool",
        KW_BREAK = "break",
        KW_BYTE = "byte",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CHAR = "char",
        KW_CHECKED = "checked",
        KW_CLASS = "class",
        KW_CONST = "const",
        KW_CONTINUE = "continue",
        KW_DECIMAL = "decimal",
        KW_DEFAULT = "default",
        KW_DELEGATE = "delegate",
        KW_DO = "do",
        KW_DOUBLE = "double",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EVENT = "event",
        KW_EXPLICIT = "explicit",
        KW_EXTERN = "extern",
        // Only where an extension block can start (see the lexer): C# keeps
        // `extension` contextual, and it is a common identifier elsewhere.
        KW_EXTENSION = "extension",
        KW_FALSE = "false",
        KW_FINALLY = "finally",
        KW_FIXED = "fixed",
        KW_FLOAT = "float",
        KW_FOR = "for",
        KW_FOREACH = "foreach",
        KW_GOTO = "goto",
        KW_IF = "if",
        KW_IMPLICIT = "implicit",
        KW_IN = "in",
        KW_INT = "int",
        KW_INTERFACE = "interface",
        KW_INTERNAL = "internal",
        KW_IS = "is",
        KW_LOCK = "lock",
        KW_LONG = "long",
        KW_NAMESPACE = "namespace",
        KW_NEW = "new",
        KW_NULL = "null",
        KW_OBJECT = "object",
        KW_OPERATOR = "operator",
        KW_OUT = "out",
        KW_OVERRIDE = "override",
        KW_PARAMS = "params",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_PUBLIC = "public",
        KW_READONLY = "readonly",
        KW_REF = "ref",
        KW_RETURN = "return",
        KW_SBYTE = "sbyte",
        KW_SEALED = "sealed",
        KW_SHORT = "short",
        KW_SIZEOF = "sizeof",
        KW_STACKALLOC = "stackalloc",
        KW_STATIC = "static",
        KW_STRING = "string",
        KW_STRUCT = "struct",
        KW_SWITCH = "switch",
        KW_THIS = "this",
        KW_THROW = "throw",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_TYPEOF = "typeof",
        KW_UINT = "uint",
        KW_ULONG = "ulong",
        KW_UNCHECKED = "unchecked",
        KW_UNSAFE = "unsafe",
        KW_SAFE = "safe",
        KW_UNION = "union",
        KW_USHORT = "ushort",
        KW_USING = "using",
        KW_VIRTUAL = "virtual",
        KW_VOID = "void",
        KW_VOLATILE = "volatile",
        KW_WHILE = "while",
        /// Contextual keywords: names everywhere but where they mean something.
        KW_ASYNC = "async",
        KW_AWAIT = "await",
        KW_RECORD = "record",
        KW_PARTIAL = "partial",
        KW_WHERE = "where",
        KW_GET = "get",
        KW_SET = "set",
        KW_INIT = "init",
        KW_ADD = "add",
        KW_REMOVE = "remove",
        KW_VALUE = "value",
        KW_WHEN = "when",
        KW_REQUIRED = "required",
        KW_GLOBAL = "global",
        KW_NAMEOF = "nameof",
        KW_DYNAMIC = "dynamic",
        KW_SCOPED = "scoped",
        KW_YIELD = "yield",
        KW_ALIAS = "alias",
        KW_FILE = "file",
        KW_WITH = "with",
        KW_VAR = "var",
        /// A pattern negator: `x is not null`. A name everywhere else.
        KW_NOT = "not",
        /// Pattern combinators: `x is A or B`, `x is string and not null`. A
        /// name everywhere else, but never a designator (see `_pattern_designator`).
        KW_AND = "and",
        KW_OR = "or",
        KW_NOTNULL = "notnull",
        KW_UNMANAGED = "unmanaged",
        /// The words of a query expression, keywords only inside one.
        KW_FROM = "from",
        KW_LET = "let",
        KW_JOIN = "join",
        KW_ON = "on",
        KW_EQUALS = "equals",
        KW_INTO = "into",
        KW_ORDERBY = "orderby",
        KW_ASCENDING = "ascending",
        KW_DESCENDING = "descending",
        KW_SELECT = "select",
        KW_GROUP = "group",
        KW_BY = "by",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        ELLIPSIS = "...",
        AT = "@",
        COLONCOLON = "::",
        COLON = ":",
        QUESTION = "?",
        /// A `?` that no operand follows: it ends a nullable type, never a
        /// conditional's test.
        NULLABLE = "?nullable",
        /// The `?` of `a?[i]`, or of the type `int?[]`.
        QUESTION_INDEX = "?index",
        NULLISH = "??",
        NULLISH_EQ = "??=",
        CONDITIONAL_ACCESS = "?.",
        ARROW = "=>",
        /// The `=>` after a switch arm's `when` guard, which would otherwise make a
        /// lambda of a guard that ends in a name.
        ARM_ARROW = "=>arm",
        // `#else` between two unfinished fragments of one construct.
        BRANCH = "#else",
        SPREAD = "..",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        /// A `>` no operand can follow, so it closes a type argument list:
        /// `Foo<T>)`, `Foo<T>.Bar`.
        GT_END = ">end",
        /// A `>` right before another `>`: the first half of `>>`, `>>>`, or a
        /// type argument list closing right before another.
        GT_JOINED = ">joined",
        BANG = "!",
        /// A `!` no operand follows: the null-forgiving operator.
        FORGIVE = "!forgiving",
        TILDE = "~",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        SHL = "<<",
        ANDAND = "&&",
        OROR = "||",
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
        SHL_EQ = "<<=",
        ARROW2 = "->",
    }

    compilation_unit: _top*,
    _top:
        &(["global"] "using" (_name "=" | "static" | _type ";")) using_directive
        | &([attributes] [modifiers] "namespace") namespace_declaration
        | &("extension") extension_declaration
        | extern_alias_directive
        // The predicate names the declaration keyword so a standalone attribute
        // section below can be told apart from a declaration's own attributes.
        | &([attributes] [modifiers] ("class" | "struct" | "interface" | "enum" | "record" | "delegate" | KW_UNION)) _type_declaration
        // `[assembly: CLSCompliant(true)]`: a global attribute stands alone, and the
        // only attribute-led alternative was a type declaration, so a file of
        // them was recovered as ERRORs at the top (AssemblyAttributes.cs).
        | &(attributes) attributes
        // A program's top-level statements.
        | &([attributes] _local_modifiers _type _name [type_parameters] formal_parameters) local_function
        | &(_local_modifiers _type _name ["="]) local_variable_declaration
        | &("using" _local_modifiers _type _name "=") using_declaration
        | &("using" using_header _statement) using_statement
        | &("await" "using" _local_modifiers _type _name "=") await_using_declaration
        | &(_name ":") labeled_statement
        | _plain_statement,

    extern_alias_directive: "extern" "alias" _name ";",
    using_directive: ["global"] "using" (using_static | _alias_directive | &(using_group) using_group | using_plain),
    using_static: "static" _type ";",
    using_plain: _type ";",
    using_group: using_items ";",
    using_items: "(" _using_item ("," _using_item)* ")",
    _using_item: ["static"] _type,
    _alias_directive: _name "=" _type ";",

    namespace_declaration: [attributes] [modifiers] "namespace" _qualified_name (BRANCH "namespace" namespace_alternative)* namespace_tail,
    // The head another branch of a conditional writes.
    namespace_alternative: _qualified_name,
    type_alternative: [modifiers] ["class" | "struct" | "interface" | "enum" | "record"] _name [type_parameters] [base_list],
    member_alternative:
        &([attributes] [modifiers] _type _name ("=" | "," | ";" | dimensions)) field_declaration member_alternative
        | [attributes] [modifiers] _member_head formal_parameters,
    property_alternative: [modifiers] _type _member_name,
    _member_head: &(_type _name) _type _name | _name,
    namespace_tail: ";" _top* | namespace_block,
    namespace_block: "{" _top* "}",
    // `[global::System.Serializable()]`: a generated file writes every attribute
    // with an alias-qualified name (`global::`), and the separator set only knew
    // `.`, so each attribute was an ERROR that recovery spread over the class
    // header below it (newtonsoft CustomerDataSet.cs: 44 error nodes).
    _qualified_name: _type_name (("." | "::") _type_name)*,

    attributes: attribute_section+,
    // `[Obsolete]`, `[assembly: AssemblyVersion("1")]`, `[return: NotNull]`:
    // the target is part of the section, not part of the attribute's name. The
    // grammar had no target rule at all, so a return-value attribute — the one
    // shape a nullable-annotated API writes on every method — left a MISSING
    // node and swallowed the declaration below it.
    //
    // The predicate leads the alternative so a plain `[ApiController]` never
    // takes the targeted form: `assembly`, `module`, `field` and the rest are
    // plain identifiers, `return` is the keyword token the lexer produces.
    attribute_section: "[" (attribute %? ",") "]",
    // [Foo<int>], [JSMarshalAs<JSType.Array<JSType.Number>>]: a generic attribute
    // names its type arguments after the attribute name, and the rule only knew
    // a qualified name (40 files carry one).
    attribute: &((IDENT | "return" | "event") ":") _targeted_attribute | _qualified_name [type_arguments] [attribute_arguments],
    _targeted_attribute: (IDENT | "return" | "event") ":" _qualified_name [type_arguments] [attribute_arguments],
    attribute_arguments: "(" (_attribute_argument %? ",") ")",
    _attribute_argument: &(_name ":") named_attribute_argument | _expression,
    named_attribute_argument: _name ":" _expression,

    modifiers: _modifier+,
    // `ref` is a modifier as well as a parameter direction: `ref struct S`,
    // `readonly ref struct S`, `public ref int P;` and `ref int M()` all write
    // it before the type, and no declaration accepted it — every ref struct file
    // failed on its first line (180 in the corpus carry one). A parameter's
    // `ref` is read by `parameter` below, which comes after the type, so the
    // two never stand in the same place.
    _modifier:
        "public" | "private" | "protected" | "internal" | "static" | "abstract" | "sealed"
        | "partial" | "readonly" | "unsafe" | "safe" | "virtual" | "override" | "new" | "extern"
        | "async" | "const" | "volatile" | "fixed" | "required" | KW_FILE
        // `internal ref struct NumberBuffer`, `readonly ref struct Span<T>`:
        // C# 7.2 spells a by-ref type with `ref` in front of the keyword, and
        // the modifier list had no `ref`, so every such type failed and took
        // everything inside it (60 files on `Debug.Assert` alone).
        | "ref",
    // `async` is a local-function modifier (`static async ValueTask<T> Impl()`),
    // and without it the declaration shape matched a local variable: the type
    // was `ValueTask`, the `<` an ERROR, and the whole enclosing member fell
    // back (52 files, all of System.Linq.AsyncEnumerable).
    _local_modifiers: (attribute_section | "const" | "ref" | "readonly" | "scoped" | "static" | "unsafe" | "extern" | "async")*,

    // ---- type declarations ----

    _type_declaration:
        &([attributes] [modifiers] "class") class_declaration
        | &([attributes] [modifiers] "struct") struct_declaration
        | &([attributes] [modifiers] "interface") interface_declaration
        | &([attributes] [modifiers] "enum") enum_declaration
        | &([attributes] [modifiers] KW_UNION) union_declaration
        | &([attributes] [modifiers] "record") record_declaration
        | &([attributes] [modifiers] "delegate") delegate_declaration,

    // `private class HomeSectionBuilder(HomeSection section) : List<PageItem>`:
    // C# 12 put a primary constructor on ordinary classes and structs, and the
    // rule only knew the record form, so every such type was an ERROR and the
    // whole file fell back to the lexer.
    class_declaration: [attributes] [modifiers] "class" _name (BRANCH type_alternative)* [type_parameters] [class_parameters] [base_list] (BRANCH type_alternative)* [type_parameter_constraints] _type_body,
    class_parameters: "(" (parameter %? ",") ")",
    struct_parameters: "(" (parameter %? ",") ")",

    struct_declaration: [attributes] [modifiers] "struct" _name [type_parameters] [struct_parameters] [base_list] [type_parameter_constraints] _type_body,
    interface_declaration: [attributes] [modifiers] "interface" _name [type_parameters] [base_list] [type_parameter_constraints] _type_body,
    record_declaration: [attributes] [modifiers] "record" ["class" | "struct"] _name [type_parameters] [record_parameters] [base_list] [type_parameter_constraints] _type_body,
    // `partial class A(int x);`, `class E : Exception;`: a type may have no body.
    _type_body: class_body [";"] | ";",
    record_parameters: "(" (parameter %? ",") ")",
    enum_declaration: [attributes] [modifiers] "enum" _name (BRANCH type_alternative)* [":" _type] (enum_body [";"] | ";"),
    union_declaration: [attributes] [modifiers] KW_UNION _name [type_parameters] union_cases [base_list] [type_parameter_constraints] _type_body,
    union_cases: "(" (_type %? ",") ")",
    enum_body: "{" (enum_member %? ",") "}",
    enum_member: [attributes] _name ["=" _expression],
    delegate_declaration: [attributes] [modifiers] "delegate" ["ref" ["readonly"]] _type _name [type_parameters] formal_parameters [type_parameter_constraints] ";",
    // The receiver list is a parameter list whose name is optional
    // (extension(int), extension(BitArray bitArray)), and the body is an
    // ordinary class body.
    extension_declaration: "extension" [type_parameters] extension_receiver [type_parameter_constraints] class_body,
    extension_receiver: "(" (_extension_parameter %? ",") ")",
    _extension_parameter: [attributes] _parameter_modifier* _type [_name],

    // `class B(int x) : A(x), I`: a primary constructor passes its base arguments
    // in the base list.
    base_list: ":" _base_type ("," _base_type)*,
    _base_type: _type [arguments],
    _nullable_mark: "?" | NULLABLE | QUESTION_INDEX,
    // `where T : class, new() where U : struct`: C# opens a fresh `where` for
    // every type parameter, and the rule held one clause whose commas were
    // misread as more constraints — so a second clause was an ERROR on the
    // declaration (138 corpus files write two).
    type_parameter_constraints: type_parameter_constraint+,
    type_parameter_constraint: "where" _name ":" _constraint_item ("," _constraint_item)*,
    // where T : allows ref struct: C# 13's anti-constraint says a type argument
    // may be a ref struct. It starts with an identifier, so _type took "allows"
    // and left ref struct as an ERROR (21 files).
    _constraint_item: "class" [_nullable_mark] | "struct" | "default" | &(KW_NOTNULL) KW_NOTNULL | &(KW_UNMANAGED) KW_UNMANAGED | new_constraint | &(_name "ref") allows_constraint | _type,
    // "allows" is a contextual keyword, so the lexer gives it IDENT and the DSL
    // has no literal for that text: _name matches it, then the two keywords.
    allows_constraint: _name "ref" "struct",
    new_constraint: "new" empty_arguments,
    empty_arguments: "(" ")",
    type_parameters: "<" (type_parameter %? ",") _gt,
    type_parameter: [attributes] ["in" | "out"] _name,

    class_body: "{" _class_member* "}",
    // Every predicate reads the attributes again, so the common members come
    // first; `record R(int x)` would read as a method that returns `record`.
    _class_member:
        &([attributes] [modifiers] "record" ["class" | "struct"] _name) record_declaration
        | &([attributes] [modifiers] _type _member_name [type_parameters] formal_parameters) method_declaration
        | &([attributes] [modifiers] _type _member_name "=>") expression_bodied_member
        | &([attributes] [modifiers] _type _member_name (BRANCH property_alternative)* property_body) property_declaration
        | &([attributes] [modifiers] "~" _name) destructor_declaration
        // extension(BitArray bitArray) { ... }, extension<T>(List<T> list) { ... }:
        // C# 14's extension block is a member of a static class. The lexer mints
        // the keyword only where a receiver list can start, so no constructor or
        // field can be confused with one.
        | &("extension") extension_declaration
        | &([attributes] [modifiers] _name formal_parameters) constructor_declaration
        | &([attributes] [modifiers] "static" _name formal_parameters) constructor_declaration
        | &([attributes] [modifiers] "class") class_declaration
        | &([attributes] [modifiers] "struct") struct_declaration
        | &([attributes] [modifiers] "interface") interface_declaration
        | &([attributes] [modifiers] "enum") enum_declaration
        | &([attributes] [modifiers] KW_UNION) union_declaration
        // public delegate void F(int x): a nested delegate is a type declaration,
        // and the member list had no alternative for one, so the type parsed as
        // a function pointer that was missing its star and the declaration was
        // an ERROR (23 files). The predicate asks for a return type after
        // delegate, so delegate*<...> stays a function pointer field.
        | &([attributes] [modifiers] "delegate" ["ref" ["readonly"]] _type _name [type_parameters] formal_parameters) delegate_declaration
        | &([attributes] [modifiers] ["implicit" | "explicit"] [_explicit_interface] "operator" ["checked"] _type formal_parameters) conversion_operator_declaration
        // static byte IAdditionOperators<byte, byte, byte>.operator +(byte, byte):
        // an explicit interface implementation names the interface before
        // operator. The interface is read as a name and its type arguments,
        // never through _type, which would take the "." for a qualified type.
        | &([attributes] [modifiers] _type _explicit_interface "operator") operator_declaration
        | &([attributes] [modifiers] _type "operator") operator_declaration
        // `public static implicit operator T(Source s)`: a conversion writes no
        // return type and puts the target type after `operator`, so the
        // shape the rule above expects (`_type "operator"`) never held one and
        // every converting operator was an ERROR in its own member.
        | &([attributes] [modifiers] ("implicit" | "explicit") "operator") conversion_operator_declaration
        | &([attributes] [modifiers] _type [_explicit_interface] "this") indexer_declaration
        | &([attributes] [modifiers] "event") event_declaration
        // `List<int> rows = null;` compares, read as an expression.
        | &([attributes] [modifiers] _type _name ("=" | "," | ";" | dimensions)) field_declaration
        // A preprocessor conditional can split a member in two: `bool X =>`
        // above `#if`, `true;` in one branch and a whole statement in the other.
        // The second branch is then code where a member is expected, and with no
        // alternative for it the whole line was one ERROR (newtonsoft
        // CustomerDataSet.cs, Helpers.cs: a call atom the CST never wrote).
        // A member declaration is tried first, so nothing valid moves.
        | branch_tail
        | &(_expression ";") expression_statement
        | ";",

    method_declaration: [attributes] [modifiers] _type _member_name [type_parameters] formal_parameters (BRANCH member_alternative)* [type_parameter_constraints] (block | "=>" _ref_expression ";" (BRANCH "=>" _ref_expression ";")* | ";"),
    expression_bodied_member: [attributes] [modifiers] _type _member_name "=>" _ref_expression ";" (BRANCH "=>" _ref_expression ";")*,
    constructor_declaration: [attributes] [modifiers] _name formal_parameters (BRANCH member_alternative)* [constructor_initializer (BRANCH constructor_initializer)*] (block | "=>" _expression ";" (BRANCH "=>" _expression ";")* | ";"),
    constructor_initializer: ":" ("base" | "this") arguments,
    destructor_declaration: [attributes] [modifiers] "~" _name empty_arguments (block | "=>" _expression ";" (BRANCH "=>" _expression ";")* | ";"),
    property_declaration: [attributes] [modifiers] _type _member_name (BRANCH property_alternative)* property_body [property_tail],
    property_tail: "=" (_declared_value | array_initializer) ";" | ";",
    property_body: "{" accessor_declaration* "}",
    // `public int P { get => 1; set => _p = value; }`: an expression-bodied
    // accessor is written with `=>` and no block, and the grammar only knew the
    // block and the `;`, so every property with one failed to parse and took the
    // whole file's record with it.
    accessor_declaration: [attributes] [modifiers] ("get" | "set" | "init" | "add" | "remove") (block | "=>" _ref_expression ";" | ";"),
    // `set => _f = value;` is the same rule's third alternative: the arrow body
    // is a value, and a rule that knew only the block and the `;` made every
    // arrow accessor one ERROR.
    // `public object this[int i] => GetItem(i);`: an indexer may be
    // expression-bodied, and only the accessor form was in the rule.
    indexer_declaration: [attributes] [modifiers] _type [_explicit_interface] "this" indexer_parameters (property_body [property_tail] | "=>" _ref_expression ";"),
    indexer_parameters: "[" (parameter %? ",") "]",
    event_declaration: [attributes] [modifiers] "event" _type _member_name event_tail,
    // `event A Added, Removed;`: one declaration may name several events.
    event_tail: event_accessors | ["=" _expression] ("," _variable_declarator)* ";",
    event_accessors: "{" accessor_declaration* "}",
    // static abstract T operator +(T left, T right);: an interface operator
    // has no body, and only the block and arrow forms were in the rule, so the
    // missing body was an ERROR (12 files, all System.Numerics interfaces).
    // checked operators write checked between operator and its token.
    operator_declaration: [attributes] [modifiers] ["implicit" | "explicit"] _type _operator_name formal_parameters (block | "=>" _expression ";" | ";"),
    _operator_name: _explicit_operator_name | "operator" ["checked"] _operator_token,
    _explicit_operator_name: _explicit_interface "operator" ["checked"] _operator_token,
    // `IList<T>.`, `global::System.IFoo.`: the interface a member implements,
    // through the dot before `this` or `operator`.
    _explicit_interface: (_type_name [type_arguments] ("." | "::"))+,
    // `public static explicit operator System.Reflection.Metadata.AssemblyDefinitionHandle
    // (System.Reflection.Metadata.EntityHandle handle)`: a conversion operator names
    // its target type AFTER `operator`, so the type the arm expected in front of
    // the keyword was `explicit` itself and every conversion operator - 180 corpus
    // files, and the whole body of each ref assembly - failed to parse.
    conversion_operator_declaration: [attributes] [modifiers] ["implicit" | "explicit"] [_explicit_interface] "operator" ["checked"] _type formal_parameters (block | "=>" _expression ";" | ";"),
    _operator_token: PLUS | MINUS | STAR | SLASH | PERCENT | AMP | PIPE | CARET | BANG | TILDE | EQ | NE | LT | GT | LE | GE | INCREMENT | DECREMENT | "true" | "false"
        | "<<" | GT_JOINED [GT_JOINED] (">" | ">=") | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=",
    branch_tail: BRANCH (":" _else_value ";" | "=>" _ref_expression ";" | "=" (_declared_value | array_initializer) ";"),
    field_declaration: [attributes] [modifiers] _type _variable_declarator ("," _variable_declarator)* ";",
    // `bool[] values = { true, false };`: a declaration may initialise from a bare
    // array initialiser, which is not an expression, so the declarator held no
    // form for one and every such declaration was one ERROR.
    // `fixed byte _buffer[16];`: a fixed-size buffer writes its length after the
    // name; `bool[] values = { true, false };`: a declaration may initialise from
    // a bare array initialiser, which is not an expression. Either form held no
    // rule and made the whole declaration one ERROR.
    _variable_declarator: _name [dimensions] ["=" (BRANCH "return")* (_declared_value | array_initializer)],

    // ---- types ----

    _type: precedence _type_head {
        // `byte* Base;`: a pointer type writes its `*` after the type it points
        // at, and only the prefix form was in the table, so every pointer
        // declaration was one ERROR and the file fell back (C# corpus: 26 files
        // carry a pointer declarator). `**` is the same operator twice.
        postfix "*" => pointer_type,
        postfix _nullable_mark => nullable_type,
        postfix type_arguments => generic_type,
        postfix "." _type_name => qualified_type,
        postfix "::" _type_name => alias_qualified_type,
        postfix dimensions => array_type,
        postfix &(BRANCH _type_head) BRANCH _type => alternative_type,
    },
    // The type after `is` and `as`: a `?` there ends a nullable type only where no
    // operand follows, or `x is T ? a : b` would lose its conditional.
    _tested_type: precedence _type_head {
        postfix NULLABLE | QUESTION_INDEX => nullable_type,
        postfix &(type_arguments) type_arguments => generic_type,
        postfix "." _type_name => qualified_type,
        postfix "::" _type_name => alias_qualified_type,
        postfix &(rank_specifier) rank_specifier => array_type,
    },
    rank_specifier: "[" ","* "]",
    // `delegate* unmanaged<void*, void*, int> callback`: a function pointer type —
    // the shape every interop binding writes — had no rule at all, so each one
    // was an ERROR in the member that held it (119 corpus files). The calling
    // convention is a name (`unmanaged`, `managed`) with an optional ABI
    // (`unmanaged[Cdecl]`), and `delegate*<int, void>` writes none.
    _type_head: _type_name | _predefined_type | tuple_type | function_pointer_type,
    function_pointer_type: "delegate" "*" [function_pointer_convention] _pointed_signature,
    _pointed_signature: "<" (_pointed_parameter % ",") _gt,
    _pointed_parameter: ["ref" ["readonly"] | "in" | "out"] _type,
    function_pointer_convention: (KW_UNMANAGED | IDENT) [abi_specifier],
    abi_specifier: "[" (_name % ",") "]",
    _predefined_type:
        "bool" | "byte" | "sbyte" | "short" | "ushort" | "int" | "uint" | "long" | "ulong"
        | "char" | "float" | "double" | "decimal" | "object" | "string" | "void",
    tuple_type: "(" _tuple_element "," _tuple_element ("," _tuple_element)* ")",
    // `(Type, string)`, `(int count, string name)`, `(Vector128<byte>, ...)`:
    // a tuple element names its type and may leave the name out. The required
    // name made a tuple type without names two ERRORs, and
    // `Dictionary<(Type, string), T>` cost its whole file (87 files carried a
    // tuple type); in a method's return type the same ERROR swallowed the body
    // with it, which is what took the runtime's whole vector and Number code.
    _tuple_element: _type [_name],
    dimensions: "[" ("," | _expression)* "]",
    // typeof(IDictionary<,>), DebuggerProxy<,,>: an unbound generic type leaves
    // its arguments empty, and the list required a type in every slot, so each
    // comma was an ERROR (24 files).
    type_arguments: "<" _type? ("," _type?)* _gt,
    _gt: ">" | GT_END | GT_JOINED,
    _ended_type_arguments: "<" (_type %? ",") GT_END,
    formal_parameters: "(" (parameter %? ",") ")",
    // `scoped ref int d`, `ref readonly int e`: a parameter writes two of these
    // and the rule allowed one, so every such signature was one ERROR (62 corpus
    // files write `scoped ref`, 183 `ref readonly`).
    // `Guid id = default(Guid)`, `int n = default`: a parameter default is a
    // value, and `default` is kept out of `_primary` on purpose (it also labels
    // a switch section), so the parameter rule names `default_expression`
    // itself. Without it every signature with a defaulted parameter was one
    // ERROR and the whole file fell back to the lexer (180 rows in the corpus).
    // `string key!!` is the null check .NET wrote before `ThrowIfNull`.
    parameter: &(KW_ARGLIST) KW_ARGLIST | [attributes] _parameter_modifier* _type _name ["!" FORGIVE] ["=" _expression@assign],
    _parameter_modifier: "this" | "ref" | "out" | "in" | "params" | "scoped" | "readonly",
    arguments: "(" (_argument %? ",") ")",
    // `f(timeout: 5, default)` and `new Foo(reader, path: null)`: a named
    // argument is `name ":" value`, and only the attribute grammar knew the
    // form. Without it every call that names an argument was an ERROR, and the
    // whole enclosing method went with it.
    _argument:
        &(_name ":") named_argument
        | &(("ref" | "out" | "in") _type _name) out_declaration
        | ("ref" | "out" | "in") _expression
        | _expression,
    named_argument: _name ":" _argument_value,
    // `Read(count: out _)`: a named argument may be passed by reference too.
    _argument_value: &(("ref" | "out" | "in") _type _name) out_declaration | ["ref" | "out" | "in"] _expression,
    out_declaration: ("ref" | "out" | "in") _type _name,

    // ---- statements ----

    block: "{" _statement* "}",
    _statement:
        // `static Span<char> TrimFallback(Span<char> span) { ... }`: a local
        // function is a member inside a block, and the local declaration shape
        // matched it first (`Span<char> TrimFallback`), so the `(` was an ERROR
        // and the whole enclosing member fell back (MemoryExtensions.Trim.cs).
        // The predicate asks for the parameter list, which no local declaration
        // can have, so the two never stand in the same place.
        &([attributes] _local_modifiers _type _name [type_parameters] formal_parameters) local_function
        | &(_local_modifiers _type _name ["="]) local_variable_declaration
        // await using var e = ...: the declaration form takes the same await
        // prefix as the block form, and only the block form was a statement.
        | &("await" "using" _local_modifiers _type _name "=") await_using_declaration
        | &("using" _local_modifiers _type _name "=") using_declaration
        | &([attributes] [modifiers] "class" _name) class_declaration
        | &([attributes] [modifiers] "struct" _name) struct_declaration
        | &([attributes] [modifiers] "interface" _name) interface_declaration
        | &([attributes] [modifiers] "record" ["class" | "struct"] _name) record_declaration
        | &(_name ":") labeled_statement
        | &("default" ":") switch_default_label
        | using_statement
        | _plain_statement,
    _plain_statement:
        block
        | branch_tail
        | BRANCH _statement
        | ";"
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | foreach_statement
        | switch_statement
        | try_statement
        | lock_statement
        | return_statement
        | &("throw") throw_statement
        | break_statement
        | continue_statement
        | goto_statement
        | yield_statement
        | checked_statement
        | unsafe_statement
        | fixed_statement
        | expression_statement,

    local_variable_declaration: _local_modifiers _type _variable_declarator ("," _variable_declarator)* ";",
    local_function: [attributes] _local_modifiers _type _name [type_parameters] formal_parameters [type_parameter_constraints] (block | "=>" _ref_expression ";" | ";"),
    using_declaration: "using" _local_modifiers _type _variable_declarator ("," _variable_declarator)* ";",
    await_using_declaration: "await" using_declaration,
    labeled_statement: _name ":" _statement,
    switch_default_label: "default" ":",
    if_statement: "if" parenthesized_expression _statement ["else" _statement],
    while_statement: "while" parenthesized_expression _statement,
    do_statement: "do" _statement "while" parenthesized_expression ";",
    for_statement: "for" for_header _statement,
    for_header: "(" [_for_init] ";" [_expression] ";" [_expression ("," _expression)*] ")",
    _for_init:
        &(_local_modifiers _type _name) _local_modifiers _type _variable_declarator ("," _variable_declarator)*
        | _expression ("," _expression)*,
    // await foreach (var x in source): the async form writes await in front.
    foreach_statement: ["await"] "foreach" foreach_header _statement,
    // `foreach ((A a, B b) in pairs)`, `foreach (var (k, v) in map)`: the loop
    // may take its element apart.
    foreach_header: "(" _foreach_target "in" _expression ")",
    _foreach_target: &(_local_modifiers _type _name "in") _local_modifiers _type _name | _expression@cond,
    switch_statement: "switch" parenthesized_expression switch_body,
    switch_body: "{" switch_section* "}",
    // `x switch { Pattern when guard => value, ... }`: each arm is a pattern,
    // an optional guard, and the value. The guard is read below the lambda
    // tier, or `when flag => 1` would read `flag => 1` as a lambda.
    switch_expr_body: "{" (switch_expr_arm %? ",") "}",
    switch_expr_arm: _pattern_chain (["when" _expression] ARM_ARROW | "=>") _expression,
    switch_section: (switch_label ":" | "default" ":") _statement*,
    switch_label: "case" _case_pattern ["when" _expression],
    // A pattern is what `is`, `case` and a switch arm take: a type with an
    // optional shape and name (`Point { X: 1 } p`), a shape alone, a list, a
    // comparison (`> 4`), a constant, or patterns joined by `and`, `or`, `not`.
    _pattern_chain: _pattern ((KW_AND | KW_OR) _pattern)*,
    _pattern:
        &(KW_NOT) KW_NOT _pattern
        | &("var" positional_pattern) "var" positional_pattern
        // `case (char)0x9:` is a cast, `(> 1 and < 5)` and `(var a, 0)` are not.
        | &(cast_type _pattern_cast_operand) _expression@shift
        | &(positional_pattern) positional_pattern [pattern_object] [_designator_name]
        | &(list_pattern) list_pattern [_designator_name]
        // `Max - 1`: an operator after the name makes it a constant, not a type.
        | &(_dotted_name ("+" | "-" | "/" | "%" | "<<" | GT_JOINED)) _expression@shift
        | &(_dotted_name ("|" | "&" | "^")) _expression@bor
        | &(_tested_type) _tested_type [positional_pattern] [pattern_object] [_designator_name]
        | pattern_object [_designator_name]
        | relational_pattern
        | _expression@shift,
    _pattern_cast_operand: &(cast_type) cast_type | parenthesized_expression | _literal | IDENT | "-" | "~" | "unchecked" | _predefined_type,
    // `case A | B:`: a label may be a constant expression no pattern can hold.
    _case_pattern: &(_literal ("|" | "&" | "^")) _expression@bor | _pattern_chain,
    relational_pattern: ("<" | "<=" | ">" | ">=") _expression@shift,
    positional_pattern: "(" (_pattern_member %? ",") ")",
    list_pattern: "[" (_list_pattern_item %? ",") "]",
    _list_pattern_item: &(SPREAD) slice_pattern | _pattern_chain,
    slice_pattern: SPREAD [_pattern_chain],
    spread_element: SPREAD [_expression],
    // `_items = [];`, `return [a, ..rest];`: C# 12's collection expression. The
    // expression table had no `[` at all, so every one was an error node, and
    // the recovery after it filed the next `_items[index] = value` under the
    // target `index`.
    collection_expression: "[" [collection_items] "]",
    collection_items: _collection_item %? ",",
    // A range element starts with `..` too (`[1..2]`), and a spread is what
    // `[..a]` means, so the spread is taken only when its token is there.
    _collection_item: &(SPREAD) spread_element | _expression,
    pattern_object: "{" [pattern_members] "}",
    pattern_members: _pattern_member %? ",",
    // `{ Owner.Name: "x" }`: a member may be a path.
    _pattern_member: &(_dotted_name ":") _dotted_name ":" _pattern_chain | _pattern_chain,
    _dotted_name: (_name | _predefined_type) (("." | "::") _type_name)*,
    // A designator is a plain name: `o is string s` binds `s`, but in
    // `o is A or B` the `or` is a combinator, never a binder named `or`.
    // `when` is not a designator: `_ when flag => 1` is a discard with a guard,
    // and the designator would take `when` as its name and fail on `flag`.
    _designator_name:
        IDENT | "async" | "record" | "partial" | "get" | "set" | "init" | "add"
        | "remove" | "value" | "required" | "global" | "dynamic" | "scoped"
        | "yield" | "alias" | "file" | KW_VAR | KW_UNMANAGED | KW_NOTNULL,
    try_statement: "try" block catch_clause* [finally_clause],
    catch_clause: "catch" [catch_declaration] ["when" parenthesized_expression] (BRANCH "catch" [catch_declaration] ["when" parenthesized_expression])* block,
    // `catch (ArgumentException) { }` and `catch (FormatException) when (p)`: the
    // type alone catches every instance of it, and the required name turned the
    // whole try block into an ERROR on the clause.
    catch_declaration: "(" [_local_modifiers] _type [_name] ")",
    finally_clause: "finally" block,
    // await using (resource): the async form writes await in front.
    using_statement: ["await"] "using" using_header _statement,
    // `using (n)`, `using (data)`: the header's resource is an expression, and
    // only a declared one writes a type and a name first. Requiring the
    // declaration made every plain `using (expr)` - and the chained
    // `using (a)\nusing (b)\n{ ... }` that the interop files are written in - an
    // ERROR after the header (104 C# files with a chained header).
    // using (responder), using (writer.PushSequence()): the declaration prefix
    // is optional, but an optional *sequence* does not backtrack here, so _type
    // took the expression's name and the missing = was an ERROR (43 files). The
    // predicate asks for the whole declaration shape first, the same way the
    // statement rule tells a local function from a local variable.
    using_header: "(" _using_header_tail ")",
    _using_header_tail:
        &(_local_modifiers _type _name "=") _local_modifiers _type _variable_declarator ("," _variable_declarator)*
        | _expression,
    lock_statement: "lock" parenthesized_expression _statement,
    checked_statement: ("checked" | "unchecked") block,
    unsafe_statement: "unsafe" block,
    fixed_statement: "fixed" fixed_header _statement,
    fixed_header: "(" [_local_modifiers] _type _variable_declarator ("," _variable_declarator)* ")",
    return_statement: "return" [_declared_value] ";",
    throw_statement: "throw" [_expression] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    goto_statement: "goto" ("case" _expression | "default" | _name) ";",
    yield_statement: "yield" ("return" _expression | "break") ";",
    expression_statement: _expression ";",
    // `(a + b)`, `return (src, hexMap);`, `(int a, var b) = pair;`: one rule, for a
    // tuple is known only at its comma, and a predicate that looked for it read
    // every nested parenthesis twice at each level.
    parenthesized_expression: "(" _tuple_element_value ("," _tuple_element_value)* ")",
    // `(Hash: h, Seed: s)`: a tuple element may carry a name. The predicate
    // keeps `(a ? b : c)` an expression: only `name :` is a name.
    named_tuple_element: _name ":" _expression,

    // ---- expressions ----

    _expression: precedence _primary {
        // x = ref y: the value of an assignment may be a ref expression
        // (a ref local or a ref field in a constructor), and only the plain
        // value was read, so every `= ref` was an ERROR (6 files).
        assign: right "=" ["ref"] | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" | GT_JOINED GT_JOINED ">=" | "??=" => assignment_expression,
        left BRANCH => alternative_expression,
        cond: postfix "?" _ref_expression ":" (BRANCH _ref_expression ":")* _else_value => conditional_expression,
        // `arr[1..^1]`, `Take(0..5)`, `[..]`: C# 8's range operator, with an
        // omitted operand on either side. `..` was only a spread inside a
        // collection or a list pattern, so a range anywhere else was an ERROR.
        range: postfix ".." [_expression@nullish] => range_expression,
        nullish: left "??" => binary_expression,
        left "||" => binary_expression,
        left "&&" => binary_expression,
        bor: left "|" => binary_expression,
        xor: left "^" => binary_expression,
        band: left "&" => binary_expression,
        eq: left "==" | "!=" => binary_expression,
        // `Comparer<T>.Default`, `Helper<int, string>.Bar()`: a generic name as
        // the receiver of a member access or a static call. Without it `<` read
        // as a comparison and the `>` closed it with a MISSING operand. The
        // predicate keeps `a < b > c` a comparison: only `Name<...>.` is a name.
        generic_name: postfix &(_ended_type_arguments) type_arguments => generic_type,
        rel: left "<" | ">" | "<=" | ">=" => binary_expression,
        postfix "as" _tested_type => binary_expression,
        // `o is string s`, `o is not null`, `o is { Length: 0 }`: the right
        // side of `is` is a pattern (a type with an optional designator, a
        // constant, or a property pattern), not an expression. Read as a
        // binary operand, the designator after the type was one MISSING per
        // line and the whole file fell back (C# corpus: 15 files).
        type_test: postfix "is" _pattern_chain => is_pattern,
        shift: left "<<" | GT_JOINED ">" | GT_JOINED GT_JOINED ">" => binary_expression,
        add: left "+" | "-" => binary_expression,
        mul: left "*" | "/" | "%" => binary_expression,
        // `span[^1]`, `arr[^i]`: C# 8's index-from-end is a prefix `^`, and the
        // table only knew it as xor, so every `[^n]` was an ERROR inside its
        // subscript and took the statement with it (MemoryExtensions.Trim.cs).
        unary: prefix "+" | "-" | "!" | "~" | "++" | "--" | "await" | "&" | "*" | "^" => unary_expression,
        postfix "++" | "--" => postfix_expression,
        postfix arguments => invocation_expression,
        postfix "?." _name => conditional_member_access,
        // `files?` with `.Skip(1)` on the next line.
        postfix NULLABLE "." _name => conditional_member_access,
        postfix "?." arguments => conditional_invocation,
        postfix "." _name => member_access,
        // `p->field`: a pointer member access. `->` was a token with no rule,
        // so every unsafe pointer body was an ERROR; the one-pass reader
        // already joins it like a dot.
        postfix ARROW2 _name => member_access,
        // `global::System.Math.Max(1, 2)`: the alias qualifier is a name
        // separator in expressions too, not only in types and attributes.
        postfix "::" _name => alias_qualified_expression,
        postfix "." type_arguments _name => member_access,
        postfix subscript => element_access,
        postfix QUESTION_INDEX subscript => element_access,
        postfix "!" | FORGIVE => null_forgiving,
        with_expr: postfix "with" object_initializer => with_expression,
        // `x switch { null => 0, _ => x }`: a switch expression is a postfix on
        // the value it switches on. Without it the whole initialiser was an
        // ERROR and the CST dropped the subject and every arm (the lexer kept
        // them), so every such expression was a lost row.
        switch_expr: postfix "switch" switch_expr_body => switch_expression,
        postfix &(type_arguments arguments) type_arguments arguments => generic_invocation,
    },

    _else_value: ["ref"] _expression@cond,

    _primary:
        &(lambda_parameters "=>") lambda_expression
        | &(_lambda_modifier* _tested_type lambda_parameter_list "=>") typed_lambda_expression
        | &(definite_cast_type) cast_expression
        | &(cast_type _cast_operand) cast_expression
        | &("var" tuple_designation) "var" tuple_designation
        | parenthesized_expression
        | collection_expression
        // `a[..5]`, `a[..]`: a range that starts the expression. Read here and
        // not in the precedence table so it does not compete with the spread of
        // a collection or a list pattern, which start with the same token.
        | range_prefix
        | _literal
        | _name
        | "this"
        | "base"
        | &("new" array_specifier) implicit_array_creation
        | &("new" tuple_type dimensions) object_creation
        | &("new" arguments) implicit_creation
        // `Error = delegate(object sender, ErrorEventArgs args) { ... }`: C# 2's
        // anonymous method is a value, and the grammar only knew `delegate`
        // as the head of a type declaration, so every handler written that
        // way failed inside its initialiser.
        | anonymous_method
        | &(("async" | "static") "delegate") ("async" | "static") anonymous_method
        | &("new" _type) object_creation
        // Last, so no predicate reads its body: one that did would read it
        // twice a level, and test data nests anonymous objects a dozen deep.
        | anonymous_object
        // `x ?? throw new ArgumentNullException(nameof(x))`, `=> throw new
        // NotImplementedException()`: C# 7 put `throw` in expression position,
        // and the grammar only knew it as a statement, so every null-coalescing
        // guard and every throw-bodied member failed (NotImplementedException
        // alone: 58 files).
        | throw_expression
        | query_expression
        | typeof_expression
        | sizeof_expression
        | nameof_expression
        | checked_expression
        | _predefined_type
        | stackalloc_expression
        // `F(default)`, `x = default`, `=> default`: the zero value is an
        // expression. The word also labels a switch section, and a section's
        // statement list would swallow that label -- `_statement` reads it as a
        // label statement below, so both meanings stay.
        | default_expression,
    _literal:
        INTEGER | FLOAT | CHAR | STRING | VERBATIM_STRING | INTERPOLATED_STRING | RAW_STRING
        | "true" | "false" | "null",
    // `default` and `default(T)`: the value of the type's zero state. The word
    // was left out of the language because it also labels a switch section, and
    // that label is matched by `switch_section` before any statement is tried,
    // so the two never meet.
    default_expression: "default" [parenthesized_type],
    // The value of a declarator, which may be `default`. `default` is kept out
    // of `_primary` on purpose: it also labels a switch section, and a statement
    // list that could start one would swallow the label (`default:` became an
    // expression statement and an error node at the colon).
    // The full expression, not the assignment tier: `Func<int, int> f = x => x`
    // puts a lambda where the value goes, and the lambda postfix sits above that
    // tier, so every lambda initialiser was an error.
    _declared_value: ["ref"] _expression,
    // static () => 1, async x => await f(x): a lambda may carry the static and
    // async modifiers, and the parameter list had no place for them, so the
    // whole argument was an ERROR (10 files).
    lambda_expression: lambda_parameters "=>" _lambda_body,
    typed_lambda_expression: _lambda_modifier* _tested_type lambda_parameter_list "=>" _lambda_body,
    lambda_parameters: _lambda_modifier* lambda_parameter_clause,
    lambda_parameter_clause: lambda_parameter_list | _name,
    lambda_parameter_list: "(" (lambda_parameter %? ",") ")",
    _lambda_modifier: "static" | "async",
    lambda_parameter: [attributes] _parameter_modifier* _lambda_name ["=" _expression@cond],
    _lambda_name: &(_type _name) _type _name | _name,
    cast_type: "(" _type ")",
    cast_expression: cast_type _expression@unary,
    // `(OverrideMode)(_mode & ModeMask)`, `(ExpressionType)(-1)`: the spec reads
    // `(x)(y)` as a cast whatever `x` is (12.9.7). With no parenthesised operand
    // here the pair was an invocation of a parenthesised name: the cast type was
    // lost and the lexer's return value never paired. `(T)(object)v` is a cast
    // of a cast, and `(object)` is a type, not a parenthesised expression.
    // `(uint)char.ConvertToUtf32(a, b)`: a predefined type may lead a static call,
    // and no _cast_operand form started there, so the cast became a parenthesised
    // expression plus an ERROR and the call inside it was lost
    // (CustomEncoderReplacementFallback.cs).
    _cast_operand: _literal | _name | "this" | "base" | "new" | "typeof" | "sizeof" | "nameof" | "default" | "delegate"
        | "checked" | "unchecked" | "stackalloc" | "await" | KW_FROM | "!" | "~" | &(cast_type) cast_type | parenthesized_expression | _predefined_type,
    // `(int)-x`, `(byte*)&y`, `(ReadOnlySpan<int>)[1, 2]`: a type no expression can
    // spell makes the parentheses a cast whatever operand follows.
    definite_cast_type: "(" _definite_type ")",
    _definite_type: _predefined_type _type_mark* | function_pointer_type _type_mark*
        | _type_name (("." | "::") _type_name)* (type_arguments _type_mark* | _type_mark+),
    _type_mark: "*" | _nullable_mark | rank_specifier,
    // `ref x` is an expression that may only stand where a value is stored or
    // returned: `ref int a = ref b;`, `return ref x;`, `=> ref x`. Written as a
    // prefix operator of the expression table it collided with an argument's
    // `ref x` (a call's argument and a value position start the same way), so
    // the prefix is read here, at the three places that take one, and a ref
    // local and a ref return stop being one ERROR each.
    _ref_expression: ["ref"] _expression,
    _lambda_body: block | _ref_expression,
    object_creation: "new" _type [arguments] [object_initializer],
    anonymous_method: "delegate" [formal_parameters] block,
    implicit_creation: "new" arguments [object_initializer],
    implicit_array_creation: "new" array_specifier+ [array_initializer],
    array_specifier: array_size_specifier | array_rank_specifier,
    array_size_specifier: "[" [_expression] "]",
    array_rank_specifier: "[" ","+ "]",
    anonymous_object: "new" anonymous_body,
    anonymous_body: "{" (_anonymous_member %? ",") "}",
    _anonymous_member: &(_name "=") _name "=" _expression | _expression,
    object_initializer: "{" (_initializer_item %? ",") "}",
    // `int[,] table = { { 00, 02 }, { 06, 01 } }`: a multidimensional initialiser
    // nests its rows, and an item could only be an expression - a brace is
    // not one - so every row was an ERROR of its own (the four Lunisolar
    // calendars: 1,562 error nodes in KoreanLunisolarCalendar.cs alone).
    _initializer_item:
        &(_name "=") _name "=" _member_value
        // `[key] = value`: an indexer entry, not a collection expression.
        | &(subscript "=") subscript "=" _member_value
        | array_initializer
        | _expression,
    // `Converters = { a, b }`: a member's own initialiser has no `new`.
    _member_value: array_initializer | _ref_expression,
    array_initializer: "{" (_initializer_item %? ",") "}",
    subscript: "[" (_argument %? ",") "]",
    range_prefix: SPREAD [_expression@assign],
    throw_expression: "throw" _expression,
    typeof_expression: "typeof" parenthesized_type,
    sizeof_expression: "sizeof" parenthesized_type,
    nameof_expression: "nameof" nameof_arguments,
    nameof_arguments: "(" (&(_dotted_name type_arguments) _type | _expression) ")",
    parenthesized_type: "(" _type ")",
    checked_expression: ("checked" | "unchecked" | "unsafe") checked_arguments,
    checked_arguments: "(" _expression ")",
    // `stackalloc char[64].Slice(0, n)` slices what it allocates.
    stackalloc_expression: "stackalloc" (_allocated_type dimensions | rank_specifier) [array_initializer],
    _allocated_type: precedence _type_head {
        postfix "*" => pointer_type,
        postfix type_arguments => generic_type,
        postfix "." _type_name => qualified_type,
        postfix "::" _type_name => alias_qualified_type,
    },

    // `(int a, var b) = pair;`, `var (a, b) = pair;`: a deconstruction declares
    // its names inside the tuple.
    _tuple_element_value: &(lambda_parameters "=>") lambda_expression | &(_tested_type _name) declaration_expression | &("var" tuple_designation) "var" tuple_designation | &(_name ":") named_tuple_element | _expression,
    declaration_expression: _type _name,
    tuple_designation: "(" (_designation % ",") ")",
    _designation: _name | tuple_designation,

    // ---- queries ----

    // `from x in xs where x.Ok orderby x.Name select x`.
    query_expression: from_clause _query_body,
    _query_body: _query_clause* (select_clause | group_clause) [query_continuation],
    query_continuation: "into" _name _query_body,
    _query_clause: from_clause | let_clause | where_clause | join_clause | orderby_clause,
    from_clause: "from" _range_variable "in" _expression,
    _range_variable: &(_type _name) _type _name | _name,
    let_clause: "let" _name "=" _expression,
    where_clause: "where" _expression,
    join_clause: "join" _range_variable "in" _expression "on" _expression "equals" _expression ["into" _name],
    orderby_clause: "orderby" _ordering ("," _ordering)*,
    _ordering: _expression ["ascending" | "descending"],
    select_clause: "select" _expression,
    group_clause: "group" _expression "by" _expression,

    // `object IEnumerator.Current { get { … } }`, `void IDisposable.Dispose()`:
    // an explicit interface implementation names its member with a dotted
    // name, and a property written that way failed to parse at all, so the
    // whole file fell back on one member (104 corpus files).
    // A member name may also START with a generic interface:
    // `ICollection<JToken?> IDictionary<string, JToken?>.Values` begins its
    // name with `IDictionary<...>` because the return type is the
    // `ICollection`, and that form failed to parse and took the class body
    // with it. The predicate asks for a dot after the segment, so a generic
    // method's `Foo<T>(` - no dot - keeps its own `type_parameters`.
    _member_name: &(_member_segment ("." | "::")) _member_segment (("." | "::") _member_segment)* | _name,
    // `int IOptions<CacheOptions>.Value { get; }`: an explicit interface
    // implementation may name a generic interface, and a type argument
    // between the dots is not a name, so that member did not parse and took
    // its whole class body down. The segment stays behind a `.`, so a generic
    // method's `Foo<T>(` - no dot first - never reaches it and keeps its own
    // `type_parameters`.
    _member_segment: &(_name type_arguments) _name type_arguments | _name,
    _name:
        _plain_name | KW_AND | KW_OR,
    _plain_name:
        IDENT | "async" | "record" | "partial" | "where" | "get" | "set" | "init" | "add"
        | "remove" | "value" | "when" | "required" | "global" | "dynamic" | "scoped"
        | "yield" | "alias" | "not" | "file" | "extension" | "__arglist" | "var" | "unmanaged" | "notnull",
    _type_name: _name,
} }

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    match c.peek() {
        b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c'));
            WHITESPACE
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        // Unicode Space_Separator (Zs) characters are valid C# whitespace (ECMA-334 §6.3.4).
        0xc2 if c.peek_at(1) == 0xa0 => {
            c.bump_n(2);
            WHITESPACE
        }
        0xe1 if c.starts_with(b"\xe1\x9a\x80") => {
            c.bump_n(3);
            WHITESPACE
        }
        0xe2 if (c.peek_at(1) == 0x80 && matches!(c.peek_at(2), 0x80..=0x8a | 0xaf))
            || (c.peek_at(1) == 0x81 && c.peek_at(2) == 0x9f) =>
        {
            c.bump_n(3);
            WHITESPACE
        }
        0xe3 if c.starts_with(b"\xe3\x80\x80") => {
            c.bump_n(3);
            WHITESPACE
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            c.bump_n(2);
            while !c.at_end() && !c.starts_with(b"*/") {
                c.bump();
            }
            c.bump_n(2);
            COMMENT
        }
        b'#' => {
            // A preprocessor directive, and (at the start) a shebang.
            let start = c.pos();
            c.eat_while(|byte| byte != b'\n');
            let line = c.since(start);
            if never_compiled(line) {
                skip_branch(c);
            } else if consume_branch_if_header(c, line) {
                return COMMENT;
            } else if splits_fragment(c, line) {
                return BRANCH;
            }
            COMMENT
        }
        b'@' if c.peek_at(1) == b'"' => {
            c.bump_n(2);
            if verbatim_string(c) {
                utf8_string_suffix(c);
                VERBATIM_STRING
            } else {
                BAD_LITERAL
            }
        }
        b'@' if c.peek_at(1) == b'$' && c.peek_at(2) == b'"' => {
            c.bump_n(3);
            if interpolated_string(c, true) { INTERPOLATED_STRING } else { BAD_LITERAL }
        }
        b'@' if is_word_start(c.peek_at(1)) => {
            // A verbatim identifier: `@class` is the name `class`.
            c.bump();
            c.eat_while(is_word_byte);
            IDENT
        }
        // $""" ... """ and $$""" ... """: an interpolated raw string. The
        // dollars are part of the literal; the holes inside use as many braces
        // as there are dollars, and the one-pass lexer reads them (see
        // src/lexer.rs). The CST keeps the literal whole, as it does for the
        // plain raw string.
        b'$' if raw_interpolated_start(c) => {
            while c.peek() == b'$' {
                c.bump();
            }
            raw_literal(c)
        }
        b'$' if c.peek_at(1) == b'"' => {
            c.bump_n(2);
            if interpolated_string(c, false) { INTERPOLATED_STRING } else { BAD_LITERAL }
        }
        b'$' if c.peek_at(1) == b'@' && c.peek_at(2) == b'"' => {
            c.bump_n(3);
            if interpolated_string(c, true) { INTERPOLATED_STRING } else { BAD_LITERAL }
        }
        b'"' if c.starts_with(b"\"\"\"") => {
            raw_literal(c)
        }
        b'"' => {
            c.bump();
            if c.quoted(b'"', true) {
                utf8_string_suffix(c);
                STRING
            } else {
                BAD_LITERAL
            }
        }
        b'\'' => {
            c.bump();
            if c.quoted(b'\'', true) { CHAR } else { BAD_LITERAL }
        }
        b'0'..=b'9' => number(c),
        b'.' if c.peek_at(1).is_ascii_digit() => number(c),
        byte if is_word_start(byte) || word_escape(c.rest()) > 0 => {
            let start = c.pos();
            word(c);
            let word = c.since(start);
            if word == b"safe" && modifies(c.previous()) && is_word_start(next_byte(c, 0)) {
                return KW_SAFE;
            }
            // C# 15's `closed class` and `union Pet(Cat, Dog)`: names elsewhere.
            if word == b"closed" {
                let next = c.rest().trim_ascii_start();
                let modified = modifies(c.previous()) && [&b"record"[..], b"abstract", b"partial"].iter().any(|word| next.starts_with(word));
                if modified || next.starts_with(b"class ") {
                    return KW_SAFE;
                }
            }
            if word == b"union" && !ends_operand(c.previous()) && names_cases(c) {
                return KW_UNION;
            }
            // `with` copies a value only in front of an initialiser.
            if word == b"with" && next_byte(c, 0) != b'{' {
                return IDENT;
            }
            // extension(T t) and extension<T>(T t) open a C# 14 extension block.
            // Anywhere else `extension` stays an ordinary name, so the keyword
            // is minted only when the receiver list follows the word.
            if word == b"extension" && extension_block_start(c) {
                return KW_EXTENSION;
            }
            if word == b"from" && query_starts(c.rest()) {
                return KW_FROM;
            }
            match query_word(word) {
                Some(kind) if ends_operand(c.previous()) && query_word_follows(c, start, kind) => kind,
                _ => keyword(word),
            }
        }
        _ => operator(c),
    }
}

#[inline]
fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[inline]
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// An identifier, with the `\u6F22` escapes it may hold.
fn word(c: &mut Cursor) {
    loop {
        c.eat_while(is_word_byte);
        match word_escape(c.rest()) {
            0 => return,
            len => c.bump_n(len),
        }
    }
}

/// The length of the Unicode escape that `rest` starts with, or 0.
fn word_escape(rest: &[u8]) -> usize {
    let len = match rest {
        [b'\\', b'u', ..] => 6,
        [b'\\', b'U', ..] => 10,
        _ => return 0,
    };
    if rest.get(2..len).is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit)) { len } else { 0 }
}

/// Whether a token is a modifier that the contextual `safe` may stand beside.
fn modifies(kind: Kind) -> bool {
    matches!(kind, KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_INTERNAL | KW_STATIC | KW_PARTIAL | KW_EXTERN | KW_READONLY)
}

/// The words of a directive line: `# if  DEBUG` is `if` and `DEBUG`.
fn directive(line: &[u8]) -> (&[u8], &[u8]) {
    let text = line[1..].trim_ascii();
    let end = text.iter().position(|&byte| !is_word_byte(byte)).unwrap_or(text.len());
    (&text[..end], text[end..].trim_ascii())
}

/// ` Pet(` or ` Option<T>(`, all on one line.
fn names_cases(c: &Cursor) -> bool {
    let line = c.rest().split(|&byte| byte == b'\n').next().unwrap_or(&[]).trim_ascii_start();
    let end = line.iter().position(|&byte| !is_word_byte(byte)).unwrap_or(line.len());
    end > 0 && line.get(end).is_some_and(|&byte| byte == b'(' || (byte == b'<' && line[end..].contains(&b'(')))
}

/// `#if false`: the lines up to the next branch are no code in any build.
fn never_compiled(line: &[u8]) -> bool {
    let (word, condition) = directive(line);
    let end = condition.iter().position(|&byte| !is_word_byte(byte)).unwrap_or(condition.len());
    word == b"if" && &condition[..end] == b"false" && (end == condition.len() || condition[end..].trim_ascii().starts_with(b"//"))
}

/// Skips to the line of the `#else`, `#elif` or `#endif` that ends the branch.
fn skip_branch(c: &mut Cursor) {
    let mut depth = 0u32;
    while !c.at_end() {
        c.bump();
        let line = c.rest().split(|&byte| byte == b'\n').next().unwrap_or(&[]);
        if line.trim_ascii_start().starts_with(b"#") {
            match directive(line.trim_ascii_start()).0 {
                b"if" => depth += 1,
                b"else" | b"elif" | b"endif" if depth == 0 => return,
                b"endif" => depth -= 1,
                _ => {}
            }
        }
        c.eat_while(|byte| byte != b'\n');
    }
}

/// When `#if ... else if (a && #else else if (b && #endif c)` repeats the
/// `else if (` header inside `#else`/`#elif` right after `&&` or `||`, consume
/// the repeated header through `(` as a `COMMENT` so parentheses stay balanced
/// and the condition expression parses intact.
fn consume_branch_if_header(c: &mut Cursor, line: &[u8]) -> bool {
    if !matches!(c.previous(), ANDAND | OROR) || !matches!(directive(line).0, b"else" | b"elif") {
        return false;
    }
    let rest = c.rest();
    let mut i = 0;
    loop {
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
        if rest.get(i..i + 2) == Some(b"//") || rest.get(i) == Some(&b'#') {
            while i < rest.len() && rest[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        break;
    }
    if rest.get(i..i + 4) == Some(b"else") && !rest.get(i + 4).is_some_and(|&b| is_word_byte(b)) {
        i += 4;
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    if rest.get(i..i + 2) != Some(b"if") || rest.get(i + 2).is_some_and(|&b| is_word_byte(b)) {
        return false;
    }
    i += 2;
    while i < rest.len() && rest[i].is_ascii_whitespace() {
        i += 1;
    }
    if rest.get(i) != Some(&b'(') {
        return false;
    }
    c.bump_n(i + 1);
    true
}

/// Whether the closing `)` or `}` at `c.pos()` is a duplicate delimiter at the
/// end of an `#else`/`#elif` branch whose matching opener was already closed by
/// the preceding `#if` branch (e.g. `#if A true); #else false); #endif` or
/// `#if DEBUG ... } else { ... } #else goto LDone; } #endif`).
#[cold]
#[inline(never)]
fn redundant_branch_close(c: &Cursor, open: u8, close: u8) -> bool {
    let rest = c.rest();
    let mut i = 1;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
        i += 1;
    }
    if close == b')' {
        while i < rest.len() && rest[i] == b')' {
            i += 1;
            while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
                i += 1;
            }
        }
        if rest.get(i) != Some(&b';') {
            return false;
        }
        i += 1;
    }
    loop {
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
        if rest.get(i..i + 2) == Some(b"//") {
            while i < rest.len() && rest[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        break;
    }
    if rest.get(i) != Some(&b'#') {
        return false;
    }
    let dir_end = rest[i..].iter().position(|&b| b == b'\n').map_or(rest.len(), |n| i + n);
    if !matches!(directive(&rest[i..dir_end]).0, b"endif" | b"else" | b"elif") {
        return false;
    }

    // Scan backwards from c.pos() to locate the enclosing #else/#elif at depth 0,
    // and ensure the matching #if was not skipped by never_compiled.
    let before = &c.source()[..c.pos()];
    let min_offset = before.len().saturating_sub(16 * 1024);
    let mut line_end = before.len();
    let mut pp_depth = 0u32;
    let mut branch_start: Option<usize> = None;
    let mut lines_checked = 0u32;
    while line_end > min_offset && lines_checked < 256 {
        lines_checked += 1;
        let line_start = before[..line_end].iter().rposition(|&b| b == b'\n').map_or(0, |n| n + 1);
        let trimmed = before[line_start..line_end].trim_ascii_start();
        if trimmed.starts_with(b"#") {
            match directive(trimmed).0 {
                b"endif" => pp_depth += 1,
                b"if" => {
                    if pp_depth == 0 {
                        if branch_start.is_none() || never_compiled(trimmed) {
                            return false;
                        }
                        break;
                    }
                    pp_depth -= 1;
                }
                b"else" | b"elif" if pp_depth == 0 => {
                    if branch_start.is_none() {
                        branch_start = Some((line_end + 1).min(before.len()));
                    }
                }
                _ => {}
            }
        }
        if line_start == 0 {
            break;
        }
        line_end = line_start - 1;
    }
    let Some(start) = branch_start else {
        return false;
    };

    // Count open/close balance inside the #else/#elif branch before c.pos().
    let slice = &before[start..];
    let mut depth = 0i32;
    let mut j = 0;
    let mut in_block_comment = false;
    let mut at_line_start = true;
    while j < slice.len() {
        let b = slice[j];
        if in_block_comment {
            if b == b'*' && slice.get(j + 1) == Some(&b'/') {
                in_block_comment = false;
                j += 2;
                continue;
            }
            j += 1;
            continue;
        }
        if at_line_start {
            if matches!(b, b' ' | b'\t' | b'\r') {
                j += 1;
                continue;
            }
            if b == b'#' {
                while j < slice.len() && slice[j] != b'\n' {
                    j += 1;
                }
                continue;
            }
            at_line_start = false;
        }
        if b == b'\n' {
            at_line_start = true;
            j += 1;
            continue;
        }
        if b == b'/' && slice.get(j + 1) == Some(&b'/') {
            while j < slice.len() && slice[j] != b'\n' {
                j += 1;
            }
            continue;
        }
        if b == b'/' && slice.get(j + 1) == Some(&b'*') {
            in_block_comment = true;
            j += 2;
            continue;
        }
        if b == b'@' && slice.get(j + 1) == Some(&b'"') {
            j += 2;
            while j < slice.len() {
                if slice[j] == b'"' {
                    if slice.get(j + 1) == Some(&b'"') {
                        j += 2;
                    } else {
                        j += 1;
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            let q = b;
            j += 1;
            while j < slice.len() && slice[j] != q {
                j += if slice[j] == b'\\' { 2 } else { 1 };
            }
            j += 1;
            continue;
        }
        if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
        }
        j += 1;
    }
    depth <= 0
}

/// Whether the `#else` just read stands between two unfinished fragments: an
/// operand or a name before it, and another one after it.
fn splits_fragment(c: &Cursor, line: &[u8]) -> bool {
    let previous = c.previous();
    let typed = predefined_type(previous);
    if !matches!(directive(line).0, b"else" | b"elif")
        || !(typed
            || matches!(
                previous,
                IDENT | INTEGER | FLOAT | CHAR | STRING | VERBATIM_STRING | INTERPOLATED_STRING | RAW_STRING | RPAREN | GT | GT_END
                    | KW_THIS | KW_NULL | KW_TRUE | KW_FALSE | KW_VALUE | COLON | ASSIGN | SEMI
            ))
    {
        return false;
    }
    let next = c.rest().split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii_start);
    let Some(next) = next.filter(|line| !line.is_empty()).find(|line| !line.starts_with(b"#") && !line.starts_with(b"//")) else {
        return false;
    };
    if previous == SEMI {
        return next.starts_with(b"=>")
            || (next.starts_with(b":") && !next.starts_with(b"::"))
            || (next.starts_with(b"=") && !next.starts_with(b"=="));
    }
    if !is_word_start(next[0]) {
        if previous == RPAREN && (next[0] == b'[' || (next[0] == b':' && !next.starts_with(b"::"))) {
            return true;
        }
        return !matches!(previous, ASSIGN) && (next[0].is_ascii_digit() || matches!(next[0], b'"' | b'$' | b'@'));
    }
    let end = next.iter().position(|&byte| !is_word_byte(byte)).unwrap_or(next.len());
    let op_split = matches!(previous, ASSIGN);
    match keyword(&next[..end]) {
        IDENT => !op_split && query_word(&next[..end]).is_none(),
        KW_RETURN => previous == ASSIGN,
        KW_NAMESPACE => previous == IDENT,
        KW_CATCH => previous == RPAREN,
        KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_INTERNAL => matches!(previous, IDENT | GT | RPAREN),
        KW_VALUE | KW_NEW | KW_NULL | KW_TRUE | KW_FALSE | KW_THIS | KW_BASE | KW_TYPEOF | KW_NAMEOF | KW_AWAIT => !typed && !op_split,
        kind => typed && !op_split && predefined_type(kind),
    }
}

fn predefined_type(kind: Kind) -> bool {
    matches!(
        kind,
        KW_BOOL | KW_BYTE | KW_SBYTE | KW_SHORT | KW_USHORT | KW_INT | KW_UINT | KW_LONG | KW_ULONG
            | KW_CHAR | KW_FLOAT | KW_DOUBLE | KW_DECIMAL | KW_OBJECT | KW_STRING
    )
}

/// The rest of a verbatim string after its `@"`: `""` is one quote, a line
/// break is allowed. True if it closed.
fn verbatim_string(c: &mut Cursor) -> bool {
    loop {
        if c.at_end() {
            return false;
        }
        if c.peek() == b'"' {
            if c.peek_at(1) == b'"' {
                c.bump_n(2);
                continue;
            }
            c.bump();
            return true;
        }
        c.bump();
    }
}

/// The rest of an interpolated string after its opening `$"` (or `$@"`). Holes
/// are scanned with balanced braces and quoted strings inside them skipped,
/// and stay opaque. `{{` and `}}` are literal braces. True if it closed.
fn interpolated_string(c: &mut Cursor, verbatim: bool) -> bool {
    loop {
        if c.at_end() {
            return false;
        }
        match c.peek() {
            b'"' if verbatim && c.peek_at(1) == b'"' => c.bump_n(2),
            b'"' => {
                c.bump();
                return true;
            }
            b'\n' | b'\r' if !verbatim => return false,
            b'\\' if !verbatim => c.bump_n(2),
            b'{' if c.peek_at(1) == b'{' => c.bump_n(2),
            b'}' if c.peek_at(1) == b'}' => c.bump_n(2),
            b'{' => {
                c.bump();
                if !interpolation_hole(c) {
                    return false;
                }
            }
            _ => c.bump(),
        }
    }
}

/// A `{...}` hole of an interpolated string, through its `}`. Nested braces,
/// quoted strings and comments are skipped. False if it never closes.
fn interpolation_hole(c: &mut Cursor) -> bool {
    let mut depth = 1u32;
    while !c.at_end() {
        match c.peek() {
            b'{' => {
                depth += 1;
                c.bump();
            }
            b'}' => {
                depth -= 1;
                c.bump();
                if depth == 0 {
                    return true;
                }
            }
            b'"' => {
                c.bump();
                if !c.quoted(b'"', true) {
                    return false;
                }
            }
            b'\'' => {
                c.bump();
                if !c.quoted(b'\'', true) {
                    return false;
                }
            }
            b'/' if c.peek_at(1) == b'/' => {
                c.eat_while(|byte| byte != b'\n');
            }
            b'/' if c.peek_at(1) == b'*' => {
                c.bump_n(2);
                while !c.at_end() && !c.starts_with(b"*/") {
                    c.bump();
                }
                c.bump_n(2);
            }
            _ => {
                c.bump();
            }
        }
    }
    false
}

fn raw_literal(c: &mut Cursor) -> Kind {
    if !raw_string(c) {
        return BAD_LITERAL;
    }
    utf8_string_suffix(c);
    RAW_STRING
}

/// A raw string literal: three or more quotes, to the same run of quotes.
fn raw_string(c: &mut Cursor) -> bool {
    let mut quotes = 0;
    while c.peek_at(quotes) == b'"' {
        quotes += 1;
    }
    c.bump_n(quotes);
    loop {
        if c.at_end() {
            return false;
        }
        if c.peek() == b'"' {
            let mut run = 0;
            while c.peek_at(run) == b'"' {
                run += 1;
            }
            if run >= quotes {
                c.bump_n(run);
                return true;
            }
            c.bump_n(run);
        } else {
            c.bump();
        }
    }
}

/// The UTF-8 suffix of a string literal: "text"u8 is a ReadOnlySpan<byte>, and
/// the one-pass reader already joins the suffix to its string. Without it the
/// deep lexer ended the string before u8 and the two tokens were an ERROR
/// (Crc32ParameterSetTests.cs).
fn utf8_string_suffix(c: &mut Cursor) {
    if matches!(c.peek(), b'u' | b'U') && c.peek_at(1) == b'8' && !is_word_byte(c.peek_at(2)) {
        c.bump_n(2);
    }
}

/// Whether a raw interpolated string starts here: one or more dollars and
/// then a run of at least three quotes.
fn raw_interpolated_start(c: &Cursor) -> bool {
    let mut ahead = 0;
    while c.peek_at(ahead) == b'$' {
        ahead += 1;
    }
    ahead > 0 && c.peek_at(ahead) == b'"' && c.peek_at(ahead + 1) == b'"' && c.peek_at(ahead + 2) == b'"'
}

/// Whether the word just read is followed by an extension receiver list.
fn extension_block_start(c: &Cursor) -> bool {
    let mut ahead = 0;
    while matches!(c.peek_at(ahead), b' ' | b'\t') {
        ahead += 1;
    }
    matches!(c.peek_at(ahead), b'(' | b'<')
}

/// Whether `from` opens a query: a range variable, with or without its type,
/// and then `in`.
fn query_starts(rest: &[u8]) -> bool {
    let mut words = 0;
    let mut paren_depth = 0u32;
    let mut at = 0;
    while let Some(&byte) = rest.get(at) {
        if is_word_start(byte) || byte == b'@' {
            let end = rest[at + 1..].iter().position(|&next| !is_word_byte(next)).map_or(rest.len(), |len| at + 1 + len);
            if paren_depth == 0 && &rest[at..end] == b"in" {
                return words > 0;
            }
            words += 1;
            at = end;
        } else if byte == b'(' {
            paren_depth += 1;
            at += 1;
        } else if byte == b')' {
            if paren_depth == 0 {
                return false;
            }
            paren_depth -= 1;
            at += 1;
        } else if byte.is_ascii_whitespace()
            || ((words > 0 || paren_depth > 0) && matches!(byte, b'.' | b',' | b'<' | b'>' | b'?' | b'[' | b']' | b':'))
        {
            at += 1;
        } else {
            return false;
        }
    }
    false
}

fn query_word(text: &[u8]) -> Option<Kind> {
    Some(match text {
        b"let" => KW_LET,
        b"join" => KW_JOIN,
        b"on" => KW_ON,
        b"equals" => KW_EQUALS,
        b"into" => KW_INTO,
        b"orderby" => KW_ORDERBY,
        b"ascending" => KW_ASCENDING,
        b"descending" => KW_DESCENDING,
        b"select" => KW_SELECT,
        b"group" => KW_GROUP,
        b"by" => KW_BY,
        _ => return None,
    })
}

/// Whether a token can end an expression or a type: a clause word of a query
/// always comes after one, and a name never does.
fn ends_operand(kind: Kind) -> bool {
    matches!(
        kind,
        IDENT | INTEGER | FLOAT | CHAR | STRING | VERBATIM_STRING | INTERPOLATED_STRING | RAW_STRING
            | RPAREN | RBRACKET | RBRACE | GT | GT_END | NULLABLE | BANG | FORGIVE | INCREMENT | DECREMENT
            | KW_THIS | KW_BASE | KW_NULL | KW_TRUE | KW_FALSE | KW_DEFAULT
            | KW_ASYNC | KW_RECORD | KW_PARTIAL | KW_GET | KW_SET | KW_INIT | KW_ADD | KW_REMOVE | KW_VALUE
            | KW_REQUIRED | KW_GLOBAL | KW_DYNAMIC | KW_SCOPED | KW_ALIAS | KW_FILE | KW_VAR
            | KW_ASCENDING | KW_DESCENDING
    ) || predefined_type(kind)
}

/// Whether the clause word at `start` belongs to a query: what follows can
/// start its operand, and a `from` clause opened before it at the same depth.
fn query_word_follows(c: &Cursor, start: usize, kind: Kind) -> bool {
    let rest = c.rest();
    let next = rest.iter().position(|byte| !byte.is_ascii_whitespace()).map_or(&rest[rest.len()..], |at| &rest[at..]);
    let operand = match next.first() {
        Some(&byte) if is_word_start(byte) => !(next.starts_with(b"in") && next.get(2).is_some_and(|&after| !is_word_byte(after))),
        Some(byte) => byte.is_ascii_digit() || matches!(byte, b'(' | b'[' | b'"' | b'\'' | b'$' | b'@' | b'!' | b'-' | b'~' | b'/'),
        None => false,
    };
    (operand || matches!(kind, KW_ASCENDING | KW_DESCENDING)) && inside_query(c.source(), start)
}

/// Looks back from `at` for the `from` of a query, past closed brackets and
/// one-line strings, to the start of the statement.
fn inside_query(source: &[u8], at: usize) -> bool {
    let mut depth = 0u32;
    let mut index = at;
    while index > 0 {
        index -= 1;
        match source[index] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return false,
            b'(' | b'[' | b'{' => depth -= 1,
            b';' if depth == 0 => return false,
            b'"' => {
                let line = source[..index].iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
                if let Some(open) = source[line..index].iter().rposition(|&byte| byte == b'"') {
                    index = line + open;
                }
            }
            b'f' if depth == 0 && source[index..].starts_with(b"from") && (index == 0 || !is_word_byte(source[index - 1])) => {
                if source.get(index + 4).is_some_and(|byte| byte.is_ascii_whitespace()) && query_starts(&source[index + 4..]) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether the `=>` at the cursor ends a `when` guard: the word comes before it
/// with no comma, arrow or open bracket in between, a guard's length away.
fn ends_guard(c: &Cursor) -> bool {
    let source = c.source();
    let mut depth = 0u32;
    let mut index = c.pos();
    let stop = index.saturating_sub(1000);
    while index > stop {
        index -= 1;
        match source[index] {
            b'/' if index > 0 && source[index - 1] == b'*' => {
                index = source[..index - 1].windows(2).rposition(|pair| pair == b"/*").unwrap_or(0);
            }
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return false,
            b'(' | b'[' | b'{' => depth -= 1,
            _ if depth > 0 => {}
            b',' | b';' => return false,
            b'>' if index > 0 && source[index - 1] == b'=' => return false,
            b'w' if source[index..].starts_with(b"when") => {
                let alone = !source.get(index + 4).is_some_and(|&byte| is_word_byte(byte));
                let line = source[..index].iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
                if alone
                    && !(index > 0 && is_word_byte(source[index - 1]))
                    && !source[line..index].windows(2).any(|pair| pair == b"//")
                    && !is_catch_when(source, index)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}


/// Whether the `when` at `when_pos` is an exception filter (`catch (...) when (...)`)
/// rather than a switch-expression arm guard.
fn is_catch_when(source: &[u8], when_pos: usize) -> bool {
    let mut i = skip_ws_and_comments_back(source, when_pos);
    if i > 0 && source[i - 1] == b')' {
        let mut depth = 1u32;
        i -= 1;
        while i > 0 && depth > 0 {
            i -= 1;
            match source[i] {
                b'/' if i > 0 && source[i - 1] == b'*' => {
                    i = source[..i - 1].windows(2).rposition(|pair| pair == b"/*").unwrap_or(0);
                }
                b')' => depth += 1,
                b'(' => depth -= 1,
                _ => {}
            }
        }
        if depth != 0 {
            return false;
        }
        i = skip_ws_and_comments_back(source, i);
    }
    i >= 5
        && &source[i - 5..i] == b"catch"
        && !(i > 5 && is_word_byte(source[i - 6]))
}

/// Skip ASCII whitespace and `/* ... */` / `// ...` comments backward from `pos`.
fn skip_ws_and_comments_back(source: &[u8], mut pos: usize) -> usize {
    loop {
        while pos > 0 && source[pos - 1].is_ascii_whitespace() {
            pos -= 1;
        }
        if pos >= 2 && source[pos - 2] == b'*' && source[pos - 1] == b'/' {
            pos = source[..pos - 2].windows(2).rposition(|pair| pair == b"/*").unwrap_or(0);
            continue;
        }
        let line_start = source[..pos].iter().rposition(|&b| b == b'\n').map_or(0, |nl| nl + 1);
        if let Some(rel) = source[line_start..pos].windows(2).position(|pair| pair == b"//") {
            pos = line_start + rel;
            continue;
        }
        return pos;
    }
}

/// The first byte after `ahead` that is not white space or a comment, or 0.
fn next_byte(c: &Cursor, ahead: usize) -> u8 {
    code_after(c, ahead).first().copied().unwrap_or(0)
}

/// The source after `ahead`, from the first byte that is code.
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

/// The kind of a lone `?`: a conditional's test is followed by an operand, a
/// nullable type is not, and `?[` with no space before it is an access.
fn question(c: &Cursor) -> Kind {
    let next = next_byte(c, 1);
    if c.peek_at(1) == b'[' && !c.behind(1).is_ascii_whitespace() {
        return if matches!(next_byte(c, 2), b']' | b',') { NULLABLE } else { QUESTION_INDEX };
    }
    match next {
        b'.' if !matches!(code_after(c, 1).get(1), Some(b'0'..=b'9' | b'.')) => NULLABLE,
        b')' | b',' | b';' | b']' | b'}' | b'>' | b'=' | b'|' | b':' | b'?' => NULLABLE,
        _ if names_declared(c) => NULLABLE,
        b'&' if c.starts_with(b"? &&") || c.starts_with(b"?&&") => NULLABLE,
        _ => QUESTION,
    }
}

/// `(object? value, int? count) = …`: a name after the `?` and then a comma or a
/// closing bracket. A conditional would go on with a colon.
fn names_declared(c: &Cursor) -> bool {
    let rest = c.rest()[1..].trim_ascii_start();
    let end = rest.iter().position(|&byte| !is_word_byte(byte)).unwrap_or(rest.len());
    end > 0 && matches!(rest[end..].trim_ascii_start().first(), Some(b',' | b')'))
}

/// The kind of a `>` that no `>` or `=` follows.
fn greater(c: &Cursor) -> Kind {
    match next_byte(c, 1) {
        b')' | b',' | b';' | b']' | b'}' | b':' => GT_END,
        b'.' if !code_after(c, 1).get(1).is_some_and(u8::is_ascii_digit) => GT_END,
        _ => GT,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"abstract" => KW_ABSTRACT,
        b"__arglist" => KW_ARGLIST,
        b"as" => KW_AS,
        b"base" => KW_BASE,
        b"bool" => KW_BOOL,
        b"break" => KW_BREAK,
        b"byte" => KW_BYTE,
        b"case" => KW_CASE,
        b"catch" => KW_CATCH,
        b"char" => KW_CHAR,
        b"checked" => KW_CHECKED,
        b"class" => KW_CLASS,
        b"const" => KW_CONST,
        b"continue" => KW_CONTINUE,
        b"decimal" => KW_DECIMAL,
        b"default" => KW_DEFAULT,
        b"delegate" => KW_DELEGATE,
        b"do" => KW_DO,
        b"double" => KW_DOUBLE,
        b"else" => KW_ELSE,
        b"enum" => KW_ENUM,
        b"event" => KW_EVENT,
        b"explicit" => KW_EXPLICIT,
        b"extern" => KW_EXTERN,
        b"false" => KW_FALSE,
        b"finally" => KW_FINALLY,
        b"fixed" => KW_FIXED,
        b"float" => KW_FLOAT,
        b"for" => KW_FOR,
        b"foreach" => KW_FOREACH,
        b"goto" => KW_GOTO,
        b"if" => KW_IF,
        b"implicit" => KW_IMPLICIT,
        b"in" => KW_IN,
        b"int" => KW_INT,
        b"interface" => KW_INTERFACE,
        b"internal" => KW_INTERNAL,
        b"is" => KW_IS,
        b"lock" => KW_LOCK,
        b"long" => KW_LONG,
        b"namespace" => KW_NAMESPACE,
        b"new" => KW_NEW,
        b"null" => KW_NULL,
        b"object" => KW_OBJECT,
        b"operator" => KW_OPERATOR,
        b"out" => KW_OUT,
        b"override" => KW_OVERRIDE,
        b"params" => KW_PARAMS,
        b"private" => KW_PRIVATE,
        b"protected" => KW_PROTECTED,
        b"public" => KW_PUBLIC,
        b"readonly" => KW_READONLY,
        b"ref" => KW_REF,
        b"return" => KW_RETURN,
        b"sbyte" => KW_SBYTE,
        b"sealed" => KW_SEALED,
        b"short" => KW_SHORT,
        b"sizeof" => KW_SIZEOF,
        b"stackalloc" => KW_STACKALLOC,
        b"static" => KW_STATIC,
        b"string" => KW_STRING,
        b"struct" => KW_STRUCT,
        b"switch" => KW_SWITCH,
        b"this" => KW_THIS,
        b"throw" => KW_THROW,
        b"true" => KW_TRUE,
        b"try" => KW_TRY,
        b"typeof" => KW_TYPEOF,
        b"uint" => KW_UINT,
        b"ulong" => KW_ULONG,
        b"unchecked" => KW_UNCHECKED,
        b"unsafe" => KW_UNSAFE,
        b"ushort" => KW_USHORT,
        b"using" => KW_USING,
        b"virtual" => KW_VIRTUAL,
        b"void" => KW_VOID,
        b"volatile" => KW_VOLATILE,
        b"while" => KW_WHILE,
        b"async" => KW_ASYNC,
        b"await" => KW_AWAIT,
        b"record" => KW_RECORD,
        b"partial" => KW_PARTIAL,
        b"where" => KW_WHERE,
        b"get" => KW_GET,
        b"set" => KW_SET,
        b"init" => KW_INIT,
        b"add" => KW_ADD,
        b"remove" => KW_REMOVE,
        b"value" => KW_VALUE,
        b"when" => KW_WHEN,
        b"required" => KW_REQUIRED,
        b"global" => KW_GLOBAL,
        b"nameof" => KW_NAMEOF,
        b"dynamic" => KW_DYNAMIC,
        b"scoped" => KW_SCOPED,
        b"yield" => KW_YIELD,
        b"alias" => KW_ALIAS,
        b"file" => KW_FILE,
        b"with" => KW_WITH,
        b"var" => KW_VAR,
        b"not" => KW_NOT,
        b"and" => KW_AND,
        b"or" => KW_OR,
        b"notnull" => KW_NOTNULL,
        b"unmanaged" => KW_UNMANAGED,
        _ => IDENT,
    }
}

/// Decimal, hex and binary integers, decimal and hexadecimal floats, `_`
/// separators and the `u`, `l`, `f`, `d`, `m` suffixes.
fn number(c: &mut Cursor) -> Kind {
    let mut kind = INTEGER;
    let hex = c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X');
    if c.peek() == b'0' && matches!(c.peek_at(1), b'x' | b'X' | b'b' | b'B') {
        c.bump_n(2);
    }
    let digits = |c: &mut Cursor| {
        if hex {
            c.eat_while(|byte| byte.is_ascii_hexdigit() || byte == b'_');
        } else {
            c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
        }
    };
    digits(c);
    // `1..2` is a range, not the float `1.` and the number `.2`: a dot that
    // starts the range operator is not a decimal point.
    if c.peek() == b'.' && c.peek_at(1) != b'.' && !is_word_start(c.peek_at(1)) {
        kind = FLOAT;
        c.bump();
        digits(c);
    }
    if matches!(c.peek(), b'e' | b'E') && (c.peek_at(1).is_ascii_digit() || (matches!(c.peek_at(1), b'+' | b'-') && c.peek_at(2).is_ascii_digit())) {
        kind = FLOAT;
        c.bump_n(2);
        c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    }
    while matches!(c.peek(), b'u' | b'U' | b'l' | b'L' | b'f' | b'F' | b'd' | b'D' | b'm' | b'M') {
        if matches!(c.peek(), b'f' | b'F' | b'd' | b'D' | b'm' | b'M') {
            kind = FLOAT;
        }
        c.bump();
    }
    kind
}

fn operator(c: &mut Cursor) -> Kind {
    let (a, b, d) = (c.peek(), c.peek_at(1), c.peek_at(2));
    let (kind, width) = match (a, b, d) {
        (b'(', _, _) => (LPAREN, 1),
        (b')', b';' | b')' | b' ' | b'\t', _) => (if redundant_branch_close(c, b'(', b')') { COMMENT } else { RPAREN }, 1),
        (b')', _, _) => (RPAREN, 1),
        (b'[', _, _) => (LBRACKET, 1),
        (b']', _, _) => (RBRACKET, 1),
        (b'{', _, _) => (LBRACE, 1),
        (b'}', b'\n' | b'\r' | b' ' | b'\t' | b'/' | b'#', _) => (if redundant_branch_close(c, b'{', b'}') { COMMENT } else { RBRACE }, 1),
        (b'}', _, _) => (RBRACE, 1),
        (b';', _, _) => (SEMI, 1),
        (b',', _, _) => (COMMA, 1),
        (b'.', b'.', b'.') => (ELLIPSIS, 3),
        // `[..a, b]` and `is [1, ..]`: the spread of a collection expression
        // and of a list pattern. Without the token the grammar could not even
        // name it.
        (b'.', b'.', _) => (SPREAD, 2),
        (b'.', _, _) => (DOT, 1),
        (b'@', _, _) => (AT, 1),
        (b':', b':', _) => (COLONCOLON, 2),
        (b':', _, _) => (COLON, 1),
        (b'?', b'?', b'=') => (NULLISH_EQ, 3),
        (b'?', b'?', _) => (NULLISH, 2),
        (b'?', b'.', _) => (CONDITIONAL_ACCESS, 2),
        (b'?', _, _) => (question(c), 1),
        (b'=', b'>', _) => (if ends_guard(c) { ARM_ARROW } else { ARROW }, 2),
        (b'=', b'=', _) => (EQ, 2),
        (b'=', _, _) => (ASSIGN, 1),
        (b'-', b'>', _) => (ARROW2, 2),
        (b'!', b'=', _) => (NE, 2),
        (b'!', _, _) => (if matches!(next_byte(c, 1), b')' | b';' | b',' | b'.' | b']' | b'}' | b'[' | b'?' | b':' | b'&' | b'|') { FORGIVE } else { BANG }, 1),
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
        (b'*', b'=', _) => (STAR_EQ, 2),
        (b'*', _, _) => (STAR, 1),
        (b'/', b'=', _) => (SLASH_EQ, 2),
        (b'/', _, _) => (SLASH, 1),
        (b'%', b'=', _) => (PERCENT_EQ, 2),
        (b'%', _, _) => (PERCENT, 1),
        (b'&', b'&', _) => (ANDAND, 2),
        (b'&', b'=', _) => (AMP_EQ, 2),
        (b'&', _, _) => (AMP, 1),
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

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fixtures;

    const VALID: &[(&str, &str)] = &[
        ("Cache.cs", "using_directive using_directive namespace_declaration"),
        ("Controller.cs", "using_directive using_directive using_directive using_directive namespace_declaration"),
        ("Extensions.cs", "using_directive using_directive using_directive namespace_declaration"),
        ("Models.cs", "using_directive using_directive namespace_declaration"),
        ("Options.cs", "using_directive using_directive namespace_declaration"),
        ("Program.cs", "using_directive using_directive using_directive using_directive namespace_declaration"),
        ("Repository.cs", "using_directive using_directive using_directive using_directive namespace_declaration"),
        ("Workers.cs", "using_directive using_directive using_directive using_directive namespace_declaration"),
    ];

    const MALFORMED: &[(&str, &str)] = &[
        ("broken_signature.cs", "namespace_declaration"),
        ("unclosed_brace.cs", "namespace_declaration"),
        ("unterminated_string.cs", "namespace_declaration"),
    ];

    #[test]
    fn csharp_fixtures_parse_cleanly() {
        fixtures::valid("csharp", &CSHARP, VALID);
    }

    #[test]
    fn csharp_malformed_fixtures_keep_the_root_and_report_inside_it() {
        fixtures::malformed("csharp", &CSHARP, MALFORMED);
    }

    #[test]
    fn csharp_member_declarations_take_bodies_and_dotted_names() {
        assert!(fixtures::clean(&CSHARP, "class C { int P { get => 1; set => _p = value; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { object IEnumerator.Current { get { throw null; } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void IDisposable.Dispose() { } }"));
        assert!(fixtures::clean(&CSHARP, "class C { [Obsolete(\"x\")] int P { get => 1; } }"));
    }

    #[test]
    fn csharp_pointer_member_range_and_named_tuple_are_expressions() {
        // `p->field`: the `->` token had no rule, so an unsafe block was an ERROR.
        assert!(fixtures::clean(&CSHARP, "class C { unsafe int F(S* p) { return p->x; } }"));
        // `a[1..^1]`, `a[..5]`, `a[..]`: the range operator with an operand on
        // either side or neither.
        assert!(fixtures::clean(&CSHARP, "class C { int[] F(int[] a) { return a[1..^1]; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { int[] F(int[] a) { return a[..5]; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { int[] F(int[] a) { return a[..]; } }"));
        // `(Hash: h, Seed: s)`: a tuple element may carry a name.
        assert!(fixtures::clean(&CSHARP, "class C { object F() { var t = (Hash: 1, Seed: \"x\"); return t; } }"));
    }

    #[test]
    fn csharp_pattern_combinators_are_not_recovery_errors() {
        // `or` after a type was read as a designator name, leaving the right side
        // of the combinator unparsed and the enclosing statement lost.
        assert!(fixtures::clean(&CSHARP, "class C { bool F(E f) { return f is E.B or E.C; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { bool F(object o) { return o is string and not null; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { int F(int x) { switch (x) { case 1 or 2: return 1; } return 0; } }"));
        // `or` and `and` stay ordinary names outside a pattern.
        assert!(fixtures::clean(&CSHARP, "class C { int or; int F() { var and = 1; return and; } }"));
    }

    #[test]
    fn csharp_switch_expressions_are_not_recovery_errors() {
        assert!(fixtures::clean(&CSHARP, "class C { object P { get; } = fsi switch { null => throw new E(), _ => fsi }; }"));
        assert!(fixtures::clean(&CSHARP, "class C { int F(object o) { return o switch { null => 1, int n when n > 0 => n, _ => 2, }; } }"));
        // `DirectoryInfo { Exists: false } => ...`: a type then a property pattern
        // is one arm, and the arm after it still parses.
        assert!(fixtures::clean(&CSHARP, "class C { int F(object o) { return o switch { D { Exists: false } => 1, _ => 2 }; } }"));
        // `when flag => 1` is a guard then an arm, never a lambda `flag => 1`.
        assert!(fixtures::clean(&CSHARP, "class C { int F(bool flag) { return 0 switch { _ when flag => 1, _ => 2 }; } }"));
    }

    #[test]
    fn csharp_alias_qualified_names_parse_cleanly() {
        // A generated DataSet writes every attribute and base type with a
        // `global::` alias: the attribute name rule only knew `.` between
        // segments, so each attribute was an ERROR that recovery spread over
        // the class header below it.
        assert!(fixtures::clean(&CSHARP, "namespace N { [global::System.Serializable()] class C : global::System.Data.DataSet { } }"));
        assert!(fixtures::clean(&CSHARP, "namespace N { class C { [return: global::System.Diagnostics.CodeAnalysis.NotNull] int F() => 1; } }"));
        // ... and in an expression, where `global` was a name and `::` ended it.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var g = global::System.Math.Max(1, 2); } }"));
    }

    #[test]
    fn csharp_generic_receiver_takes_its_member() {
        // `Comparer<T>.Default`, `Helper<int, string>.Bar()`: the `<` after a
        // name was read as a comparison, and its `>` closed the left operand
        // with a MISSING right one. Only `Name<...>.` is a name; the predicate
        // keeps `a < b > c` a comparison chain.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var x = Helper<int>.Value; var y = Foo<int, string>.Bar(); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { bool F(int a, int b, int c) { return a < b > c; } }"));
    }

    #[test]
    fn csharp_ref_assignments_parse() {
        // x = ref y: the right side of an assignment may be a ref expression.
        assert!(fixtures::clean(&CSHARP, "class C { int[] a; int x; C() { x = ref a[0]; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { int x; int M() { ref int r = ref x; r = ref x; return r; } }"));
        // ... and a plain assignment is unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { int x; void M() { x = 1; x += 2; } }"));
    }

    #[test]
    fn csharp_non_generic_extension_blocks_parse() {
        // extension(BitArray bitArray) { ... }: the named receiver form.
        assert!(fixtures::clean(&CSHARP, "static class E { extension(BitArray bitArray) { public int Count => bitArray.Count; } }"));
        assert!(fixtures::clean(&CSHARP, "static class E { extension(int) { public static int Zero => 0; } }"));
        // ... and the generic form still parses.
        assert!(fixtures::clean(&CSHARP, "static class E { extension<T>(List<T> list) { public void Add(T item) { } } }"));
        // extension is still an ordinary name away from a receiver list.
        assert!(fixtures::clean(&CSHARP, "class C { int extension; int M() { extension = 1; return extension; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { extension(1); } void extension(int x) { } }"));
    }

    #[test]
    fn csharp_interpolated_raw_strings_parse() {
        // $$"""...""" and $"""...""": the dollars belong to the raw literal.
        assert!(fixtures::clean(&CSHARP, "class C { string s = $$\"\"\"a {{x}} b\"\"\"; }"));
        assert!(fixtures::clean(&CSHARP, "class C { string s = $\"\"\"a {x} b\"\"\"; }"));
        // ... and the plain raw string is unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { string s = \"\"\"a {x} b\"\"\"; }"));
    }

    #[test]
    fn csharp_lists_and_commented_accesses_parse() {
        assert!(fixtures::clean(&CSHARP, "class C { string[] L { get; set; } = { \"*\" }; int[][] M { get; } = { {1}, {2, 3} }; }"));
        // A comment between `?` and `.` does not make a conditional of it.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var d = a.First()? // why\n .Case.Get(); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var d = a.First()? /* why */ .Case.Get(); } }"));
        // ... and a conditional stays one.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var d = a ? // why\n .5 : b; } }"));
    }

    #[test]
    fn csharp_utf8_string_suffix_parses() {
        // "text"u8 is a ReadOnlySpan<byte>: the suffix belongs to the literal.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var s = \"123456789\"u8; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var s = @\"x\"u8; } }"));
        // ... and u8 is still an ordinary name elsewhere.
        assert!(fixtures::clean(&CSHARP, "class C { int u8; int M() { return u8; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var s = \"plain\"; } }"));
    }

    #[test]
    fn csharp_explicit_interface_operators_parse() {
        // The interface qualifier before operator was not part of the member,
        // so every explicit implementation was an ERROR.
        assert!(fixtures::clean(&CSHARP, "class C { static byte IAdditionOperators<byte, byte, byte>.operator +(byte left, byte right) => 0; }"));
        assert!(fixtures::clean(&CSHARP, "class C { static byte IAdditionOperators<byte, byte, byte>.operator checked +(byte left, byte right) => 0; }"));
        assert!(fixtures::clean(&CSHARP, "class C { static C IFoo.operator -(C a, C b) => a; }"));
        // ... and plain and checked operators are unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { public static C operator +(C a, C b) => a; public static C operator checked -(C a, C b) => a; }"));
    }

    #[test]
    fn csharp_static_and_async_lambdas_parse() {
        // static () => 1, async x => await f(x): the lambda parameter list had
        // no place for the static and async modifiers.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(static () => 1); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(static x => x); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(async () => await G()); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(static async x => await G(x)); } }"));
        // ... and a plain lambda is unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(x => x); F((int x) => x); } }"));
    }

    #[test]
    fn csharp_generic_extension_blocks_parse() {
        // extension<T>(List<T> list) { ... }: a C# 14 extension block is a
        // member of a static class, and the member list had no alternative.
        assert!(fixtures::clean(&CSHARP, "static class E { extension<T>(List<T> list) { public void Add(T item) { } } }"));
        assert!(fixtures::clean(&CSHARP, "static class E { extension<T>(ref TensorSpan<T> tensor) where T : struct { } }"));
        assert!(fixtures::clean(&CSHARP, "static class E { extension<T>(Tensor<T> tensor) { public int Rank => tensor.Rank; } }"));
    }

    #[test]
    fn csharp_unmanaged_is_also_an_identifier() {
        // Native unmanaged: unmanaged is a contextual keyword and a legal
        // parameter name, and _name lacked it.
        assert!(fixtures::clean(&CSHARP, "class C { static int F(Native unmanaged) => 0; }"));
        // ... and it is still a constraint and a function-pointer convention.
        assert!(fixtures::clean(&CSHARP, "class C<T> where T : unmanaged { }"));
        assert!(fixtures::clean(&CSHARP, "class C { unsafe delegate* unmanaged<int, void> f; }"));
    }

    #[test]
    fn csharp_await_using_and_await_foreach_parse() {
        // await using (resource), await using var x = ..., await foreach: the
        // async forms write await in front, and no statement rule took it.
        assert!(fixtures::clean(&CSHARP, "class C { async Task M() { await using (var s = Open()) { } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { async Task M() { await using var s = Open(); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { async Task M() { await foreach (var x in Seq()) { } } }"));
        // ... and the plain forms are unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { using (var s = Open()) { } foreach (var x in Seq()) { } } }"));
    }

    #[test]
    fn csharp_interface_operators_may_have_no_body() {
        // static abstract T operator +(T left, T right); - an interface operator
        // has no body, and the rule required one.
        assert!(fixtures::clean(&CSHARP, "interface I<T> { static abstract T operator +(T left, T right); }"));
        assert!(fixtures::clean(&CSHARP, "interface I<T> { static abstract IAdditionOperators<T, T, T> operator +(T left, T right); }"));
        assert!(fixtures::clean(&CSHARP, "interface I<T> { static abstract bool operator ==(T left, T right); }"));
        // ... and the bodies still parse.
        assert!(fixtures::clean(&CSHARP, "class C { public static C operator +(C a, C b) => a; public static C operator -(C a, C b) { return a; } }"));
    }

    #[test]
    fn csharp_allows_ref_struct_constraint_parses() {
        // C# 13's anti-constraint: the identifier "allows" was read as the
        // constrained type and ref struct was left as an ERROR.
        assert!(fixtures::clean(&CSHARP, "interface I<T> where T : allows ref struct { }"));
        assert!(fixtures::clean(&CSHARP, "class C<T> where T : class, allows ref struct { }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M<T>() where T : allows ref struct { } }"));
    }

    #[test]
    fn csharp_nested_delegate_declarations_parse() {
        // A delegate nested in a type was read as a function pointer missing
        // its star, so the declaration was an ERROR.
        assert!(fixtures::clean(&CSHARP, "class C { public delegate void F(int x); }"));
        assert!(fixtures::clean(&CSHARP, "class C { public delegate TResult F<TResult>(TResult x); }"));
        assert!(fixtures::clean(&CSHARP, "class C { [Obsolete] internal delegate int G(ref int x); }"));
        // ... and a function pointer field is still a type, not a declaration.
        assert!(fixtures::clean(&CSHARP, "class C { unsafe delegate*<int, void> cb; }"));
    }

    #[test]
    fn csharp_generic_attributes_parse() {
        // The attribute name could not carry type arguments.
        assert!(fixtures::clean(&CSHARP, "class C { [Foo<int>] void M() { } }"));
        assert!(fixtures::clean(&CSHARP, "class C { [Foo<int>(1)] int P { get; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { [Obsolete] void M() { } }"));
    }

    #[test]
    fn csharp_unbound_generic_type_arguments_parse() {
        // typeof(IDictionary<,>): an unbound generic leaves every argument
        // empty, and the type-argument list required a type in each slot.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var t = typeof(IDictionary<,>); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var t = typeof(DebuggerProxy<,,>); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var t = typeof(Lazy<,>); } }"));
        // ... and a bound list and a comparison chain are unchanged.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { var t = typeof(Dictionary<int, string>); } }"));
        assert!(fixtures::clean(&CSHARP, "class C { bool F(int a, int b, int c) { return a < b > c; } }"));
    }

    #[test]
    fn csharp_using_statement_expressions_parse() {
        // The optional declaration prefix swallowed the expression's name and
        // left a MISSING = as an ERROR.
        assert!(fixtures::clean(&CSHARP, "class C { void M(System.IDisposable responder) { using (responder) { } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { using (GetWriter()) { } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { using (a.b.C()) { } } }"));
        // ... and the declaration forms stay declarations.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { using (var stream = Open()) { } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { using (System.IO.Stream s = Open()) { } } }"));
    }

    #[test]
    fn csharp_async_local_functions_are_declarations() {
        // `async` was missing from the local modifier list, so the declaration
        // matched a local variable: the generic return type's `<` was an ERROR
        // and the enclosing member fell back.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { static async ValueTask<int> Impl() { return 1; } } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { async Task<int> Impl() => 1; } }"));
        assert!(fixtures::clean(&CSHARP, "class C { void M() { static async IAsyncEnumerable<KeyValuePair<T, U>> Impl() { yield break; } } }"));
    }

    #[test]
    fn csharp_default_is_a_value_outside_a_switch_label() {
        // `F(default)`, `x = default`, `=> default`: the zero value is an
        // expression everywhere a switch section label cannot be.
        assert!(fixtures::clean(&CSHARP, "class C { void M() { F(default); F(default(int)); int x = default; x = default; } int P => default; }"));
        // ... and the label is still a label.
        assert!(fixtures::clean(&CSHARP, "class C { void M(int x) { switch (x) { case 1: F(); break; default: return; } } }"));
    }

    #[test]
    fn csharp_lexer_reads_string_forms() {
        let kinds = fixtures::tokens(&CSHARP, "class A { string a = \"x\"; string b = @\"c:\\tmp\"; string c = $\"{a} {b}\"; }");
        let strings: Vec<&str> = kinds.iter().copied().filter(|kind| kind.ends_with("string_literal")).collect();
        assert_eq!(strings, ["string_literal", "verbatim_string_literal", "interpolated_string_literal"]);
        assert!(fixtures::clean(&CSHARP, "class A { int F() { return 1; } }"));
        assert!(!fixtures::clean(&CSHARP, "class A { int F( { } }"));
    }

    #[test]
    fn csharp_preprocessor_split_members_still_parse() {
        // A conditional can split a member in two: the code below the first
        // branch is then a statement where a member is expected, and it used
        // to be one ERROR with no call atom (`bool X =>` above `#if`, a
        // statement in one branch).
        assert!(fixtures::clean(&CSHARP, "class C { internal static bool X =>\n#if A\n        true;\n#else\n        RuntimeInformation.IsOSPlatform(OSPlatform.Windows);\n#endif\n}"));
        assert!(fixtures::clean(&CSHARP, "class C { string F(string text) =>\n#if NET\n        text.ReplaceLineEndings(\"\\n\");\n#else\n        text.Replace(\"\\r\\n\", \"\\n\");\n#endif\n}"));
    }

    /// Every row left an error node in the tree before its rule was written.
    #[test]
    fn csharp_real_file_forms_parse() {
        for body in [
            "(int a, var b) = F();",
            "foreach (var (k, v) in xs) F(k);",
            "var q = from a in xs let b = a.B where b > 1 orderby b descending select new { a, b };",
            "var q = from a in xs join b in ys on a.Id equals b.Id into g group a by a.K into h select h;",
            "_ = x is { Length: > 3, Name: \"a\" or \"b\" } and not null;",
            "var y = o switch { int n when n > 1 => n, string { Length: 0 } => 0, (1, 2) => 3, _ => 4 };",
            "var y = x switch { > 1 and < 3 => 1, not null => 2, _ => throw new E() };",
            "a?.B?[1]?.C(); d ??= e; f = g!.H!;",
            "_ = new { A = 1, b.C, D = new { E = new { F = 2 } } };",
            "x = a with { B = 1, C = { 1, 2 } };",
            "Span<int> a = (Span<int>)[1, 2]; var b = (int)-x; var c = (T)(object)d;",
            "F(a,\n#if X\n b\n#else\n c\n#endif\n );",
        ] {
            assert!(fixtures::clean(&CSHARP, &format!("class C {{ void M() {{ {body} }} }}")), "{body}");
        }
        for source in [
            "class C(int x, string y) : B(x), I { int X { get; } = x; }",
            "public sealed record class Q(string A) : P(1, 2);",
            "union Shape(Circle, Square);",
            "public closed class L { } closed class M { }",
            "class C { int F(string key!!) => 1; }",
            "class C { void I<A>.M<T>() where T : class?, new() { } int I<A>.P { get; } }",
            "global using A = System.B; using static X.Y; extern alias Z;",
            "#if false\nclass { broken\n#endif\nclass C { }",
        ] {
            assert!(fixtures::clean(&CSHARP, source), "{source}");
        }
    }

    /// One predicate that reads a nested body reads the innermost one twice a
    /// level, and the budget of steps ends the tree there.
    #[test]
    fn csharp_nested_anonymous_objects_stay_linear() {
        let body = format!("{}1{}", "new { A = ".repeat(24), " }".repeat(24));
        assert!(fixtures::clean(&CSHARP, &format!("class C {{ object X = {body}; }}")));
    }

    #[test]
    fn csharp_preprocessor_split_declarations_and_expressions_parse() {
        for source in [
            // Split class header with modifiers on the alternate branch
            "#if A\nnamespace N1\n#else\nnamespace N2\n#endif\n{\n#if A\n    public class C : Base\n#else\n    internal sealed class C : Base\n#endif\n    { }\n}",
            // Split enum header with modifiers on the alternate branch
            "namespace N {\n#if A\n    public enum E\n#else\n    internal enum E\n#endif\n    { One, Two }\n}",
            // Split property header with modifiers on the alternate branch
            "class C {\n#if A\n    public object? P\n#else\n    private object? P\n#endif\n    { get; set; }\n}",
            // Split field + constructor header across #if/#else
            "class C {\n#if A\n    private readonly Span<object?> _v;\n    public C(int x, Span<object?> v)\n#else\n    private readonly object?[] _v;\n    public C(int x, object?[] v)\n#endif\n    { _v = v; }\n}",
            // Split conditional ternary branch
            "class C { Exception F(bool ok, string p) => ok ?\n#if A\n    new Exception(p, null) :\n#else\n    new Exception(p) :\n#endif\n    new Exception(); }",
            // Split local declaration initializer vs return statement
            "class C { int F() {\n#if DEBUG\n    int r =\n#else\n    return\n#endif\n        G();\n#if DEBUG\n    return r;\n#endif\n} int G() => 1; }",
        ] {
            assert!(fixtures::clean(&CSHARP, source), "{source}");
        }
    }

    #[test]
    fn csharp_preprocessor_unbalanced_branches_parse() {
        for source in [
            // Repeated `else if (` header split across #if/#else after `&&`
            "class C { bool M(int a, int b) {\n    if (a == 0) { return false; }\n#if MT\n    else if (a > 0 &&\n#else\n    else if (b == 0 &&\n#endif\n        Check(a))\n    { return true; }\n    return false;\n} bool Check(int x) => x > 0; }",
            // Duplicate closing `);` in #else branch of an expression-bodied property
            "class C {\n    private static bool Enabled => Read(\n        \"flag\",\n#if WASI\n        true);\n#else\n        false);\n#endif\n    static bool Read(string k, bool d) => d;\n}",
            // Duplicate closing `}` in #else branch after `} else { ... }` in #if
            "class C {\n    void M(bool ok) {\n        if (ok) {\n#if DEBUG\n            Work();\n        }\n        else {\n            Fail();\n        }\n#else\n            goto Done;\n        }\n#endif\n        if (ok) {\n            After();\n        }\n    Done:;\n    }\n    void Work() {} void Fail() {} void After() {}\n}",
            // `#if false` skipped by never_compiled must keep `#else`'s closing `}`
            "class C {\n    void M(bool ok) {\n        if (ok) {\n#if false\n            Work();\n        }\n#else\n            After();\n        }\n#endif\n    }\n    void Work() {} void After() {}\n}",
        ] {
            assert!(fixtures::clean(&CSHARP, source), "{source}");
        }
    }

    #[test]
    fn csharp_unicode_zs_whitespace_and_pattern_query_constructs_parse() {
        for source in [
            // ECMA-334 §6.3.4 Unicode Zs whitespace (NBSP U+00A0, thin space U+2009, ideographic U+3000)
            "class C {\u{00A0}int\u{2009}x\u{3000}=\u{00A0}1; }",
            // LINQ from with parenthesized tuple range type
            "class C { object M() => from (int min, int max) pair in Load() select pair.min; object Load() => null; }",
            // Parenthesized expression cast inside switch pattern
            "class C { bool M(short s) => s switch { (short)(Kind.A + 1) => true, _ => false }; }",
            // Preprocessor-split arrow body on method and property
            "class C {\n    int M()\n#if A\n        => One();\n#else\n        => Two();\n#endif\n    int P\n#if A\n        => 1;\n#else\n        => 2;\n#endif\n    int One() => 1; int Two() => 2;\n}",
            // Preprocessor-split constructor initializer and catch clause
            "class C {\n    C(int a)\n#if A\n        : this(a, 1)\n#else\n        : this(a, 2)\n#endif\n    {}\n    C(int a, int b) {}\n    void M() { try {}\n#if A\n    catch (System.Exception ex)\n#else\n    catch (System.Exception)\n#endif\n    {} }\n}",
            // Preprocessor-split member alternative with attributes, plus branch_tail (=, :, =>)
            "class C {\n#if A\n    [Attr]\n    void M()\n#else\n    [Attr]\n    public void M()\n#endif\n    {\n        bool x =\n#if A\n            false;\n#else\n            true;\n#endif\n        throw ok ? new System.Exception()\n#if A\n            : new System.Exception(\"a\");\n#else\n            : new System.Exception(\"b\");\n#endif\n    }\n    bool ok;\n}",
        ] {
            assert!(fixtures::clean(&CSHARP, source), "{source}");
        }
    }

    #[test]
    fn catch_when_followed_by_expression_bodied_local_function_parses() {
        let source = r#"class C {
    void Run() {
        try {
            Work();
        } catch (System.Exception ex) when (IsTransient(ex)) {
            int Helper(int x) => x + 1;
            Use(Helper(1));
        }
    }
    void Work() {}
    bool IsTransient(System.Exception e) => true;
    void Use(int v) {}
}"#;
        assert!(fixtures::clean(&CSHARP, source), "{source}");
    }
}
