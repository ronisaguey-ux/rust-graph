//! C through `grammar!`: translation unit, declarations, declarators,
//! statements and one precedence table. The preprocessor is trivia (see
//! `mod.rs`); braces are plain tokens so a predicate can find the `{` that
//! makes a definition.
//!
//! What real translation units need, and how it is decided without a symbol
//! table:
//!
//! - **A typedef name is a type by shape.** `Foo x;` is two names in a row and
//!   no expression can be that, so it is a declaration (`bare_user_declaration`);
//!   `Foo *x;` is a declaration only at file scope (`user_pointer_declaration`),
//!   because inside a function it must stay the multiplication `x * y`. A
//!   keyword in front settles it: `const Foo *p;` is a declaration.
//! - **A macro before a declaration is a qualifier.** `NPY_NO_EXPORT int f(void);`
//!   and `XMLPUBFUN xmlRegexpPtr f(...)` are read as `macro_qualified_item`,
//!   which only matches when a whole declaration follows the name.
//! - **A macro with no declarator is a field.** `PyObject_HEAD` inside a struct
//!   is `macro_field`; the predicate above it claims every name that does have
//!   a declarator, so the two cannot be confused.
//!
//! Not modelled: `_Generic`, compound literals, K&R parameter declarations, a
//! pointer declarator of a typedef name inside a function body (it reads as a
//! multiplication, which is the older and still legal reading), and operator
//! spelling other than the punctuation forms. Everything listed here as
//! modelled has a fixture or a test.

use std::cell::RefCell;

