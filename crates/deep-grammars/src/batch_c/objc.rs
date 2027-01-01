//! Objective-C through `grammar!`: C's skeleton plus `@interface`,
//! `@implementation`, `@protocol`, protocols, properties and message sends.
//!
//! `#import` is an ordinary preprocessor directive, so it is trivia. A message
//! is one postfix row, `[receiver selector]`, which is also how `a[0]` reads:
//! Objective-C has no separate subscript syntax, and the tree names it
//! `message` either way.
//!
//! Objective-C++ is read by the same grammar: classes, templates, lambdas,
//! `new` and `delete`. Its words are names wherever C allows them, which
//! `contextual` decides from the tokens around them.
//!
//! No macro is known by name. One that stands for a word of a declaration is
//! told from the name by what follows it.

use std::cell::{Cell, RefCell};

use super::{directive, is_word_byte, is_word_start, literal_prefix, number, quoted, trivia};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { OBJC {
    name = "objc";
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
        KW_IN = "in",
        KW_INLINE = "inline",
        KW_INT = "int",
        KW_LONG = "long",
        KW_REGISTER = "register",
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
        KW_BOOL = "BOOL",
        KW_ID = "id",
        KW_SEL = "SEL",
        KW_CLASS = "Class",
        KW_SELF = "self",
        KW_SUPER = "super",
        KW_NIL = "nil",
        KW_YES = "YES",
        KW_NO = "NO",
        KW_COVARIANT = "__covariant",
        KW_CONTRAVARIANT = "__contravariant",
        KW_TYPEOF = "typeof",
        KW_AUTO_TYPE = "__auto_type",
        KW_ONEWAY = "oneway",
        KW_NAMESPACE = "namespace",
        KW_USING = "using",
        /// `restrict`, `_Atomic`, `_Complex`, `_Thread_local`, `constexpr`:
        /// qualifiers that say nothing the facts need.
        KW_QUALIFIER = "type_qualifier",
        KW_NEW = "new",
        KW_DELETE = "delete",
        KW_TRY = "try",
        /// `_Atomic(T)`; without the parentheses it is a qualifier.
        KW_ATOMIC = "_Atomic",
        KW_CATCH = "catch",
        /// Objective-C++: `class X : public Y {`, `template <typename T>`.
        KW_CPP_CLASS = "class",
        KW_TEMPLATE = "template",
        /// The last `*` of a type that stands alone, as in `va_arg(args, T *)`:
        /// no operand follows it, so it cannot be a product.
        TYPE_STAR = "*type",

        AT_INTERFACE = "@interface",
        AT_IMPLEMENTATION = "@implementation",
        AT_PROTOCOL = "@protocol",
        AT_END = "@end",
        AT_CLASS = "@class",
        AT_PROPERTY = "@property",
        AT_SYNTHESIZE = "@synthesize",
        AT_DYNAMIC = "@dynamic",
        AT_SELECTOR = "@selector",
        AT_ENCODE = "@encode",
        AT_OPTIONAL = "@optional",
        AT_REQUIRED = "@required",
        AT_TRY = "@try",
        AT_CATCH = "@catch",
        AT_FINALLY = "@finally",
        AT_THROW = "@throw",
        AT_AUTORELEASEPOOL = "@autoreleasepool",
        AT_SYNCHRONIZED = "@synchronized",
        /// `@public`, `@protected`, `@private`, `@package`: an ivar block's
        /// visibility markers. They stood as error nodes in every class that
        /// declares its own storage, and took the rest of the interface with them.
        AT_PUBLIC = "@public",
        AT_PROTECTED = "@protected",
        AT_PRIVATE = "@private",
        AT_PACKAGE = "@package",
        AT_IMPORT = "@import",
        /// `if (@available(iOS 13.0, *))`: the platform check, an expression
        /// only where a condition is expected.
        AT_AVAILABLE = "@available",
        AT_DEFS = "@defs",
        AT_COMPATIBILITY_ALIAS = "@compatibility_alias",
        AT_MACRO = "@macro",
        /// `IBOutlet` / `IBInspectable`: interface-builder words that stand
        /// between a property's attribute list and its type.
        KW_IBOUTLET = "IBOutlet",
        /// `(__bridge_transfer id)x`: the ownership transfer a cast names in
        /// front of the type it casts to.
        /// `(nullable NSDate *)date`: a nullability qualifier in front of the
        /// type in a parameter, which every modern Apple header writes.
        /// `__block RACCommand *command;`, `__weak id target;`: the ownership
        /// qualifiers a block or a capture list writes in front of a type.
        KW_BLOCK = "__block",
        KW_WEAK = "__weak",
        KW_STRONG = "__strong",
        KW_UNSAFE_UNRETAINED = "__unsafe_unretained",
        KW_AUTORELEASING = "__autoreleasing",
        KW_KINDOF = "__kindof",
        KW_UNUSED = "__unused",
        KW_NULLABLE = "nullable",
        KW_NONNULL = "nonnull",
        KW_NULL_UNSPECIFIED = "null_unspecified",
        KW_NULL_RESETTABLE = "null_resettable",
        KW_BRIDGE = "__bridge",
        KW_BRIDGE_TRANSFER = "__bridge_transfer",
        KW_BRIDGE_RETAINED = "__bridge_retained",
        KW_IBINSPECTABLE = "IBInspectable",
        /// `@` of `@{ … }` and `@[ … ]`: the literal's bracket is the ordinary
        /// one, so it pairs with its closer inside a message the literal is an
        /// argument of - a combined token is invisible to the pairing stack.
        AT = "@",
        AT_NUMBER = "@number",

        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        ELLIPSIS = "...",
        QUESTION = "?",
        COLON = ":",
        COLONCOLON = "::",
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
        &("extern" STR "{") extern_c_block
        | &("extern" STR) extern_c_item
        | template_declaration
        | &(_record_key [_struct_name] "{") declaration_statement
        | &("namespace") namespace_definition
        | &("using" "namespace") using_directive
        | using_declaration
        | &(IDENT "@interface") bare_macro_item
        | &(IDENT "@protocol") bare_macro_item
        | &(IDENT "@implementation") bare_macro_item
        | &(IDENT "@class") bare_macro_item
        | &("typedef" IDENT arguments "{") macro_enum_declaration
        | &(_function_shape) _function_item
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator "{") static_user_function
        | &(declaration_specifiers _declarator "{") function_definition
        | &(declaration_specifiers _declarator type_specifier) function_definition
        | &(declaration_specifiers _declarator ("=" | "," | ";")) declaration_statement
        | &(_qualified_user_head _declarator ("=" | "," | ";")) declaration_statement
        | &(_macro_qualified_head _declarator ("=" | ";")) macro_qualified_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "{") user_function
        | objc_interface
        | objc_implementation
        | objc_method_definition
        | &(AT_MACRO) at_macro_definition
        | &("@protocol" IDENT (";" | ",")) objc_forward_declaration
        | objc_protocol
        | objc_class_declaration
        | objc_compatibility_alias
        | objc_import
        | &(IDENT macro_text_parens "{") macro_block_statement
        | &(IDENT macro_text_parens) macro_call_statement
        // `FOUNDATION_EXPORT double IQKeyboardManagerSwiftVersionNumber;`:
        // an export macro in front of a declaration is one statement to the
        // one-pass reader - the macro's name, then the type and the name it
        // declares - and with no rule the macro was the whole item and the
        // declaration under it was recovered.
        | &(IDENT [macro_attribute_arguments] _export_type_head _declarator ("=" | "," | ";" | IDENT)) export_macro_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | IDENT)) declaration_statement
        | &(declaration_specifiers) declaration_statement
        // `NS_ASSUME_NONNULL_BEGIN`, and every other bare macro that stands as
        // an item of its own: without this alternative the item reached the
        // tree only through error recovery, and a file that ended on one - which
        // is every modern Apple header - kept a trailing ERROR node.
        | &(IDENT) bare_macro_item
        | ";",

    extern_c_block: "extern" STR "{" _top_item* "}",
    /// `extern "C" BOOL f(id x) { … }`
    extern_c_item: "extern" STR _top_item,
    /// `template <typename T, int N = 1> T f(T x) { … }`
    template_declaration: template_head _top_item,
    template_head: KW_TEMPLATE _template_parameters,
    _template_parameters: "<" _template_word* _gt,
    _template_word: IDENT | NUMBER | type_specifier | "const" | "," | "..." | "=" | "*" | TYPE_STAR | "&" | "::" | _template_parameters,
    namespace_definition: "namespace" [IDENT] "{" _top_item* "}",
    using_directive: "using" "namespace" _scoped_ident ";",
    using_declaration: "using" _scoped_ident ["=" type_name] ";",
    _scoped_ident: IDENT ("::" (IDENT | "id"))*,
    objc_compatibility_alias: "@compatibility_alias" IDENT IDENT ";",
    macro_block_statement: IDENT arguments compound_statement,

    /// `EXPMatcherInterface(endWith, (id expected));`, `NS_ENUM_BEGIN(…)`:
    /// a macro invocation with a semicolon that expands to something the
    /// grammar cannot see. Expecta and the UIKit headers are full of them and
    /// every one was an error node at file scope.
    /// `QuickSpecBegin(Spec)` and `EXPMatcherInterface(endWith, (id expected));`:
    /// a macro invocation with or without the semicolon. The Quick/Spec framework
    /// writes its spec headers as a bare call with no semicolon at file scope, so
    /// an optional `;` and one alternative covers both shapes - two alternatives
    /// would be indistinguishable at `IDENT "("`.
    macro_call_statement: IDENT arguments [";"],
    /// `FOUNDATION_EXPORT double VersionNumber;`: an export or visibility
    /// macro in front of a declaration. The macro is a name to the one-pass
    /// reader and the declaration follows it on the same line.
    _export_qual: "auto" | "register" | "inline" | "const" | "volatile" | nullability,
    _export_type_head:
        &(_export_qual* type_specifier _export_specifier* _post_type_qual* _declarator_start) _export_qual* type_specifier _export_specifier* _post_type_qual*
        | _export_qual* plain_type_name [_type_arguments] _post_type_qual*,
    /// What a declarator opens with. A lookahead over all of it reads every
    /// parameter list once more.
    _declarator_start: pointer* ["&" | "&&"] (IDENT | "self" | "id" | macro_text_parens),
    /// `CF_INLINE WARN_UNUSED CGSize scale(CGSize s) { … }`: a second macro
    /// stands in front of the type.
    _function_type_head:
        &(IDENT _export_type_head _function_name "{") IDENT _export_type_head
        | &(IDENT IDENT _export_type_head _function_name "{") IDENT IDENT _export_type_head
        | _export_type_head,
    export_macro_declaration: IDENT [macro_attribute_arguments] _export_type_head [_init_declarators] macro_attribute* ";",
    export_macro_function: IDENT [macro_attribute_arguments] _function_type_head _declarator compound_statement,
    /// `static inline __attribute__((always_inline)) BOOL f(id x) { … }`: the
    /// macro stands between the storage class and the type.
    _macro_qualified_head: declaration_specifiers IDENT [macro_attribute_arguments] (&(_export_qual* type_specifier) declaration_specifiers | plain_type_name [_type_arguments] _post_type_qual*),
    macro_qualified_function: _macro_qualified_head _declarator compound_statement,
    macro_qualified_declaration: _macro_qualified_head [_init_declarators] macro_attribute* ";",
    /// Every specifier an export declaration opens with, storage classes
    /// (`typedef`, `extern`, `static`) excepted: a bare macro like
    /// `NS_ASSUME_NONNULL_BEGIN` over `extern NSString * const X;` or
    /// `typedef ...` is a macro item, not an export prefix on the next line.
    _export_specifier: _export_qual | type_specifier,
    /// `NS_ASSUME_NONNULL_BEGIN` on a line of its own: a bare macro with no
    /// arguments and no semicolon, which every modern Apple header opens and
    /// closes with. Nothing else at file scope is a single name, so the guard
    /// is the top item that follows it.
    bare_macro_item: IDENT,
    /// `@safecategory(NSObject, Extra) … @end`: a macro that opens a class.
    at_macro_definition: AT_MACRO [arguments] _implementation_item* "@end",
    /// `@synthesizeAssociation(Foo, bar);`, `@concrete`: a libextobjc macro
    /// that stands among the members of a class or protocol.
    at_macro_item: AT_MACRO [arguments] [";"],

    function_definition: declaration_specifiers _declarator _parameter_declaration* compound_statement,
    /// `static void f(a, b) float a[4]; int b; { … }`
    _parameter_declaration: declaration_specifiers [_init_declarators] ";",
    user_function: plain_type_name [_type_arguments] _post_type_qual* _declarator compound_statement,
    /// `static dispatch_queue_t f(void) { … }`: a storage class in front of a
    /// typedef'd return type. `declaration_specifiers` has no room for an
    /// unknown type name, so this shape - which AFNetworking and ReactiveObjC
    /// open a private helper with - was two error nodes.
    static_user_function: declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator compound_statement,

    _post_type_qual:
        "const" | "volatile" | KW_QUALIFIER | nullability
        | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF | KW_UNUSED,
    declaration_statement:
        &(_record_key [_struct_name] "{") _default_declaration
        // `const int result __attribute__((unused)) = f();`: the type is
        // complete, so the first name is the variable.
        | &(_typed_specifiers pointer* IDENT IDENT macro_text_parens "=") _default_declaration
        | &(_typed_specifiers _function_name (";" | ",")) _default_declaration
        | &(_qualified_user_head _declarator) _qualified_user_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator) _user_type_declaration
        | _default_declaration,
    /// `*f(T x) MACRO`: behind a complete type, the name in front of the
    /// parentheses is the function. Read as `f (T x)`, it was a type.
    /// Words, a group and a brace: one pass over the head of an item tells a
    /// function from a declaration, which most items of a header are.
    _function_shape: _function_shape_word+ macro_text_parens (_function_shape_word | macro_text_parens)* "{",
    _function_shape_word:
        IDENT | _specifier_word | "struct" | "union" | "enum" | "void" | "char" | "short" | "int" | "long" | "float"
        | "double" | "signed" | "unsigned" | "id" | "SEL" | "Class" | "BOOL" | KW_AUTO_TYPE | "*" | TYPE_STAR | "&"
        | "&&" | "::" | "->" | _type_arguments,
    _function_item:
        &(_typed_specifiers _function_name "{") function_definition
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _function_name "{") static_user_function
        | &(plain_type_name [_type_arguments] _post_type_qual* _function_name "{") user_function
        | &(_macro_qualified_head _function_name "{") macro_qualified_function
        | &(IDENT [macro_attribute_arguments] _function_type_head _function_name "{") export_macro_function
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator "{") static_user_function
        | &(declaration_specifiers _declarator "{") function_definition
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "{") user_function
        | &(IDENT macro_text_parens "{") macro_block_statement
        | &(declaration_specifiers) declaration_statement
        | &(IDENT macro_text_parens) macro_call_statement
        | bare_macro_item,
    _function_name:
        &(pointer) pointer+ ["&" | "&&"] _function_callee macro_text_parens _function_word*
        | ["&" | "&&"] _name macro_text_parens _function_word*,
    _function_callee: &(IDENT IDENT) IDENT IDENT | _name,
    _function_word: "const" | IDENT [macro_text_parens],
    _typed_specifiers: _specifier_word* type_specifier (type_specifier | _specifier_word)*,
    _specifier_word:
        "extern" | "static" | "auto" | "register" | "inline" | "const" | "volatile" | KW_QUALIFIER
        | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_UNUSED | nullability,
    _qualified_user_head: declaration_specifiers plain_type_name [_type_arguments] _post_type_qual*,
    _qualified_user_declaration: _qualified_user_head [_init_declarators] macro_attribute* ";",
    _user_type_declaration: plain_type_name [_type_arguments] _post_type_qual* [_init_declarators] macro_attribute* ";",
    _default_declaration: declaration_specifiers [_init_declarators] macro_attribute* ";",
    _init_declarators: _init_declarator ("," _pointer_qualifier* _init_declarator)*,
    _init_declarator: _declarator [":" _expression@assign] ["=" _initializer],
    _initializer: designated_field | &(array_suffix "=") designated_index | _expression@assign,
    initializer_list: "{" (_initializer %? ",") "}",
    designated_field: "." _message_name "=" _initializer,
    designated_index: array_suffix "=" _initializer,


    declaration_specifiers: _declaration_specifier+,
    _declaration_specifier:
        "typedef" | "extern" | "static" | "auto" | "register" | "inline" | "const" | "volatile" | KW_QUALIFIER
        | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF
        | KW_UNUSED | KW_IBOUTLET | KW_IBINSPECTABLE | nullability
        | type_specifier,
    type_specifier:
        "void" | "char" | "short" | "int" | "long" | "float" | "double"
        | "signed" | "unsigned" | _qualified_id | "SEL" | "Class" [_type_arguments] | "BOOL"
        | KW_AUTO_TYPE
        | typeof_specifier
        | atomic_specifier
        | struct_or_union_specifier
        | enum_specifier,
    typeof_specifier: KW_TYPEOF typeof_arguments,
    typeof_arguments: "(" (&(_type_prefixed | _user_cast_type) type_name | _expression) ")",
    /// `_Atomic(BOOL) done;`
    atomic_specifier: KW_ATOMIC typeof_arguments,
    _qualified_id: "id" [_type_arguments],
    /// `std::vector<T>::size_type` names a type behind the arguments.
    plain_type_name: &(_scoped_ident _type_arguments "::") _scoped_ident _type_arguments "::" _scoped_ident | _scoped_ident,

    struct_or_union_specifier: _record_key [_struct_name] [struct_body],
    _record_key: "struct" | "union" | KW_CPP_CLASS,
    /// `struct Class : Object { … }`, in Objective-C++.
    _struct_name: &(IDENT (":" | IDENT ":") IDENT) IDENT [IDENT] base_clause | IDENT,
    base_clause: ":" (_base_name % ","),
    _base_name: &(IDENT IDENT) IDENT _base_name | plain_type_name [_type_arguments],
    struct_body: "{" _struct_declaration* "}",
    _struct_declaration:
        &(IDENT ":" (IDENT | type_specifier | "~" | "}" | "static" | "const" | _record_key | KW_TEMPLATE)) access_label
        | ";"
        | template_member
        | &(_record_key [_struct_name] "{") declaration_specifiers [_struct_declarator % ","] ";"
        | &(IDENT (type_specifier | "const" | "static" | IDENT (IDENT | pointer | "::" | _type_arguments))) _qualified_member
        | &("~") cpp_constructor
        | &(IDENT macro_text_parens (":" | "{" | ";" | "=" | IDENT)) cpp_constructor
        | &(IDENT "~") cpp_constructor
        | &(IDENT IDENT macro_text_parens ":") cpp_constructor
        | &(_function_shape) _function_item
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator "{") static_user_function
        | &(declaration_specifiers _declarator "{") function_definition
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "{") user_function
        | &(declaration_specifiers (":" _expression@assign)? ";") declaration_specifiers [":" _expression@assign] ";"
        | &(_typed_specifiers _function_name) declaration_specifiers (_struct_declarator % ",") ";"
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _struct_declarator) declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* (_struct_declarator % ",") ";"
        | (declaration_specifiers | plain_type_name [_type_arguments] _post_type_qual*) (_struct_declarator % ",") ";",
    _struct_declarator: _declarator [":" _expression@assign] ["=" ("default" | _initializer)],
    /// `virtual void f() = 0;`, `unowned T *x;`, `mutable std::atomic<int> n;`
    _qualified_member: IDENT _struct_declaration,
    /// `public:`
    access_label: IDENT ":",
    template_member: template_head _struct_declaration,
    /// `X(int a) : a(a), b{2} { … }`, `~X() = default;`
    cpp_constructor: &(IDENT (IDENT | "~")) IDENT _constructor | _constructor,
    _constructor: ["~"] IDENT parameter_list IDENT* [":" (member_initializer % ",")] (compound_statement | "=" ("default" | IDENT) ";" | ";"),
    member_initializer: _scoped_ident [_type_arguments] (arguments | initializer_list),

    /// `typedef NS_ENUM(NSUInteger, YYTextGrabberDirection) { kStart = 1, … };`
    /// and `typedef NS_OPTIONS(NSUInteger, X) { … };`: the Foundation macro that
    /// declares an enum. The macro's arguments sit between `typedef` and the
    /// body, so the ordinary declaration path saw `typedef NS_ENUM` as a type
    /// and then a brace it could not place — one error node per enum, and every
    /// Apple-flavoured header has one.
    macro_enum_declaration: "typedef" IDENT arguments enum_body macro_attribute* ";",

    enum_specifier: "enum" [IDENT] [":" (declaration_specifiers | plain_type_name)] [enum_body],
    enum_body: "{" (_enumerator %? ",") "}",
    _enumerator: IDENT [macro_attribute_arguments] macro_attribute* ["=" _expression@assign],

    /// `void *JNICALL f(int x)`: a calling convention behind the stars.
    _declarator:
        &(pointer+ IDENT IDENT macro_text_parens "{") pointer+ IDENT direct_declarator
        | pointer* ["&" | "&&"] direct_declarator,
    pointer: ("*" | TYPE_STAR) _pointer_qualifier*,
    _pointer_qualifier:
        "const" | "volatile" | KW_QUALIFIER | nullability
        | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF | KW_UNUSED,
    direct_declarator: _direct_base _declarator_suffix*,
    _direct_base: block_direct_declarator | _name | "self" | "id" | parenthesized_declarator,
    /// `@property (copy) id (^handler)(id);`: the property holds a block, so
    /// its name sits inside a caret's parentheses and its parameter list
    /// follows as an ordinary declarator suffix.
    block_direct_declarator: "(" [IDENT] "^" _pointer_qualifier* [IDENT [IDENT] array_suffix*] ")",
    parenthesized_declarator: "(" _declarator ")",
    _declarator_suffix: trailing_return | array_suffix | parameter_list | attribute_macro | KW_UNUSED | "const",
    /// `auto f(int x) -> int { … }`
    trailing_return: "->" type_name,
    array_suffix: "[" _pointer_qualifier* [_expression ["..." _expression]] "]",
    parameter_list: "(" [_parameter % ","] ")",
    /// `API_AVAILABLE(macos(10.12))` before a declaration is one item to the
    /// one-pass reader, and the parenthesised body reads as a declarator: a
    /// number is the only piece of a macro body `_parameter` cannot hold.
    _any_declarator: &(_declarator) _declarator | _abstract_declarator,
    _parameter:
        &(IDENT (type_specifier | IDENT "*")) _macro_parameter
        | &(IDENT IDENT nullability) _qualified_macro_parameter
        | &(IDENT IDENT IDENT) _infix_macro_parameter
        | &(block_type_name block_caret_group) block_pointer_type
        | &(declaration_specifiers plain_type_name type_macro_arguments _post_type_qual* _any_declarator) declaration_specifiers plain_type_name type_macro_arguments _post_type_qual* _any_declarator
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _any_declarator) _qualified_user_parameter
        | &(plain_type_name type_macro_arguments _post_type_qual* _any_declarator) plain_type_name type_macro_arguments _post_type_qual* _any_declarator
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator) _user_type_parameter
        | &(plain_type_name [_type_arguments] _post_type_qual* _abstract_declarator) _user_abstract_parameter
        | &(plain_type_name numeric_arguments) plain_type_name parameter_list
        | &(declaration_specifiers) _default_parameter
        | &(plain_type_name) _user_bare_parameter
        | parenthesized_expression
        | NUMBER
        | "...",
    /// `f(block_t NS_NOESCAPE _Nullable work)`
    _qualified_macro_parameter: plain_type_name IDENT nullability+ _any_declarator,
    /// `f(block_t NS_NOESCAPE work)`
    _infix_macro_parameter: plain_type_name IDENT _declarator,
    /// `f(NS_NOESCAPE void (^work)(size_t i))`: a macro in front of the type.
    _macro_parameter: IDENT (&(block_type_name block_caret_group) block_pointer_type | &(declaration_specifiers) _default_parameter | plain_type_name [_type_arguments] _post_type_qual* [_any_declarator]),
    numeric_arguments: "(" (NUMBER %? ",") ")",
    _qualified_user_parameter: declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _any_declarator,
    _user_type_parameter: plain_type_name [_type_arguments] _post_type_qual* _declarator,
    _user_abstract_parameter: plain_type_name [_type_arguments] _post_type_qual* _abstract_declarator,
    _user_bare_parameter: plain_type_name [_type_arguments] _post_type_qual*,
    _default_parameter: declaration_specifiers [_any_declarator],

    /// `void (*)(id, SEL)`, `id (^)(int)`: a pointer to a function, or a block.
    function_pointer_head: "(" ("*" | TYPE_STAR | "^") _pointer_qualifier* ")",
    _abstract_declarator: &(pointer* function_pointer_head) pointer* function_pointer_head (parameter_list | array_suffix) | pointer+ abstract_suffix* | "&" _pointer_qualifier* | array_suffix+,
    abstract_suffix: array_suffix | parameter_list | attribute_macro | KW_UNUSED,
    type_name: _type_prefixed | &(plain_type_name type_macro_arguments) _macro_user_type_name | _user_type_name,
    _type_prefixed: declaration_specifiers [plain_type_name [_type_arguments]] _post_type_qual* [_abstract_declarator],
    _macro_user_type_name: plain_type_name type_macro_arguments _post_type_qual* [_abstract_declarator],
    _user_type_name: plain_type_name [_type_arguments] _post_type_qual* [_abstract_declarator],
    type_macro_arguments: "(" (type_name % ",") ")",
    _type_arguments: "<" (_type_argument % ",") _gt,
    _type_argument: &(IDENT (type_specifier | IDENT)) IDENT type_name | [_variance] type_name,
    _variance: "__covariant" | "__contravariant",

    compound_statement: "{" _statement* "}",

    _statement:
        &("{") compound_statement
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
        | synchronized_statement
        | autoreleasepool_statement
        | objc_synthesize
        | objc_dynamic
        | &(_record_key [_struct_name] "{") declaration_statement
        | &(declaration_specifiers _declarator ("=" | "," | ";")) declaration_statement
        | &(_qualified_user_head _declarator ("=" | "," | ";")) declaration_statement
        | &(_macro_qualified_head _declarator ("=" | ";")) macro_qualified_declaration
        | &(declaration_specifiers) declaration_statement
        | &(IDENT called_name ";") expression_statement
        | &(plain_type_name [_type_arguments] IDENT prototype_parameters ";") declaration_statement
        | &(plain_type_name [_type_arguments] IDENT macro_text_parens ";") constructor_declaration
        | &(IDENT plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";")) export_macro_declaration
        | &("using" "namespace") using_directive
        | using_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | IDENT)) declaration_statement
        | stray_else
        // `updateValidationTestPrologue` on a line of its own: a macro whose
        // expansion ends in a semicolon.
        | &(IDENT _statement_word) bare_macro_item
        | &(AT_MACRO "{") at_macro_block
        | &(AT_MACRO macro_text_parens "{") at_macro_block
        | cpp_try_statement
        | ";"
        | expression_statement,

    /// `T f(const U *u, int n);`: a prototype names its parameters.
    prototype_parameters: "(" (_prototype_parameter % ",") ")",
    _prototype_parameter: "const"* (type_specifier | plain_type_name) pointer* IDENT,
    /// `MutexLocker l(lock);`: an object built where it is declared.
    constructor_declaration: plain_type_name [_type_arguments] IDENT arguments ";",
    /// `guard(x) else { return; }`: the macro in front expands to the `if`.
    stray_else: "else" _statement,
    /// `try { … } catch (const std::exception &e) { … }`, in Objective-C++.
    cpp_try_statement: "try" compound_statement cpp_catch_clause+,
    cpp_catch_clause: "catch" catch_parameter compound_statement,
    /// `@onExit { … };`
    at_macro_block: AT_MACRO [arguments] compound_statement,
    /// What can only open a new statement.
    _statement_word:
        "if" | "for" | "while" | "do" | "switch" | "return" | "break" | "continue" | "goto" | "case" | "default"
        | "@try" | "@throw" | "@synchronized" | "@autoreleasepool"
        | "static" | "extern" | "auto" | "register" | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_UNUSED
        | type_specifier,

    /// `f(g);`, `f(g(x));`: a call of `f`, not a declaration of `g`.
    called_name: "(" IDENT _declarator_suffix* ")",

    if_statement: "if" (parenthesized_expression | macro_condition) _statement ["else" _statement],
    /// `if CMTIME_IS_VALID(time)`: the macro brings the parentheses.
    macro_condition: IDENT arguments,
    switch_statement: "switch" parenthesized_expression switch_body,
    switch_body: "{" _switch_item* "}",
    _switch_item: case_statement | default_statement | _statement,
    case_statement: "case" _expression@assign ["..." _expression@assign] ":" _statement*,
    default_statement: "default" ":" _statement*,
    while_statement: "while" parenthesized_expression _statement,
    do_statement: "do" _statement "while" parenthesized_expression ";",
    for_statement: "for" (&(for_in_header) for_in_header | for_header) _statement,
    for_header: "(" [_for_init] ";" [_expression] ";" [_expression ("," _expression)*] ")",
    _for_init: &(declaration_specifiers) _for_declaration | &(plain_type_name _declarator) _qualified_for_declaration | _expression ("," _expression)*,
    _qualified_for_declaration: plain_type_name (_init_declarator % ","),
    _for_declaration: declaration_specifiers (_init_declarator % ","),
    for_in_header: "(" (&(IDENT "in") IDENT | &(_qualified_user_head _declarator) _qualified_user_head _declarator | declaration_specifiers [_declarator] | plain_type_name [_type_arguments] _post_type_qual* _declarator) ("in" | ":") _expression ")",
    parenthesized_expression: "(" _parenthesized ")",
    /// `if (CFTypeRef element = f())` declares what it tests, in Objective-C++.
    _parenthesized:
        &(declaration_specifiers _declarator "=") argument_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "=") argument_declaration
        | _expression ("," _expression)* [IDENT],
    return_statement: "return" [&(IDENT macro_text_parens "{") macro_block | _expression] ";",
    break_statement: "break" ";",
    continue_statement: "continue" ";",
    goto_statement: "goto" (IDENT | "*" _expression) ";",
    labeled_statement: IDENT ":" _statement,
    try_statement: "@try" compound_statement catch_clause* [finally_clause],
    catch_clause: "@catch" catch_parameter compound_statement,
    catch_parameter: "(" [_parameter] ")",
    finally_clause: "@finally" compound_statement,
    throw_statement: "@throw" [_expression] ";",
    synchronized_statement: "@synchronized" synchronized_arguments compound_statement,
    synchronized_arguments: "(" _expression ")",
    autoreleasepool_statement: "@autoreleasepool" compound_statement,
    /// The `;` may be in what a macro expands to: `weakify(self)`, `NS_HANDLER`.
    expression_statement: _expression ("," _expression)* [";"],

    // ---- @-declarations ----

    // A category is the same line with a parenthesised name where a
    // superclass would be: `@interface Foo ()` is the anonymous extension a
    // class continues itself with, `@interface Foo (Bar)` a named one.
    /// Two heads under `#if` / `#else` share the members behind the second one.
    objc_interface: _interface_head+ _interface_item* "@end",
    _interface_head: "@interface" IDENT [_type_parameters] [":" IDENT [_type_arguments]] [category] [_type_arguments] [protocol_list] macro_attribute* [ivar_block],
    /// `<__covariant ObjectType : id<NSCopying>>`
    _type_parameters: "<" (_type_parameter % ",") _gt,
    _type_parameter: [_variance] type_name [":" type_name],
    category: "(" [IDENT] ")",
    protocol_list: "<" (protocol_name % ",") _gt,
    protocol_name: IDENT,
    _gt: ">" | GT_JOINED,
    ivar_block: "{" _ivar_item* "}",
    _ivar_item:
        ivar_visibility
        | &(declaration_specifiers) declaration_statement
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | ":" | IDENT)) declaration_statement
        | &(IDENT macro_text_parens) macro_call_statement
        | &(IDENT) bare_macro_item
        | ";",
    ivar_visibility: "@public" | "@protected" | "@private" | "@package",
    _interface_item:
        &("typedef" IDENT arguments "{") macro_enum_declaration
        | objc_method_declaration
        | objc_property_declaration
        | &(declaration_specifiers) declaration_statement
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | IDENT)) declaration_statement
        | &(IDENT macro_text_parens) macro_call_statement
        | &(IDENT) bare_macro_item
        | ";",

    objc_implementation: "@implementation" IDENT [":" IDENT] [category] [ivar_block] _implementation_item* "@end",
    _implementation_item:
        &("typedef" IDENT arguments "{") macro_enum_declaration
        | objc_method_definition
        | &(_function_shape) _function_item
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator "{") static_user_function
        | &(declaration_specifiers _declarator "{") function_definition
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "{") user_function
        | &(declaration_specifiers _declarator type_specifier) function_definition
        | objc_synthesize
        | objc_dynamic
        | at_macro_item
        | &("namespace") namespace_definition
        | &(IDENT macro_text_parens "{") macro_block_statement
        | &(declaration_specifiers) declaration_statement
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | IDENT)) declaration_statement
        | &(IDENT macro_text_parens) macro_call_statement
        | &(IDENT) bare_macro_item
        | ";",
    // Two heads under `#if` / `#else` share the body behind the second one.
    objc_method_definition: ("-" | "+") [method_type] method_selector [_method_def_tail],
    _method_def_tail:
        &(_message_name ":") _selector_keyword [_method_def_tail]
        | &(":" ) _selector_keyword [_method_def_tail]
        | macro_attribute* [";"] compound_statement,
    /// `- (instancetype)initWithFrame:(CGRect)frame NS_REQUIRES_SUPER;`: a
    /// declaration may carry attribute macros after its parameter list, and a
    /// required `;` straight after the selector made every one of those an
    /// ERROR - which took the whole interface with it.
    objc_method_declaration: ("-" | "+") [method_type] method_selector _method_decl_tail,
    _method_decl_tail:
        &(_message_name ":") _selector_keyword _method_decl_tail
        | &(":" ) _selector_keyword _method_decl_tail
        | macro_attribute* ";",
    macro_attribute: IDENT [macro_attribute_arguments],
    /// `NS_SWIFT_NAME(f(_:))`, `API_AVAILABLE(macos(10.10))`,
    /// `__attribute__((deprecated("x")))`: an attribute macro's body is not an
    /// argument list - a Swift name is a selector spelled inside the
    /// parentheses - so it is read permissively: an expression, a nested group,
    /// or a bare punctuation token.
    macro_attribute_arguments: "(" _macro_attribute_item* ")",
    _macro_attribute_item:
        macro_attribute_group
        | _message_name | nullability | KW_CLASS | KW_YES | KW_NO | KW_NIL | "..." | NUMBER | STR | CHAR_LITERAL
        | ":" | "," | "=" | "." | "*" | TYPE_STAR | "<" | ">" | "&" | "-" | "+" | "!" | "~",
    macro_attribute_group: "(" _macro_attribute_item* ")",
    /// `NSNotification * __attribute__((unused))`: the same name-and-body shape
    /// written after a pointer or a declarator instead of after a method.
    attribute_macro: IDENT [macro_attribute_arguments],
    /// `- (void)run:(void (^)(void))done;` and `+ (instancetype)f:(id (^)(id))b;`:
    /// a block-typed parameter. The type is a type, a caret in parentheses and
    /// the block's own parameter list; the grammar had no such type, so every
    /// method that takes a completion block was an error node.
    /// `(nullable NSDate *)date`, `(nonnull NSString *)name`: a nullability
    /// qualifier in front of a parameter's type is written on every modern
    /// header, and the type rule had no room for the word.
    method_type: "(" _method_type_words ")",
    /// `(NS_NOESCAPE Block)b`, `(__attribute__((noescape)) void (^)(id))b`,
    /// `(inout CGPoint *)p`: words in front of the type.
    _method_type_words:
        &(_method_qualifier) _method_qualifier _method_type_words
        | &(IDENT (type_specifier | IDENT | "in")) IDENT _method_type_words
        | &(IDENT macro_attribute_arguments (type_specifier | IDENT)) macro_attribute _method_type_words
        | &(block_type_name block_caret_group) block_pointer_type
        | type_name,
    _method_qualifier: nullability | KW_IN | KW_ONEWAY | KW_UNUSED | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF | KW_IBOUTLET | KW_IBINSPECTABLE,
    nullability: KW_NULLABLE | KW_NONNULL | KW_NULL_UNSPECIFIED | KW_NULL_RESETTABLE,
    block_pointer_type: block_type_name block_pointer_parameters,
    /// `(RACDisposable * (^)(id s))`: a block's return type may be a class
    /// name and a pointer, and the rule only took the name - so every block
    /// parameter that returns an object was an error node.
    block_type_name: (plain_type_name [_type_arguments] | declaration_specifiers) _post_type_qual* pointer* _post_type_qual* | pointer+,
    block_pointer_parameters: block_caret_group parameter_list,
    block_caret_group: "(" [IDENT] "^" _pointer_qualifier* [IDENT [IDENT]] ")",
    method_selector:
        &(_message_name ":") _selector_keyword
        // `- (id)PREFIXED(find):(id)x;`: a macro builds the first name.
        | &(IDENT macro_text_parens ":") IDENT arguments _selector_keyword
        | &(IDENT macro_text_parens) IDENT arguments
        | _message_name,
    /// `format:(NSString *)format, ...`: a variadic method's last parameter is
    /// followed by a comma and an ellipsis.
    _selector_keyword: [_message_name] ":" [method_type] [KW_UNUSED] [_param_name] ["," "..."],
    _param_name: IDENT | KW_NEW | KW_DELETE | "self" | "super" | "id" | KW_NULLABLE | KW_NONNULL,

    objc_protocol: _protocol_head+ _protocol_item* "@end",
    _protocol_head: "@protocol" IDENT [protocol_list] macro_attribute*,
    _protocol_item:
        &("typedef" IDENT arguments "{") macro_enum_declaration
        | objc_method_declaration
        | objc_property_declaration
        | optional_marker
        | at_macro_item
        | required_marker
        | &(declaration_specifiers) declaration_statement
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator ("=" | "," | ";" | IDENT)) declaration_statement
        | &(IDENT macro_text_parens) macro_call_statement
        | &(IDENT) bare_macro_item
        | ";",
    optional_marker: "@optional",
    required_marker: "@required",
    objc_forward_declaration: "@protocol" IDENT ("," IDENT)* ";",
    objc_class_declaration: "@class" (_class_name % ",") ";",
    _class_name: IDENT [_type_arguments],

    objc_property_declaration: "@property" [property_attributes] _property_qualifier* _property_type _post_type_qual* (_declarator % ",") macro_attribute* ";",
    _property_qualifier: KW_IBOUTLET | KW_IBINSPECTABLE | nullability | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF | KW_UNUSED | "const" | "volatile",
    _property_type:
        &(declaration_specifiers plain_type_name type_macro_arguments _post_type_qual* _declarator) declaration_specifiers plain_type_name type_macro_arguments
        | &(declaration_specifiers plain_type_name [_type_arguments] _post_type_qual* _declarator) declaration_specifiers plain_type_name [_type_arguments]
        | &(plain_type_name type_macro_arguments _post_type_qual* _declarator) plain_type_name type_macro_arguments
        | declaration_specifiers
        | plain_type_name [_type_arguments],
    property_attributes: "(" (_property_attribute %? ",") ")",
    /// `@property (nonatomic, weak, readonly, nullable) id target;`: the
    /// nullability words are attributes here, and making them tokens for the
    /// parameter rule turned every such property into an error node.
    _property_attribute: _property_attribute_name ["=" selector_name],
    _property_attribute_name:
        IDENT | KW_NULLABLE | KW_NONNULL | KW_NULL_UNSPECIFIED | KW_NULL_RESETTABLE | KW_CLASS,

    objc_synthesize: "@synthesize" (_synthesized_name % ",") ";",
    _synthesized_name: IDENT ["=" IDENT],
    objc_dynamic: "@dynamic" (IDENT % ",") ";",
    objc_import: "@import" (_message_name % ".") ";",

    // ---- expressions ----

    _expression: precedence _primary {
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | GT_JOINED ">=" => assignment_expression,
        cond: postfix "?" ":" _expression@assign | "?" _expression@assign ":" _expression@assign => conditional_expression,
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
        unary: prefix "!" | "~" | "-" | "+" | "*" | "&" | "++" | "--" => unary_expression,
        postfix "++" | "--" => update_expression,
        postfix arguments => call_expression,
        // `X ".suffix"`, `f(y) "…"`: the preprocessor joins the pieces.
        postfix string => concatenated_string,
        postfix message => subscript_expression,
        postfix "." _member => field_expression,
        postfix "->" _member => field_expression,
    },

    _primary:
        &(compound_literal_type "{") compound_literal_expression
        | &(cast_type) cast_expression
        | &(user_cast_head _cast_operand) user_cast_expression
        | sizeof_expression
        | selector_expression
        | protocol_expression
        | at_macro_expression
        | availability_expression
        | at_literal
        | encode_expression
        | &(statement_expression) statement_expression
        | parenthesized_expression
        | block_literal
        | &(lambda_capture [parameter_list] ["->" type_name] "{") lambda_expression
        | message
        | string
        | initializer_list
        | &(_scoped_ident _type_arguments macro_text_parens) template_call
        | &(_scoped_ident initializer_list) type_initializer
        | &(IDENT macro_text_braces) macro_block
        | new_expression
        | delete_expression
        | "self"
        | "super"
        | "nil"
        | "YES"
        | "NO"
        | _name
        | NUMBER
        | AT_NUMBER
        | CHAR_LITERAL,

    compound_literal_expression: compound_literal_type initializer_list,
    compound_literal_type: "(" type_name ")",
    /// `[&total](int x) -> int { … }`, in Objective-C++.
    lambda_expression: lambda_capture [parameter_list] ["->" type_name] compound_statement,
    lambda_capture: "[" (_capture %? ",") "]",
    _capture: "=" | "&" [IDENT | "self"] | IDENT ["=" _expression@assign] | "self" | "*" "self",
    template_call: _scoped_ident _type_arguments arguments,
    /// `CGRect{.origin = p}`
    type_initializer: _scoped_ident initializer_list,
    /// `f:BlockProvider { … }`: a macro that opens a block.
    macro_block: IDENT [arguments] compound_statement,
    /// `new (place) T(x)` builds the object in memory that exists.
    new_expression: ["::"] "new" [new_placement] (plain_type_name | type_specifier) [_type_arguments] [arguments],
    new_placement: "(" (_expression@assign % ",") ")",
    delete_expression: "delete" [empty_brackets] _expression@unary,
    empty_brackets: "[" "]",
    at_literal: "@" (dictionary_group | array_group | parenthesized_expression),

    /// `^{ … }`, `^void (void) { … }`, `^(int x) { … }`, `^NSString * _Nullable (NSString * _Nonnull key) { … }`:
    /// a block literal is a caret, an optional return type, an optional parameter list and a body.
    block_literal: "^" [block_return_type] [block_parameters] compound_statement,
    block_return_type:
        (&(declaration_specifiers plain_type_name) declaration_specifiers plain_type_name [_type_arguments]
         | &(declaration_specifiers) declaration_specifiers
         | plain_type_name [_type_arguments]) _post_type_qual* pointer* _post_type_qual*,
    block_parameters: "(" [_parameter %? ","] ")",

    _name: &(IDENT "::") scoped_identifier | IDENT,
    scoped_identifier: _scoped_ident,
    /// `({ int q = one(); two(q); q; })`: the last statement is the value.
    statement_expression: "(" compound_statement ")",
    /// `event.default`, `node.id`: a keyword is a member like any name.
    _member: _message_name | "~" IDENT,
    /// `@"%" PRIx64 ": %@"`, `@"" APP_ID`: a macro among the pieces. A name
    /// after a string is a macro unless it is the selector of a message.
    string: _string_pieces,
    _string_pieces:
        &(STR (STR | AT_MACRO)) STR _string_more
        | &(STR IDENT macro_attribute_arguments) STR _string_more
        | &(STR IDENT (STR | IDENT | AT_MACRO | "," | ";")) STR _string_more
        | STR,
    _string_more:
        _string_pieces
        | &(AT_MACRO (STR | AT_MACRO)) AT_MACRO _string_more
        | AT_MACRO
        | &(IDENT (STR | AT_MACRO)) IDENT _string_more
        | &(IDENT macro_attribute_arguments) string_macro [_string_more]
        | &(IDENT IDENT (STR | IDENT | AT_MACRO | "," | ";")) IDENT _string_more
        | IDENT,
    /// `"." VERSION_STRING(MINOR)`
    string_macro: IDENT arguments,
    /// `f:(__bridge NSString *)(name) size:n`: the selector goes on.
    cast_expression: cast_type (&(parenthesized_name _message_name ":") parenthesized_expression | _expression@unary),
    /// `(__bridge CFStringRef)domain`, `(__bridge_transfer id)obj`: a bridged
    /// cast names the ownership transfer and then the type, with or without a
    /// trailing `*`.
    cast_type: "(" (bridge_qualifier (_type_prefixed | _user_type_name) | _type_prefixed | _user_cast_type) ")",
    /// `(NSInteger)value`, `(NSString *)string`: a cast to a class name. It is
    /// read as a cast only when an operand follows, so `(DDLogFlagError),` in an
    /// enum body and `(y);` stay parenthesised expressions.
    user_cast_expression: user_cast_head _expression@unary,
    user_cast_head: "(" plain_type_name [_type_arguments] _post_type_qual* ")",
    /// `(NSString *)x`. No attribute macro is read behind the `*`: `(a * B)`
    /// is a product.
    _user_cast_type: plain_type_name [_type_arguments] _post_type_qual* _nonempty_abstract_declarator,
    _nonempty_abstract_declarator: &(pointer* function_pointer_head) pointer* function_pointer_head parameter_list | pointer+ (array_suffix | parameter_list)*,
    /// What may follow a class-name cast: a token that starts an expression and
    /// is never a binary operator, so `(a) * b` stays a product and `(a) - b`
    /// a subtraction.
    _cast_operand:
        IDENT | NUMBER | STR | CHAR_LITERAL | AT_NUMBER
        | "self" | "super" | "nil" | "YES" | "NO" | "sizeof" | "!" | "~"
        | &(cast_type) cast_type | parenthesized_expression | at_literal | block_literal | "@selector" | selector_message,
    selector_message: "[" _expression _message_selector "]",
    bridge_qualifier: KW_BRIDGE | KW_BRIDGE_TRANSFER | KW_BRIDGE_RETAINED,
    sizeof_expression: "sizeof" sizeof_operand,
    sizeof_operand: &(cast_type) cast_type | &(parenthesized_name) parenthesized_expression | _expression@unary,
    parenthesized_name: "(" _name ")",
    selector_expression: "@selector" selector_arguments,
    /// `@protocol(NSObject)`: a directive that names a protocol, like
    /// `@selector`. With no rule it was an error node, and the call the lexer
    /// files for it went missing - every `conformsToProtocol:@protocol(…)`
    /// assertion in the NSObject tests lost a call.
    protocol_expression: "@protocol" protocol_arguments,
    protocol_arguments: "(" _name ")",
    /// `@weakify(self)`, `@keypath(self.enabled)`: a macro that opens with an
    /// `@word` and takes arguments. The one-pass reader files it as a call of
    /// the word without the `@`, so the tree has to see a call here.
    at_macro_expression: AT_MACRO [arguments],
    /// `if (@available(iOS 13.0, tvOS 13, macOS 10.15, *))`: one entry per
    /// platform, each a name and a dotted version, and the `*` that says the
    /// list is over. Nothing read it, so every availability check was an error
    /// and the `if` around it took the rest of the method with it.
    availability_expression: "@available" availability_arguments,
    availability_arguments: "(" (_availability_entry % ",") ")",
    _availability_entry: IDENT [_availability_version] | "*" | TYPE_STAR,
    _availability_version: NUMBER ("." NUMBER)*,
    /// `@{ @"key": @1 }`, `@[ @1, @2 ]`, and `@(expr)`: the literal forms every
    /// modern Objective-C file writes.
    dictionary_group: "{" (dictionary_entry %? ",") "}",
    dictionary_entry: _expression [":" _expression],
    array_group: "[" (_expression %? ",") "]",
    /// `@selector(getRed:green:blue:alpha:)`: the selector's spelling, with
    /// no parameter names between the pieces - the declaration rule would eat
    /// `green` as a name and then have nowhere to put the next colon.
    selector_arguments: "(" (selector_name | selector_arguments) ")",
    selector_name: &(_selector_piece) _selector_piece+ | _message_name,
    _selector_piece: [_message_name] (":" | "::"),
    encode_expression: "@encode" encode_arguments,
    encode_arguments: "(" type_name ")",
    arguments: "(" (_argument_text %? ",") ")",
    /// `SHADER_STRING(varying highp vec2 at; void main() { … })`: three words in
    /// a row open no C, so the argument is text of another language.
    macro_text: _macro_text_item+,
    macro_text_parens: "(" _macro_text_item* ")",
    macro_text_brackets: "[" _macro_text_item* "]",
    macro_text_braces: "{" _macro_text_item* "}",
    _macro_text_item:
        _message_name | nullability | bridge_qualifier | macro_text_parens | macro_text_brackets | macro_text_braces
        | NUMBER | STR | CHAR_LITERAL | AT_NUMBER | AT_MACRO | AT
        | "," | ";" | "." | "..." | "?" | ":" | "::" | "->" | "=" | "==" | "!=" | "<" | "<=" | ">" | ">=" | GT_JOINED | "<<"
        | "+" | "-" | "*" | TYPE_STAR | "/" | "%" | "&" | "&&" | "|" | "||" | "^" | "~" | "!" | "++" | "--"
        | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<="
        | "typedef" | "sizeof" | "SEL" | "Class" | "nil" | "YES" | "NO" | KW_TYPEOF | KW_AUTO_TYPE | KW_ONEWAY | KW_QUALIFIER
        | KW_IBOUTLET | KW_IBINSPECTABLE | KW_BLOCK | KW_WEAK | KW_STRONG | KW_UNSAFE_UNRETAINED | KW_AUTORELEASING | KW_KINDOF | KW_UNUSED
        | "@selector" | "@encode" | "@protocol" | "@try" | "@catch" | "@finally" | "@throw" | "@autoreleasepool" | "@synchronized" | "@available",
    /// `LOCK(a = b; c = d;)`: a macro takes statements as well as values.
    _argument_text: _argument [IDENT] [";" _statement*],
    _argument:
        &(initializer_list) initializer_list
        | &("{") compound_statement
        | &(["const"] IDENT IDENT (IDENT | type_specifier)) macro_text
        | &(["const"] IDENT type_specifier) macro_text
        | &("const"* type_specifier IDENT "=" _macro_constant_item+ ";" (IDENT IDENT IDENT | type_specifier IDENT macro_text_parens)) macro_text
        | &(IDENT NUMBER) macro_text
        | macro_operator
        | &(IDENT "::" _scoped_ident macro_text_parens) _expression@assign
        | &(_scoped_ident _type_arguments macro_text_parens) _expression@assign
        | &(IDENT (":" | "::")) selector_text
        | bridged_argument
        | &(_statement_open) _statement+
        | &(declaration_specifiers _declarator "=") argument_declaration
        | &(_qualified_user_head _declarator "=") argument_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator "=") argument_declaration
        | &(plain_type_name [_type_arguments] _post_type_qual* "*"* TYPE_STAR) macro_type_argument
        | &(plain_type_name _type_arguments pointer) _user_type_or_parameter
        | &(plain_type_name [_type_arguments] _post_type_qual* IDENT) _user_type_parameter
        | &(_generic_text) _user_bare_parameter
        | &(declaration_specifiers) _default_parameter
        | &(cast_type _expression@unary) _expression@assign
        | &(macro_param_list) macro_param_list
        | _expression@assign,
    _macro_constant_item: NUMBER | IDENT | "+" | "-" | "*" | "/" | macro_text_parens,
    /// `CMTIME_COMPARE_INLINE(a, ==, b)`
    macro_operator: "==" | "!=" | "<" | "<=" | ">" | ">=" | "=" | "/" | "%" | "|" | "||" | "&&",
    _statement_open: "if" | "for" | "while" | "do" | "switch" | "return" | "break" | "continue" | "goto" | "@try" | "@throw" | "@synchronized" | "@autoreleasepool",
    /// `LOCK(NSUInteger n = list.count)`
    argument_declaration: (&(_qualified_user_head _declarator) _qualified_user_head | declaration_specifiers | plain_type_name [_type_arguments] _post_type_qual*) _init_declarator,
    /// `va_arg(args, NSString *)`
    macro_type_argument: plain_type_name [_type_arguments] _post_type_qual* pointer+,
    _user_type_or_parameter: plain_type_name _type_arguments pointer+ [direct_declarator],
    /// `M(NSArray<T *>, x)`: no product or comparison ends in `*>`.
    _generic_text: _scoped_ident "<" (_generic_pointer % ",") _gt,
    _generic_pointer: plain_type_name [_type_arguments] _post_type_qual* pointer,
    /// `f(__bridge T, x)`: a macro that writes the cast.
    bridged_argument: bridge_qualifier _expression@assign,
    /// `M(compare:options:)`, `M(colorWithHue:0.5 alpha:1)`: a selector, or the
    /// tail of a message, as the text of a macro argument.
    selector_text: _selector_text_piece+,
    _selector_text_piece: [IDENT] (":" | "::") [_expression@assign],
    macro_param_list: "(" (&(declaration_specifiers) _macro_param_head | &(plain_type_name [_type_arguments] _post_type_qual* IDENT) _macro_two_ident_head | _macro_param_pair) ")",
    _macro_param_head: _default_parameter ("," _macro_param)*,
    _macro_two_ident_head: _user_type_parameter ("," _macro_param)*,
    _macro_param_pair: _macro_param "," (_macro_param % ","),
    _macro_param:
        &(declaration_specifiers) _default_parameter
        | &(plain_type_name [_type_arguments] _post_type_qual* _declarator) _user_type_parameter
        | &(plain_type_name [_type_arguments] _post_type_qual* _abstract_declarator) _user_abstract_parameter
        | "...",
    message: "[" _receiver [_message_selector] "]",
    /// `[(view) hide]`, `[(__bridge NSArray *)(list) firstObject]`: the name in
    /// parentheses is the receiver, unless an operand of a cast follows.
    _receiver:
        &(IDENT _message_name ":") IDENT
        | &(("self" | "super") _message_name ":") ("self" | "super")
        | &(_scoped_ident _type_arguments macro_text_parens) _expression
        | &(_scoped_ident _type_arguments) generic_receiver
        | &([cast_type] parenthesized_name _message_name (_message_name | "." | "->" | macro_text_parens | macro_text_brackets)) _expression
        | &(cast_type parenthesized_name _message_name) receiver_cast
        | &(parenthesized_name _message_name) parenthesized_expression
        | &(IDENT (IDENT | "self" | "super") _message_name) macro_receiver
        | _expression,
    /// `[MACRO obj sel:arg]`, `[mColor s addObject:x]`: a macro qualifier or
    /// split identifier before the selector keeps the message arguments parsed.
    macro_receiver: IDENT (IDENT | "self" | "super"),
    receiver_cast: cast_type parenthesized_expression,
    generic_receiver: _scoped_ident _type_arguments,
    _message_selector: _message_name | _message_keywords,
    _message_keywords: _message_keyword [_message_rest],
    _message_rest: &(_message_name ":") _message_keywords | &(":") _message_keywords | trailing_macro,
    /// `[NSString stringWithFormat:@"%@", @""VERSION]`
    trailing_macro: IDENT,
    _message_keyword: [_message_name] ":" _expression ("," _expression)*,
    /// `[RACSignal return:value]`, `[formatter default]`: a C keyword is a
    /// perfectly good Objective-C selector, and a lexer that keeps `return` a
    /// keyword leaves an error node inside every message that spells one - which
    /// in turn took down the block or the call that held it.
    _message_name:
        IDENT | KW_RETURN | KW_DEFAULT | KW_IN | KW_FOR | KW_IF | KW_ELSE | KW_CASE
        | KW_WHILE | KW_DO | KW_BREAK | KW_CONTINUE | KW_GOTO | KW_ENUM | KW_STRUCT
        | KW_UNION | KW_SIGNED | KW_UNSIGNED | KW_STATIC | KW_AUTO | KW_EXTERN
        | KW_CONST | KW_VOLATILE | KW_INLINE | KW_SWITCH | KW_ID | KW_SELF | KW_SUPER
        | KW_NAMESPACE | KW_USING | KW_INT | KW_VOID | KW_REGISTER | KW_SHORT | KW_LONG
        | KW_CHAR | KW_FLOAT | KW_DOUBLE | KW_BOOL | KW_NEW | KW_DELETE | KW_TRY | KW_CATCH,
} }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delim {
    Brace,
    AtLiteral,
    Bracket,
    Paren,
}

