//! C++ through `grammar!`: C's skeleton with namespaces, classes, templates,
//! references, `new`/`delete`, named casts, lambdas and concepts.
//!
//! What a line of C++ is cannot be told from its first tokens: `Foo bar(baz);`
//! declares, `foo(bar);` calls, `a < b` compares and `a<b>` names a type. So the
//! file is read twice. `cpp_brackets` pairs its brackets, `<` and `>` included,
//! then `cpp_shape` decides once what each item, type and argument is and puts a
//! mark without bytes before it. The rules below read the marks, and none of
//! them has to try one reading after another:
//!
//! - **A name is a type by what stands around it.** `PyObject *f(void)` is a
//!   definition, `Foo x;` a declaration and `T(x)` a call.
//! - **A macro is told by where it stands**: a line of its own, a word before a
//!   declaration or among its specifiers, or the header of a block.
//! - **The arguments of a macro may be anything.** Where they are no expressions
//!   and no types they are read as raw tokens with their brackets closed.
//! - **`#if` and `#else` are both read** if each holds whole statements. If they
//!   are pieces of one statement, only the first is.
//!
//! Not modelled: modules (`import`, `export`), trigraphs and digraphs, and the
//! text of a macro definition, which is trivia.

use std::cell::RefCell;

use super::cpp_shape::shape;
use super::{directive, is_word_byte, is_word_start, number, quoted, trivia};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, UNKNOWN, WHITESPACE};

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
        /// The outer brackets of `[[nodiscard]]`.
        ATTRIBUTE_OPEN = "[[" open attributes,
        ATTRIBUTE_END = "]]" close attributes,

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
        /// `co_await` and `co_yield`: an operator before a value.
        KW_AWAIT = "co_await",
        KW_REQUIRES = "requires",

        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        DOT_STAR = ".*",
        ELLIPSIS = "...",
        QUESTION = "?",
        COLON = ":",
        SCOPE = "::",
        ARROW = "->",
        ARROW_STAR = "->*",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        SPACESHIP = "<=>",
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

        // The tokens `cpp_shape` tells apart by what stands around them.

        /// The `<` and the `>` of template arguments and parameters.
        ANGLE = "<template" open angles,
        ANGLE_END = ">template" close angles,
        /// The `::` that begins a name.
        GLOBAL = "::global",
        /// The `...` that is an operand: `(... && xs)`.
        FOLD = "...fold",
        /// The `throw` inside an expression: `ok ? x : throw y`.
        THROW_VALUE = "throw value",

        // Marks without bytes, which say what follows them.

        /// The definition of a function, by the shape of its header.
        FUNCTION = "marks function",
        USER_FUNCTION = "marks user function",
        SCOPED_FUNCTION = "marks scoped function",
        PLAIN_FUNCTION = "marks plain function",
        MEMBER_FUNCTION = "marks member function",
        MEMBER = "marks member",
        SCOPED_DESTRUCTOR = "marks scoped destructor",
        CONSTRUCTOR = "marks constructor",
        SPECIFIED_CONSTRUCTOR = "marks specified constructor",
        DESTRUCTOR = "marks destructor",
        /// The declaration of a constructor or a destructor.
        SPECIAL = "marks special member",
        DESTRUCTOR_ONLY = "marks destructor declaration",
        /// A declaration, by what it begins with; one that begins with the name
        /// of a type begins with `PLAIN` or `SCOPED`.
        DECLARES = "marks declaration",
        SPECIFIED = "marks specified declaration",
        CONSTRUCTS = "marks construction",
        /// The name of a type, without and with `::`, and any other name with `::`.
        PLAIN = "marks plain type",
        SCOPED = "marks scoped name",
        /// The class of a pointer to a member.
        MEMBER_OF = "marks member pointer",
        /// The name of a member that is defined outside its class.
        OWNED = "marks member name",
        /// A declarator in brackets: `(*callback)`.
        INNER = "marks inner declarator",
        /// The names of a structured binding.
        BINDING = "marks binding",
        /// Arguments where a declarator might have parameters.
        CONSTRUCTED = "marks constructor arguments",
        /// A macro: an item of its own, one before a declaration, one inside a
        /// declaration, one that is a statement, and one that heads a block.
        MACRO = "marks macro",
        QUALIFIER = "marks qualifying macro",
        SPECIFIER = "marks specifying macro",
        MACRO_CALL = "marks macro call",
        BLOCK_MACRO = "marks macro block",
        /// A loop over a range.
        RANGE = "marks range",
        /// A cast, and one to the name of a type.
        CAST = "marks cast",
        USER_CAST = "marks user cast",
        /// The type of `sizeof(T *)`.
        SIZED = "marks measured type",
        /// Template arguments that are followed by arguments.
        CALLED = "marks called template",
        /// A parameter of a template that is a value.
        VALUE = "marks value parameter",
        /// An argument that is a type, that is statements, and arguments that
        /// only their macro understands.
        TYPE = "marks type argument",
        STATEMENTS = "marks statement argument",
        RAW = "marks raw arguments",
    }

    translation_unit: _item*,

    /// What a file, a namespace and a class hold.
    _item:
        FUNCTION function_definition
        | USER_FUNCTION specified_user_function
        | SCOPED_FUNCTION scoped_user_function
        | PLAIN_FUNCTION plain_user_function
        | MEMBER_FUNCTION specified_scoped_function
        | MEMBER scoped_member_definition
        | SCOPED_DESTRUCTOR scoped_destructor_definition
        | CONSTRUCTOR constructor_definition
        | SPECIFIED_CONSTRUCTOR specified_constructor_definition
        | DESTRUCTOR destructor_definition
        | SPECIAL special_member_declaration
        | DESTRUCTOR_ONLY destructor_declaration
        | operator_member
        | declaration_statement
        | linkage_specification
        | namespace_definition
        | template_declaration
        | using_declaration
        // A leading standard attribute: `[[nodiscard]] int f();`. The next item
        // is parsed normally, so the attribute never has to be understood.
        | attributed_item
        | "__extension__" _item
        | access_specifier
        // `JSON_PRIVATE_UNLESS_TESTED:`: a macro standing where `private:` would.
        | macro_access_specifier
        | QUALIFIER macro_qualified_item
        | MACRO macro_line
        // `TEST(Vector, PushesBack) { ... }`: a test macro opens a block, so the
        // call is not a statement that wants its `;`.
        | BLOCK_MACRO macro_block
        | MACRO_CALL macro_call_statement
        | static_assert_statement
        | asm_statement
        | ";",

    /// `extern "C" { ... }`: a linkage block. Also `extern template class X;`.
    linkage_specification: "extern" (string ("{" _item* "}" | _item) | template_declaration),
    /// A visibility macro in front of a declaration.
    macro_qualified_item: IDENT _item,
    /// `PyDoc_STRVAR(name, "...");`: a macro that expands to a declaration.
    macro_call_statement: IDENT arguments [parameter_list _function_tail] ["=" ("default" | "delete" | NUMBER)] ";",
    /// A macro that is an item or a statement of its own, without a `;`:
    /// `NLOHMANN_JSON_NAMESPACE_BEGIN`, `Q_OBJECT`, `MSVC_PUSH_DISABLE(4100)`.
    /// What it expands to is the next item, parsed normally.
    macro_line: IDENT [arguments],
    /// A macro invocation that is the header of a block: `TEST`, `TEST_F`,
    /// `MATCHER`, `ACTION` and every other googletest entry macro. The body is
    /// an ordinary compound statement; the semicolon some macros still write
    /// after it is optional.
    macro_block: IDENT [arguments] [parameter_list _function_tail] compound_statement [";"],

    /// The definitions of functions. What is before the name tells them apart.
    function_definition: declaration_specifiers _declarator _function_tail _function_body,
    specified_user_function: declaration_specifiers _user_type _declarator _function_tail _function_body,
    scoped_user_function: SCOPED scoped_type_name _cv_qualifier* _declarator _function_tail _function_body,
    plain_user_function: PLAIN plain_type_name _cv_qualifier* _declarator _function_tail _function_body,
    /// `Greenlet::Greenlet(PyGreenlet *p) : base(p) { ... }`: an out-of-line
    /// constructor, and its destructor.
    scoped_member_definition: SCOPED scoped_type_name parameter_list _function_tail _function_body,
    scoped_destructor_definition: IDENT "::" "~" IDENT parameter_list _function_tail _function_body,
    /// `int Guard::level() const { ... }`: a method defined out of line.
    specified_scoped_function:
        [declaration_specifiers] [_user_type] pointer* OWNED scoped_type_name parameter_list _function_tail _function_body,
    constructor_definition: IDENT parameter_list _function_tail _function_body,
    specified_constructor_definition: declaration_specifiers IDENT parameter_list _function_tail _function_body,
    destructor_definition: "~" IDENT parameter_list _function_tail _function_body,
    destructor_declaration: "~" IDENT parameter_list _function_tail ["=" ("default" | "delete" | NUMBER)] ";",
    /// `Foo();`, `Foo() = default;`, `Foo(const Foo&) = delete;`.
    special_member_declaration: (IDENT | SCOPED scoped_type_name) parameter_list _function_tail ["=" ("default" | "delete" | NUMBER)] ";",
    /// `operator bool() const;`, `operator T*() { ... }`: an operator member
    /// whose return type is absent.
    operator_member: operator_name parameter_list _function_tail (["=" ("default" | "delete" | NUMBER)] ";" | _function_body),
    _function_body: [member_initializer_list] compound_statement,
    member_initializer_list: ":" (_member_initializer % ","),
    _member_initializer: user_type_name member_initializer_args ["..."],
    member_initializer_args: arguments | initializer_list,

    /// What may follow the parameters of a function.
    _function_tail: _function_qualifier*,
    _function_qualifier:
        _cv_qualifier | "&" | "&&" | "mutable" | "constexpr" | "override" | "final"
        | noexcept_spec | throw_specification | trailing_return
        | requires_clause | attribute | standard_attribute | SPECIFIER macro_specifier,
    /// `noexcept` and `noexcept(expr)`: the second form asks whether the
    /// expression can throw, the first promises it cannot.
    noexcept_spec: "noexcept" [noexcept_arguments],
    noexcept_arguments: "(" _expression ")",
    throw_specification: "throw" parameter_list,
    trailing_return: "->" _type_id,
    _cv_qualifier: "const" | "volatile",

    // ---- declarations ----

    declaration_statement:
        SCOPED scoped_type_name _cv_qualifier* (_init_declarator % ",") ";"
        | PLAIN plain_type_name _cv_qualifier* (_init_declarator % ",") ";"
        | CONSTRUCTS constructor_declaration
        | SPECIFIED specified_user_declaration
        | DECLARES declaration_specifiers (_init_declarator % ",") ";",
    /// `static PyObject *f(void);`, `extern PyTypeObject x;`.
    specified_user_declaration: declaration_specifiers _user_type (_init_declarator % ",") ";",
    /// `LockGuard lock(mutex);`: a typedef name and a constructor call.
    constructor_declaration: _user_type IDENT arguments ("," _init_declarator)* ";",
    _init_declarator: (_declarator | BINDING pointer* structured_binding) _function_tail [_asm_label] [":" _expression@assign] ["=" _initial_value | initializer_list],
    _initial_value: "default" | &("delete" ";") "delete" | _expression@assign | initializer_list,
    _asm_label: "asm" asm_body,
    /// `auto [key, value] = pair;`
    structured_binding: "[" (IDENT % ",") "]",
    initializer_list: "{" (_initializer %? ",") "}",
    _initializer: designated_field | &(array_suffix "=") designated_index | _expression@assign | initializer_list,
    designated_field: "." IDENT ("=" (_expression@assign | initializer_list) | initializer_list),
    designated_index: array_suffix "=" _initializer,

    static_assert_statement: "static_assert" arguments ";",

    /// `__asm__ __volatile__ ("..." : "=m"(x) : : "memory");`.
    asm_statement: "asm" _asm_qualifier* (asm_body ";" | compound_statement),
    _asm_qualifier: "volatile" | "inline" | "goto",
    asm_body: "(" [asm_template] _asm_operand_list* ")",
    /// A template is string literals with macros spliced between them.
    asm_template: (STR | IDENT)+,
    _asm_operand_list: ":" (_asm_operand %? ",") | "::" (_asm_operand %? ","),
    _asm_operand: [asm_operand_name] (STR | IDENT) [asm_operand_expression],
    asm_operand_name: "[" IDENT "]",
    asm_operand_expression: "(" _expression ")",

    declaration_specifiers: _declaration_specifier+,
    _declaration_specifier:
        "typedef" | "extern" | "static" | "auto" | "register" | "inline" | "mutable"
        | "constexpr" | "virtual" | explicit_specifier | "friend" | "const" | "volatile"
        | "thread_local"
        | "typename"
        | "__extension__"
        | attribute
        | standard_attribute
        | SPECIFIER macro_specifier
        | type_specifier,
    explicit_specifier: "explicit" [noexcept_arguments],
    /// A macro among specifiers: `static JSON_INLINE int f();`.
    macro_specifier: IDENT [arguments],
    /// `[[nodiscard]]`, `[[gnu::always_inline]]`, `[[deprecated("...")]]`: two
    /// bracket groups, the outer one pairing with the last `]`.
    standard_attribute: "[[" standard_attribute_body "]]",