use super::c_shape::shape;
use super::feed::Feed;
use super::{directive, is_word_byte, is_word_start, literal_prefix, number, quoted, trivia};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { C {
    name = "c";
    lex = lex;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{",
        RBRACE = "}",

        IDENT = "identifier",
        NUMBER = "number",
        STR = "string_literal",
        CHAR_LITERAL = "char_literal",
        BAD_LITERAL = "bad_literal" bad,
        /// One preprocessor line, with its continuations: trivia.
        DIRECTIVE = "preprocessor" trivia,
        /// A macro that only annotates what follows it (`UNUSED node *n`).
        ANNOTATION = "annotation" trivia,

        KW_AUTO = "auto",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CHAR = "char",
        KW_CONST = "const",
        KW_CONTINUE = "continue",
        KW_DEFAULT = "default",
        KW_DO = "do",
        KW_DOUBLE = "double",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXTERN = "extern",
        KW_FLOAT = "float",
        KW_FOR = "for",
        KW_GOTO = "goto",
        KW_IF = "if",
        KW_INLINE = "inline",
        KW_INT = "int",
        KW_LONG = "long",
        KW_REGISTER = "register",
        KW_RESTRICT = "restrict",
        KW_RETURN = "return",
        KW_SHORT = "short",
        KW_SIGNED = "signed",
        KW_SIZEOF = "sizeof",
        KW_STATIC = "static",
        KW_STRUCT = "struct",
        KW_SWITCH = "switch",
        KW_TYPEDEF = "typedef",
        KW_UNION = "union",
        KW_UNSIGNED = "unsigned",
        KW_VOID = "void",
        KW_VOLATILE = "volatile",
        KW_WHILE = "while",
        KW_BOOL = "_Bool",
        KW_COMPLEX = "_Complex",
        KW_IMAGINARY = "_Imaginary",
        KW_ALIGNAS = "_Alignas",
        KW_ALIGNOF = "_Alignof",
        KW_ATOMIC = "_Atomic",
        KW_NORETURN = "_Noreturn",
        KW_STATIC_ASSERT = "_Static_assert",
        KW_THREAD_LOCAL = "_Thread_local",
        /// GCC's attribute introducer: `__attribute__((packed))`.
        KW_ATTRIBUTE = "__attribute__",
        /// MSVC's: `__declspec(dllexport)`.
        KW_DECLSPEC = "__declspec",
        /// GCC's "ignore the following construct's extension warning".
        KW_EXTENSION = "__extension__",
        KW_REAL = "__real__",
        KW_IMAG = "__imag__",
        /// `asm`, `__asm`, `__asm__`: one inline-assembly statement.
        KW_ASM = "asm",
        /// `typeof`, `__typeof`, `__typeof__`: the GNU type-of operator.
        KW_TYPEOF = "typeof",

        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        ELLIPSIS = "...",
        QUESTION = "?",
        COLON = ":",
        ARROW = "->",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        /// A `>` directly before another `>`: the first of the pair, so a
        /// template closer and a shift can both use it.
        GT_JOINED = ">joined",
        SHL = "<<",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        ANDAND = "&&",
        PIPE = "|",
        OROR = "||",
        CARET = "^",
        TILDE = "~",
        BANG = "!",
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

        // Marks: `c_shape` puts them, without bytes, before what they name.
        /// A macro that is a whole statement, member or item.
        STATEMENT_MACRO = "marks statement macro",
        /// A macro that names a type.
        TYPE_MACRO = "marks type macro",
        /// An argument that is a type.
        TYPE_ARGUMENT = "marks type argument",
        /// A macro among the words of a declaration.
        QUALIFIER = "marks qualifying macro",
        /// A macro that makes the name of what is declared.
        NAMING = "marks macro name",
        /// A macro that stands for `struct`.
        AGGREGATE = "marks aggregate",
        /// `public:` in a part of a header that is for C++.
        LABEL = "marks label",
        /// An argument that is a list of parameters, or a constructor.
        PARAMETERS = "marks parameters",
        /// What comes after `extern "C"`.
        LINKED = "marks linked item",
        /// An argument that names a function of another language.
        SELECTOR = "marks selector",
        /// Before the `{` of a block that is an argument.
        BLOCK = "marks block",
        /// A macro that takes members, and the first of them.
        GROUP = "marks member group",
        MEMBERS = "marks members",
        /// A bare operator token passed as a macro argument.
        OPERATOR_ARG = "marks operator argument",
    }

    /// A block alone is the body of a function whose header is in another `#if`.
    /// A file that is included in the middle of a table holds rows: `{ 1, "a" },`.
    translation_unit: (_top_item | &(compound_statement) compound_statement | initializer_list ","?)*,

    _top_item:
        STATEMENT_MACRO macro_line
        | NAMING macro_named_item
        | &(_body_head) declaration_statement
        | &(declaration_specifiers _defined "{") function_definition
        | &(declaration_specifiers user_type_name _defined "{") user_function_definition
        | &(user_type_name _defined "{") bare_user_function_definition
        | &("extern" string) linkage_specification
        | &(IDENT IDENT _qualified_tail) double_qualified_item
        | &(IDENT _qualified_tail) macro_qualified_item
        | &(declaration_specifiers IDENT _qualified_tail) specified_macro_item
        | &(IDENT parameter_list "{") implicit_function
        | &(user_type_name "*") user_pointer_declaration
        | &(user_type_name run_declarator parameter_list) user_pointer_declaration
        | declaration_statement
        | static_assert_statement
        | asm_statement
        | ";"
        | macro_call_statement,

    /// The declarator of a definition: `run(void) FAST {`.
    _defined: _declarator (attribute | _qualifying_macro)*,
    _qualifying_macro: QUALIFIER (macro_specifier | attribute),
    macro_specifier: IDENT [arguments],
    /// `STDMETHOD(Close)(THIS) PURE;`: a macro makes the name and the type.
    macro_named_item: macro_name parameter_list (compound_statement | _declarator_tail ";"),
    macro_name: IDENT arguments,

    function_definition: declaration_specifiers _defined compound_statement,
    /// A definition whose return type is a typedef name: `PyObject *f(void) {`.
    user_function_definition: declaration_specifiers user_type_name _defined compound_statement,
    bare_user_function_definition: user_type_name _defined compound_statement,
    /// `PyDoc_STRVAR(name, "...");`: a macro that expands to a declaration, at
    /// file scope. Nothing else is a statement there, so this is the only
    /// expression-shaped form the root accepts.
    /// The semicolon is optional: `E(ENOTEMPTY, "Directory not empty")` is a
    /// whole macro statement of its own in musl's `__strerror.h`, and requiring
    /// the `;` made every one of its 95 lines an error.
    macro_call_statement: IDENT (PARAMETERS parameter_list | arguments) _qualifying_macro* [";"],
    /// `GUARD(1, 2)`: a macro that is a statement, a member or an item and has
    /// no `;` of its own.
    macro_line: IDENT [arguments | PARAMETERS parameter_list],
    /// `extern "C" { ... }` and `extern "C" int f(void);`: a linkage block.
    linkage_specification: "extern" string LINKED ("{" _top_item* "}" | _top_item),
    /// A visibility macro in front of a declaration: `NPY_NO_EXPORT int f(void);`,
    /// `XMLPUBFUN xmlRegexpPtr xmlRegexpCompile(...)`. The guard above claims
    /// the name only when a whole declaration follows it, so a macro *call*
    /// statement at file scope is still an expression.
    macro_qualified_item: IDENT _qualified_tail,
    /// `XML_DEPRECATED XMLPUBFUN xmlRegexpPtr f(void);`: two visibility macros.
    double_qualified_item: IDENT IDENT _qualified_tail,
    /// `extern NPY_NO_EXPORT PyTypeObject PyUFunc_Type;`: the macro comes after
    /// a storage class. The guard above keeps it out of the way of every plain
    /// declaration, and marks the name where no declarator follows.
    specified_macro_item: declaration_specifiers IDENT _qualified_tail,
    _qualified_tail:
        &(declaration_specifiers _defined "{") function_definition
        | &(declaration_specifiers user_type_name _defined "{") user_function_definition
        | &(user_type_name _defined "{") bare_user_function_definition
        | &(IDENT parameter_list "{") implicit_function
        | &(user_type_name "*") user_pointer_declaration
        // `REDISMODULE_API mstime_t (*GetExpire)(RedisModuleKey *key) ATTR;`: a
        // typedef return type and a parenthesised declarator with no `*` before
        // it. Reached only after a leading macro name, so a plain `Foo(x);`
        // statement is still read as a call.
        | &(user_type_name parenthesized_declarator) user_pointer_declaration
        | declaration_statement
        | static_assert_statement,
    /// A definition whose return type is supplied by the macro above it:
    /// `PyMODINIT_FUNC ENTRY_FUNC_NAME(void) { ... }`.
    implicit_function: IDENT parameter_list compound_statement,

    declaration_statement:
        &(_body_head) _default_declaration
        | &(declaration_specifiers user_type_name ("*" | IDENT | NAMING)) specified_user_declaration
        | &("typedef" user_type_name _declarator) typedef_user_declaration
        | &(declaration_specifiers user_type_name pointed_name) specified_user_declaration
        | &(declaration_specifiers user_type_name run_declarator parameter_list) specified_user_declaration
        | &(user_type_name (IDENT | NAMING)) bare_user_declaration
        | _default_declaration,
    /// `extern status_t (*run)(int);`
    pointed_name: "(" "*" IDENT ")",
    /// `status_t (CALL *run)(int) = NULL;`
    run_declarator: "(" [IDENT] pointer _declarator ")",
    /// `static const Foo *f(void);`: a keyword-qualified typedef name.
    specified_user_declaration: declaration_specifiers user_type_name (_init_declarator % ",") ";",
    /// `buffer *buffer_new(int size);`: a typedef name and a pointer declarator.
    /// Only file scope accepts this: inside a function `x * y;` must stay a
    /// multiplication.
    user_pointer_declaration: user_type_name _pointer_named_declarator ("," _pointer_named_declarator)* ";",
    _pointer_named_declarator: attribute* pointer* _named_declarator_head _declarator_suffix* _declarator_tail,
    /// `lua_State *(lua_newstate) (lua_Alloc f, void *ud);`: the declarator is
    /// parenthesised, so its name sits inside `(…)` and not directly after the
    /// pointers. The IDENT-only form read the parenthesis as a missing name and
    /// the whole prototype became an ERROR node.
    _named_declarator_head: IDENT | NAMING macro_name | parenthesized_declarator,
    /// `typedef Foo (*handler)(void);`: a typedef whose type is a typedef name.
    typedef_user_declaration: "typedef" user_type_name _init_declarator ("," _init_declarator)* ";",
    /// `Foo x;`: a typedef name and a named declarator. It never starts with a
    /// `*`, so `x * y;` in a function stays a multiplication.
    bare_user_declaration: user_type_name _named_init_declarator ("," _pointer_named_declarator)* ";",
    _named_init_declarator: (IDENT | NAMING macro_name) _declarator_suffix* _declarator_tail,
    _default_declaration: declaration_specifiers (_init_declarator % ",") ";",
    /// A typedef name where a type specifier is expected.
    user_type_name: (IDENT | TYPE_MACRO IDENT arguments) (_pointer_qualifier | _qualifying_macro)*,
    /// `register long long r4 __asm__("$4") = fd;`: a declarator may name the
    /// machine register it lives in, and the label sits where an attribute
    /// would, in front of the initializer.
    /// `REDISMODULE_API void * (*Alloc)(size_t n) REDISMODULE_ATTR;`: a macro
    /// after the declarator is an attribute suffix, not another declarator.
    _init_declarator: attribute* _declarator _declarator_tail,
    /// Attributes, labels and macros come in any order: `THROW __asm("x") PURE`.
    _declarator_tail: (attribute | asm_label | trailing_macro | _qualifying_macro)* ["=" _initializer (attribute | trailing_macro)*],
    asm_label: "asm" asm_label_arguments,
    asm_label_arguments: "(" (STR | IDENT [arguments])+ ")",
    _initializer: designated_field | designated_index | _expression@assign | initializer_list,
    /// `= PROGRAM ".1"`: the macro is a string.
    macro_string: IDENT string,
    /// The separator is optional because a macro element can carry its own
    /// comma: `A(1)` and `A(2)` on consecutive lines are two elements when `A`
    /// expands to `{ ... },`, which is how the Arm libm tables are written. A
    /// trailing comma is still accepted.
    initializer_list: "{" [_initializer_list_items] "}",
    _initializer_list_items: (_initializer ","?)+,
    /// C99 `.name = value` inside an initializer list. A designator list chains
    /// fields and array indices in any order: `.it_value.tv_sec = seconds`,
    /// `.cat[LC_CTYPE] = &loc`.
    designated_field: "." IDENT ("." IDENT | array_suffix)* "=" _initializer | &(IDENT ":") IDENT ":" _initializer,
    /// C99 `[index] = value` inside an initializer list, optionally chained with
    /// further indices or member designators (`[0].field = val`).
    designated_index: array_suffix ("." IDENT | array_suffix)* "=" _initializer,

    static_assert_statement: "_Static_assert" static_assert_arguments ";",
    static_assert_arguments: "(" _expression ["," string] ")",

    /// `__asm__ __volatile__ ("..." : "=m"(x) : : "memory");`. The template and
    /// each operand are string literals, so the colons are separators rather
    /// than punctuation the expression grammar would have to swallow.
    /// Alternative bodies across `#if`/`#else` appear consecutively because
    /// directives are trivia.
    asm_statement: "asm" _asm_qualifier* (asm_body+ | IDENT+) ";",
    _asm_qualifier: "volatile" | "inline" | "goto",
    asm_body: "(" [asm_template] _asm_operand_list* ")",
    /// A template is string literals with macros spliced between them:
    /// `"addu "REG_FP",%0\n"`.
    asm_template: (string | IDENT)+,
    _asm_operand_list: ":" (_asm_operand %? ","),
    _asm_operand: [asm_operand_name] (string | IDENT) [asm_operand_expression],
    asm_operand_name: "[" IDENT "]",
    asm_operand_expression: "(" _expression ")",

    declaration_specifiers: _declaration_specifier+,
    _declaration_specifier:
        "typedef" | "extern" | "static" | "auto" | "register" | "inline" | "_Noreturn"
        | "_Thread_local" | "const" | "volatile" | "restrict"
        | "_Atomic" [atomic_type]
        | _qualifying_macro
        | "_Alignas" alignment_arguments
        | "__extension__"
        | attribute
        | type_specifier,
    alignment_arguments: "(" _expression ")",
    atomic_type: "(" (&(type_name) type_name | user_type_name pointer*) ")",

    /// `__attribute__((packed, aligned(4)))` and `__declspec(dllexport)`.
    attribute: ("__attribute__" | "__declspec") attribute_arguments,
    attribute_arguments: "(" attribute_body ")",
    attribute_body: attribute_group | _attribute_argument ("," _attribute_argument)*,
    attribute_group: "(" (_attribute_argument %? ",") ")",
    /// An attribute argument is a name with an optional call: `packed`,
    /// `aligned(4)`, `optimize("O2")`. It never starts with `(`, so the group
    /// above is told apart from a bare list in one token. A qualifier is a name
    /// here though it is a keyword elsewhere: `__attribute__((const))`.
    _attribute_argument: _attribute_name [arguments],
    _attribute_name: IDENT | "const" | "volatile" | "restrict",

    type_specifier:
        "void" | "char" | "short" | "int" | "long" | "float" | "double"
        | "signed" | "unsigned" | "_Bool" | "_Complex" | "_Imaginary"
        | typeof_specifier
        | struct_or_union_specifier
        | AGGREGATE macro_aggregate
        | enum_specifier,
    /// `interface Shape : public Base {`: a macro stands for `struct`.
    macro_aggregate: IDENT [arguments] IDENT* [":" (IDENT ","?)+] struct_body,
    typeof_specifier: "typeof" typeof_arguments,
    typeof_arguments: "(" _expression ")",

    /// `const struct node {`: a type that is defined where it is used.
    _body_head: _qualifier* ("struct" | "union" | "enum") [IDENT [arguments]] "{",
    _qualifier: "typedef" | "extern" | "static" | "const" | "volatile",

    struct_or_union_specifier: ("struct" | "union") attribute* [_tag] [struct_body],
    // `struct TAG(node) {`: a macro makes the name.
    _tag:
        &(IDENT arguments ("{" | "*" | IDENT)) IDENT arguments
        | IDENT,
    struct_body: "{" (STATEMENT_MACRO macro_line | NAMING macro_named_item | LABEL access_label | PARAMETERS constructor_declaration | GROUP member_group | _struct_declaration | ";")* "}",
    /// `GROUP(, addrs, , int from; int to;);`
    member_group: IDENT group_members ";",
    group_members: "(" ([IDENT] ",")* MEMBERS _struct_declaration* ")",
    access_label: IDENT ":",
    /// `Point(int x, int y);` in a part of a header that is for C++.
    constructor_declaration: IDENT parameter_list _declarator_tail ";",
    _struct_declaration:
        // Read before the other forms: each of them would read the body again,
        // and a body in a body would double that work at every level.
        &(_body_head) declaration_specifiers (_struct_declarator % ",") ";"
        | &(user_type_name _member_declarator_list ";") user_struct_declaration
        | &(declaration_specifiers user_type_name _struct_declarator)
            _specified_user_struct_declaration
        | &(declaration_specifiers _struct_declarator "," _struct_declarator)
            declaration_specifiers (_struct_declarator % ",") ";"
        | declaration_specifiers (_struct_declarator % ",") ";"
        | macro_field,
    /// `const Foo *next, *prev;`, `volatile int mask[2];`: a typedef name is
    /// claimed as the type only when a declarator follows it, so `int a[2];`
    /// never loses its name and `int a;` still parses as one declarator.
    _specified_user_struct_declaration:
        declaration_specifiers user_type_name (_struct_declarator % ",") ";",
    /// `PyObject *weakreflist;`: a typedef name and its declarators. A struct
    /// body holds declarations only, so the `x * y;` ambiguity does not exist
    /// here and the bare name is safe to accept.
    user_struct_declaration: user_type_name _member_declarator_list ";",
    _member_declarator_list: _member_declarator ("," _member_declarator)*,
    /// A field macro that expands to whole members and has no declarator and
    /// no semicolon of its own: `PyObject_HEAD`. The predicate above claims
    /// every name that does have one, so this is the only reading left.
    macro_field: IDENT,
    /// A struct member's declarator: no parameter list, so a bare field macro
    /// can never be mistaken for the start of `Foo Bar(...)`.
    _member_declarator: pointer* _member_direct _member_tail | _bit_width,
    _member_tail: (attribute | trailing_macro)* [_bit_width | "=" _expression@assign],
    /// `unsigned flags : 3, : 5;`: a field may have no name.
    _bit_width: ":" _expression@assign (attribute | trailing_macro)*,
    /// A deprecation macro after a member's declarator: `char **names
    /// XML_DEPRECATED_MEMBER;`.
    /// `int log(const char *fmt, ...) MUST_CHECK PRINTF_LIKE(1, 2);`: an
    /// attribute under another name, which may take arguments of its own.
    trailing_macro: IDENT [arguments],
    _member_direct: (IDENT | NAMING macro_name) array_suffix* | parenthesized_declarator _declarator_suffix*,
    _struct_declarator: _declarator _member_tail | _bit_width,

    enum_specifier: "enum" attribute* [IDENT] [enum_body],
    /// A macro of enumerators brings its own commas: `COLORS(ENTRY)`.
    enum_body: "{" (_enumerator ","?)* "}",
    _enumerator: IDENT [arguments] (attribute | _qualifying_macro)* ["=" _expression@assign],

    _declarator: pointer* direct_declarator,
    /// `^` is the pointer to a block.
    pointer: ("*" | "^") (_pointer_qualifier | attribute | _qualifying_macro)*,
    _pointer_qualifier: "const" | "volatile" | "restrict",
    direct_declarator: _direct_base _declarator_suffix*,
    _direct_base: IDENT | NAMING macro_name | parenthesized_declarator,
    parenthesized_declarator: "(" _pointed_declarator ")",
    _pointed_declarator: &(IDENT "*") calling_convention _declarator | _qualifying_macro _declarator | _declarator,
    /// `int (WINAPI *run)(void *)`: how a pointed-to function is called.
    calling_convention: IDENT,
    _declarator_suffix: array_suffix | parameter_list,
    /// `int buf[static 1]`, `char canon[static 256]`: C99 array-parameter
    /// qualifiers sit between the brackets and the size, and musl uses the
    /// `static` form in every lookup prototype.
    array_suffix: "[" array_qualifier* [_array_size] "]",
    _array_size: &("*" "]") "*" | _expression,
    array_qualifier: "static" | "const" | "volatile" | "restrict",
    parameter_list: "(" (_parameter % ",") ")",
    _parameter:
        // `int (*)(void *, int)`: an unnamed function pointer is a
        // parenthesised abstract declarator and matched nothing below, so every
        // prototype with a callback parameter kept an error node.
        &(declaration_specifiers parenthesized_abstract)
            declaration_specifiers parenthesized_abstract abstract_suffix* _parameter_tail
        // `int run(int)`: the name is no type.
        | &(declaration_specifiers IDENT parameter_list) declaration_specifiers _declarator _parameter_tail
        | declaration_specifiers [user_type_name] [_declarator_or_abstract] _parameter_tail
        | user_parameter
        | "...",
    /// `Foo *self`, `Foo*`, `Foo`: a typedef name and either a named or an
    /// abstract declarator. `void *key __stored_key`: a macro after it is an
    /// attribute of the parameter (`__attribute__((unused))` under another
    /// name), and a parameter never ends with two names in a row otherwise.
    user_parameter: [TYPE_ARGUMENT] user_type_name _declarator_or_abstract _parameter_tail,
    /// A header for C++ too may give a parameter a value.
    _parameter_tail: (attribute | trailing_macro)* ["=" _expression@assign],
    _declarator_or_abstract: pointer* [&(parenthesized_abstract) parenthesized_abstract | direct_declarator] abstract_suffix*,

    /// `*`, `**`, `*(*)(void)`: pointers, an optional parenthesised part and
    /// suffixes. It always starts with a `*`, so a `(` after a type id is still
    /// an argument list (`new T(5)`, `int f(void)`).
    _abstract_declarator: pointer+ [parenthesized_abstract] abstract_suffix*,
    parenthesized_abstract: "(" _abstract_declarator ")",
    abstract_suffix: array_suffix | parameter_list,
    type_name: declaration_specifiers [user_type_name] [_type_abstract_declarator],
    /// In a type name a parenthesised part may come first: `int (*)(void)` is
    /// the type of a function pointer, so `sizeof(int (*)(void))` parses. A
    /// type name may also be suffixes alone: `(long[]){s, ns}` and
    /// `(char [16])` are unnamed array types.
    _type_abstract_declarator:
        pointer+ [parenthesized_abstract] abstract_suffix*
        | parenthesized_abstract abstract_suffix*
        | abstract_suffix+,

    compound_statement: "{" _statement* "}",

    _statement:
        STATEMENT_MACRO macro_line
        | compound_statement
        | empty_statement
        | if_statement
        | switch_statement
        | while_statement
        | do_statement
        | for_statement
        | return_statement
        | break_statement
        | continue_statement
        | goto_statement
        | labeled_statement
        | case_statement
        | default_statement
        | static_assert_statement
        | asm_statement
        // `client *replica = listNodeValue(ln);`: a typedef name with a
        // pointer inside a block is a multiplication unless the statement
        // binds a value — `x * y = 1;` is not an assignment anyone writes, so
        // the initialiser is what tells this declaration from the product,
        // and `x * y;` still reads as one.
        | &(user_type_name pointer+ IDENT _declarator_suffix* "=") user_pointer_declaration
        // `TEST("create list") { … }`: a function-like macro that opens a
        // block is a call and a statement in one, and no C rule reads the two
        // together - the expression statement needs its `;` and cannot start
        // the block. The shape is the macro name, its arguments, then a
        // compound statement, and it is guarded by the block so a plain call
        // keeps its statement.
        | &(IDENT [arguments] "{") macro_block_statement
        | declaration_statement
        | expression_statement,

    /// A macro invocation that is the header of a block, with or without the
    /// semicolon some macros still write after the body.
    macro_block_statement: IDENT [arguments] compound_statement [";"],

    /// A body that is nothing: `while ((r=read())==-1);`, `for (; *p; p++);`.
    /// The null statement is also what follows a label with no work of its own:
    /// `case 1: ;`. It is one rule, reachable from both alternations above.
    empty_statement: ";",

    if_statement: "if" parenthesized_expression _statement ["else" _statement],
    switch_statement: "switch" parenthesized_expression switch_body,
    /// A case label is a statement of its own: musl's iconv opens `if (0) {`
    /// and puts `case UTF_32BE:` inside it, so the labels cannot be a rule of
    /// the switch body alone.
    switch_body: "{" _statement* "}",
    case_statement: "case" _expression@assign ":" _statement*,
    default_statement: "default" ":" _statement*,
    while_statement: "while" parenthesized_expression _statement,
    do_statement: "do" _statement "while" parenthesized_expression ";",
    for_statement: "for" for_header _statement,
    for_header: "(" [_for_init] ";" [_expression] ";" [_expression] ")",
    /// `for (uint32_t i = firstword + 1; …)`: a typedef name declares the loop's
    /// own variable, and the header's init had only a keyword specifier and an
    /// expression, so the declaration was read as a merge and the whole family
    /// of `for` loops over a user type was an error node (46 rows in one
    /// croaring header, every bitset loop on the corpus).
    _for_init: &(declaration_specifiers user_type_name ("*" | IDENT)) _for_specified_declaration | _for_declaration | &(user_type_name IDENT) _for_user_declaration | _expression,
    _for_declaration: declaration_specifiers (_init_declarator % ","),
    /// `for (const node *p = first; p; p = p->next)`
    _for_specified_declaration: declaration_specifiers user_type_name (_init_declarator % ","),
    _for_user_declaration: user_type_name (_named_init_declarator % ","),
    /// `(w LS 24)`: a macro can spell the operator (`#define LS <<`), so an
    /// identifier sits between two operands. No C expression puts two operands
    /// in a row, so after a whole expression an identifier opens another one -
    /// the optional pair is the macro operator and its operand, and a group
    /// that has none is unchanged.
    parenthesized_expression: "(" _expression [ &(IDENT arguments) _expression | IDENT _expression ] ")",
    return_statement: "return" [_expression] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    goto_statement: "goto" (IDENT | "*" _expression) ";",
    labeled_statement: IDENT ":" _statement,
    expression_statement: _expression ";",

    _expression: precedence _primary {
        comma: left "," => sequence_expression,
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" => assignment_expression,
        cond: postfix "?" [_expression@assign] ":" _expression@assign => conditional_expression,
        lor: left "||" => binary_expression,
        land: left "&&" => binary_expression,
        bor: left "|" => binary_expression,
        bxor: left "^" => binary_expression,
        band: left "&" => binary_expression,
        eq: left "==" | "!=" => binary_expression,
        rel: left "<" | ">" | "<=" | ">=" => binary_expression,
        shift: left "<<" | GT_JOINED ">" => binary_expression,
        add: left "+" | "-" => binary_expression,
        mul: left "*" | "/" | "%" => binary_expression,
        unary: prefix "__real__" | "__imag__" | "!" | "~" | "-" | "+" | "*" | "&" => unary_expression,
        prefix "++" | "--" => update_expression,
        postfix "++" | "--" => update_expression,
        postfix arguments => call_expression,
        postfix subscript => subscript_expression,
        postfix "." _member => field_expression,
        postfix "->" _member => field_expression,
    },

    _primary:
        &(compound_head "{") compound_literal
        | &(cast_type) cast_expression
        | &(user_cast_head (IDENT | NUMBER | STR | CHAR_LITERAL | "sizeof" | "~" | "!")) user_cast_expression
        // `(word)(unsigned char)in[3]`: a cast of a cast.
        | &(user_cast_head cast_type) user_cast_expression
        | &(user_cast_head user_cast_head (IDENT | NUMBER | "{")) user_cast_expression
        | sizeof_expression
        | alignof_expression
        | parenthesized_expression
        | string
        | &(IDENT STR) macro_string
        | _name
        | NUMBER
        | CHAR_LITERAL,

    _name: IDENT,
    _member: IDENT,
    string: STR _string_tail*,
    /// `"%" PRIx64 "\n"`: the format macros are strings too, and a string with
    /// a macro spliced between its pieces is one string to the one-pass reader.
    /// A macro may take arguments (`STRINGIFY(n)`) and the last piece may be
    /// the macro alone, so the tail takes an identifier with its call.
    _string_tail: STR | IDENT [arguments],
    cast_expression: cast_type _expression@unary,
    /// `(posix_spawnattr_t){ 0 }`, `(long[]){ (long)m, type }`: a compound
    /// literal is a type and an initializer list, not a cast of one. Read as a
    /// cast the initializer was left over and the statement was recovered as
    /// an error, which cost every file that used one more than the 1% budget
    /// allows (26 corpus files, musl and redis).
    compound_literal: compound_head initializer_list,
    compound_head: "(" _compound_type_body ")",
    _compound_type_body:
        &(type_name) type_name
        | &(_user_cast_type) _user_cast_type
        | _array_only_type
        | _named_type,
    /// `long[]`, `long[6]`: a keyword type with an abstract suffix. `type_name`
    /// does not accept one — its abstract declarator always starts with a `*` —
    /// and a compound literal writes `(long[]){ … }` without one.
    _array_only_type: declaration_specifiers abstract_suffix+,
    /// `Foo[]`, `Foo[3]`, `Foo`: the same for a typedef name.
    _named_type: user_type_name abstract_suffix*,
    /// `(PyCFunction) f`: a cast to a typedef name. It is read as a cast only
    /// when an operand that cannot be a binary operator follows, so `(a) * b`
    /// stays a multiplication.
    user_cast_expression: user_cast_head _expression@unary,
    user_cast_head: "(" user_type_name ")",

    cast_type: "(" _cast_type_body ")",
    /// `(int *)`, `(struct s *)` and `(Foo *)`: a keyword type or a typedef name.
    _cast_type_body: type_name | _user_cast_type,
    /// A cast to a typedef name only counts when a `*` or a `(...)` follows it:
    /// `(Foo)` alone is a parenthesised expression, as it has always been.
    _user_cast_type: user_type_name _nonempty_abstract_declarator,
    _nonempty_abstract_declarator:
        pointer+ [parenthesized_abstract] abstract_suffix*
        | parenthesized_abstract abstract_suffix*,
    sizeof_expression: "sizeof" sizeof_operand,
    sizeof_operand: &(cast_type) cast_type | _expression@unary,
    alignof_expression: "_Alignof" cast_type,
    /// A macro takes empty arguments too: `ENTRY(1, AES, , )`.
    arguments: "(" [_argument] ("," [_argument])* ")",
    /// `va_arg(ap, const char *)`, `offsetof(struct s, tail)`: the second
    /// argument of these macros is a type, not a value. A type name always
    /// starts with a declaration specifier keyword, so the choice is decided on
    /// the first token and no expression is ever read as one.
    _argument:
        &(IDENT NUMBER) platform_version
        | TYPE_ARGUMENT _user_cast_type
        | PARAMETERS (parameter_list | prototype_argument)
        | designated_field
        | SELECTOR (IDENT ":")+
        | BLOCK compound_statement
        | initializer_list
        | &(type_name) type_name
        | "%" (NUMBER | IDENT)
        | OPERATOR_ARG operator_argument
        // `make(size FROM_HERE)`: a macro that brings more arguments, and
        // `OPTIONS(NONE AVAILABLE(15.0) = 1)`.
        | _expression@assign trailing_macro* ["=" _expression@assign],
    operator_argument:
        "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<"
        | ">joined" (">=" | ">")
        | "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<="
        | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "!" | "~" | "++" | "--",
    /// `int NOTHROW(run(int n)) {`: a macro is given all but the type.
    prototype_argument: IDENT parameter_list,
    /// `__builtin_available(macOS 10.9, iOS 7, *)`: the versions it asks for.
    /// The `*` that ends the list stands for every other platform.
    platform_version: &(IDENT NUMBER "," "*") IDENT NUMBER "," "*" | IDENT NUMBER,
    subscript: "[" _expression "]",
} }