#[derive(Clone, Copy)]
struct Branch {
    delim_depth: usize,
    net_lbrace: i32,
    if_net_lbrace: i32,
    else_lbrace_budget: i32,
    in_else: bool,
    branch_tokens: u32,
    in_at_literal: bool,
    pb_depth: u32,
}

/// Reusable per-thread streaming preprocessor state (zero per-file heap allocations after warmup).
struct PreprocState {
    branches: Vec<Branch>,
    delims: Vec<Delim>,
    pb_depth: u32,
}

impl PreprocState {
    const fn new() -> Self {
        Self {
            branches: Vec::new(),
            delims: Vec::new(),
            pb_depth: 0,
        }
    }

    #[inline]
    fn reset(&mut self) {
        self.branches.clear();
        self.delims.clear();
        self.pb_depth = 0;
    }

    /// Update branch state on a preprocessor directive line. Returns `true` when
    /// a zero-width `,` should be owed after `#else`/`#elif` to separate
    /// alternative entries inside an Objective-C `@{...}` or `@[...]` literal.
    fn on_directive(&mut self, text: &[u8], previous: Kind) -> bool {
        let word = text[1..].trim_ascii_start();
        if word.starts_with(b"if")
            && word
                .get(2)
                .is_none_or(|b| !is_word_byte(*b) || word.starts_with(b"ifdef") || word.starts_with(b"ifndef"))
        {
            self.branches.push(Branch {
                delim_depth: self.delims.len(),
                net_lbrace: 0,
                if_net_lbrace: 0,
                else_lbrace_budget: 0,
                in_else: false,
                branch_tokens: 0,
                in_at_literal: matches!(self.delims.last(), Some(Delim::AtLiteral)),
                pb_depth: self.pb_depth,
            });
            return false;
        }
        if word.starts_with(b"endif") {
            self.branches.pop();
            return false;
        }
        if word.starts_with(b"else") || word.starts_with(b"elif") {
            if let Some(branch) = self.branches.last_mut() {
                if !branch.in_else {
                    branch.if_net_lbrace = branch.net_lbrace;
                }
                branch.in_else = true;
                branch.else_lbrace_budget = branch.if_net_lbrace.max(0);
                let need_comma = branch.in_at_literal
                    && self.delims.len() == branch.delim_depth
                    && branch.branch_tokens > 0
                    && is_literal_value_end(previous);
                branch.branch_tokens = 0;
                return need_comma;
            }
        }
        false
    }

