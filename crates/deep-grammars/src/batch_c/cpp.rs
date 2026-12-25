//! C++ through `grammar!`: C's skeleton with namespaces, classes, templates,
//! references, `new`/`delete`, named casts and lambdas.
//!
//! The `>`-splitting of the shared lexer is what makes nested templates parse:
//! `_gt: ">" | GT_JOINED` closes both lists in `vector<vector<int>>`, and the
//! shift row spells `>>` as the same pair, so `a >> b` is a shift.
//!
//! Real declarations are decided by shape, not by a symbol table:
//!
//! - **A typedef name is a type.** `PyObject *f(void)` is a definition, `Foo x;`
//!   a declaration, and `const Foo *p;` a qualified declaration.
//! - **A macro before a declaration is a qualifier**, matched only when a whole
//!   declaration follows it, so a macro *call* at file scope stays a call.
//! - **A parenthesised typedef name is a cast** only when an operand that cannot
//!   be a binary operator follows it, so `(a) * b` remains a multiplication.
//! - **Out-of-line members are their own rules**: `Foo::Foo(...) : base(...) { }`,
//!   `Foo::~Foo() { }` and `int Foo::bar() const { }`.
//!
//! Not modelled: operator overloads (`operator+`, `operator new`), conversion
//! operators, user-defined literals, `consteval`/`concept`/`requires`/
//! `co_await` (the C++20 surface), and a field macro inside a class body (which
//! is ambiguous with a member function declaration within the three-token
//! lookahead the runtime allows).

use super::{directive, is_word_byte, is_word_start, number, quoted, trivia};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, UNKNOWN};