pub fn lex(c: &mut Cursor) -> Kind {
    FEED.with(|feed| feed.borrow_mut().step(c, shape))
}

thread_local! {
    static FEED: RefCell<Feed> = const { RefCell::new(Feed::new()) };
}

/// One token at the cursor, by its spelling alone.
pub(super) fn spell(c: &mut Cursor) -> Kind {
    if let Some(kind) = trivia(c) {
        return kind;
    }
    if directive(c) {
        return DIRECTIVE;
    }
    match c.peek() {
        // A line goes on after a backslash, outside a directive too.
        b'\\' if matches!(c.peek_at(1), b'\n' | b'\r') => {
            c.bump_n(2);
            WHITESPACE
        }
        b'"' => {
            c.bump();
            if quoted(c, b'"') { STR } else { BAD_LITERAL }
        }
        b'\'' => {
            c.bump();
            if quoted(c, b'\'') { CHAR_LITERAL } else { BAD_LITERAL }
        }
        b'0'..=b'9' => {
            number(c, false);
            // `AVAILABLE(macos(10.13.4))`
            while c.peek() == b'.' && c.peek_at(1).is_ascii_digit() {
                c.bump();
                c.eat_while(|byte| byte.is_ascii_digit());
            }
            NUMBER
        }
        b'.' if c.peek_at(1).is_ascii_digit() => {
            number(c, false);
            NUMBER
        }
        byte if is_word_start(byte) => word(c),
        _ => operator(c),
    }
}