    #[inline]
    fn on_token(&mut self, kind: Kind, previous: Kind) -> Kind {
        if kind == LBRACE {
            if let Some(branch) = self.branches.last_mut() {
                if branch.in_else && branch.else_lbrace_budget > 0 && self.pb_depth == branch.pb_depth {
                    branch.else_lbrace_budget -= 1;
                    // Neutralize duplicate `#else` `{` opened by `#if`:
                    // drop a leading `{`, or turn `if (...) {` into `if (...) ;`
                    // so calls in both branches stay parsed with balanced braces.
                    return if branch.branch_tokens > 0
                        && matches!(previous, RPAREN | KW_ELSE | KW_DO | AT_TRY | AT_FINALLY | AT_AUTORELEASEPOOL)
                    {
                        SEMI
                    } else {
                        WHITESPACE
                    };
                }
            }
            let delim = if previous == AT { Delim::AtLiteral } else { Delim::Brace };
            self.delims.push(delim);
            for branch in &mut self.branches {
                if !branch.in_else && self.pb_depth == branch.pb_depth {
                    branch.net_lbrace += 1;
                }
            }
        } else if kind == RBRACE {
            self.delims.pop();
            for branch in &mut self.branches {
                if !branch.in_else && self.pb_depth == branch.pb_depth {
                    branch.net_lbrace -= 1;
                }
            }
        } else if kind == LBRACKET {
            let delim = if previous == AT { Delim::AtLiteral } else { Delim::Bracket };
            self.delims.push(delim);
            self.pb_depth += 1;
        } else if kind == RBRACKET {
            self.delims.pop();
            self.pb_depth = self.pb_depth.saturating_sub(1);
        } else if kind == LPAREN {
            self.delims.push(Delim::Paren);
            self.pb_depth += 1;
        } else if kind == RPAREN {
            self.delims.pop();
            self.pb_depth = self.pb_depth.saturating_sub(1);
        }
        if let Some(branch) = self.branches.last_mut() {
            branch.branch_tokens = branch.branch_tokens.saturating_add(1);
        }
        kind
    }
}

