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
pub(super) use super::feed::Token;
use super::feed::Feed;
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
        /// The last class of a file, without its `;`.
        UNENDED = "marks unended declaration",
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
        /// A `requires A<T>;` inside a `requires { ... }`.
        NESTED = "marks nested requirement",
        /// The body of a macro's block that holds declarations.
        MEMBERS = "marks members",
        /// A macro that stands for `struct`.
        INTERFACE = "marks interface",
        /// A macro that stands for `enum` with an enumerator body.
        ENUM_MACRO = "marks enum macro",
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
    macro_block: IDENT [arguments] [parameter_list _function_tail] (compound_statement | MEMBERS class_body) [";"],

    /// The definitions of functions. What is before the name tells them apart.
    function_definition: declaration_specifiers _declarator _function_tail _function_body,
    specified_user_function: declaration_specifiers _user_type _declarator _function_tail _function_body,
    scoped_user_function: SCOPED scoped_type_name _type_qualifier* _declarator _function_tail _function_body,
    plain_user_function: PLAIN plain_type_name _type_qualifier* _declarator _function_tail _function_body,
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
    special_member_declaration: ["explicit"] (IDENT | SCOPED scoped_type_name) parameter_list _function_tail ["=" ("default" | "delete" | NUMBER)] ";",
    /// `operator bool() const;`, `operator T*() { ... }`: an operator member
    /// whose return type is absent.
    operator_member: operator_name parameter_list _function_tail (["=" ("default" | "delete" | NUMBER)] ";" | _function_body),
    _function_body: [member_initializer_list] compound_statement | "try" [member_initializer_list] compound_statement catch_clause*,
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
    /// What may stand between the name of a type and what it declares.
    _type_qualifier: _cv_qualifier | "constexpr" | "auto" | "static" | "inline" | "extern" | attribute | standard_attribute | SPECIFIER macro_specifier,

    // ---- declarations ----

    declaration_statement:
        SCOPED scoped_type_name _type_qualifier* (_init_declarator % ",") ";"
        | PLAIN plain_type_name _type_qualifier* (_init_declarator % ",") ";"
        | CONSTRUCTS constructor_declaration
        | SPECIFIED specified_user_declaration
        | UNENDED declaration_specifiers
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
    initializer_list: "{" [_initializer_list_items] "}",
    /// `ENTRY(a) ENTRY(b)` are two elements: a macro may carry its own comma.
    _initializer_list_items: (_initializer ","?)+,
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

    enum_specifier:
        "enum" ["class" | "struct"] _class_qualifier* [_class_name] [":" _type_id] [enum_body]
        | ENUM_MACRO macro_specifier enum_body,
    enum_body: "{" (_enumerator %? ",") "}",
    _enumerator: IDENT [arguments] _class_qualifier* ["=" _expression@assign],

    // ---- namespaces, using, templates ----

    namespace_definition:
        ["inline"] "namespace" standard_attribute* ([_namespace_name] _name_macro* namespace_body | IDENT "=" [GLOBAL] _namespace_name ";"),
    _namespace_name: IDENT ("::" ["inline"] IDENT)*,
    _name_macro: attribute | SPECIFIER macro_specifier,
    namespace_body: "{" _item* "}",

    using_declaration:
        "using" "namespace" [GLOBAL] _namespace_name ";"
        | "using" IDENT _class_qualifier* "=" _type_id ";"
        | "using" (_used_name % ",") (QUALIFIER macro_specifier)* ";",
    _used_name: ["typename"] [GLOBAL] _name_part ("::" (_name_part | operator_name | "~" IDENT))* [arguments | "..."],

    /// `template <class T> ...`, and `template class X<int>;`, which makes one.
    template_declaration: "template" [template_parameter_list] [requires_clause] _item,
    template_parameter_list: "<template" (_template_parameter % ",") ">template",
    _template_parameter: type_parameter | template_template_parameter | VALUE non_type_parameter,
    type_parameter: ("typename" | "class") ["..."] [IDENT] ["=" _type_id],
    template_template_parameter: "template" template_parameter_list ("typename" | "class") ["..."] [IDENT] ["=" _type_id],
    non_type_parameter: _parameter_type _parameter_declarator ["=" (TYPE _type_id | _expression@assign)],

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
    _requirement: compound_requirement | NESTED requires_clause ";" | _expression ";",
    compound_requirement: initializer_list ["noexcept"] ["->" _type_id] ";",

    // ---- classes ----

    class_specifier: ("class" | "struct" | "union" | INTERFACE macro_specifier) _class_qualifier* [_class_name] ["final"] [base_clause] [class_body],
    _class_qualifier: attribute | standard_attribute | SPECIFIER macro_specifier,
    _class_name: IDENT [template_arguments] | SCOPED scoped_type_name,
    base_clause: ":" (_base_specifier % ","),
    _base_specifier: ("virtual" | "public" | "private" | "protected" | SPECIFIER macro_specifier)* _type_id,
    class_body: "{" _item* "}",
    access_specifier: ("public" | "private" | "protected") [IDENT] ":",
    macro_access_specifier: IDENT ":",
    /// `[[nodiscard]] class X {}` or `__attribute__((weak)) extern "C" ...`:
    /// the attribute decorates the item after it.
    attributed_item: (standard_attribute | attribute)+ _item,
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
        SCOPED scoped_type_name _type_qualifier*
        | PLAIN plain_type_name _type_qualifier*
        | declaration_specifiers [SCOPED scoped_type_name _type_qualifier* | PLAIN user_type_name _type_qualifier*],
    _parameter_declarator: pointer* ["..."] [direct_declarator] abstract_suffix* _parameter_macro*,
    _parameter_macro: attribute | SPECIFIER macro_specifier,
    abstract_suffix: array_suffix | parameter_list | "const" | "volatile" | "&" | "&&" | noexcept_spec | "...",

    _type_id: _parameter_type _abstract_part*,
    _abstract_part: pointer | array_suffix | parameter_list | INNER parenthesized_declarator | "const" | "volatile" | noexcept_spec | "...",
    /// The name of a type after specifiers.
    _user_type: (PLAIN | SCOPED) user_type_name _type_qualifier*,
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

    if_statement: "if" ["constexpr" | SPECIFIER IDENT] parenthesized_expression _statement ["else" _statement],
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
        SCOPED scoped_type_name _type_qualifier* (_init_declarator % ",")
        | PLAIN plain_type_name _type_qualifier* (_init_declarator % ",")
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
        | &(IDENT STR) macro_string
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
    /// `PROGRAM ".1"`: the macro is a string.
    macro_string: IDENT string,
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
    static FEED: RefCell<Feed> = const { RefCell::new(Feed::new()) };
}