/// A word, or a literal with one of the C prefixes (`L"..."`, `u8"..."`).
fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let mut length = c.eat_while(is_word_byte);
    // `Group\\Name`: a macro is given the name of a class in another language.
    loop {
        let slashes = c.rest().iter().take_while(|&&byte| byte == b'\\').count();
        if slashes < 2 || !is_word_byte(c.peek_at(slashes)) {
            break;
        }
        c.bump_n(slashes);
        length += slashes + c.eat_while(is_word_byte);
    }
    let text = &start[..length];
    if matches!(c.peek(), b'"' | b'\'') {
        if literal_prefix(text).is_some() {
            let quote = c.peek();
            c.bump();
            let closed = quoted(c, quote);
            return match (closed, quote) {
                (false, _) => BAD_LITERAL,
                (true, b'"') => STR,
                (true, _) => CHAR_LITERAL,
            };
        }
    }
    keyword(text)
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        // The alternate spellings GCC and MSVC add for the same keywords: they
        // are the same token, so a grammar rule never has to name both.
        b"__inline" | b"__inline__" => KW_INLINE,
        b"__restrict" | b"__restrict__" => KW_RESTRICT,
        b"__const" | b"__const__" => KW_CONST,
        b"__volatile" | b"__volatile__" => KW_VOLATILE,
        b"__signed" | b"__signed__" => KW_SIGNED,
        b"__thread" => KW_THREAD_LOCAL,
        b"__attribute" | b"__attribute__" => KW_ATTRIBUTE,
        b"__declspec" => KW_DECLSPEC,
        b"__extension__" => KW_EXTENSION,
        b"__real" | b"__real__" => KW_REAL,
        b"__imag" | b"__imag__" => KW_IMAG,
        b"__complex" | b"__complex__" => KW_COMPLEX,
        b"asm" | b"__asm" | b"__asm__" => KW_ASM,
        b"typeof" | b"__typeof" | b"__typeof__" => KW_TYPEOF,
        b"auto" => KW_AUTO,
        b"break" => KW_BREAK,
        b"case" => KW_CASE,
        b"char" => KW_CHAR,
        b"const" => KW_CONST,
        b"continue" => KW_CONTINUE,
        b"default" => KW_DEFAULT,
        b"do" => KW_DO,
        b"double" => KW_DOUBLE,
        b"else" => KW_ELSE,
        b"enum" => KW_ENUM,
        b"extern" => KW_EXTERN,
        b"float" => KW_FLOAT,
        b"for" => KW_FOR,
        b"goto" => KW_GOTO,
        b"if" => KW_IF,
        b"inline" => KW_INLINE,
        b"int" => KW_INT,
        b"long" => KW_LONG,
        b"register" => KW_REGISTER,
        b"restrict" => KW_RESTRICT,
        b"return" => KW_RETURN,
        b"short" => KW_SHORT,
        b"signed" => KW_SIGNED,
        b"sizeof" => KW_SIZEOF,
        b"static" => KW_STATIC,
        b"struct" => KW_STRUCT,
        b"switch" => KW_SWITCH,
        b"typedef" => KW_TYPEDEF,
        b"union" => KW_UNION,
        b"unsigned" => KW_UNSIGNED,
        b"void" => KW_VOID,
        b"volatile" => KW_VOLATILE,
        b"while" => KW_WHILE,
        b"_Bool" => KW_BOOL,
        b"_Complex" => KW_COMPLEX,
        b"_Imaginary" => KW_IMAGINARY,
        b"_Alignas" => KW_ALIGNAS,
        b"_Alignof" => KW_ALIGNOF,
        b"_Atomic" => KW_ATOMIC,
        b"_Noreturn" => KW_NORETURN,
        b"_Static_assert" => KW_STATIC_ASSERT,
        b"_Thread_local" => KW_THREAD_LOCAL,
        _ => IDENT,
    }
}