#[inline]
fn is_literal_value_end(kind: Kind) -> bool {
    matches!(
        kind,
        IDENT | NUMBER | STR | CHAR_LITERAL | AT_NUMBER | RPAREN | RBRACKET | RBRACE | KW_NIL | KW_YES | KW_NO | KW_SELF | KW_SUPER
    )
}

thread_local! {
    static PREPROC: RefCell<PreprocState> = const { RefCell::new(PreprocState::new()) };
    static PENDING_COMMA: Cell<bool> = const { Cell::new(false) };
    static IN_BRANCH: Cell<bool> = const { Cell::new(false) };
}

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    if c.pos() == 0 && c.previous() == UNKNOWN {
        PENDING_COMMA.set(false);
        IN_BRANCH.set(false);
        PREPROC.with(|cell| cell.borrow_mut().reset());
    } else if PENDING_COMMA.get() {
        PENDING_COMMA.set(false);
        return COMMA;
    }
    if let Some(kind) = trivia(c) {
        return kind;
    }
    if c.peek() == b'\\' && matches!(c.peek_at(1), b'\n' | b'\r') {
        c.bump();
        c.eat(b'\r');
        c.eat(b'\n');
        return WHITESPACE;
    }
    let start = c.pos();
    if directive(c) {
        let previous = c.previous();
        let text = c.since(start);
        let (owe_comma, in_branch) = PREPROC.with(|cell| {
            let mut s = cell.borrow_mut();
            let owe = s.on_directive(text, previous);
            (owe, !s.branches.is_empty())
        });
        IN_BRANCH.set(in_branch);
        if owe_comma {
            PENDING_COMMA.set(true);
            c.owe(1);
        }
        return DIRECTIVE;
    }
    let kind = match c.peek() {
        b'@' => at_word(c),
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
            // `UIColorHex(5D5C5A)`, `API(X, 7_0)`: digits and letters without
            // a break are one preprocessing number.
            c.eat_while(is_word_byte);
            // `@available(macOS 10.14.4, *)`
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
    };
    if matches!(kind, LBRACE | RBRACE | LBRACKET | RBRACKET | LPAREN | RPAREN) || IN_BRANCH.get() {
        let previous = c.previous();
        return PREPROC.with(|cell| cell.borrow_mut().on_token(kind, previous));
    }
    kind
}