pub fn lex(c: &mut Cursor) -> Kind {
    FEED.with(|feed| feed.borrow_mut().step(c, shape))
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
    let delimiter: Vec<u8> = c.since(start).to_vec();
    c.bump();
    loop {
        if c.at_end() {
            return false;
        }
        if c.peek() == b')' && c.rest().get(1..).is_some_and(|rest| rest.starts_with(&delimiter)) {
            c.bump_n(delimiter.len() + 1);
            return c.eat(b'"');
        }
        c.bump();
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        // The alternate spellings GCC and MSVC add for the same keywords.
        b"thread_local" => KW_THREAD_LOCAL,
        b"alignas" | b"_Alignas" => KW_ALIGNAS,
        b"__attribute" | b"__attribute__" => KW_ATTRIBUTE,
        b"__declspec" => KW_DECLSPEC,
        b"__extension__" => KW_EXTENSION,
        b"asm" | b"__asm" | b"__asm__" => KW_ASM,
        b"typeof" | b"__typeof" | b"__typeof__" => KW_TYPEOF,
        b"co_await" | b"co_yield" => KW_AWAIT,
        b"requires" => KW_REQUIRES,
        b"auto" => KW_AUTO,
        b"break" => KW_BREAK,
        b"case" => KW_CASE,
        b"catch" => KW_CATCH,
        b"char" => KW_CHAR,
        b"class" => KW_CLASS,
        b"const" | b"__const" | b"__const__" => KW_CONST,
        b"constexpr" | b"consteval" | b"constinit" => KW_CONSTEXPR,
        b"continue" => KW_CONTINUE,
        b"decltype" => KW_DECLTYPE,
        b"default" => KW_DEFAULT,
        b"delete" => KW_DELETE,
        b"do" => KW_DO,
        b"double" => KW_DOUBLE,
        b"else" => KW_ELSE,
        b"enum" => KW_ENUM,
        b"explicit" => KW_EXPLICIT,
        b"extern" => KW_EXTERN,
        b"false" => KW_FALSE,
        b"final" => KW_FINAL,
        b"float" => KW_FLOAT,
        b"for" => KW_FOR,
        b"friend" => KW_FRIEND,
        b"goto" => KW_GOTO,
        b"if" => KW_IF,
        b"inline" | b"__inline" | b"__inline__" | b"__forceinline" => KW_INLINE,
        b"int" | b"__int128" => KW_INT,
        b"long" => KW_LONG,
        b"mutable" => KW_MUTABLE,
        b"namespace" => KW_NAMESPACE,
        b"new" => KW_NEW,
        b"noexcept" => KW_NOEXCEPT,
        b"nullptr" => KW_NULLPTR,
        b"operator" => KW_OPERATOR,
        b"override" => KW_OVERRIDE,
        b"private" => KW_PRIVATE,
        b"protected" => KW_PROTECTED,
        b"public" => KW_PUBLIC,
        b"register" => KW_REGISTER,
        b"return" | b"co_return" => KW_RETURN,
        b"short" => KW_SHORT,
        b"signed" | b"__signed" | b"__signed__" => KW_SIGNED,
        b"sizeof" => KW_SIZEOF,
        b"static" => KW_STATIC,
        b"static_assert" | b"_Static_assert" => KW_STATIC_ASSERT,
        b"static_cast" => KW_STATIC_CAST,
        b"dynamic_cast" => KW_DYNAMIC_CAST,
        b"reinterpret_cast" => KW_REINTERPRET_CAST,
        b"const_cast" => KW_CONST_CAST,
        b"struct" => KW_STRUCT,
        b"switch" => KW_SWITCH,
        b"template" => KW_TEMPLATE,
        b"this" => KW_THIS,
        b"throw" => KW_THROW,
        b"true" => KW_TRUE,
        b"try" => KW_TRY,
        b"typedef" => KW_TYPEDEF,
        b"typename" => KW_TYPENAME,
        b"union" => KW_UNION,
        b"unsigned" => KW_UNSIGNED,
        b"using" => KW_USING,
        b"virtual" => KW_VIRTUAL,
        b"void" => KW_VOID,
        b"volatile" | b"__volatile" | b"__volatile__" => KW_VOLATILE,
        b"while" => KW_WHILE,
        b"bool" => KW_BOOL,
        _ => IDENT,
    }
}