fn operator(c: &mut Cursor) -> Kind {
    let (a, b, d) = (c.peek(), c.peek_at(1), c.peek_at(2));
    let (kind, width) = match (a, b, d) {
        (b'.', b'.', b'.') => (ELLIPSIS, 3),
        (b'<', b'<', b'=') => (SHL_EQ, 3),
        (b'<', b'<', _) => (SHL, 2),
        (b'<', b'=', _) => (LE, 2),
        (b'<', _, _) => (LT, 1),
        // A `>` before another is one token; the next step takes the second,
        // so `>>` is a pair and `>>=` is this plus `>=`.
        (b'>', b'>', _) => (GT_JOINED, 1),
        (b'>', b'=', _) => (GE, 2),
        (b'>', _, _) => (GT, 1),
        (b'=', b'=', _) => (EQ, 2),
        (b'=', _, _) => (ASSIGN, 1),
        (b'!', b'=', _) => (NE, 2),
        (b'!', _, _) => (BANG, 1),
        (b'&', b'&', _) => (ANDAND, 2),
        (b'&', b'=', _) => (AMP_EQ, 2),
        (b'&', _, _) => (AMP, 1),
        (b'|', b'|', _) => (OROR, 2),
        (b'|', b'=', _) => (PIPE_EQ, 2),
        (b'|', _, _) => (PIPE, 1),
        (b'^', b'=', _) => (CARET_EQ, 2),
        (b'^', _, _) => (CARET, 1),
        (b'+', b'+', _) => (INCREMENT, 2),
        (b'+', b'=', _) => (PLUS_EQ, 2),
        (b'+', _, _) => (PLUS, 1),
        (b'-', b'-', _) => (DECREMENT, 2),
        (b'-', b'>', _) => (ARROW, 2),
        (b'-', b'=', _) => (MINUS_EQ, 2),
        (b'-', _, _) => (MINUS, 1),
        (b'*', b'=', _) => (STAR_EQ, 2),
        (b'*', _, _) => (STAR, 1),
        (b'/', b'=', _) => (SLASH_EQ, 2),
        (b'/', _, _) => (SLASH, 1),
        (b'%', b'=', _) => (PERCENT_EQ, 2),
        (b'%', _, _) => (PERCENT, 1),
        (b'~', _, _) => (TILDE, 1),
        (b'(', _, _) => (LPAREN, 1),
        (b')', _, _) => (RPAREN, 1),
        (b'[', _, _) => (LBRACKET, 1),
        (b']', _, _) => (RBRACKET, 1),
        (b'{', _, _) => (LBRACE, 1),
        (b'}', _, _) => (RBRACE, 1),
        (b',', _, _) => (COMMA, 1),
        (b';', _, _) => (SEMI, 1),
        (b':', _, _) => (COLON, 1),
        (b'?', _, _) => (QUESTION, 1),
        (b'.', _, _) => (DOT, 1),
        _ => {
            c.bump_char();
            return UNKNOWN;
        }
    };
    c.bump_n(width);
    kind
}

