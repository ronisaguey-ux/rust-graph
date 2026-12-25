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

    template_declaration: "template" template_parameter_list _top_item,
    template_parameter_list: "<" (_template_parameter % ",") _gt,
    _template_parameter: type_parameter | non_type_parameter,
    type_parameter: ("typename" | "class") ["..."] [IDENT] ["..."] ["=" _type_id],
    non_type_parameter: _non_class_specifier+ ["..."] [_declarator] ["=" _expression@assign],
    _non_class_specifier:
        "const" | "volatile" | "unsigned" | "signed" | "short" | "long" | "int" | "char"
        | "bool" | "auto" | enum_specifier | user_type_name,

    /// A template argument is a type, a function type (`bool(int)`), an
    /// expression (`array<int, 4>`, `enable_if_t<n > 0>`) or a pack
    /// (`make_void<Ts...>`). The type reading is tried first, so `Foo<Bar>`
    /// keeps naming a type; the others only take what a type cannot be.
    template_arguments: "<" (_template_argument_pack % ",") _gt,
    _template_argument: &(declaration_specifiers parameter_list) function_type | _type_id | &(_expression) _expression@add,
    function_type: declaration_specifiers parameter_list,
    _template_argument_pack: _template_argument ["..."],
    _gt: ">" | GT_JOINED,

    // ---- classes ----

    class_specifier: ("class" | "struct" | "union") [IDENT] [template_arguments] ["final"] [base_clause] [class_body],
    base_clause: ":" (_base_specifier % ","),
    _base_specifier: ["virtual"] [("public" | "private" | "protected")] _type_id,
    class_body: "{" _class_member* "}",
    _class_member:
        &(IDENT parameter_list [noexcept_spec] ("{" | ":")) constructor_definition
        | &(IDENT parameter_list [noexcept_spec] (";" | "=")) special_member_declaration
        | &("~" IDENT parameter_list [noexcept_spec] ("{" | ":")) destructor_definition
        | &("~" IDENT parameter_list [noexcept_spec] ";") destructor_declaration
        | &(declaration_specifiers _declarator _function_tail "{") function_definition
        | &(scoped_type_name _declarator _function_tail "{") scoped_user_function
        | &(plain_type_name _declarator _function_tail "{") plain_user_function
        // `explicit FieldHelper(int a) : field_(a) {}`: a constructor whose
        // specifier (explicit, constexpr) comes first.
        | &(declaration_specifiers IDENT parameter_list [noexcept_spec] ":" ) specified_constructor_definition
        | access_specifier
        // `JSON_PRIVATE_UNLESS_TESTED:`: a macro standing where `private:` would.
        | &(IDENT ":") macro_access_specifier
        | &(IDENT+ _macro_line_tail) macro_line
        | attributed_member
        | operator_member
        | template_declaration
        | declaration_statement
        | ";",
    access_specifier: ("public" | "private" | "protected") ":",
    macro_access_specifier: IDENT ":",
    /// `[[nodiscard]] class X {}`: the attribute decorates the item after it.
    attributed_item: standard_attribute+ _top_item,
    attributed_member: standard_attribute+ _class_member,
    /// `operator bool() const;`, `X& operator=(const X&) { ... }`: an operator
    /// member whose return type is absent or already read.
    operator_member: operator_name parameter_list _function_tail ["=" ("default" | "delete" | NUMBER)] (";" | compound_statement),
    /// `operator+`, `operator()`, `operator new[]`, `operator bool`: the name a
    /// declarator can be built on.
    operator_name: "operator" _operator_suffix,
    _operator_suffix:
        "+" | "-" | "*" | "/" | "%" | "^" | "&" | "|" | "~" | "!" | "=" | "<" | ">"
        | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "++" | "--" | "," | "->" ["*"]
        | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|=" | "<<" | "<<="
        | GT_JOINED ">" | GT_JOINED ">="
        | "new" [operator_index_suffix] | "delete" [operator_index_suffix]
        | operator_call_suffix | operator_index_suffix
        | _operator_conversion_type,
    operator_call_suffix: "(" ")",
    operator_index_suffix: "[" "]",
    /// `operator bool`, `operator const char*`, `operator std::string& >: the
    /// type a conversion operator converts to. The pointer is kept apart from
    /// the declarator's own parameter list.
    _operator_conversion_type: declaration_specifiers [pointer] | user_type_name [pointer],
    constructor_definition: IDENT parameter_list [noexcept_spec] [member_initializer_list] compound_statement,
    specified_constructor_definition: declaration_specifiers IDENT parameter_list [noexcept_spec] [member_initializer_list] compound_statement,
    destructor_definition: "~" IDENT parameter_list [noexcept_spec] [member_initializer_list] compound_statement,
    destructor_declaration: "~" IDENT parameter_list [noexcept_spec] ";",
    /// `Foo();`, `Foo() = default;`, `Foo(const Foo&) = delete;`.
    special_member_declaration: IDENT parameter_list [noexcept_spec] ["=" ("default" | "delete" | NUMBER)] ";",
    member_initializer_list: ":" (_member_initializer % ","),
    _member_initializer: user_type_name member_initializer_args,
    member_initializer_args: arguments | initializer_list,

    // ---- types and declarators ----

    _declarator: pointer* direct_declarator,
    pointer: ("*" | "&" | "&&") _pointer_qualifier*,
    _pointer_qualifier: "const" | "volatile",
    direct_declarator: _direct_base _declarator_suffix*,
    _direct_base: IDENT | parenthesized_declarator | operator_name | destructor_name,
    /// `virtual ~Interface() = default;`: a destructor name where a declarator
    /// stands, so the ordinary declaration paths can read it.
    destructor_name: "~" IDENT,
    parenthesized_declarator: "(" _declarator ")",
    _declarator_suffix: array_suffix | parameter_list,
    array_suffix: "[" [_expression] "]",
    parameter_list: "(" (_parameter % ",") ")",
    _parameter: _parameter_shape ["=" _expression@assign] | "...",
    _parameter_shape:
        &(scoped_type_name) _scoped_user_parameter
        | _user_type_parameter
        | &(declaration_specifiers scoped_type_name) _scoped_parameter
        | &(declaration_specifiers user_type_name) _specified_user_parameter
        | _default_parameter,
    _scoped_user_parameter: scoped_type_name _declarator,
    _user_type_parameter: plain_type_name _declarator_or_abstract,
    _scoped_parameter: declaration_specifiers scoped_type_name [_declarator_or_abstract],
    _specified_user_parameter: declaration_specifiers user_type_name [_declarator_or_abstract],
    _default_parameter: declaration_specifiers [_declarator] ["..."],

    _declarator_or_abstract: pointer* ["..."] [direct_declarator] abstract_suffix*,
    /// It always starts with a `*`, so a `(` after a type id is an argument
    /// list and not an abstract declarator.
    _abstract_declarator: pointer+ [parenthesized_abstract] abstract_suffix*,
    parenthesized_abstract: "(" _abstract_declarator ")",
    abstract_suffix: array_suffix | parameter_list,

    _type_id: _type_prefixed | &(scoped_type_name) _scoped_type_id | _user_type_id,
    _type_prefixed: declaration_specifiers [user_type_name] [_abstract_declarator],
    user_type_name: ["::"] _name_part ("::" _name_part)*,
    _user_type_id: plain_type_name [_abstract_declarator],
    _scoped_type_id: scoped_type_name [_abstract_declarator],
    scoped_type_name: ["::"] _name_part ("::" _name_part)+,
    plain_type_name: _name_part,
    _name_part: IDENT [template_arguments],

    // ---- statements ----

    compound_statement: "{" _statement* "}",

    _statement:
        compound_statement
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
        | try_statement
        | throw_statement
        | static_assert_statement
        | asm_statement
        | &(declaration_specifiers) declaration_statement
        | &(scoped_type_name _declarator) declaration_statement
        | &(plain_type_name IDENT) declaration_statement
        | &(plain_type_name "*" IDENT) declaration_statement
        | &(IDENT arguments "{") macro_block
        | expression_statement,

    if_statement: "if" parenthesized_expression _statement ["else" _statement],
    switch_statement: "switch" parenthesized_expression switch_body,
    switch_body: "{" _switch_item* "}",
    _switch_item: case_statement | default_statement | _statement,
    case_statement: "case" _expression@assign ":" _statement*,
    default_statement: "default" ":" _statement*,
    while_statement: "while" parenthesized_expression _statement,
    do_statement: "do" _statement "while" parenthesized_expression ";",
    for_statement: &("for" range_for_header) range_for_statement | classic_for_statement,
    classic_for_statement: "for" for_header _statement,
    for_header: "(" [_for_init] ";" [_expression] ";" [_expression] ")",
    range_for_statement: "for" range_for_header _statement,
    range_for_header: "(" _range_for_declaration ":" _expression ")",
    _range_for_declaration: declaration_specifiers _declarator | plain_type_name _declarator,
    /// `for (uint32_t i = 1; i < n; i++)`: see the C grammar's `_for_init` —
    /// a typedef name declares the loop's variable, and the header's init read
    /// as an expression was two names in a row, which is an error node on every
    /// bitset loop of the croaring corpus (46 rows in one header alone).
    _for_init: &(declaration_specifiers) _for_declaration
        | &(user_type_name IDENT) _for_user_declaration
        | _expression,
    _for_declaration: declaration_specifiers (_init_declarator % ","),
    _for_user_declaration: user_type_name (_init_declarator % ","),
    parenthesized_expression: "(" _expression ")",
    return_statement: "return" [_expression | initializer_list] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    goto_statement: "goto" (IDENT | "*" _expression) ";",
    labeled_statement: IDENT ":" _statement,
    try_statement: "try" compound_statement catch_clause+,
    catch_clause: "catch" catch_parameter compound_statement,
    catch_parameter: "(" [_parameter] ")",
    throw_statement: "throw" [_expression] ";",
    expression_statement: _expression ";",

    // ---- expressions ----

    _expression: precedence _primary {
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" => assignment_expression,
        cond: postfix "?" _expression@assign ":" _expression@assign => conditional_expression,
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
        unary: prefix "!" | "~" | "-" | "+" | "*" | "&" => unary_expression,
        prefix "++" | "--" => update_expression,
        postfix "++" | "--" => update_expression,
        postfix arguments => call_expression,
        postfix &(template_arguments arguments) template_arguments arguments => call_expression,
        postfix &(template_arguments ("::" | ")" | "," | ";" | "}" | "{")) template_arguments => template_id_expression,
        postfix initializer_list => braced_init_expression,
        postfix "..." => pack_expansion,
        postfix subscript => subscript_expression,
        postfix "." _member => field_expression,
        postfix "->" _member => field_expression,
        postfix "::" _member => qualified_expression,
    },

    _primary:
        &(cast_type) cast_expression
        | &(user_cast_head (IDENT | NUMBER | STR | CHAR_LITERAL | "true" | "false" | "nullptr")) user_cast_expression
        | named_cast
        | sizeof_expression
        | new_expression
        | delete_expression
        | lambda_expression
        | parenthesized_expression
        | string
        | "this"
        | "true"
        | "false"
        | "nullptr"
        | "::" _name_part
        | _name
        | NUMBER
        | CHAR_LITERAL,

    _name: IDENT,
    _member: IDENT | operator_name,
    string: STR+,
    cast_expression: cast_type _expression@unary,
    /// `(PyCFunction) f`: a cast to a typedef name. It is read as a cast only
    /// when an operand that cannot be a binary operator follows, so `(a) * b`
    /// stays a multiplication.
    user_cast_expression: user_cast_head _expression@unary,
    user_cast_head: "(" user_type_name ")",

    cast_type: "(" _cast_body ")",
    _cast_body: _type_prefixed | _user_cast_type,
    /// `(Node *)`: a cast to a typedef name with a declarator.
    _user_cast_type: user_type_name _nonempty_abstract_declarator,
    _nonempty_abstract_declarator:
        pointer+ [parenthesized_abstract] abstract_suffix*
        | parenthesized_abstract abstract_suffix*,
    sizeof_expression: "sizeof" sizeof_operand,
    sizeof_operand: &(cast_type) cast_type | "..." arguments | _expression@unary,
    named_cast: named_cast_head parenthesized_expression,
    named_cast_head: ("static_cast" | "dynamic_cast" | "reinterpret_cast" | "const_cast") "<" _type_id _gt,
    new_expression: "new" [new_placement] _type_id [arguments] [array_suffix],
    new_placement: "(" (_argument %? ",") ")",
    delete_expression: "delete" [empty_brackets] _expression@unary,
    empty_brackets: "[" "]",
    lambda_expression: lambda_capture [parameter_list] ["mutable"] [noexcept_spec] ["->" _type_id] compound_statement,
    lambda_capture: "[" (_capture_item %? ",") "]",
    _capture_item: "=" IDENT | "&" IDENT | "=" | "&" | "this" | IDENT,
    arguments: "(" (_argument %? ",") ")",
    _argument: _expression@assign | initializer_list,
    subscript: "[" _expression "]",
} }

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    if let Some(kind) = trivia(c) {
        return kind;
    }
    if directive(c) {
        return DIRECTIVE;
    }
    match c.peek() {
        b'"' => {
            c.bump();
            if quoted(c, b'"') { STR } else { BAD_LITERAL }
        }
        b'\'' => {
            c.bump();
            if quoted(c, b'\'') { CHAR_LITERAL } else { BAD_LITERAL }
        }
        b'0'..=b'9' => {
            number(c, true);
            NUMBER
        }
        b'.' if c.peek_at(1).is_ascii_digit() => {
            number(c, true);
            NUMBER
        }
        byte if is_word_start(byte) => word(c),
        _ => operator(c),
    }
}