fn operator(c: &mut Cursor) -> Kind {
    let (a, b, d) = (c.peek(), c.peek_at(1), c.peek_at(2));
    let (kind, width) = match (a, b, d) {
        (b'.', b'.', b'.') => (ELLIPSIS, 3),
        (b'.', b'*', _) => (DOT_STAR, 2),
        (b':', b':', _) => (SCOPE, 2),
        (b'<', b'<', b'=') => (SHL_EQ, 3),
        (b'<', b'<', _) => (SHL, 2),
        (b'<', b'=', b'>') => (SPACESHIP, 3),
        (b'<', b'=', _) => (LE, 2),
        (b'<', _, _) => (LT, 1),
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
        (b'-', b'>', b'*') => (ARROW_STAR, 3),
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
/// DEEP_CPP_CORPUS=/tmp/opencode/ccorpus cargo test -p deep-grammars --lib \
///   cpp::corpus::clean_files -- --ignored --nocapture
/// ```
#[cfg(test)]
mod corpus {
    use std::fs;

    use super::CPP;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    /// Every file in the directory, as `(name, did it parse with no error node, error count)`.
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
            let Ok(outcome) = workspace.parse(&src, &CPP, &Budget::default()) else { continue };
            if !outcome.complete() {
                continue;
            }
            let nodes = &workspace.tree.nodes;
            let errors = nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0).count();
            out.push((path.file_name().unwrap().to_string_lossy().into_owned(), errors == 0, errors));
        }
        out
    }

    /// One file's error regions, with the source each one covers.
    #[test]
    #[ignore]
    fn one_file() {
        let Ok(path) = std::env::var("DEEP_CPP_ONE") else { return };
        let src = fs::read(&path).expect("file");
        let mut workspace = Workspace::default();
        workspace.parse(&src, &CPP, &Budget::default()).expect("parse");
        let nodes = &workspace.tree.nodes;
        for node in nodes.iter() {
            if node.kind != ERROR && node.flags & HAS_ERROR == 0 {
                continue;
            }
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
        let Ok(dir) = std::env::var("DEEP_CPP_CORPUS") else { return };
        let results = scan(&dir, &["cpp", "hpp", "cc", "h"]);
        let clean = results.iter().filter(|(_, clean, _)| *clean).count();
        for (name, clean, errors) in &results {
            if !*clean {
                println!("FAIL {name} {errors}");
            }
        }
        println!("C++: {clean}/{} clean", results.len());
    }
}

