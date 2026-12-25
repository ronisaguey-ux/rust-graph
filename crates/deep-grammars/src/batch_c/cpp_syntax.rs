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
    standard_attribute_body: "[" _raw* "]",
    /// `__attribute__((packed, aligned(4)))` and `__declspec(dllexport)`.
    attribute: ("__attribute__" | "__declspec") attribute_arguments | "alignas" arguments,
    attribute_arguments: "(" attribute_body ")",
    attribute_body: attribute_group | _attribute_argument ("," _attribute_argument)*,
    attribute_group: "(" (_attribute_argument %? ",") ")",
    /// An attribute argument is a name with an optional call: `packed`,
    /// `aligned(4)`, `optimize("O2")`.
    _attribute_argument: (IDENT | "const") [arguments],
    type_specifier:
        _basic_type
        | "decltype" decltype_arguments ("::" _name_part)*
        | "typeof" decltype_arguments
        | class_specifier
        | enum_specifier,
    _basic_type:
        "void" | "char" | "short" | "int" | "long" | "float" | "double"
        | "signed" | "unsigned" | "bool",
    decltype_arguments: "(" (TYPE _type_id | "auto" | _comma_expression) ")",

    enum_specifier: "enum" ["class" | "struct"] _class_qualifier* [_class_name] [":" _type_id] [enum_body],
    enum_body: "{" (_enumerator %? ",") "}",
    _enumerator: IDENT [arguments] (standard_attribute | attribute)* ["=" _expression@assign],

    // ---- namespaces, using, templates ----

    namespace_definition:
        ["inline"] "namespace" standard_attribute* ([_namespace_name] _name_macro* namespace_body | IDENT "=" [GLOBAL] _namespace_name ";"),
    _namespace_name: IDENT ("::" ["inline"] IDENT)*,
    _name_macro: attribute | SPECIFIER macro_specifier,
    namespace_body: "{" _item* "}",

    using_declaration:
        "using" "namespace" [GLOBAL] _namespace_name ";"
        | "using" IDENT standard_attribute* "=" _type_id ";"
        | "using" (_used_name % ",") ";",
    _used_name: ["typename"] [GLOBAL] _name_part ("::" (_name_part | operator_name | "~" IDENT))* [arguments | "..."],

    /// `template <class T> ...`, and `template class X<int>;`, which makes one.
    template_declaration: "template" [template_parameter_list] [requires_clause] _item,
    template_parameter_list: "<template" (_template_parameter % ",") ">template",
    _template_parameter: type_parameter | template_template_parameter | VALUE non_type_parameter,
    type_parameter: ("typename" | "class") ["..."] [IDENT] ["=" _type_id],
    template_template_parameter: "template" template_parameter_list ("typename" | "class") ["..."] [IDENT] ["=" _type_id],
    non_type_parameter: _parameter_type _parameter_declarator ["=" _expression@assign],

    template_arguments: "<template" (_template_argument % ",") ">template",
    /// A template argument is a type, a function type (`bool(int)`), an
    /// expression (`array<int, 4>`, `enable_if_t<n > 0>`) or a pack
    /// (`make_void<Ts...>`).
    _template_argument: TYPE _type_id | _expression@cond | initializer_list,

    requires_clause: "requires" _constraint (("&&" | "||") _constraint)*,
    _constraint: "!"* _primary_constraint,
    _primary_constraint: parenthesized_expression | requires_expression | [GLOBAL] _name_part ("::" _name_part)*,
    requires_expression: "requires" [parameter_list] requirement_body,
    requirement_body: "{" _requirement* "}",
    _requirement: compound_requirement | _expression ";",
    compound_requirement: initializer_list ["noexcept"] ["->" _type_id] ";",

    // ---- classes ----

    class_specifier: ("class" | "struct" | "union") _class_qualifier* [_class_name] ["final"] [base_clause] [class_body],
    _class_qualifier: attribute | standard_attribute | SPECIFIER macro_specifier,
    _class_name: IDENT [template_arguments] | SCOPED scoped_type_name,
    base_clause: ":" (_base_specifier % ","),
    _base_specifier: ("virtual" | "public" | "private" | "protected" | SPECIFIER macro_specifier)* _type_id,
    class_body: "{" _item* "}",
    access_specifier: ("public" | "private" | "protected") [IDENT] ":",
    macro_access_specifier: IDENT ":",
    /// `[[nodiscard]] class X {}`: the attribute decorates the item after it.
    attributed_item: standard_attribute+ _item,
    /// `operator+`, `operator()`, `operator new[]`, `operator bool`: the name a
    /// declarator can be built on.
    operator_name: "operator" _operator_suffix,
    _operator_suffix:
        "+" | "-" | "*" | "/" | "%" | "^" | "&" | "|" | "~" | "!" | "=" | "<" | ">"
        | "==" | "!=" | "<=" | ">=" | "<=>" | "&&" | "||" | "++" | "--" | "," | "->" | "->*"
        | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|=" | "<<" | "<<="
        | GT_JOINED ">" | GT_JOINED ">="
        | "new" [operator_index_suffix] | "delete" [operator_index_suffix]
        | operator_call_suffix | operator_index_suffix
        // `operator""_json`: a literal of the user's.
        | STR [IDENT]
        | _operator_conversion_type,
    operator_call_suffix: "(" ")",
    operator_index_suffix: "[" "]",
    /// `operator bool`, `operator const char*`, `operator std::string&`: the
    /// type a conversion operator converts to. The pointer is kept apart from
    /// the declarator's own parameter list.
    _operator_conversion_type: (declaration_specifiers [_user_type] | _user_type) pointer*,

    // ---- types and declarators ----

    _declarator: pointer* direct_declarator,
    pointer: ("*" | "&" | "&&" | MEMBER_OF [GLOBAL] _name_part "::" (_name_part "::")* "*") _pointer_qualifier*,
    _pointer_qualifier: _cv_qualifier | attribute | SPECIFIER macro_specifier,
    direct_declarator: _direct_base _declarator_suffix*,
    _direct_base: IDENT [template_arguments] | SCOPED scoped_type_name | INNER parenthesized_declarator | operator_name | destructor_name,
    /// `virtual ~Interface() = default;`: a destructor name where a declarator
    /// stands, so the ordinary declaration paths can read it.
    destructor_name: "~" IDENT,
    parenthesized_declarator: "(" (SPECIFIER macro_specifier)* (pointer+ ["..."] [direct_declarator] | direct_declarator) ")",
    _declarator_suffix: array_suffix | parameter_list | CONSTRUCTED arguments,
    array_suffix: "[" [_expression] "]",
    parameter_list: "(" (_parameter % ",") ")",
    _parameter: _parameter_type _parameter_declarator ["=" (_expression@assign | initializer_list)] | "...",
    _parameter_type:
        SCOPED scoped_type_name _cv_qualifier*
        | PLAIN plain_type_name _cv_qualifier*
        | declaration_specifiers [SCOPED scoped_type_name _cv_qualifier* | PLAIN user_type_name _cv_qualifier*],
    _parameter_declarator: pointer* ["..."] [direct_declarator] abstract_suffix* _parameter_macro*,
    _parameter_macro: attribute | SPECIFIER macro_specifier,
    abstract_suffix: array_suffix | parameter_list | "const" | "&" | "&&" | noexcept_spec | "...",

    _type_id: _parameter_type _abstract_part*,
    _abstract_part: pointer | array_suffix | parameter_list | INNER parenthesized_declarator | "const" | noexcept_spec | "...",
    /// The name of a type after specifiers.
    _user_type: (PLAIN | SCOPED) user_type_name _cv_qualifier*,
    user_type_name: [GLOBAL] _name_part ("::" _type_part)*,
    scoped_type_name: [GLOBAL] _name_part ("::" _type_part)*,
    plain_type_name: _name_part,
    _name_part: IDENT [template_arguments],
    _type_part: ["template"] _name_part | operator_name | destructor_name,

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
        | case_statement
        | default_statement
        | labeled_statement
        | try_statement
        | throw_statement
        | static_assert_statement
        | asm_statement
        | declaration_statement
        | using_declaration
        | "__extension__" using_declaration
        | namespace_definition
        | attributed_statement
        | MACRO macro_line
        | BLOCK_MACRO macro_block
        | expression_statement
        | ";",

    if_statement: "if" ["constexpr"] parenthesized_expression _statement ["else" _statement],
    switch_statement: "switch" parenthesized_expression _statement,
    case_statement: "case" _expression@assign ["..." _expression@assign] ":",
    default_statement: "default" ":",
    while_statement: "while" parenthesized_expression _statement,
    do_statement: "do" _statement "while" parenthesized_expression ";",
    for_statement: RANGE range_for_statement | classic_for_statement,
    classic_for_statement: "for" for_header _statement,
    for_header: "(" [_condition] ";" [_condition] ";" [_comma_expression] ")",
    range_for_statement: "for" range_for_header _statement,
    range_for_header: "(" _range_for_declaration ":" (_expression | initializer_list) ")",
    _range_for_declaration: _parameter_type (_declarator | BINDING pointer* structured_binding),
    /// What a statement tests, which may declare a variable. A block in
    /// parentheses is GNU's `({ ... })`.
    parenthesized_expression: "(" (compound_statement | _condition [";" [_condition]]) ")",
    _condition: _tested_declaration | _comma_expression,
    _tested_declaration:
        SCOPED scoped_type_name _cv_qualifier* (_init_declarator % ",")
        | PLAIN plain_type_name _cv_qualifier* (_init_declarator % ",")
        | DECLARES declaration_specifiers [_user_type] (_init_declarator % ","),
    _comma_expression: _expression ("," _expression)*,
    return_statement: "return" [_comma_expression | initializer_list] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    goto_statement: "goto" (IDENT | "*" _expression) ";",
    labeled_statement: IDENT ":" ,
    try_statement: "try" compound_statement catch_clause+,
    catch_clause: "catch" catch_parameter compound_statement,
    catch_parameter: "(" [_parameter] ")",
    throw_statement: "throw" [_expression] ";",
    /// `[[fallthrough]];`
    attributed_statement: standard_attribute+ _statement,
    expression_statement: _comma_expression ";",

    // ---- expressions ----

    _expression: precedence _primary {
        prefix THROW_VALUE => throw_expression,
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" => assignment_expression,
        postfix &("=" "{") "=" initializer_list => assignment_expression,
        cond: postfix "?" [_expression] ":" _expression@assign => conditional_expression,
        lor: left "||" => binary_expression,
        land: left "&&" => binary_expression,
        bor: left "|" => binary_expression,
        bxor: left "^" => binary_expression,
        band: left "&" => binary_expression,
        eq: left "==" | "!=" => binary_expression,
        rel: left "<" | ">" | "<=" | ">=" => binary_expression,
        order: left "<=>" => binary_expression,
        shift: left "<<" | GT_JOINED ">" => binary_expression,
        add: left "+" | "-" => binary_expression,
        mul: left "*" | "/" | "%" => binary_expression,
        member: left ".*" | "->*" => binary_expression,
        unary: prefix "!" | "~" | "-" | "+" | "*" | "&" | "&&" | "co_await" | "__extension__" => unary_expression,
        prefix "++" | "--" => update_expression,
        postfix "++" | "--" => update_expression,
        postfix arguments => call_expression,
        postfix CALLED template_arguments arguments => call_expression,
        postfix template_arguments => template_id_expression,
        postfix initializer_list => braced_init_expression,
        postfix "..." => pack_expansion,
        postfix subscript => subscript_expression,
        postfix "." ["template"] _member => field_expression,
        postfix "->" ["template"] _member => field_expression,
        postfix "::" ["template"] _member => qualified_expression,
    },

    _primary:
        CAST cast_expression
        | USER_CAST user_cast_expression
        | named_cast
        | sizeof_expression
        | new_expression
        | delete_expression
        | lambda_expression
        | requires_expression
        | parenthesized_expression
        | string
        | "this"
        | "true"
        | "false"
        | "nullptr"
        | GLOBAL (_name | operator_name | new_expression | delete_expression)
        | _name
        | operator_name
        | functional_type
        | noexcept_spec
        | FOLD
        | NUMBER
        | CHAR_LITERAL,

    _name: IDENT,
    _member: IDENT | operator_name | destructor_member,
    /// `it->~T()`: a destructor that is called.
    destructor_member: "~" (IDENT | _basic_type | "decltype" decltype_arguments),
    /// String literals side by side, with macros and user suffixes between them.
    string: STR (STR | IDENT)*,
    /// `unsigned(x)`, `typename T::type{}`: a type that is called.
    functional_type:
        _basic_type+
        | "auto"
        | "typename" (PLAIN plain_type_name | SCOPED scoped_type_name)
        | ("decltype" | "typeof") decltype_arguments,
    cast_expression: cast_type _expression@unary,
    /// `(PyCFunction) f`: a cast to a typedef name. It is read as a cast only
    /// when an operand that cannot be a binary operator follows, so `(a) * b`
    /// stays a multiplication.
    user_cast_expression: user_cast_head _expression@unary,
    user_cast_head: "(" (PLAIN | SCOPED) user_type_name ")",
    /// `(Node *)`, `(const char *)`.
    cast_type: "(" _type_id ")",
    sizeof_expression: "sizeof" sizeof_operand,
    sizeof_operand: SIZED cast_type | "..." arguments | _expression@unary,
    named_cast: named_cast_head parenthesized_expression,
    named_cast_head: ("static_cast" | "dynamic_cast" | "reinterpret_cast" | "const_cast") cast_target,
    cast_target: "<template" _type_id ">template",
    new_expression: "new" [new_placement] (_new_type | CAST cast_type) array_suffix* [arguments | initializer_list],
    _new_type: _parameter_type pointer*,
    new_placement: "(" (_argument %? ",") ")",
    delete_expression: "delete" [empty_brackets] _expression@unary,
    empty_brackets: "[" "]",
    lambda_expression: lambda_capture [template_parameter_list] [parameter_list] _function_tail compound_statement,
    lambda_capture: "[" (_capture_item %? ",") "]",
    _capture_item: "=" | "&" | ["&"] ["..."] IDENT ["..."] ["=" _expression@assign | initializer_list] | ["*"] "this",
    arguments: "(" [RAW _raw* | _argument ("," [_argument])*] ")",
    _argument: TYPE _type_id | STATEMENTS compound_statement | _expression@assign | initializer_list,
    subscript: "[" (_expression | initializer_list) ("," _expression)* "]",

    /// Any tokens at all, with their brackets closed.
    _raw: raw_group | raw_list | raw_template | _raw_token,
    raw_group: "(" _raw* ")",
    raw_list: "[" _raw* "]",
    raw_template: "<template" _raw* ">template",
    _raw_token:
        LBRACE | RBRACE | IDENT | NUMBER | STR | CHAR_LITERAL | KW_AUTO | KW_BREAK | KW_CASE | KW_CATCH | KW_CHAR | KW_CLASS
        | KW_CONST | KW_CONSTEXPR | KW_CONTINUE | KW_DECLTYPE | KW_DEFAULT | KW_DELETE | KW_DO | KW_DOUBLE | KW_ELSE
        | KW_ENUM | KW_EXPLICIT | KW_EXTERN | KW_FALSE | KW_FINAL | KW_FLOAT | KW_FOR | KW_FRIEND | KW_GOTO | KW_IF
        | KW_INLINE | KW_INT | KW_LONG | KW_MUTABLE | KW_NAMESPACE | KW_NEW | KW_NOEXCEPT | KW_NULLPTR | KW_OPERATOR
        | KW_OVERRIDE | KW_PRIVATE | KW_PROTECTED | KW_PUBLIC | KW_REGISTER | KW_RETURN | KW_SHORT | KW_SIGNED | KW_SIZEOF
        | KW_STATIC | KW_STATIC_ASSERT | KW_STATIC_CAST | KW_DYNAMIC_CAST | KW_REINTERPRET_CAST | KW_CONST_CAST | KW_STRUCT
        | KW_SWITCH | KW_TEMPLATE | KW_THIS | KW_THROW | KW_TRUE | KW_TRY | KW_TYPEDEF | KW_TYPENAME | KW_UNION | KW_UNSIGNED
        | KW_USING | KW_VIRTUAL | KW_VOID | KW_VOLATILE | KW_WHILE | KW_BOOL | KW_THREAD_LOCAL | KW_ALIGNAS | KW_ATTRIBUTE
        | KW_DECLSPEC | KW_EXTENSION | KW_ASM | KW_TYPEOF | COMMA | SEMI | DOT | DOT_STAR | ELLIPSIS | QUESTION | COLON
        | SCOPE | ARROW | ARROW_STAR | ASSIGN | EQ | NE | LT | LE | SPACESHIP | GT | GE | GT_JOINED | SHL | PLUS | MINUS
        | STAR | SLASH | PERCENT | AMP | ANDAND | PIPE | OROR | CARET | TILDE | BANG | INCREMENT | DECREMENT | PLUS_EQ
        | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ | AMP_EQ | PIPE_EQ | CARET_EQ | SHL_EQ | GLOBAL | FOLD | THROW_VALUE
        | KW_AWAIT | KW_REQUIRES,
} }