/// `@keyword`, or an Objective-C string literal `@"..."`.
fn at_word(c: &mut Cursor) -> Kind {
    if c.peek_at(1) == b'"' {
        c.bump();
        c.bump();
        return if quoted(c, b'"') { STR } else { BAD_LITERAL };
    }
    // `@{ … }`, `@[ … ]`, `@( … )`, `@ { … }`: only the `@` is a token here;
    // the bracket or paren stays itself so it pairs inside an enclosing message.
    if matches!(c.peek_at(1), b'{' | b'[' | b'(' | b' ' | b'\t' | b'\r' | b'\n') {
        c.bump();
        return AT;
    }
    // `@'a'`: a boxed character literal.
    if c.peek_at(1) == b'\'' {
        c.bump();
        c.bump();
        return if quoted(c, b'\'') { AT_NUMBER } else { BAD_LITERAL };
    }
    // `@1`, `@3.5`, `@.5`, `@-1`, `@+1`: a boxed number, which is how every modern
    // file writes an NSNumber in a collection literal.
    if c.peek_at(1).is_ascii_digit()
        || (matches!(c.peek_at(1), b'-' | b'+' | b'.') && c.peek_at(2).is_ascii_digit())
    {
        c.bump();
        if matches!(c.peek(), b'-' | b'+') {
            c.bump();
        }
        number(c, false);
        return AT_NUMBER;
    }
    let start = c.rest();
    c.bump();
    let length = c.eat_while(is_word_byte);
    match &start[1..length + 1] {
        b"interface" => AT_INTERFACE,
        b"implementation" => AT_IMPLEMENTATION,
        b"protocol" => AT_PROTOCOL,
        b"end" => AT_END,
        b"class" => AT_CLASS,
        b"property" => AT_PROPERTY,
        b"synthesize" => AT_SYNTHESIZE,
        b"dynamic" => AT_DYNAMIC,
        b"selector" => AT_SELECTOR,
        b"encode" => AT_ENCODE,
        b"optional" => AT_OPTIONAL,
        b"required" => AT_REQUIRED,
        b"try" => AT_TRY,
        b"catch" => AT_CATCH,
        b"finally" => AT_FINALLY,
        b"throw" => AT_THROW,
        b"autoreleasepool" => AT_AUTORELEASEPOOL,
        b"synchronized" => AT_SYNCHRONIZED,
        b"import" => AT_IMPORT,
        b"available" => AT_AVAILABLE,
        b"defs" => AT_DEFS,
        b"compatibility_alias" => AT_COMPATIBILITY_ALIAS,
        b"public" => AT_PUBLIC,
        b"protected" => AT_PROTECTED,
        b"private" => AT_PRIVATE,
        b"package" => AT_PACKAGE,
        // `@weakify(self)`, `@keypath(self.enabled)`, `@onExit { … }`: an
        // `@word` the grammar has no keyword for is a libextobjc macro. Reading
        // it as unknown bytes made every file that uses one an error node.
        _ => AT_MACRO,
    }
}