/// The fixtures this grammar owns, and the construct each one proves: one node
/// kind and the exact source text it must span.
///
/// ```text
/// fixtures/cpp_*.cpp  ->  deep-grammars/src/batch_c/cpp.rs
/// ```
#[cfg(test)]
mod kinds {
    use std::fs;
    use std::path::PathBuf;

    use super::CPP;
    use crate::deep::syntax::{Kind, Language, ERROR, FIRST_LANGUAGE_KIND};
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    /// `(fixture, first node of this kind, exact text it spans)`.
    const FIXTURES: &[(&str, &[(&str, &str)])] = &[
        (
            "cpp_attributes_asm.cpp",
            &[("attribute", "__attribute__((always_inline))"), ("asm_statement", "__asm__ volatile(\"mov %0, %%eax\" : \"=r\"(counter));")],
        ),
        (
            "cpp_linkage_and_using.cpp",
            &[
                (
                    "linkage_specification",
                    "extern \"C\" {\n#endif\n\nint c_api_entry(int argc);\n\n#ifdef __cplusplus\n}",
                ),
                ("using_declaration", "using helpers::LockGuard;"),
            ],
        ),
        (
            "cpp_out_of_line_members.cpp",
            &[
                ("scoped_member_definition", "Guard::Guard(mutex &lock) : held(lock), depth(1) {\n}"),
                ("specified_scoped_function", "int Guard::level() const {\n    return depth;\n}"),
                ("scoped_destructor_definition", "Guard::~Guard() {\n}"),
            ],
        ),
        (
            "cpp_template_params.cpp",
            &[("non_type_parameter", "cleanup Function"), (
                    "class_specifier",
                    "class Holder {\npublic:\n    Holder() : value(0) {\n    }\n    int value;\n}",
                )],
        ),
        (
            "cpp_test_macro.cpp",
            &[("macro_block", "TEST(Vector, PushesBack)\n{\n    int values[4] = {0};\n    values[0] = 1;\n}")],
        ),
        (
            "cpp_user_types.cpp",
            &[
                ("specified_user_declaration", "static Result *build(Context &context, int flags);"),
                ("constructor_declaration", "LockGuard lock(context.mutex);"),
                ("cast_type", "(Node *)"),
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
            .unwrap_or_else(|| panic!("the C++ grammar has no kind named {name}"));
        FIRST_LANGUAGE_KIND + at as Kind
    }

    #[test]
    fn every_cpp_fixture_parses_and_spans_the_construct_it_names() {
        let dir = fixtures();
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("cpp_") && name.ends_with(".cpp"))
            .collect();
        names.sort();
        let listed: Vec<String> = FIXTURES.iter().map(|(name, _)| (*name).to_string()).collect();
        assert_eq!(names, listed, "fixtures/: the table and the directory disagree");

        for (name, expectations) in FIXTURES {
            let path = dir.join(name);
            let src = fs::read(&path).unwrap();
            let mut workspace = Workspace::default();
            let outcome = workspace.parse(&src, &CPP, &Budget::default()).expect("too large");
            assert!(outcome.complete(), "{name}: the parse did not finish");
            let nodes = &workspace.tree.nodes;
            let errors = nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0).count();
            assert_eq!(errors, 0, "{name}: {errors} error nodes:\n{}", workspace.tree.sexp(&CPP, true));
            for (kind_name, text) in *expectations {
                let kind = kind_of(&CPP, kind_name);
                let node = nodes.iter().find(|node| node.kind == kind).unwrap_or_else(|| panic!("{name}: no {kind_name} node"));
                let span = String::from_utf8_lossy(&src[node.start as usize..node.end as usize]).into_owned();
                assert_eq!(span, *text, "{name}: the first {kind_name} spans something else");
            }
        }
    }
}
