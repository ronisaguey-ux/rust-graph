//! Java through `grammar!`: Slice 4. Node names follow Tree-sitter's Java
//! where that costs nothing; the tree is not the same tree.
//!
//! Choices that make Java LL(3):
//!
//! - `>` right before `>` is `GT_JOINED`, so `List<List<T>>` closes two
//!   argument lists, and the shifts `>>` and `>>>` and their assignments are
//!   `GT_JOINED` runs, as in the Rust grammar. `@interface` and `non-sealed`
//!   are one token each.
//! - A lambda `x -> e` is a postfix `->` row at the loosest level, as
//!   JavaScript's arrows are; `(a, b) -> e` starts with a predicate on its
//!   parameter list. Case labels enter the table above it (`@cond`), so
//!   `case A -> f();` is a case, not a lambda.
//! - What only a longer look tells apart is decided by predicates: a cast
//!   (`(T) x` against `(a) + b`: a reference type casts only an operand that
//!   cannot be read as a sum), a local declaration (`List<T> x` against an
//!   expression), and what a member is after its modifiers.
//! - Local declarations take only the modifiers a local may have, never
//!   `default`, so a `default:` label ends a switch group's statements.

use super::lexer::Cursor;
use super::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { JAVA {
    name = "java";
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
        TEXT_BLOCK = "text_block",
        /// A string, character literal or text block with no end.
        BAD_LITERAL = "bad_literal" bad,

        KW_ABSTRACT = "abstract",
        KW_ASSERT = "assert",
        KW_BOOLEAN = "boolean",
        KW_BREAK = "break",
        KW_BYTE = "byte",
        KW_CASE = "case",
        KW_CATCH = "catch",
        KW_CHAR = "char",
        KW_CLASS = "class",
        KW_CONTINUE = "continue",
        KW_DEFAULT = "default",
        KW_DO = "do",
        KW_DOUBLE = "double",
        KW_ELSE = "else",
        KW_ENUM = "enum",
        KW_EXTENDS = "extends",
        KW_FINAL = "final",
        KW_FINALLY = "finally",
        KW_FLOAT = "float",
        KW_FOR = "for",
        KW_IF = "if",
        KW_IMPLEMENTS = "implements",
        KW_IMPORT = "import",
        KW_INSTANCEOF = "instanceof",
        KW_INT = "int",
        KW_INTERFACE = "interface",
        KW_LONG = "long",
        KW_NATIVE = "native",
        KW_NEW = "new",
        KW_PACKAGE = "package",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_PUBLIC = "public",
        KW_RETURN = "return",
        KW_SHORT = "short",
        KW_STATIC = "static",
        KW_STRICTFP = "strictfp",
        KW_SUPER = "super",
        KW_SWITCH = "switch",
        KW_SYNCHRONIZED = "synchronized",
        KW_THIS = "this",
        KW_THROW = "throw",
        KW_THROWS = "throws",
        KW_TRANSIENT = "transient",
        KW_TRY = "try",
        KW_VOID = "void",
        KW_VOLATILE = "volatile",
        KW_WHILE = "while",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_NULL = "null",
        KW_NON_SEALED = "non-sealed",
        AT_INTERFACE = "@interface",
        /// Contextual keywords: names everywhere but where they mean something.
        KW_RECORD = "record",
        KW_YIELD = "yield",
        KW_SEALED = "sealed",
        KW_PERMITS = "permits",
        KW_WHEN = "when",
        KW_MODULE = "module",
        KW_OPEN = "open",
        KW_REQUIRES = "requires",
        KW_EXPORTS = "exports",
        KW_OPENS = "opens",
        KW_TO = "to",
        KW_USES = "uses",
        KW_PROVIDES = "provides",
        KW_WITH = "with",
        KW_TRANSITIVE = "transitive",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        ELLIPSIS = "...",
        AT = "@",
        COLONCOLON = "::",
        COLON = ":",
        QUESTION = "?",
        ARROW = "->",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        /// A `>` right before another `>`: the first half of `>>`, `>>>`, `>>=`,
        /// or a type argument list closing right before another.
        GT_JOINED = ">joined",
        BANG = "!",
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
    }

    program: _top*,
    _top:
        &([modifiers] "package") package_declaration
        | import_declaration
        | &([modifiers] ["open"] "module") module_declaration
        | _class_body_declaration,

    package_declaration: [modifiers] "package" _qualified_name ";",
    import_declaration: "import" ["static"] _name ("." (_name | "*"))* ";",
    _qualified_name: _name ("." _name)*,

    module_declaration: [modifiers] ["open"] "module" _qualified_name module_body,
    module_body: "{" _module_directive* "}",
    _module_directive:
        requires_module_directive
        | exports_module_directive
        | opens_module_directive
        | uses_module_directive
        | provides_module_directive,
    requires_module_directive: "requires" ("transitive" | "static")* _qualified_name ";",
    exports_module_directive: "exports" _qualified_name ["to" _qualified_name ("," _qualified_name)*] ";",
    opens_module_directive: "opens" _qualified_name ["to" _qualified_name ("," _qualified_name)*] ";",