fn word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    let length = c.eat_while(is_word_byte);
    let text = &start[..length];
    if matches!(c.peek(), b'"' | b'\'') {
        if literal_prefix(text).is_some() {
            let quote = c.peek();
            c.bump();
            return match (quoted(c, quote), quote) {
                (false, _) => BAD_LITERAL,
                (true, b'"') => STR,
                (true, _) => CHAR_LITERAL,
            };
        }
    }
    match keyword(text) {
        IDENT if text == b"class" && opens_cpp_class(c) => KW_CPP_CLASS,
        IDENT if text == b"template" && next_byte(c) == b'<' => KW_TEMPLATE,
        IDENT if text == b"operator" => operator_name(c),
        kind @ (KW_IN | KW_NAMESPACE | KW_USING | KW_NEW | KW_DELETE | KW_TRY | KW_CATCH) if !contextual(kind, c) => IDENT,
        KW_QUALIFIER if text == b"_Atomic" && c.peek() == b'(' => KW_ATOMIC,
        kind => kind,
    }
}

/// `in`, `namespace`, `using`, `new` and `delete` are words of the language only in front
/// of what they introduce; a parameter or a local may carry the same name.
fn contextual(kind: Kind, c: &Cursor) -> bool {
    let next = next_byte(c);
    match kind {
        // `(NSArray *)in { … }`, `[in count]`, `(id)in with:(id)x`
        KW_IN if next == b'{' => false,
        KW_IN if is_word_start(next) => !matches!(behind_word(c), b':' | b']'),
        KW_IN => !matches!(next, b')' | b',' | b';' | b']' | b'.' | b'=' | b':' | b'+' | b'-' | b'/' | b'<' | b'>' | b'&' | b'|' | b'?' | b'%' | b'}' | 0),
        KW_TRY => next == b'{',
        KW_CATCH => next == b'(',
        KW_NAMESPACE => is_word_start(next) || next == b'{',
        // `new (place) T(x)`; `T *new(int size)` declares a function.
        KW_NEW if next == b'(' => !matches!(c.previous(), IDENT | STAR | TYPE_STAR | KW_VOID | KW_ID) && word_behind_group(c),
        KW_DELETE if next == b'[' => c.rest().iter().copied().filter(|byte| !byte.is_ascii_whitespace()).nth(1) == Some(b']'),
        _ => is_word_start(next),
    }
}