/// The corpus measurement: not part of the suite, run by hand on real code.
///
/// ```text
/// DEEP_C_CORPUS=/tmp/opencode/ccorpus cargo test -p deep-grammars --lib \
///   c::corpus::clean_files -- --ignored --nocapture
/// ```
#[cfg(test)]
mod corpus {
    use std::fs;

    use super::C;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    /// Every file in the directory, as `(name, did it parse with no error node)`.
    fn scan(dir: &str, only: &[&str]) -> Vec<(String, bool, usize)> {
        let mut out = Vec::new();
        let mut names: Vec<_> = fs::read_dir(dir).expect("corpus dir").filter_map(Result::ok).map(|e| e.path()).collect();
        names.sort();
        for path in names {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !only.contains(&extension) {
                continue;
            }
            let Ok(src) = fs::read(&path) else { continue };
            let mut workspace = Workspace::default();
            let Ok(outcome) = workspace.parse(&src, &C, &Budget::default()) else { continue };
            if !outcome.complete() {
                continue;
            }
            let nodes = &workspace.tree.nodes;
            let errors = nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0).count();
            out.push((path.file_name().unwrap().to_string_lossy().into_owned(), errors == 0, errors));
        }
        out
    }

    /// The first error's own text plus the line it starts on, for clustering.
    fn detail(dir: &str, name: &str) -> String {
        let path = std::path::Path::new(dir).join(name);
        let Ok(src) = fs::read(&path) else { return String::new() };
        let mut workspace = Workspace::default();
        let Ok(_) = workspace.parse(&src, &C, &Budget::default()) else { return String::new() };
        let mut nodes: Vec<_> = workspace.tree.nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0).collect();
        nodes.sort_by_key(|node| (node.start, node.end));
        let Some(node) = nodes.first() else {
            return String::new();
        };
        let at = (node.start as usize).min(src.len());
        let end = (node.end as usize).min(src.len()).max(at);
        let start = src[..at].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let line = String::from_utf8_lossy(&src[start..end.max(at)]).split_whitespace().collect::<Vec<_>>().join(" ");
        line.chars().take(80).collect()
    }

    /// One file's error regions, with the source each one covers.
    #[test]
    #[ignore]
    fn one_file() {
        let Ok(path) = std::env::var("DEEP_C_ONE") else { return };
        let src = fs::read(&path).expect("file");
        let mut workspace = Workspace::default();
        workspace.parse(&src, &C, &Budget::default()).expect("parse");
        let mut nodes: Vec<_> = workspace.tree.nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0).collect();
        nodes.sort_by_key(|node| (node.start, node.end));
        for node in nodes {
            let at = (node.start as usize).min(src.len());
            let end = (node.end as usize).min(src.len());
            let text = String::from_utf8_lossy(&src[at..end.max(at).min(at + 120)]);
            let line = src[..at].iter().filter(|byte| **byte == b'\n').count() + 1;
            println!("{}..{} L{} {:?}", at, end, line, text.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }

    #[test]
    #[ignore]
    fn clean_files() {
        let Ok(dir) = std::env::var("DEEP_C_CORPUS") else { return };
        let results = scan(&dir, &["c", "h"]);
        let clean = results.iter().filter(|(_, clean, _)| *clean).count();
        for (name, clean, errors) in &results {
            if !*clean {
                println!("FAIL {name} {errors} {}", detail(&dir, name));
            }
        }
        println!("C: {clean}/{} clean", results.len());
    }
}