/// A word; a literal prefix (`L"..."`, `u8R"(...)"`) starts a literal.
fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let length = c.eat_while(is_word_byte);
    let text = &start[..length];
    match c.peek() {
        b'"' if raw_prefix(text) => {
            c.bump();
            if raw_string(c) { STR } else { BAD_LITERAL }
        }
        b'"' | b'\'' if string_prefix(text) => {
            let quote = c.peek();
            c.bump();
            match (quoted(c, quote), quote) {
                (false, _) => BAD_LITERAL,
                (true, b'"') => STR,
                (true, _) => CHAR_LITERAL,
            }
        }
        _ => keyword(text),
    }
}

/// `R`, `LR`, `uR`, `UR`, `u8R`: a raw string follows.
fn raw_prefix(word: &[u8]) -> bool {
    matches!(word, b"R" | b"LR" | b"uR" | b"UR" | b"u8R")
}

/// `L`, `u`, `U`, `u8`, and the raw forms' non-`R` prefixes.
fn string_prefix(word: &[u8]) -> bool {
    matches!(word, b"L" | b"u" | b"U" | b"u8" | b"R" | b"LR" | b"uR" | b"UR" | b"u8R")
}

/// A raw string body after its opening quote: `delim( ... )delim"`. True if it
/// closed; an unclosed one runs to the end of the file.
fn raw_string(c: &mut Cursor) -> bool {
    let start = c.pos();
    let mut open = 0usize;
    while !c.at_end() && c.peek() != b'(' && open < 16 {
        if c.peek() == b')' || c.peek() == b'\\' || c.peek() == b'"' {
            return false;
        }
        c.bump();
        open += 1;
    }
    if c.peek() != b'(' {
        return false;
    }