/// Does a word follow the parentheses that are next?
fn word_behind_group(c: &Cursor) -> bool {
    let mut depth = 0usize;
    let mut rest = c.rest().iter().copied().skip_while(u8::is_ascii_whitespace);
    for byte in rest.by_ref().take(256) {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 1 => break,
            b')' => depth -= 1,
            b';' | b'{' | b'}' => return false,
            _ => {}
        }
    }
    rest.find(|byte| !byte.is_ascii_whitespace()).is_some_and(is_word_start)
}

fn next_byte(c: &Cursor) -> u8 {
    c.rest().iter().copied().find(|byte| !byte.is_ascii_whitespace()).unwrap_or(0)
}

/// The byte behind the word that follows.
fn behind_word(c: &Cursor) -> u8 {
    let mut rest = c.rest().iter().copied().skip_while(u8::is_ascii_whitespace).skip_while(|&byte| is_word_byte(byte));
    rest.find(|byte| !byte.is_ascii_whitespace()).unwrap_or(0)
}

/// `class X {`, `class X : public Y<int> {`, `class X;`. A method, a property
/// and a parameter may be called `class` too.
fn opens_cpp_class(c: &Cursor) -> bool {
    if !is_word_start(next_byte(c)) {
        return false;
    }
    let rest = c.rest();
    let end = rest.iter().position(|&byte| !is_word_byte(byte) && !byte.is_ascii_whitespace() && !matches!(byte, b':' | b',' | b'<' | b'>'));
    match end.map(|at| rest[at]) {
        Some(b'{') => true,
        Some(b';') => !rest[..end.unwrap_or(0)].contains(&b':'),
        _ => false,
    }
}