thread_local! {
    /// The tokens of the file being lexed. A file is lexed in one pass from its
    /// first byte, where it is read anew.
    static TOKENS: RefCell<Tokens> = const { RefCell::new(Tokens { all: Vec::new(), next: 0, opening: false }) };
}

struct Tokens {
    all: Vec<Token>,
    /// The index of the token that is handed out next.
    next: usize,
    /// The marks before the first token have been announced.
    opening: bool,
}

impl Tokens {
    /// How many marks come next, where the file has been read up to `end`.
    fn marks(&self, end: usize) -> usize {
        self.all[self.next..].iter().take_while(|token| token.end == end).count()
    }
}

/// A token and where it ends. A mark ends where it begins.
#[derive(Clone, Copy)]
pub(super) struct Token {
    pub kind: Kind,
    pub end: usize,
}

pub fn lex(c: &mut Cursor) -> Kind {
    TOKENS.with(|tokens| {
        let tokens = &mut *tokens.borrow_mut();
        if c.pos() == 0 && c.previous() == UNKNOWN && !std::mem::take(&mut tokens.opening) {
            *tokens = Tokens { all: shape(c.source()), next: 0, opening: false };
            let marks = tokens.marks(0);
            if marks > 0 {
                tokens.opening = true;
                c.owe(marks);
                return UNKNOWN;
            }
        }
        let Some(token) = tokens.all.get(tokens.next).copied() else { return UNKNOWN };
        tokens.next += 1;
        c.bump_n(token.end - c.pos());
        c.owe(tokens.marks(token.end));
        token.kind
    })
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
            number(c, true);
            // `10_km`, `5ms`: a suffix of the user's.
            c.eat_while(is_word_byte);
            NUMBER
        }
        b'.' if c.peek_at(1).is_ascii_digit() => {
            number(c, true);
            // `10_km`, `5ms`: a suffix of the user's.
            c.eat_while(is_word_byte);
            NUMBER
        }
        byte if is_word_start(byte) => word(c),
        _ => operator(c),
    }
}