rust_graph_deep::grammar! { CPP {
    name = "cpp";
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
        DIRECTIVE = "preprocessor" trivia,

        KW_AUTO = "auto",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CHAR = "char",
        KW_CLASS = "class",
        KW_CONST = "const",
        KW_CONSTEXPR = "constexpr",
        KW_CONTINUE = "continue",
        KW_DECLTYPE = "decltype",
        KW_DEFAULT = "default",
        KW_DELETE = "delete",
        KW_DO = "do",
        KW_DOUBLE = "double",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXPLICIT = "explicit",
        KW_EXTERN = "extern",
        KW_FALSE = "false",
        KW_FINAL = "final",
        KW_FLOAT = "float",
        KW_FOR = "for",
        KW_FRIEND = "friend",
        KW_GOTO = "goto",
        KW_IF = "if",
        KW_INLINE = "inline",
        KW_INT = "int",
        KW_LONG = "long",
        KW_MUTABLE = "mutable",
        KW_NAMESPACE = "namespace",
        KW_NEW = "new",
        KW_NOEXCEPT = "noexcept",
        KW_NULLPTR = "nullptr",
        KW_OPERATOR = "operator",
        KW_OVERRIDE = "override",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_PUBLIC = "public",
        KW_REGISTER = "register",
        KW_RETURN = "return",
        KW_SHORT = "short",
        KW_SIGNED = "signed",
        KW_SIZEOF = "sizeof",
        KW_STATIC = "static",
        KW_STATIC_ASSERT = "static_assert",
        KW_STATIC_CAST = "static_cast",
        KW_DYNAMIC_CAST = "dynamic_cast",
        KW_REINTERPRET_CAST = "reinterpret_cast",
        KW_CONST_CAST = "const_cast",
        KW_STRUCT = "struct",
        KW_SWITCH = "switch",
        KW_TEMPLATE = "template",
        KW_THIS = "this",
        KW_THROW = "throw",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_TYPEDEF = "typedef",
        KW_TYPENAME = "typename",
        KW_UNION = "union",
        KW_UNSIGNED = "unsigned",
        KW_USING = "using",
        KW_VIRTUAL = "virtual",
        KW_VOID = "void",
        KW_VOLATILE = "volatile",
        KW_WHILE = "while",
        KW_BOOL = "bool",
        KW_THREAD_LOCAL = "thread_local",
        KW_ALIGNAS = "alignas",
        /// GCC's attribute introducer: `__attribute__((packed))`.
        KW_ATTRIBUTE = "__attribute__",
        /// MSVC's: `__declspec(dllexport)`.
        KW_DECLSPEC = "__declspec",
        /// GCC's "ignore the following construct's extension warning".
        KW_EXTENSION = "__extension__",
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
        SCOPE = "::",
        ARROW = "->",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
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
    }

    translation_unit: _top_item*,

    _top_item:
        &(declaration_specifiers _declarator _function_tail "{") function_definition
        | &(declaration_specifiers user_type_name _declarator _function_tail "{") specified_user_function
        | &(scoped_type_name _declarator _function_tail "{") scoped_user_function
        | &(plain_type_name _declarator _function_tail "{") plain_user_function
        | &(declaration_specifiers scoped_type_name parameter_list _function_tail ("{" | ":")) specified_scoped_function
        | &(scoped_type_name parameter_list _function_tail ("{" | ":")) scoped_member_definition
        | &(IDENT "::" "~" IDENT parameter_list "{") scoped_destructor_definition
        | &("extern" string) linkage_specification
        | &(IDENT IDENT _qualified_tail) double_qualified_item
        | &(IDENT _qualified_tail) macro_qualified_item
        | &(declaration_specifiers IDENT _qualified_tail) specified_macro_item
        // `NS_BEGIN` / `JSON_HEDLEY_ALWAYS_INLINE` / `NS_END` before a `}`:
        // a bare macro line with no arguments. The guard names what may follow
        // it, so `Foo x;` (a declaration of a user type) is never read as a
        // macro plus a statement: an identifier after the run is not in the set.
        | &(IDENT+ _macro_line_tail) macro_line
        | namespace_definition
        | template_declaration
        | using_declaration
        // A leading standard attribute: `[[nodiscard]] int f();`. The next item
        // is parsed normally, so the attribute never has to be understood.
        | attributed_item
        // `TEST(Vector, PushesBack) { … }`: a test macro opens a block, so the
        // call is not a statement that wants its `;` - nothing in C++ reads
        // the two together otherwise, so the shape is guarded by the block.
        // Before `declaration_statement`, because a braced initializer makes
        // `TEST(x) { … }` look like a declaration with one.
        | &(IDENT arguments "{") macro_block
        | declaration_statement
        | static_assert_statement
        | asm_statement
        | ";"
        | &(IDENT arguments ";") macro_call_statement,

    /// `extern "C" { ... }`: a linkage block.
    linkage_specification: "extern" string ("{" _top_item* "}" | _top_item),
    /// A visibility macro in front of a declaration.
    macro_qualified_item: IDENT _qualified_tail,
    double_qualified_item: IDENT IDENT _qualified_tail,
    specified_macro_item: declaration_specifiers IDENT _qualified_tail,
    _qualified_tail:
        &(declaration_specifiers _declarator _function_tail "{") function_definition
        | &(declaration_specifiers user_type_name _declarator _function_tail "{") specified_user_function
        | declaration_statement
        | static_assert_statement,
    macro_call_statement: IDENT arguments ";",
    /// A macro invocation with no arguments, one item of its own:
    /// `NLOHMANN_JSON_NAMESPACE_BEGIN`, `JSON_HEDLEY_ALWAYS_INLINE`, `Q_OBJECT`.
    /// What it expands to is the next item, parsed normally.
    macro_line: IDENT+,
    /// What a bare macro line may stand in front of. Every token here starts an
    /// item that an identifier cannot continue as a declarator; an identifier,
    /// `(`, `*`, `&`, `<` or `::` is absent on purpose, so a declaration of a
    /// user type keeps its reading.
    _macro_line_tail:
        "}" | "namespace" | "template" | "class" | "struct" | "union" | "enum"
        | "static" | "inline" | "constexpr" | "extern" | "typedef" | "using" | "virtual"
        | "explicit" | "friend" | "public" | "private" | "protected"
        | "void" | "bool" | "char" | "short" | "int" | "long" | "float" | "double"
        | "unsigned" | "signed",
    /// A macro invocation that is the header of a block: `TEST`, `TEST_F`,
    /// `MATCHER`, `ACTION` and every other googletest entry macro. The body is
    /// an ordinary compound statement; the semicolon some macros still write
    /// after it is optional.
    macro_block: IDENT arguments compound_statement [";"],
    /// `PyDoc_STRVAR(name, "...");`: a macro that expands to a declaration.
    specified_user_function: declaration_specifiers user_type_name _declarator _function_tail compound_statement,
    /// `Greenlet::Greenlet(PyGreenlet *p) : base(p) { ... }`: an out-of-line
    /// constructor, and its destructor.
    scoped_member_definition: scoped_type_name parameter_list _function_tail [member_initializer_list] compound_statement,
    /// `int Guard::level() const { ... }`: a method defined out of line.
    specified_scoped_function: declaration_specifiers scoped_type_name parameter_list _function_tail [member_initializer_list] compound_statement,
    scoped_destructor_definition: IDENT "::" "~" IDENT parameter_list compound_statement,

    function_definition: declaration_specifiers _declarator _function_tail compound_statement,
    scoped_user_function: scoped_type_name _declarator _function_tail compound_statement,
    plain_user_function: plain_type_name _declarator _function_tail compound_statement,
    _function_tail: _cv_qualifier* ["&" | "&&"] [noexcept_spec] ["override"] ["final"] ["->" _type_id],
    /// `noexcept` and `noexcept(expr)`: the second form asks whether the
    /// expression can throw, the first promises it cannot.
    noexcept_spec: "noexcept" [noexcept_arguments],
    noexcept_arguments: "(" _expression ")",
    _cv_qualifier: "const" | "volatile",

    // ---- declarations ----

    declaration_statement:
        &(scoped_type_name) _scoped_user_declaration
        | &(user_type_name IDENT arguments) constructor_declaration
        | &(declaration_specifiers user_type_name ("*" | IDENT)) specified_user_declaration
        | _user_type_declaration
        | &(declaration_specifiers scoped_type_name) _scoped_qualified_declaration
        | _default_declaration,
    /// `static PyObject *f(void);`, `extern PyTypeObject x;`.
    specified_user_declaration: declaration_specifiers user_type_name (_init_declarator % ",") ";",
    _scoped_user_declaration: scoped_type_name (_init_declarator % ",") ";",
    _user_type_declaration: plain_type_name (_init_declarator % ",") ";",
    /// `LockGuard lock(mutex);`: a typedef name and a constructor call. C++
    /// reads this as a declaration, and so does the parser, in preference to
    /// the function declaration `LockGuard lock(Parameter);`.
    constructor_declaration: user_type_name IDENT arguments ("," _init_declarator)* ";",
    _scoped_qualified_declaration: declaration_specifiers scoped_type_name (_init_declarator % ",") ";",
    _default_declaration: declaration_specifiers (_init_declarator % ",") ";",
    _init_declarator: _declarator (attribute | standard_attribute)* [_function_tail] [":" _expression@assign] ["=" ("default" | &("delete" ";") "delete" | _initializer)] [initializer_list],
    _initializer: designated_field | &(array_suffix "=") designated_index | _expression@assign | initializer_list,
    initializer_list: "{" (_initializer %? ",") "}",
    designated_field: "." IDENT "=" _initializer,
    designated_index: array_suffix "=" _initializer,

    static_assert_statement: "static_assert" static_assert_arguments ";",
    static_assert_arguments: "(" _expression ["," string] ")",

    /// `__asm__ __volatile__ ("..." : "=m"(x) : : "memory");`.
    asm_statement: "asm" _asm_qualifier* asm_body ";",
    _asm_qualifier: "volatile" | "inline" | "goto",
    asm_body: "(" [asm_template] _asm_operand_list* ")",
    /// A template is string literals with macros spliced between them.
    asm_template: (string | IDENT)+,
    _asm_operand_list: ":" (_asm_operand %? ","),
    _asm_operand: [asm_operand_name] (string | IDENT) [asm_operand_expression],
    asm_operand_name: "[" IDENT "]",
    asm_operand_expression: "(" _expression ")",

    declaration_specifiers: _declaration_specifier+,
    _declaration_specifier:
        "typedef" | "extern" | "static" | "auto" | "register" | "inline" | "mutable"
        | "constexpr" | "virtual" | "explicit" | "friend" | "const" | "volatile"
        | "thread_local"
        | "typename"
        | "__extension__"
        | attribute
        | type_specifier,
    /// `[[nodiscard]]`, `[[gnu::always_inline]]`, `[[deprecated("...")]]`: two
    /// bracket groups, the outer one pairing with the last `]`.
    standard_attribute: "[" standard_attribute_body "]",
    standard_attribute_body: "[" _attribute_content* "]",
    _attribute_content:
        IDENT | "::" | "," | "..." | STR | NUMBER
        | arguments | template_arguments
        | "=" | "||" | "&&" | "!" | "?" | ":" | "==" | "!=" | ">" | "<=" | ">="
        | "|" | "&" | "+" | "-" | "*" | "/" | "%",
    /// `__attribute__((packed, aligned(4)))` and `__declspec(dllexport)`.
    attribute: ("__attribute__" | "__declspec") attribute_arguments,
    attribute_arguments: "(" attribute_body ")",
    attribute_body: attribute_group | _attribute_argument ("," _attribute_argument)*,
    attribute_group: "(" (_attribute_argument %? ",") ")",
    /// An attribute argument is a name with an optional call: `packed`,
    /// `aligned(4)`, `optimize("O2")`.
    _attribute_argument: IDENT [arguments],
    type_specifier:
        "void" | "char" | "short" | "int" | "long" | "float" | "double"
        | "signed" | "unsigned" | "bool"
        | "decltype" decltype_arguments
        | "typeof" decltype_arguments
        | class_specifier
        | enum_specifier,
    decltype_arguments: "(" _expression ")",

    enum_specifier: "enum" ["class" | "struct"] [IDENT] [":" _type_id] [enum_body],
    enum_body: "{" (_enumerator %? ",") "}",
    _enumerator: IDENT ["=" _expression@assign] standard_attribute*,

    // ---- namespaces, using, templates ----

    namespace_definition:
        ["inline"] "namespace" ([_namespace_name] namespace_body | IDENT "=" _namespace_name ";"),
    _namespace_name: IDENT ("::" IDENT)*,
    namespace_body: "{" _top_item* "}",

    using_declaration:
        "using" "namespace" [_namespace_name] ";"
        | "using" "::" _namespace_name ";"
        | "using" _namespace_name ";"
        | "using" IDENT "=" _type_id ";",