/// `operator==(`, `operator()(`, `operator bool(`: one name.
fn operator_name(c: &mut Cursor) -> Kind {
    let rest = c.rest();
    let signs = if rest.starts_with(b"()") { 2 } else { rest.iter().take_while(|byte| b"=!<>+-*/%&|^~[]".contains(byte)).count() };
    if rest[signs..].iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'(') {
        for _ in 0..signs {
            c.bump();
        }
    }
    IDENT
}

/// `T *)` and `T *,`: nothing to multiply with follows.
fn closes_type(c: &Cursor) -> bool {
    let rest = c.rest();
    let next = rest.iter().skip(1).find(|byte| !byte.is_ascii_whitespace());
    matches!(next, Some(b')' | b',' | b'>'))
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"auto" => KW_AUTO,
        b"break" => KW_BREAK,
        b"case" => KW_CASE,
        b"char" => KW_CHAR,
        b"const" | b"__const" => KW_CONST,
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
        b"in" => KW_IN,
        b"IBOutlet" => KW_IBOUTLET,
        b"__block" => KW_BLOCK,
        b"__weak" => KW_WEAK,
        b"__strong" => KW_STRONG,
        b"__unsafe_unretained" => KW_UNSAFE_UNRETAINED,
        b"__autoreleasing" => KW_AUTORELEASING,
        b"__kindof" => KW_KINDOF,
        b"__unused" => KW_UNUSED,
        b"nullable" | b"_Nullable" | b"__nullable" => KW_NULLABLE,
        b"nonnull" | b"_Nonnull" | b"__nonnull" => KW_NONNULL,
        b"null_unspecified" | b"_Null_unspecified" | b"__null_unspecified" => KW_NULL_UNSPECIFIED,
        b"null_resettable" => KW_NULL_RESETTABLE,
        b"__bridge" => KW_BRIDGE,
        b"__bridge_transfer" => KW_BRIDGE_TRANSFER,
        b"__bridge_retained" => KW_BRIDGE_RETAINED,
        b"IBInspectable" => KW_IBINSPECTABLE,
        b"inline" | b"__inline" | b"__inline__" => KW_INLINE,
        b"int" => KW_INT,
        b"long" => KW_LONG,
        b"register" => KW_REGISTER,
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
        b"volatile" | b"__volatile" | b"__volatile__" => KW_VOLATILE,
        b"while" => KW_WHILE,
        b"BOOL" => KW_BOOL,
        b"id" => KW_ID,
        b"SEL" => KW_SEL,
        b"Class" => KW_CLASS,
        b"self" => KW_SELF,
        b"super" => KW_SUPER,
        b"nil" => KW_NIL,
        b"YES" => KW_YES,
        b"NO" => KW_NO,
        b"__covariant" => KW_COVARIANT,
        b"__contravariant" => KW_CONTRAVARIANT,
        b"typeof" | b"__typeof" | b"__typeof__" | b"decltype" => KW_TYPEOF,
        b"__auto_type" => KW_AUTO_TYPE,
        b"oneway" => KW_ONEWAY,
        b"namespace" => KW_NAMESPACE,
        b"using" => KW_USING,
        b"new" => KW_NEW,
        b"delete" => KW_DELETE,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"restrict" | b"__restrict" | b"__restrict__" | b"_Atomic" | b"_Complex" | b"_Thread_local" | b"__thread" | b"thread_local" | b"constexpr" => KW_QUALIFIER,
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
        (b'*', _, _) => (if closes_type(c) { TYPE_STAR } else { STAR }, 1),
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
        (b':', b':', _) => (COLONCOLON, 2),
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