/// The fixtures this grammar owns, and the construct each one proves: one node
/// kind and the exact source text it must span.
///
/// ```text
/// fixtures/c_*.c  ->  deep-grammars/src/batch_c/c.rs
/// ```
#[cfg(test)]
mod kinds {
    use std::fs;
    use std::path::PathBuf;

    use super::C;
    use crate::deep::syntax::{Kind, Language, ERROR, FIRST_LANGUAGE_KIND};
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    /// `(fixture, first node of this kind, exact text it spans)`.
    const FIXTURES: &[(&str, &[(&str, &str)])] = &[
        (
            "c_attributes.c",
            &[
                ("attribute", "__attribute__((noreturn))"),
                ("function_definition", "__attribute__((always_inline)) static inline int twice(int value) {\n    return value + value;\n}"),
            ],
        ),
        (
            "c_declarator_pointers.c",
            &[("bare_user_declaration", "handle_t slot, *open_slot = slot;")],
        ),
        (
            "c_designated_initializers.c",
            &[
                ("designated_field", ".x = 0"),
                ("designated_index", "[1] = 7"),
                ("sequence_expression", "left = input, right = input + 1"),
            ],
        ),
        (
            "c_format_macro.c",
            &[("string", "\"%\" PRIu64 \"\\n\"")],
        ),
        (
            "c_function_pointers.c",
            &[
                ("typedef_user_declaration", "typedef outcome_t (*outcome_handler)(int value);"),
                ("user_struct_declaration", "handler dispatch;"),
                ("user_cast_expression", "(handler) invoke"),
            ],
        ),
        (
            "c_inline_asm.c",
            &[
                ("asm_statement", "__asm__ volatile(\"mov %0, sp\" : \"=r\"(sp));"),
                ("asm_operand_expression", "(sp)"),
            ],
        ),
        (
            "c_linkage_block.c",
            &[(
                "linkage_specification",
                "extern \"C\" {\n#endif\n\nint widget_open(const char *name);\nint widget_close(int handle);\n\n#ifdef __cplusplus\n}",
            )],
        ),
        (
            "c_macro_block.c",
            &[("macro_block_statement", "TEST(\"count\") {\n        seen = n;\n        TEST(\"nested\") {\n            seen++;\n        }\n    }")],
        ),
        (
            "c_macro_field.c",
            &[("macro_field", "HEADER_FIELDS"), ("user_struct_declaration", "holder_t **names;")],
        ),
        (
            "c_macro_operator.c",
            &[("parenthesized_expression", "(w LS 24)")],
        ),
        (
            "c_macro_qualifiers.c",
            &[
                ("macro_qualified_item", "EXPORT int public_entry(int argc, char **argv);"),
                ("specified_macro_item", "static EXPORT int hidden_entry(void) {\n    return 0;\n}"),
            ],
        ),
        (
            "c_parameter_macro.c",
            &[("trailing_macro", "__stored_key")],
        ),
        (
            "c_pointer_array.c",
            &[("user_pointer_declaration", "entry *slots[4] = { 0 };")],
        ),
        (
            "c_typedef_names.c",
            &[
                ("specified_user_declaration", "static const buffer *buffer_empty(void);"),
                ("user_pointer_declaration", "buffer *buffer_new(int size);"),
                ("function_definition", "int fill(void) {\n    buffer *slot;\n    const buffer *limit;\n    return slot == limit;\n}"),
            ],
        ),
    ];

    fn fixtures() -> PathBuf {
        // The grammar is compiled twice: in its own crate and, by path, inside
        // rust-graph for the shipped `--deep` path. The manifest dir differs, so
        // both layouts are tried rather than assuming one.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for candidate in [root.join("fixtures"), root.join("crates/deep-grammars/fixtures")] {
            if candidate.is_dir() {
                return candidate;
            }
        }
        root.join("fixtures")
    }

    fn kind_of(language: &'static Language, name: &str) -> Kind {
        let at = language
            .kinds
            .iter()
            .position(|info| info.name == name)
            .unwrap_or_else(|| panic!("the C grammar has no kind named {name}"));
        FIRST_LANGUAGE_KIND + at as Kind
    }

    /// The words and arguments that only a macro gives a meaning to.
    #[test]
    fn a_macro_may_take_part_in_any_declaration() {
        for (src, name, text) in [
            ("enum state next(int n) { state_t made = first(n); return made; }", "compound_statement", "{ state_t made = first(n); return made; }"),
            ("char *join(const char *fmt, ...) MUST_CHECK PRINTF_LIKE(1, 2);", "trailing_macro", "MUST_CHECK"),
            ("void log(const char *fmt, ...) PRINTF_LIKE(1, 2);", "trailing_macro", "PRINTF_LIKE(1, 2)"),
            ("status_t start(int n) MUST_CHECK;", "trailing_macro", "MUST_CHECK"),
            ("struct s { int *sizes[] COUNTED(n); };", "trailing_macro", "COUNTED(n)"),
            ("handle_t open(unsigned int (STDCALL *run)(void *), void *arg);", "calling_convention", "STDCALL"),
            ("int x[] = { ENTRY(1, AES, 128, , ) };", "arguments", "(1, AES, 128, , )"),
            ("void f(void) { if(__builtin_available(macOS 10.9, *)) g(); }", "platform_version", "macOS 10.9, *"),
            ("void f(void) { p = sys$getenv(name); }", "call_expression", "sys$getenv(name)"),
        ] {
            let mut workspace = Workspace::default();
            workspace.parse(src.as_bytes(), &C, &Budget::default()).unwrap();
            let nodes = &workspace.tree.nodes;
            assert!(nodes.iter().all(|node| node.kind != ERROR), "{src}\n{}", workspace.tree.sexp(&C, true));
            let node = nodes.iter().find(|node| node.kind == kind_of(&C, name)).unwrap_or_else(|| panic!("{src}: no {name}"));
            assert_eq!(&src[node.start as usize..node.end as usize], text, "{src}");
        }
    }

    /// A macro without its `;`, by what stands around it.
    #[test]
    fn a_macro_is_shaped_by_its_neighbours() {
        for (src, name, text) in [
            ("void f(void) { GUARD(x) step(x); }", "macro_line", "GUARD(x)"),
            ("void f(void) { begin();\nRESET\nif (a) step(a); }", "macro_line", "RESET"),
            ("struct state { ALIGN_MEMBER(64, unsigned char secret[SIZE])\n int size; };", "macro_line", "ALIGN_MEMBER(64, unsigned char secret[SIZE])"),
            ("LIB_API(const char *) name(void);", "user_type_name", "LIB_API(const char *)"),
            ("int f(MAP(node) *map);", "user_type_name", "MAP(node)"),
            ("void f(void) { p = make(node *, 3); }", "user_type_name", "node"),
            ("void f(void) { EACH { step(x); } }", "macro_block_statement", "EACH { step(x); }"),
            ("int f(UNUSED node *n) { return 1; }", "macro_specifier", "UNUSED"),
            ("struct EXPORTED node { int id; };", "struct_or_union_specifier", "struct EXPORTED node { int id; }"),
            ("int f(node *n UNUSED FAST) { return 1; }", "trailing_macro", "UNUSED"),
            ("struct TAG(node) { int a; };", "arguments", "(node)"),
            ("EVENT(open, FIELDS(field(int, a) field(int, b)))\n", "trailing_macro", "field(int, b)"),
            ("struct TAG(node) { TAG(item) * item; };", "user_type_name", "TAG(item)"),
            ("enum color { COLORS(ENTRY) LAST };", "arguments", "(ENTRY)"),
            ("void f(void) { x = (word)(unsigned char)in[3]; }", "user_cast_expression", "(word)(unsigned char)in[3]"),
            ("int f(int a) {\n#if A\n  if (a &&\n#else\n  if (!a &&\n#endif\n      ready) return 1;\n}\n", "return_statement", "return 1;"),
            ("NORETURN(void *dln_load(const char *));", "macro_call_statement", "NORETURN(void *dln_load(const char *));"),
            ("NOINLINE(struct ctx *current_ctx(void));", "macro_call_statement", "NOINLINE(struct ctx *current_ctx(void));"),
            ("void f(void) { __asm__ __volatile__ (\"flushw\" : : : \"%o7\") (\"ta 0x03\"); }", "asm_statement", "__asm__ __volatile__ (\"flushw\" : : : \"%o7\") (\"ta 0x03\");"),
            ("#if 0\nDate: Wed, 24 Apr 91 — prose!\n#endif\nint ok(void) { return 1; }\n", "return_statement", "return 1;"),
            ("int f(int x) { return g(x) ?: h(x); }", "conditional_expression", "g(x) ?: h(x)"),
            ("struct S s = { field: VALUE };", "designated_field", "field: VALUE"),
            ("const struct loc l = { .cat[LC_CTYPE] = &utf8 };", "designated_field", ".cat[LC_CTYPE] = &utf8"),
            ("struct S s[2] = { [0].name = \"a\", [1][2] = 3 };", "designated_index", "[0].name = \"a\""),
            ("static const Event A = { 1 }, __attribute__((deprecated)) B = { 2 };", "attribute", "__attribute__((deprecated))"),
            ("extern weak hidden void (*const init_start)(void), (*const init_end)(void);", "declaration_statement", "extern weak hidden void (*const init_start)(void), (*const init_end)(void);"),
            ("int f(int x) {\n  if (\n#if A\n    g(x)\n#else\n    h(x)\n#endif\n  ) return 1;\n}\n", "call_expression", "g(x)"),
        ] {
            let mut workspace = Workspace::default();
            workspace.parse(src.as_bytes(), &C, &Budget::default()).unwrap();
            let nodes = &workspace.tree.nodes;
            assert!(nodes.iter().all(|node| node.kind != ERROR), "{src}\n{}", workspace.tree.sexp(&C, true));
            let node = nodes.iter().find(|node| node.kind == kind_of(&C, name)).unwrap_or_else(|| panic!("{src}: no {name}"));
            assert_eq!(&src[node.start as usize..node.end as usize], text, "{src}");
        }
    }

    /// Each level is read once: read twice, thirty levels would not finish.
    #[test]
    fn bodies_in_bodies_are_read_once() {
        let depth = 30;
        let src = format!("{}int a;{}", "struct node { ".repeat(depth), " } next;".repeat(depth));
        let mut workspace = Workspace::default();
        let outcome = workspace.parse(src.as_bytes(), &C, &Budget::default()).unwrap();
        assert!(outcome.complete(), "the parse did not finish");
        assert!(workspace.tree.nodes.iter().all(|node| node.kind != ERROR));
    }

    #[test]
    fn every_c_fixture_parses_and_spans_the_construct_it_names() {
        let dir = fixtures();
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("c_") && name.ends_with(".c"))
            .collect();
        names.sort();
        let listed: Vec<String> = FIXTURES.iter().map(|(name, _)| (*name).to_string()).collect();
        assert_eq!(names, listed, "fixtures/: the table and the directory disagree");

        for (name, expectations) in FIXTURES {
            let path = dir.join(name);
            let src = fs::read(&path).unwrap();
            let mut workspace = Workspace::default();
            let outcome = workspace.parse(&src, &C, &Budget::default()).expect("too large");
            assert!(outcome.complete(), "{name}: the parse did not finish");
            let nodes = &workspace.tree.nodes;
            let errors = nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0).count();
            assert_eq!(errors, 0, "{name}: {errors} error nodes:\n{}", workspace.tree.sexp(&C, true));
            for (kind_name, text) in *expectations {
                let kind = kind_of(&C, kind_name);
                let node = nodes.iter().find(|node| node.kind == kind).unwrap_or_else(|| panic!("{name}: no {kind_name} node"));
                let span = String::from_utf8_lossy(&src[node.start as usize..node.end as usize]).into_owned();
                assert_eq!(span, *text, "{name}: the first {kind_name} spans something else");
            }
        }
    }
}
