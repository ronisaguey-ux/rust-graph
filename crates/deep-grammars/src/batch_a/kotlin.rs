//! Kotlin through `grammar!`, with semicolon inference done in the step lexer
//! (a line break terminates a statement when the previous token can end one
//! and the next cannot continue it).
//!
//! Node names follow Tree-sitter's Kotlin where that costs nothing; the tree
//! is not the same tree.
//!
//! **Modelled.** Package headers, imports (aliases, wildcards), file-level
//! declarations; classes, interfaces, enum classes (with constructor arguments
//! and bodies), data/value/sealed/annotation classes, objects and companion
//! objects, primary constructors with `val`/`var` parameters, secondary
//! constructors, `init` blocks, supertype lists with constructor calls,
//! generic type parameters, `where` constraints, function declarations
//! (generic, `suspend`, extension receivers, default arguments, expression
//! bodies), property declarations (`val`/`var`, custom getters and setters,
//! delegation via `by`), type aliases; statements: local declarations, `if`/
//! `else`, `while`, `do`/`while`, `for` with destructuring, `when` with
//! subject or subjectless entries, `try`/`catch`/`finally`, `return`/`throw`/
//! `break`/`continue` with labels, expression statements; expressions:
//! assignment and compound assignment, lambdas (with and without parameters,
//! trailing and standalone), `?:` elvis, `||`, `&&`, equality (including
//! referential `===`/`!==`), comparisons, `in`/`!in`, `is`/`!is`, `as`/`as?`,
//! ranges `..` and `..<`, arithmetic, unary operators, calls (including
//! generic calls and trailing lambdas), indexing, member access, safe calls
//! `?.`, callable references `::`, `!!`, postfix `++`/`--`, object
//! expressions, string templates (single token), every literal form.
//!
//! **String templates are code.** `"$name ${f(x)}"` is a `string_literal`
//! over a start token, its text, one `interpolation` per `${...}` field and an
//! end token, and the mode stack (`modes`/`switch`) hands the bytes after the
//! opening quote to the string step and the bytes inside a field back to code,
//! so a call written in a field is an ordinary subtree. `$name` stays one
//! `template_name` token: there is nothing to recurse into.
//!
//! **Not modelled.** Infix function calls are one precedence row, so
//! `1 to 2` and `version "1.0"` parse, but `a shl b` binds like any other
//! infix call rather than at Kotlin's own left-associative precedence.
//! Annotation use-site targets are kept as `@` plus a name. Operator
//! conventions (`plus`, `get`) and context receivers are not modelled. There
//! is no `expect`/`actual` pairing or multiplatform source-set logic. A
//! property's getter on the following line is a member of its own
//! (`accessor`), not attached to the property, because the class body cannot
//! tell a trailing accessor from the next declaration. Function types are
//! modelled as `(A, B) -> C` only; a parenthesised non-arrow type is not.
//!
//! **DSL gaps.** (1) Semicolon inference needs to know bracket depth, which a
//! token-at-a-time lexer cannot see; the lexer keeps a `thread_local` depth of
//! `(`/`[` so a line break inside an argument list does not become `LINE_END`.
//! This is lexer state the DSL has no place for, so it lives in the step
//! function. (2) A trailing lambda is a postfix `{...}` row; because the DSL
//! has one node kind per rule, it produces a `call_expression` rather than a
//! distinct `call_with_trailing_lambda`. (3) `if`, `when` and `try` are used
//! both as statements and as expressions; one rule each is used from both
//! positions, so the same node kind appears in either context. (4) A lambda's
//! parameters are only taken when a `->` follows, which needs the predicate
//! `&(_lambda_parameters "->")`; a plain optional parameter list would swallow
//! the first expression of an implicit-`it` lambda.

use std::cell::RefCell;

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

thread_local! {
    /// Parenthesis and bracket depth per brace frame, for Kotlin's "a newline
    /// inside parentheses is not a statement end" rule while newlines inside
    /// nested `{ ... }` lambdas and object bodies still end statements.
    static PARENS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// For each string the `STRING` mode is inside, whether it is triple-quoted
    /// and how many dollars start a template in it, innermost last: a nested
    /// string restores the outer one on the way out.
    static QUOTES: RefCell<Vec<(bool, usize)>> = const { RefCell::new(Vec::new()) };
    /// Open brackets inside each `${...}` field, innermost last, so the `}`
    /// that closes a field is the one at its own depth and a nested string or
    /// object expression cannot unbalance it.
    static FIELDS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// What the tokens of this line say about its end (see [`Line`]).
    static LINE: RefCell<Line> = const { RefCell::new(Line::new()) };
}

/// The part of a line that decides whether a break after it ends a statement,
/// where the last token alone does not tell.
struct Line {
    /// The last token closes an operand, so a name after it is an infix call.
    operand: bool,
    /// The last token is the name of an infix call: `a or` goes on.
    infix: bool,
    /// The last tokens are an annotation's name.
    annotation: bool,
    /// For each open parenthesis, whether it belongs to a head (`if (`,
    /// `@Name(`), after which a name is a statement and not an infix call.
    heads: Vec<bool>,
    /// Open `<` that may hold type arguments.
    angles: u32,
    /// The last token is a `>` that closes type arguments.
    type_end: bool,
    /// Up to here the trivia is known to run into a token that continues.
    joined: usize,
}

impl Line {
    const fn new() -> Self {
        Line { operand: false, infix: false, annotation: false, heads: Vec::new(), angles: 0, type_end: false, joined: 0 }
    }

    /// Takes the next token; `last` is the one before it.
    fn take(&mut self, kind: Kind, last: Kind) {
        // A string's own tokens do not come through here.
        let operand = match last {
            STRING_END => true,
            TEMPLATE_OPEN => false,
            _ => self.operand,
        };
        let annotation = self.annotation;
        self.infix = kind == IDENT && operand && !annotation;
        self.annotation = kind == AT || annotation && (is_name(kind) && last != IDENT || matches!(kind, DOT | COLON));
        self.type_end = false;
        match kind {
            // A `<...>` where an operand is expected is a placeholder or
            // malformed type argument list: `isStatic = <is_static>`. Opening
            // the angle here lets the matching `>` mark the end of a type, so
            // the newline after it still separates the next statement.
            LT if is_name(last) || last == KW_FUN || !operand => self.angles += 1,
            GT | GT_JOINED if self.angles > 0 => {
                self.angles -= 1;
                self.type_end = true;
            }
            COMMA | DOT | QUESTION | STAR | COLON | AT | ARROW | LPAREN | RPAREN | KW_IN => {}
            _ if is_name(kind) => {}
            _ => self.angles = 0,
        }
        self.operand = match kind {
            LPAREN => {
                self.heads.push(annotation || matches!(last, KW_IF | KW_WHILE | KW_FOR | KW_WHEN | KW_CATCH));
                false
            }
            RPAREN => !self.heads.pop().unwrap_or(false),
            IDENT => !self.infix && !self.annotation,
            INTEGER | FLOAT | CHAR | RBRACKET | RBRACE | KW_THIS | KW_NULL | KW_TRUE | KW_FALSE | BANG_BANG | KW_VALUE
            | KW_FIELD | KW_DATA | KW_ERROR | KW_FILE => true,
            _ => false,
        };
    }
}

rust_graph_deep::grammar! { KOTLIN {
    name = "kotlin";
    lex = lex;

    /// After a string's opening quote the step lexer runs in `STRING`: the
    /// bytes are text, not code, until the closing quote or a `$`.
    ///
    /// `TEMPLATE` is the opposite frame: the lexer pushed it at a `${`, so the
    /// bytes are code again until the `}` that matches that brace at the
    /// field's own bracket depth pops it.
    modes {
        STRING = lex_string_text,
        TEMPLATE = lex_template_field,
    }
    switch STRING_START => push STRING;
    switch STRING_END => pop;
    switch STRING_BAD => pop STRING;
    switch TEMPLATE_OPEN => push TEMPLATE;
    switch TEMPLATE_CLOSE => pop;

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
        /// The opening quotes of a string, `"` or `"""`.
        STRING_START = "string_start",
        /// The bytes of a string between a template and the next one.
        STRING_TEXT = "string_text",
        /// The `${` of a template: code again until the matching `}`.
        TEMPLATE_OPEN = "template_open" open field,
        /// The `}` that closes a template field at its own bracket depth.
        TEMPLATE_CLOSE = "template_close" close field,
        /// `$name`, which is one token: there is nothing to recurse into.
        SIMPLE_TEMPLATE = "template_name",
        /// The closing quotes of a string.
        STRING_END = "string_end",
        /// A one-line string that does not close on its line.
        STRING_BAD = "bad_string" bad,
        /// A string with no end.
        BAD_LITERAL = "bad_literal" bad,

        KW_AS = "as",
        KW_BREAK = "break",
        KW_CLASS = "class",
        KW_CONTINUE = "continue",
        KW_DO = "do",
        KW_ELSE = "else",
        KW_FALSE = "false",
        KW_FOR = "for",
        KW_FUN = "fun",
        KW_IF = "if",
        KW_IN = "in",
        KW_INTERFACE = "interface",
        KW_IS = "is",
        KW_NULL = "null",
        KW_OBJECT = "object",
        KW_PACKAGE = "package",
        KW_RETURN = "return",
        KW_SUPER = "super",
        KW_THIS = "this",
        KW_THROW = "throw",
        KW_TRUE = "true",
        KW_TRY = "try",
        KW_TYPEALIAS = "typealias",
        KW_VAL = "val",
        KW_VAR = "var",
        KW_WHEN = "when",
        KW_WHILE = "while",
        KW_IMPORT = "import",
        KW_FINALLY = "finally",
        KW_CATCH = "catch",
        /// Contextual keywords: names everywhere but where they mean something.
        KW_ABSTRACT = "abstract",
        KW_ACTUAL = "actual",
        KW_ANNOTATION = "annotation",
        KW_BY = "by",
        KW_COMPANION = "companion",
        KW_CONST = "const",
        KW_CONSTRUCTOR = "constructor",
        KW_CONTEXT = "context",
        KW_CROSSINLINE = "crossinline",
        KW_DATA = "data",
        KW_DELEGATE = "delegate",
        KW_DYNAMIC = "dynamic",
        KW_ENUM = "enum",
        KW_ERROR = "error",
        KW_EXPECT = "expect",
        KW_EXTERNAL = "external",
        KW_FIELD = "field",
        KW_FINAL = "final",
        KW_GET = "get",
        KW_INFIX = "infix",
        KW_INIT = "init",
        KW_INLINE = "inline",
        KW_INNER = "inner",
        KW_INTERNAL = "internal",
        KW_LATEINIT = "lateinit",
        KW_NOINLINE = "noinline",
        KW_OPEN = "open",
        KW_OPERATOR = "operator",
        KW_OUT = "out",
        KW_OVERRIDE = "override",
        KW_PRIVATE = "private",
        KW_PROTECTED = "protected",
        KW_PUBLIC = "public",
        KW_REIFIED = "reified",
        KW_SEALED = "sealed",
        KW_SET = "set",
        KW_SUSPEND = "suspend",
        KW_TAILREC = "tailrec",
        KW_VALUE = "value",
        KW_VARARG = "vararg",
        KW_WHERE = "where",
        /// `@file:JvmName("X")`: the target of a file annotation is the one
        /// place `file` means a keyword instead of a name.
        KW_FILE = "file",
        /// A line break where Kotlin infers a statement end.
        LINE_END = "line_end",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        RANGE = "..",
        RANGE_UNTIL = "..<",
        SAFE_CALL = "?.",
        ELVIS = "?:",
        BANG_BANG = "!!",
        COLONCOLON = "::",
        ARROW = "->",
        AT = "@",
        COLON = ":",
        QUESTION = "?",
        ASSIGN = "=",
        EQ = "==",
        STRICT_EQ = "===",
        NE = "!=",
        STRICT_NE = "!==",
        LT = "<",
        LE = "<=",
        GT = ">",
        GE = ">=",
        /// A `>` right before another `>`: the first half of a type argument
        /// list closing right before another.
        GT_JOINED = ">joined",
        BANG = "!",
        NOT_IN = "!in",
        NOT_IS = "!is",
        TILDE = "~",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        PERCENT = "%",
        AMP = "&",
        PIPE = "|",
        CARET = "^",
        ANDAND = "&&",
        OROR = "||",
        INCREMENT = "++",
        DECREMENT = "--",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        PERCENT_EQ = "%=",
    }

    kotlin_file: _top*,
    /// A script (`.kts`) has statements where a `.kt` file has declarations.
    /// Only the shapes a build script uses are modelled — a dotted call, its
    /// arguments, its trailing lambda, an indexed expression/assignment, or a
    /// plain assignment — and never a bare block, so a broken declaration is
    /// recovered inside itself instead of being re-read as a top-level
    /// statement.
    _top: package_header | import_header | &("@" _annotation_target) file_annotation | &([modifiers] ("get" | "set")) accessor | &("@" _name annotation_arguments LINE_END _name) annotated_script_statement | _declaration | &("field" ("=" | ":")) backing_field | if_statement | for_statement | while_statement | when_statement | try_statement | &(_script_head (type_arguments (arguments | lambda_literal) | (arguments | lambda_literal) ("." | "?.") | subscript | _script_operator)) expression_statement | &(_script_value) expression_statement | &("error" _error_script_follow) error_script_statement | script_statement | LINE_END | ";",
    /// `@Suppress("…")` above a Gradle DSL block: the annotation is a modifier
    /// of the script statement, not of a declaration. The lookahead names the
    /// shape — an annotation with a parenthesised argument, a line break, then
    /// a head and a brace — so it cannot steal an annotated declaration.
    annotated_script_statement: annotation+ [LINE_END] (_declaration | script_statement),
    /// `@file:OptIn(...)` stands before the package header and annotates the
    /// file, not the declaration under it, so it is its own top-level item:
    /// without one, an annotated file has no alternative that starts with `@`
    /// and every declaration in it is recovered inside an error. The guard is
    /// the use-site colon, which no declaration annotation has.
    file_annotation: "@" _annotation_target (annotation_list | annotation_item),
    /// `total *= 2`, `System.out?.println()`: an operator after the head.
    _script_operator: "?." | "+=" | "-=" | "*=" | "/=" | "%=" | "++" | "--" | "!!" | "?:",
    /// What starts an expression and never a declaration.
    _script_value: INTEGER | FLOAT | CHAR | STRING_START | "true" | "false" | "null" | "this" | parenthesized_expression | "!" | "++" | "--" | "throw",
    script_statement: _script_head [arguments] [lambda_literal] ["=" _expression],
    /// A plain identifier starts a script statement. A contextual keyword does
    /// not: `data class X` and `abstract class X` are declarations, and a start
    /// set that both shares cannot be decided.
    _script_head: (IDENT | "file") ("." _name)*,
    error_script_statement: "error" ("." _name)* [arguments] [lambda_literal] ["=" _expression],
    _error_script_follow: arguments | "." | "=",

    package_header: "package" _qualified_name,
    import_header: "import" _qualified_name ["as" _name],
    /// `package cases.suspend`: a package path may use a keyword as a segment
    /// after the first, and `suspend` is lexed as a keyword everywhere.
    _qualified_name: _name ("." (_name | "*" | _package_segment))*,
    _package_segment: "suspend",

    modifiers: _modifier+,
    _modifier: annotation [LINE_END] | &("error" ("class" | "object")) "error" | _modifier_word | context_receivers [LINE_END],
    /// `context(_: KaSession)` before a declaration: a modifier-shaped list
    /// of receiver types (Kotlin 2.x). Guarded by the `(` after `context`, so
    /// a call to a function named `context` is untouched.
    context_receivers: "context" context_parameters,
    context_parameters: "(" (context_parameter %? ",") ")",
    context_parameter: &(_name ":") _name ":" _type | _type,
    _modifier_word:
        "public" | "private" | "protected" | "internal" | "abstract" | "final" | "open"
        | "sealed" | "data" | "value" | "inner" | "override" | "lateinit" | "const" | "suspend"
        | "inline" | "infix" | "operator" | "tailrec" | "external" | "annotation"
        | "vararg" | "noinline" | "crossinline" | "reified" | "expect" | "actual"
        // `init` is not a modifier: it opens an `init { … }` block, and as a
        // modifier word it swallowed the keyword before `init_block` could
        // match, so every class with an `init` block recovered as a broken
        // typealias and lost the calls inside it.
        | "dynamic" | "delegate",
    annotation: "@" (&(_annotation_target) _annotation_target (annotation_list | annotation_item) | annotation_list | annotation_item),
    annotation_item: _qualified_name [annotation_arguments],
    annotation_list: "[" annotation_item+ "]",
    /// A use-site target (`@file:`, `@get:`) is a name and a colon; nothing else
    /// is one. It is guarded by a lookahead at the start of the alternative the
    /// way C#'s `[return: ...]` is, because the optional form `[_name ":"]` took
    /// `Service` in `@Service` as a target and then failed on the missing colon,
    /// which cost every annotated declaration in the language.
    /// `@file:`, `@get:`, `@param:`: a use-site target is a word and a colon.
    /// `file` is a keyword token of its own (it is the one target that annotates
    /// the file rather than a declaration), so it is spelled out here.
    _annotation_target: _name ":",

    // ---- declarations ----

    _declaration:
        &([modifiers] "fun" "interface") fun_interface_declaration
        | &([modifiers] "enum" "class") enum_class_declaration
        | &([modifiers] "class") class_declaration
        | &([modifiers] "interface") interface_declaration
        | &([modifiers] "object") object_declaration
        | &([modifiers] [_companion] "fun") function_declaration
        | &([modifiers] [_companion] ("val" | "var")) property_declaration
        | &([modifiers] "companion") companion_object
        | &([modifiers] "constructor") secondary_constructor
        | &([modifiers] "init") init_block
        | typealias_declaration,

    class_declaration:
        &([modifiers] "class" _name [type_parameters] LINE_END primary_constructor)
            [modifiers] "class" _name [type_parameters] LINE_END primary_constructor [":" supertypes] [type_constraints] [class_body]
        | [modifiers] "class" _name [type_parameters] [primary_constructor] [":" supertypes] [type_constraints] [class_body],
    /// `fun interface Plugin { fun intercept() }`: a functional interface is a
    /// declaration of its own, and read as a function it took the whole file's
    /// declaration with it.
    fun_interface_declaration: [modifiers] "fun" "interface" _name [type_parameters] [":" supertypes] [class_body],
    interface_declaration: [modifiers] "interface" _name [type_parameters] [":" supertypes] [type_constraints] [class_body],
    enum_class_declaration:
        &([modifiers] ["enum"] "class" _name [type_parameters] LINE_END primary_constructor)
            [modifiers] ["enum"] "class" _name [type_parameters] LINE_END primary_constructor [":" supertypes] [type_constraints] [enum_body]
        | [modifiers] ["enum"] "class" _name [type_parameters] [primary_constructor] [":" supertypes] [type_constraints] [enum_body],
    object_declaration: [modifiers] "object" _name [":" supertypes] [class_body],
    /// `companion object` and the block without an object, `companion { }`.
    companion_object: [modifiers] "companion" ["object" [_name] [":" supertypes]] [class_body],
    /// `companion fun Vector.mark()`: an extension of the companion.
    _companion: "companion" [modifiers],
    typealias_declaration: [modifiers] "typealias" _name [type_parameters] "=" _type,

    primary_constructor: [modifiers] ["constructor" [LINE_END]] class_parameters,
    class_parameters: "(" (class_parameter %? ",") ")",
    /// `actual val name: String` is a constructor property, but `actual` is
    /// also a legal parameter *name* (`actual: Any?`): the val/var after it is
    /// what tells the two apart, so the modifier form is entered by a
    /// predicate instead of adding `actual` to `parameter_modifiers`.
    class_parameter:
        &(_member_name ":") _member_name ":" _type ["=" _expression]
        | [class_parameter_modifiers] ["val" | "var"] _member_name ":" _type ["=" _expression],
    /// A constructor property may be `actual`/`expect` (`public actual val
    /// name: String`). The function-parameter list keeps its own modifiers:
    /// there a parameter *named* actual is legal and adding the word would
    /// swallow it.
    class_parameter_modifiers:
        (annotation | "public" | "private" | "protected" | "internal" | "final" | "open" | "vararg"
            | "noinline" | "crossinline" | "out" | "override" | "actual" | "expect")+,
    /// `constructor(x: Int) : this(x)` may end the class: the body is optional,
    /// and requiring it left an empty recovery in every constructor that
    /// delegates without one.
    secondary_constructor: [modifiers] "constructor" parameter_list [":" constructor_delegation] [block],
    constructor_delegation: ("this" | "super") arguments,
    init_block: [modifiers] "init" block,
    supertypes: _supertype ("," _supertype)*,
    _supertype:
        &(superclass_constructor) superclass_constructor
        | &(supertype_delegation) supertype_delegation
        | _type,
    superclass_constructor: _type arguments,
    supertype_delegation: _type "by" _delegate_expression,
    _delegate_expression:
        _delegate_atom ("." _name | "?." _name | arguments | type_arguments arguments | subscript | "as" ["?"] _type)*,
    _delegate_atom:
        _literal
        | _name
        | "this"
        | "super"
        | parenthesized_expression
        | absolute_reference
        | &("this" "@") labeled_this
        | &("super" "@") labeled_this
        | object_expression,
    type_constraints: "where" type_constraint ("," type_constraint)*,
    type_constraint: _name ":" _type,

    class_body: "{" _member* "}",
    _member:
        &([modifiers] "fun" "interface") fun_interface_declaration
        | &([modifiers] [_companion] "fun") function_declaration
        | &([modifiers] [_companion] ("val" | "var")) property_declaration
        | &([modifiers] "companion") companion_object
        | &([modifiers] "constructor") secondary_constructor
        | &([modifiers] "init") init_block
        | &([modifiers] "class") class_declaration
        | &([modifiers] "interface") interface_declaration
        | &([modifiers] "enum" "class") enum_class_declaration
        | &([modifiers] "object") object_declaration
        | typealias_declaration
        // `@Anno get`: an accessor may carry modifiers (annotations), and the
        // predicate reads past them to the get/set that makes it an accessor.
        | &([modifiers] ("get" | "set")) accessor
        | &(accessor) accessor
        | &("field" ("=" | ":")) backing_field
        | LINE_END
        | ";",

    function_declaration:
        [modifiers] [_companion] "fun" [type_parameters] [annotations] function_head parameter_list [":" _type]
        [type_constraints] [function_body],
    function_body: block | "=" _expression,
    function_head: &(receiver_head) receiver_head | _member_name,
    /// `JettyApplicationEngineBase.Configuration.loadConfiguration`: an
    /// extension can be declared on a qualified type, and the head is every
    /// segment — receiver and name alike — because the name is the last one and
    /// a parser that cannot backtrack cannot tell where the receiver ends. The
    /// walk names the symbol after the last segment.
    receiver_head:
        // `fun <T> (suspend () -> T).invoke(...)`: a parenthesised function
        // type can be the receiver, and it starts like a function type, so a
        // predicate checks the closing `).` before this alternative is taken.
        &(parenthesized_type ".") parenthesized_type [type_arguments] ((["?"] "." | "?.") _name [type_arguments])+
        | _type_head [type_arguments] ((["?"] "." | "?.") _name [type_arguments])+,
    parenthesized_type: "(" _type ")",
    parameter_list: "(" (parameter %? ",") ")",
    /// `(out: Writer)`: a word that could be a modifier is the name when the
    /// colon follows it.
    parameter:
        &(_member_name ":") _member_name ":" _type ["=" _expression]
        | [parameter_modifiers] _member_name ":" _type ["=" _expression],
    parameter_modifiers: (annotation | "public" | "private" | "protected" | "internal" | "final" | "open" | "vararg" | "noinline" | "crossinline" | "out" | "override")+,
    property_declaration:
        // `val (project, dsl) = …`: a destructuring declaration, told from a
        // parenthesised receiver by the `=` after the closing `)`.
        &([modifiers] ("val" | "var") destructuring_parameters "=")
            [modifiers] ("val" | "var") destructuring_parameters "=" _expression
        | [modifiers] [_companion] ("val" | "var") [type_parameters] property_head [":" _type] [type_constraints]
        (["by" _expression | "=" _expression])?,
    destructuring_parameters: "(" (destructuring_entry %? ",") ")",
    destructuring_entry: annotation* _name [":" _type],
    /// `val ApplicationRequest.uri: String`: the head is the receiver"s
    /// segments and then the name, and a parser that cannot backtrack cannot
    /// tell where the receiver ends, so it is one rule and the walk reads the
    /// last segment as the name. The old `&(_type ".") receiver_head` lookahead
    /// could never match - `_type` eats every dotted segment and then wants one
    /// more - so every extension property stopped at its first dot.
    /// `val [a, b] = pair` and `val (a, b) = pair`: a destructuring head is
    /// not a name, and without the bracket form every bracket destructuring
    /// recovered and took the calls in its initialiser with it.
    property_head: bracket_destructuring | _type_head [type_arguments] ((["?"] "." | "?.") _name [type_arguments])*,
    /// `override var size: Int = 0` / `private set`: a bare accessor has no
    /// body at all, and requiring one turned the whole property into a recovery
    /// (ArrayDeque.kt's every `private set`).
    accessor: [modifiers] ("get" | "set") [accessor_parameters] [":" _type] [("=" _expression | block)],
    /// `field = ArrayList()` under a property: the field behind it.
    backing_field: "field" [":" _type] "=" _expression,
    accessor_parameters: "(" [accessor_parameter] ")",
    accessor_parameter: [parameter_modifiers] _name [":" _type],

    enum_body: "{" (enum_entry %? ",") [";" _member*] "}",
    enum_entry: [annotations] _name [arguments] [class_body],
    annotations: (annotation [LINE_END])+,

    type_parameters: "<" (type_parameter %? ",") _gt,
    /// Variance is its own alternative rather than a modifier: `out` is also a
    /// legal name, and one optional prefix that both a modifier and a name can
    /// start cannot be decided by the first token.
    /// `reified` is a type-parameter modifier of its own: `inline fun <reified T>`
    /// is not a name the table knows, and as a bare `_name` it could not be read,
    /// so every reified generic recovered (103 of them).
    type_parameter:
        "in" _name [":" _type]
        | "out" _name [":" _type]
        | "reified" _name [":" _type]
        | [annotations] _name [":" _type],
    type_arguments: "<" (_type_argument %? ",") _gt,
    /// `Array<out T>`, `MutableList<in T>`: a type argument carries a variance
    /// modifier, and without one `Array<out T>` stopped the receiver at `Array`
    /// — the declaration took the receiver's name and its body was never walked
    /// (the stdlib wasm/generated files).
    /// `List<@kotlin.internal.NoInfer R>`: a type argument may carry an
    /// annotation, and without one the whole declaration failed to parse — the
    /// body of such a function was never walked (stdlib `_Arrays.kt`, `_Collections.kt`).
    _type_argument: "*" | (_variance)? annotation* _type,
    _variance: "out" | "in",
    _gt: ">" | GT_JOINED,

    // ---- statements ----

    block: "{" _block_item* "}",
    _block_item: _statement | LINE_END | ";",
    _statement:
        &(_declaration_head) _declaration
        | &(annotations ("for" | "while" | "do")) annotated_loop
        | &(named_destructuring "=") destructuring_statement
        | &(block) block
        | &(_name "@") labeled_statement
        | while_statement
        | do_statement
        | for_statement
        | expression_statement,
    /// `@Suppress("UNCHECKED_CAST")` above a loop, which is no expression.
    annotated_loop: annotations (for_statement | while_statement | do_statement),
    /// `(val name, val size = length) = file`: the components by their names.
    destructuring_statement: named_destructuring "=" _expression,
    named_destructuring: "(" (_named_component %? ",") ")",
    _named_component: ("val" | "var") _name [":" _type] ["=" _name],
    /// What tells a declaration from an expression that starts with the same
    /// word (`open(x)`, `object : X {}`, `fun(x: Int) = x`). Only the head is
    /// looked at: with the whole declaration in the lookahead, one error deep
    /// in a local function turned the function itself into an error.
    _declaration_head:
        [modifiers] ("val" | "var" | "typealias" | "class" | "interface" | "enum" "class" | "companion"
            | "object" _name | "fun" "interface" | "fun" [type_parameters] [annotations] function_head parameter_list),

    /// `return` and `throw` are primaries as well as statements: `a ?: return x`
    /// and `list.map { it ?: throw ... }` put them where an expression goes.
    labeled_statement: _name "@" _statement,
    if_statement: "if" parenthesized_expression [LINE_END] _statement (&(";" "else") ";" "else" _statement | "else" _statement)?,
    while_statement: "while" parenthesized_expression [LINE_END] (_statement | ";"),
    do_statement: "do" _statement [LINE_END] "while" parenthesized_expression,
    for_statement: "for" for_header [LINE_END] (_statement | ";"),
    for_header: "(" [annotations] _for_variable "in" _expression ")",
    _for_variable: _name [":" _type] | destructuring_declaration,
    destructuring_declaration: bracket_destructuring | paren_destructuring,
    bracket_destructuring: "[" (_destructured %? ",") "]",
    paren_destructuring: "(" (_destructured %? ",") ")",
    /// `(a, b: Int)` takes by position, `(val message, val _ = code)` by name.
    _destructured: ["val" | "var"] _name [":" _type] ["=" _name],
    when_statement: "when" [when_subject] when_body,
    when_subject: "(" _when_subject_body ")",
    _when_subject_body: &([annotations] ("val" | "var")) [annotations] ("val" | "var") _name [":" _type] "=" _expression | _expression,
    when_body: "{" _when_item* "}",
    _when_item: when_entry | LINE_END | ";",
    when_entry: [annotations] (_when_condition %? ",") ["if" _expression] "->" (&(block) block | _statement),
    _when_condition: "else" | "in" _expression | NOT_IN _expression | "is" _type | NOT_IS _type | _expression,
    try_statement: "try" block (catch_clause+ [finally_clause] | finally_clause),
    catch_clause: "catch" catch_parameter block,
    catch_parameter: "(" [annotations] _name ":" _type ")",
    finally_clause: "finally" block,
    return_statement: "return" ["@" _name] [_expression],
    throw_statement: "throw" _expression,
    break_statement: "break" ["@" _name],
    continue_statement: "continue" ["@" _name],
    expression_statement: _expression,

    parenthesized_expression: "(" _expression ")",
    arguments: "(" (_argument %? ",") ")",
    /// `g(*array)`, `listOf(*contentTypes)`: the star spreads an array into the
    /// parameters, so it is part of the argument - not a multiplication, not a
    /// name of its own. Without a rule the star was an ERROR inside the list.
    _argument: &(_name "=") named_argument | spread_argument | _expression,
    spread_argument: STAR _expression,
    named_argument: _name "=" _expression,
    annotation_arguments: "(" (_annotation_argument %? ",") ")",
    _annotation_argument: &(_name "=") named_argument | spread_argument | _expression,
    collection_literal: "[" (_expression %? ",") "]",

    // ---- expressions ----

    _expression: precedence _primary {
        right "=" | "+=" | "-=" | "*=" | "/=" | "%=" => assignment_expression,
        elvis: right "?:" => elvis_expression,
        left "||" => binary_expression,
        left "&&" => binary_expression,
        eq: left "==" | "!=" | "===" | "!==" => binary_expression,
        rel: left "<" | ">" | "<=" | ">=" => binary_expression,
        named: left "in" | NOT_IN => binary_expression,
        type_test: postfix "is" _type => is_expression,
        postfix NOT_IS _type => is_expression,
        cast: postfix "as" ["?"] _type => as_expression,
        infix: left _name => infix_expression,
        range: left ".." | "..<" => range_expression,
        add: left "+" | "-" => binary_expression,
        mul: left "*" | "/" | "%" => binary_expression,
        unary: prefix "-" | "+" | "!" | "~" => unary_expression,
        prefix "++" | "--" => prefix_expression,
        postfix "++" | "--" => postfix_expression,
        postfix arguments => call_expression,
        postfix &(type_arguments arguments) type_arguments arguments => call_expression,
        postfix &(type_arguments lambda_literal) type_arguments lambda_literal => call_expression,
        postfix lambda_literal => call_expression,
        postfix &(_name "@" lambda_literal) labeled_lambda => call_expression,
        postfix subscript => index_expression,
        postfix "." _member_name => navigation_expression,
        postfix "?." _member_name => navigation_expression,
        // `dsl.(extension.block)()`: the callee is a value with a receiver.
        postfix &("." parenthesized_expression) "." parenthesized_expression => navigation_expression,
        // `InternalAPI::class`: the class literal's word is the keyword
        // `class` and it is a node of its own, not a callable reference.
        postfix "::" "class" => class_literal,
        postfix "::" _name => callable_reference,
        // `Iterable<*>::iterator`, `Array<Any?>::class`, `Any?::toString`: what
        // is referred to is a type, not only a name.
        postfix &(type_arguments ["?"] "::" "class") type_arguments ["?"] "::" "class" => class_literal,
        postfix &(type_arguments ["?"] "::") type_arguments ["?"] "::" _name => callable_reference,
        postfix &("?" "::") "?" "::" _name => callable_reference,
        postfix BANG_BANG => not_null_expression,
    },

    /// `parse(::load)`: `::name` with nothing in front is a reference to a
    /// top-level callable, and as no primary it could not be an argument.
    absolute_reference: "::" _reference_name,
    /// `this@toASCIITable`, `super@Outer`: a label on `this` or `super` names the
    /// enclosing lambda or class. Read as a bare `this` the label could not
    /// follow it, so every qualified labeled receiver recovered.
    /// `super<Base>.run()`
    qualified_super: "super" type_arguments ["@" _name],
    labeled_this: ("this" | "super") "@" _name,

    _primary:
        _literal
        | _name
        | "this"
        | "super"
        | parenthesized_expression
        | lambda_literal
        // `fun Unit.(s: IntArray?): String { … }`: an anonymous function has
        // no name and may name a receiver type before its parameters.
        | anonymous_function
        | &(_name "@" lambda_literal) labeled_lambda
        | &("@") annotated_expression
        | absolute_reference
        | &("this" "@") labeled_this
        | &("super" "@") labeled_this
        | &("super" type_arguments) qualified_super
        | object_expression
        | if_statement
        | when_statement
        | try_statement
        | return_statement
        | throw_statement
        // `f(x) ?: continue`
        | break_statement
        | continue_statement
        | collection_literal
        | &("suspend" (lambda_literal | arguments)) _package_segment,
    _literal: INTEGER | FLOAT | CHAR | string_literal | "true" | "false" | "null",
    string_literal: STRING_START _string_part* STRING_END,
    _string_part: STRING_TEXT | interpolation | SIMPLE_TEMPLATE,
    interpolation: TEMPLATE_OPEN _expression TEMPLATE_CLOSE,
    subscript: "[" _expression ("," _expression)* "]",
    /// The receiver form is guarded: an optional `[_type "."]` would commit to
    /// a type and then fail on `fun (x: Int)`, where the `(` is the parameter
    /// list and also the start of a parenthesised type.
    anonymous_function: &(receiver_anonymous_function) receiver_anonymous_function | plain_anonymous_function,
    receiver_anonymous_function: "fun" [type_parameters] _type_head [type_arguments] "." parameter_list [":" _type] (block | "=" _expression),
    plain_anonymous_function: "fun" [type_parameters] parameter_list [":" _type] (block | "=" _expression),
    /// `{}` is a lambda with no body - a no-op extension, an empty receiver
    /// block, and the parameter a default argument supplies most often
    /// (`onClick = {}`). Requiring one item made every empty lambda an ERROR
    /// with a missing child, which took the file's class symbol with it.
    lambda_literal: "{" [lambda_body] "}",
    /// `requestContext@{ … }`, `run label@{ … }`: a label in front of a lambda
    /// is part of the lambda. Without the rule the label was read as a name and
    /// the brace pair could not follow it, so every labeled lambda recovered
    /// and took the statements inside it with it.
    labeled_lambda: _name "@" lambda_literal,
    annotated_expression: annotation [LINE_END] _expression,
    lambda_body: &(_lambda_parameters "->") _lambda_parameters "->" _block_item* | lambda_items,
    lambda_items: _block_item+,
    _lambda_parameters: _lambda_parameter ("," _lambda_parameter)*,
    _lambda_parameter: destructuring_parameter | _name [":" _type],
    destructuring_parameter: bracket_destructuring | paren_destructuring,
    object_expression: "object" [":" supertypes] [class_body],

    // ---- types ----

    /// A function type with a receiver — `Config.() -> Unit`, the parameter
    /// that makes `config { }` work — is a type, not a head: its receiver is
    /// whatever type the operand has already built, so `Repo.Item.() -> Unit`,
    /// `List<T>.() -> Unit` and the nullable `String?.() -> Unit` are the same
    /// row. The guard is the `(` after the dot, which a qualified name never
    /// has, so `A.B` still reads as a qualified type.
    _type: precedence _type_head {
        left "&" => intersection_type,
        left "|" => union_type,
        postfix "?" => nullable_type,
        postfix type_arguments => generic_type,
        postfix &("." function_parameters "->") "." function_parameters "->" _type => receiver_function_type,
        postfix &("?." function_parameters "->") "?." function_parameters "->" _type => receiver_function_type,
        postfix "." _name => qualified_type,
    },
    /// A parenthesised type starts exactly like a function type, so the arrow
    /// after the closing `)` decides: `(A) -> B` is a function type, while
    /// `((T) -> S)?` and `(A)` are the type in brackets.
    _type_head:
        &(function_parameters "->") function_type
        | parenthesized_type
        | &("context" context_types) context_function_type
        | suspend_function_type
        // `(): @kotlin.internal.NoInfer T`: an annotation may sit on the type
        // it decorates, in a return type or a parameter type.
        | annotated_type
        | _name,
    /// `@Composable () -> Unit`: the brackets are the function type's, not the
    /// annotation's arguments.
    annotated_type: &(plain_annotation+ function_parameters "->") plain_annotation+ _type | &(plain_annotation+ paren_union_lookahead) plain_annotation+ _type | annotations _type,
    paren_union_lookahead: "(" _type_atom ("|" _type_atom)+ ")",
    _type_atom: plain_annotation* _qualified_name [type_arguments] ["?"],
    plain_annotation: "@" _qualified_name,
    /// `context(T) () -> R`
    context_function_type: "context" context_types [LINE_END] _type,
    context_types: "(" (_type %? ",") ")",
    /// `suspend () -> Unit` and `suspend Config.() -> Unit`: the modifier is
    /// part of the type, so it is a head of its own rather than a modifier of
    /// whatever declares it — `block: suspend () -> Unit` has no function
    /// declaration to hang it on.
    suspend_function_type: "suspend" _type,
    function_type: function_parameters "->" _type,
    /// `(config: ApplicationConfig) -> PluginConfig`, `(a, b) -> Unit`: a
    /// function type may name its parameters, and a bare type list could not
    /// read the name and colon.
    function_parameters: "(" (_function_parameter %? ",") ")",
    _function_parameter: &(_name ":") _name ":" _type | _type,
    /// The name after `::`. `class` is the one a callable reference takes that
    /// is not a name anywhere else (`Foo::class` in an annotation), so it is
    /// added here rather than to `_name`, where it would start a declaration.
    _reference_name: _name | "class",
    /// Words that are keywords only where a clause can stand: `flow.catch { }`,
    /// `fun suspend(block: () -> Unit)`.
    _member_name: _name | "catch" | "finally" | "import" | "suspend",
    _name:
        IDENT | "abstract" | "actual" | "annotation" | "by" | "companion" | "const"
        | "constructor" | "context" | "crossinline" | "data" | "delegate" | "dynamic" | "enum"
        | "error" | "expect" | "external" | "field" | "file" | "final" | "get" | "infix" | "init" | "inline"
        | "inner" | "internal" | "lateinit" | "noinline" | "open" | "operator" | "out"
        | "override" | "private" | "protected" | "public" | "reified" | "sealed" | "set"
        | "tailrec" | "value" | "vararg" | "where",
} }

/// One token at the cursor.
pub fn lex(c: &mut Cursor) -> Kind {
    let last = c.previous();
    let kind = step(c);
    if !matches!(kind, WHITESPACE | COMMENT) {
        LINE.with(|line| line.borrow_mut().take(kind, last));
    }
    kind
}

fn step(c: &mut Cursor) -> Kind {
    if c.pos() == 0 {
        LINE.with(|line| *line.borrow_mut() = Line::new());
        PARENS.with(|parens| {
            let mut p = parens.borrow_mut();
            p.clear();
            p.push(0);
        });
        QUOTES.with(|quotes| quotes.borrow_mut().clear());
        FIELDS.with(|fields| fields.borrow_mut().clear());
    }
    match c.peek() {
        b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => {
            let mut line_break = false;
            let mut anonymous = false;
            c.eat_while(|byte| {
                line_break |= byte == b'\n';
                anonymous |= byte == b'\r';
                matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
            });
            if (line_break || anonymous)
                && PARENS.with(|parens| parens.borrow().last().copied().unwrap_or(0)) == 0
                && LINE.with(|line| {
                    let line = line.borrow();
                    line.type_end || ends_statement(c.previous()) && !(line.infix && c.previous() == IDENT)
                })
                && !continues(c)
            {
                LINE_END
            } else {
                WHITESPACE
            }
        }
        0xef if c.starts_with(b"\xef\xbb\xbf") => {
            c.bump_n(3);
            WHITESPACE
        }
        b'#' if c.pos() == 0 && c.peek_at(1) == b'!' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.eat_while(|byte| byte != b'\n');
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            c.bump_n(comment_width(c.rest()));
            COMMENT
        }
        // Kotlin 2.2 multi-dollar strings: `$"` and `$$"""` open a literal whose
        // interpolation needs that many dollars. Read as code, the `$` produced a
        // stray token, the string that followed lost its start, and every call on
        // the lines after it fell out of the CST (`` $$"""`` in a lambda body cost
        // the whole enclosing test function). The dollars are part of the opening
        // token and say how many of them start a template.
        b'$' if c.peek_at(1) == b'$' || c.peek_at(1) == b'"' => {
            let mut dollars = 0;
            while c.peek() == b'$' {
                dollars += 1;
                c.bump();
            }
            if c.peek() != b'"' {
                return operator(c);
            }
            let triple = c.starts_with(b"\"\"\"");
            c.bump_n(if triple { 3 } else { 1 });
            QUOTES.with(|quotes| quotes.borrow_mut().push((triple, dollars)));
            STRING_START
        }
        b'"' => {
            let triple = c.starts_with(b"\"\"\"");
            c.bump_n(if triple { 3 } else { 1 });
            QUOTES.with(|quotes| quotes.borrow_mut().push((triple, 1)));
            STRING_START
        }
        b'\'' => {
            c.bump();
            if c.quoted(b'\'', true) { CHAR } else { BAD_LITERAL }
        }
        b'`' => {
            c.bump();
            if c.eat_while(|byte| byte != b'`' && byte != b'\n') > 0 && c.eat(b'`') {
                IDENT
            } else {
                c.eat_while(|byte| byte != b'\n');
                BAD_LITERAL
            }
        }
        b'0'..=b'9' => number(c),
        b'.' if c.peek_at(1).is_ascii_digit() => number(c),
        byte if is_word_start(byte) => {
            let start = c.pos();
            c.eat_while(is_word_byte);
            keyword(c.since(start))
        }
        _ => operator(c),
    }
}

/// Whether a line break after a token of this kind may end a statement.
fn ends_statement(kind: Kind) -> bool {
    if is_name(kind) {
        return true;
    }
    matches!(
        kind,
        INTEGER | FLOAT | CHAR | STRING_END | STRING_BAD | SIMPLE_TEMPLATE
            | BAD_LITERAL | RPAREN | RBRACKET | RBRACE | KW_RETURN | KW_BREAK
            | KW_CONTINUE | KW_THIS | KW_SUPER | KW_NULL | KW_TRUE | KW_FALSE
            | INCREMENT | DECREMENT | BANG_BANG
            // `Number::class`
            | KW_CLASS
            // `val x = f() as T?` then `check(x)`: the `?` closes a nullable
            // type and ends the statement. Without it the next line folded
            // into the declaration and its call was read as a name.
            | QUESTION
    )
}

/// Whether the next token continues the previous line, so that no statement
/// ends before it; comments in between do not count. A binary `+` or `-` stands
/// at the end of its line in Kotlin: at the start of one it is a sign, as `!`
/// is a negation and `++` a prefix. `is` and `in` are deliberately absent: a
/// `when` entry starts with one.
fn continues(c: &Cursor) -> bool {
    if c.pos() < LINE.with(|line| line.borrow().joined) {
        return true;
    }
    let rest = c.rest();
    let mut at = 0;
    loop {
        at += rest[at..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        match comment_width(&rest[at..]) {
            0 => break,
            width => at += width,
        }
    }
    let next = &rest[at..];
    let joined = match next.first().copied().unwrap_or(0) {
        b'.' | b'?' | b':' | b',' | b'=' | b'*' | b'/' | b'%' | b'<' | b'>' | b'&' | b'|' | b')' | b']' | b'}' | b';' | b'{' => true,
        b'!' => next.get(1) == Some(&b'='),
        b'-' => next.get(1) == Some(&b'>'),
        byte if is_word_start(byte) => match word_at(next) {
            // The `else ->` of a `when` is not the `else` of an `if` above it.
            b"else" => {
                let after = &next[4..];
                !after[after.iter().take_while(|byte| byte.is_ascii_whitespace()).count()..].starts_with(b"->")
            }
            b"where" | b"by" | b"as" => true,
            b"catch" | b"finally" => c.previous() == RBRACE,
            _ => false,
        },
        _ => false,
    };
    if joined {
        LINE.with(|line| line.borrow_mut().joined = c.pos() + at);
    }
    joined
}

/// The width of the comment `rest` starts with, 0 if it starts with none. Block
/// comments nest.
fn comment_width(rest: &[u8]) -> usize {
    if rest.starts_with(b"//") {
        return rest.iter().position(|&byte| byte == b'\n').unwrap_or(rest.len());
    }
    if !rest.starts_with(b"/*") {
        return 0;
    }
    let (mut depth, mut at) = (1u32, 2);
    while at < rest.len() && depth > 0 {
        if rest[at..].starts_with(b"/*") {
            depth += 1;
            at += 2;
        } else if rest[at..].starts_with(b"*/") {
            depth -= 1;
            at += 2;
        } else {
            at += 1;
        }
    }
    at
}

fn word_at(rest: &[u8]) -> &[u8] {
    let end = rest.iter().position(|byte| !is_word_byte(*byte)).unwrap_or(rest.len());
    &rest[..end]
}

/// Whether a token is one `_name` accepts. Every contextual keyword is a name
/// in Kotlin, so `val value = 1` ends its line like any identifier does.
fn is_name(kind: Kind) -> bool {
    matches!(
        kind,
        IDENT | KW_ABSTRACT | KW_ACTUAL | KW_ANNOTATION | KW_BY | KW_COMPANION | KW_CONST
            | KW_CONSTRUCTOR | KW_CONTEXT | KW_CROSSINLINE | KW_DATA | KW_DELEGATE | KW_DYNAMIC
            | KW_ENUM | KW_ERROR | KW_EXPECT | KW_EXTERNAL | KW_FIELD | KW_FILE | KW_FINAL | KW_GET | KW_INFIX
            | KW_INIT | KW_INLINE | KW_INNER | KW_INTERNAL | KW_LATEINIT | KW_NOINLINE | KW_OPEN
            | KW_OPERATOR | KW_OUT | KW_OVERRIDE | KW_PRIVATE | KW_PROTECTED | KW_PUBLIC
            | KW_REIFIED | KW_SEALED | KW_SET | KW_SUSPEND | KW_TAILREC | KW_VALUE | KW_VARARG
            | KW_WHERE
    )
}

#[inline]
fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[inline]
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"as" => KW_AS,
        b"break" => KW_BREAK,
        b"class" => KW_CLASS,
        b"continue" => KW_CONTINUE,
        b"do" => KW_DO,
        b"else" => KW_ELSE,
        b"false" => KW_FALSE,
        b"for" => KW_FOR,
        b"fun" => KW_FUN,
        b"if" => KW_IF,
        b"in" => KW_IN,
        b"interface" => KW_INTERFACE,
        b"is" => KW_IS,
        b"null" => KW_NULL,
        b"object" => KW_OBJECT,
        b"package" => KW_PACKAGE,
        b"return" => KW_RETURN,
        b"super" => KW_SUPER,
        b"this" => KW_THIS,
        b"throw" => KW_THROW,
        b"true" => KW_TRUE,
        b"try" => KW_TRY,
        b"typealias" => KW_TYPEALIAS,
        b"val" => KW_VAL,
        b"var" => KW_VAR,
        b"when" => KW_WHEN,
        b"while" => KW_WHILE,
        b"import" => KW_IMPORT,
        b"finally" => KW_FINALLY,
        b"catch" => KW_CATCH,
        b"abstract" => KW_ABSTRACT,
        b"actual" => KW_ACTUAL,
        b"annotation" => KW_ANNOTATION,
        b"by" => KW_BY,
        b"companion" => KW_COMPANION,
        b"const" => KW_CONST,
        b"constructor" => KW_CONSTRUCTOR,
        b"context" => KW_CONTEXT,
        b"crossinline" => KW_CROSSINLINE,
        b"data" => KW_DATA,
        b"delegate" => KW_DELEGATE,
        b"dynamic" => KW_DYNAMIC,
        b"enum" => KW_ENUM,
        b"error" => KW_ERROR,
        b"expect" => KW_EXPECT,
        b"external" => KW_EXTERNAL,
        b"field" => KW_FIELD,
        b"final" => KW_FINAL,
        b"get" => KW_GET,
        b"infix" => KW_INFIX,
        b"init" => KW_INIT,
        b"inline" => KW_INLINE,
        b"inner" => KW_INNER,
        b"internal" => KW_INTERNAL,
        b"lateinit" => KW_LATEINIT,
        b"noinline" => KW_NOINLINE,
        b"open" => KW_OPEN,
        b"operator" => KW_OPERATOR,
        b"out" => KW_OUT,
        b"override" => KW_OVERRIDE,
        b"private" => KW_PRIVATE,
        b"protected" => KW_PROTECTED,
        b"public" => KW_PUBLIC,
        b"reified" => KW_REIFIED,
        b"sealed" => KW_SEALED,
        b"set" => KW_SET,
        b"suspend" => KW_SUSPEND,
        b"tailrec" => KW_TAILREC,
        b"value" => KW_VALUE,
        b"vararg" => KW_VARARG,
        b"where" => KW_WHERE,
        b"file" => KW_FILE,
        _ => IDENT,
    }
}

/// The quotes of the innermost string, if the mode stack and this state agree.
fn quotes() -> Option<(bool, usize)> {
    QUOTES.with(|quotes| quotes.borrow().last().copied())
}

/// What a template at the cursor holds, by its first byte: `{` or the start of
/// a name. `None` where the dollars are text: `$5`, `$$x` in a `$$$"` string.
fn template(c: &Cursor, dollars: usize) -> Option<u8> {
    let next = c.peek_at(dollars);
    ((0..dollars).all(|at| c.peek_at(at) == b'$') && (next == b'{' || is_word_start(next))).then_some(next)
}

fn pop_string() {
    QUOTES.with(|quotes| {
        quotes.borrow_mut().pop();
    });
}

/// The `STRING` mode's step: the bytes between templates, the `$` that starts
/// one, or the closing quotes. A one-line string that reaches its line end is
/// `STRING_BAD`, which costs its line and pops the mode.
pub fn lex_string_text(c: &mut Cursor) -> Kind {
    let Some((triple, dollars)) = quotes() else {
        // The mode stack and this state disagree: lexing code cannot lose a
        // token, and the parser still gets a tree.
        return lex(c);
    };
    if c.at_end() {
        pop_string();
        return STRING_BAD;
    }
    if triple {
        if c.starts_with(b"\"\"\"") {
            // Kotlin ends a raw string at the LAST three quotes of a run:
            // `""""` is one quote of content and the closing triple, which is
            // what `ReplaceWith(""""="""")` relies on.
            while c.starts_with(b"\"\"\"\"") {
                c.bump();
            }
            c.bump_n(3);
            pop_string();
            return STRING_END;
        }
    } else if c.peek() == b'"' {
        c.bump();
        pop_string();
        return STRING_END;
    }
    if !triple && matches!(c.peek(), b'\n' | b'\r') {
        c.eat(b'\r');
        c.bump();
        pop_string();
        return STRING_BAD;
    }
    match template(c, dollars) {
        Some(b'{') => {
            c.bump_n(dollars + 1);
            // The field's expression is code: the mode stack returns to code here
            // and `lex_template_field` closes it at the brace matching this one.
            FIELDS.with(|fields| fields.borrow_mut().push(0));
            return TEMPLATE_OPEN;
        }
        Some(_) => {
            c.bump_n(dollars);
            c.eat_while(is_word_byte);
            return SIMPLE_TEMPLATE;
        }
        None => {}
    }
    // Text up to a template, the closing quotes, or a line end in a one-line
    // string. `\$` is an escaped dollar and stays text.
    let start = c.pos();
    while !c.at_end() {
        let byte = c.peek();
        if byte == b'$' && template(c, dollars).is_some() {
            break;
        }
        if triple {
            if c.starts_with(b"\"\"\"") {
                break;
            }
        } else if byte == b'"' || matches!(byte, b'\n' | b'\r') {
            break;
        }
        // A raw string has no escapes.
        if byte == b'\\' && !triple {
            c.bump_n(2);
        } else {
            c.bump();
        }
    }
    if c.pos() == start {
        // A byte the checks above did not take: consume it so every step
        // advances.
        c.bump();
    }
    STRING_TEXT
}

/// The `TEMPLATE` mode's step: ordinary code, except that the `}` matching the
/// field's own `${` closes it and a line break at its own depth is not a
/// statement end (a template holds one expression, never a statement).
pub fn lex_template_field(c: &mut Cursor) -> Kind {
    let Some(depth) = FIELDS.with(|fields| fields.borrow().last().copied()) else {
        return lex(c);
    };
    if c.at_end() {
        pop_string();
        FIELDS.with(|fields| fields.borrow_mut().pop());
        return STRING_BAD;
    }
    if depth == 0 && c.peek() == b'}' {
        c.bump();
        FIELDS.with(|fields| fields.borrow_mut().pop());
        return TEMPLATE_CLOSE;
    }
    let kind = lex(c);
    match kind {
        LPAREN | LBRACKET | LBRACE => FIELDS.with(|fields| {
            if let Some(depth) = fields.borrow_mut().last_mut() {
                *depth += 1;
            }
        }),
        RPAREN | RBRACKET | RBRACE => FIELDS.with(|fields| {
            if let Some(depth) = fields.borrow_mut().last_mut() {
                *depth = depth.saturating_sub(1);
            }
        }),
        LINE_END if depth == 0 => return WHITESPACE,
        _ => {}
    }
    kind
}

/// Decimal, hexadecimal and binary numbers with `_` separators, fractions and
/// exponents, and the `f`, `F`, `L`, `u`, `U`, `uL` and `UL` suffixes.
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
    if c.peek() == b'.' && !is_word_start(c.peek_at(1)) && c.peek_at(1) != b'.' {
        kind = FLOAT;
        c.bump();
        digits(c);
    }
    if matches!(c.peek(), b'e' | b'E') && (c.peek_at(1).is_ascii_digit() || (matches!(c.peek_at(1), b'+' | b'-') && c.peek_at(2).is_ascii_digit())) {
        kind = FLOAT;
        c.bump_n(2);
        c.eat_while(|byte| byte.is_ascii_digit() || byte == b'_');
    }
    match c.peek() {
        b'f' | b'F' => {
            c.bump();
            FLOAT
        }
        b'u' | b'U' => {
            c.bump();
            if c.peek() == b'L' {
                c.bump();
            }
            kind
        }
        b'L' => {
            c.bump();
            kind
        }
        _ => kind,
    }
}

fn operator(c: &mut Cursor) -> Kind {
    let (a, b, d) = (c.peek(), c.peek_at(1), c.peek_at(2));
    let (kind, width) = match (a, b, d) {
        (b'(', _, _) => (LPAREN, 1),
        (b')', _, _) => (RPAREN, 1),
        (b'[', _, _) => (LBRACKET, 1),
        (b']', _, _) => (RBRACKET, 1),
        (b'{', _, _) => (LBRACE, 1),
        (b'}', _, _) => (RBRACE, 1),
        (b';', _, _) => (SEMI, 1),
        (b',', _, _) => (COMMA, 1),
        (b'.', b'.', b'<') => (RANGE_UNTIL, 3),
        (b'.', b'.', _) => (RANGE, 2),
        (b'.', _, _) => (DOT, 1),
        (b'?', b'.', _) => (SAFE_CALL, 2),
        // `Any?::toString`
        (b'?', b':', b':') => (QUESTION, 1),
        (b'?', b':', _) => (ELVIS, 2),
        (b'?', _, _) => (QUESTION, 1),
        (b'!', b'!', _) => (BANG_BANG, 2),
        (b'!', b'=', b'=') => (STRICT_NE, 3),
        (b'!', b'=', _) => (NE, 2),
        (b'!', b'i', b'n') if !is_word_byte(c.peek_at(3)) => (NOT_IN, 3),
        (b'!', b'i', b's') if !is_word_byte(c.peek_at(3)) => (NOT_IS, 3),
        (b'!', _, _) => (BANG, 1),
        (b':', b':', _) => (COLONCOLON, 2),
        (b':', _, _) => (COLON, 1),
        (b'-', b'>', _) => (ARROW, 2),
        (b'=', b'=', b'=') => (STRICT_EQ, 3),
        (b'=', b'=', _) => (EQ, 2),
        (b'=', _, _) => (ASSIGN, 1),
        (b'<', b'=', _) => (LE, 2),
        (b'<', _, _) => (LT, 1),
        (b'>', b'>', _) => (GT_JOINED, 1),
        (b'>', b'=', _) => (GE, 2),
        (b'>', _, _) => (GT, 1),
        (b'@', _, _) => (AT, 1),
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
        (b'&', _, _) => (AMP, 1),
        (b'|', b'|', _) => (OROR, 2),
        (b'|', _, _) => (PIPE, 1),
        (b'^', _, _) => (CARET, 1),
        _ => {
            c.bump_char();
            return UNKNOWN;
        }
    };
    // Parenthesis depth per brace frame, for the newline rule: newlines inside
    // `{ ... }` still end statements even when the brace is inside `(...)`.
    match kind {
        LPAREN | LBRACKET => PARENS.with(|parens| {
            let mut p = parens.borrow_mut();
            if p.is_empty() {
                p.push(0);
            }
            if let Some(top) = p.last_mut() {
                *top += 1;
            }
        }),
        RPAREN | RBRACKET => PARENS.with(|parens| {
            if let Some(top) = parens.borrow_mut().last_mut() {
                *top = top.saturating_sub(1);
            }
        }),
        LBRACE => PARENS.with(|parens| parens.borrow_mut().push(0)),
        RBRACE => PARENS.with(|parens| {
            let mut p = parens.borrow_mut();
            if p.len() > 1 {
                p.pop();
            }
        }),
        _ => {}
    }
    c.bump_n(width);
    kind
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fixtures;

    const VALID: &[(&str, &str)] = &[
        ("Cache.kt", "package_header import_header import_header import_header class_declaration"),
        ("Extensions.kt", "package_header import_header function_declaration function_declaration function_declaration function_declaration function_declaration"),
        ("Main.kt", "package_header import_header import_header import_header property_declaration function_declaration function_declaration function_declaration"),
        ("Models.kt", "package_header import_header enum_class_declaration class_declaration interface_declaration typealias_declaration"),
        ("Parser.kt", "package_header class_declaration class_declaration"),
        ("Repository.kt", "package_header import_header interface_declaration class_declaration class_declaration"),
        ("Routes.kt", "package_header import_header import_header class_declaration class_declaration"),
        ("Service.kt", "package_header import_header import_header class_declaration"),
    ];

    const MALFORMED: &[(&str, &str)] = &[
        ("broken_signature.kt", "package_header class_declaration"),
        ("unclosed_brace.kt", "package_header class_declaration"),
        ("unterminated_string.kt", "package_header class_declaration"),
    ];

    #[test]
    fn kotlin_fixtures_parse_cleanly() {
        fixtures::valid("kotlin", &KOTLIN, VALID);
    }

    #[test]
    fn kotlin_malformed_fixtures_keep_the_root_and_report_inside_it() {
        fixtures::malformed("kotlin", &KOTLIN, MALFORMED);
    }

    #[test]
    /// An annotation carries no statement end: `@Service` on its own line is
    /// still the modifier of the declaration under it, and the use-site target
    /// is only a target when a colon follows the name. `[_name ":"]` took
    /// `Service` as a target and then failed on a colon that was never there,
    /// which cost every annotated declaration in the language — 6 error nodes
    /// and no class symbol for `@Service class S`.
    #[test]
    fn kotlin_annotations_parse_in_every_form() {
        let rows = [
            "class S {\n    fun read(): String = \"x\"\n}\n",
            "@Service class S {\n    fun read(): String = \"x\"\n}\n",
            "@Service\nclass S {\n    fun read(): String = \"x\"\n}\n",
            "@Service\n@JvmStatic\nclass S {\n    fun read(): String = \"x\"\n}\n",
            "@Service\n\nclass S {\n    fun read(): String = \"x\"\n}\n",
            "class S {\n    @Transactional(readOnly = true)\n    fun read(): String = \"x\"\n}\n",
            "@file:JvmName(\"X\")\nclass S\n",
            "class S {\n    @get:JvmName(\"x\")\n    val a = 1\n}\n",
            "public value class UByteArray\n@PublishedApi\ninternal constructor(val storage: ByteArray) : Collection<UByte> {\n    private class Iterator(private val array: ByteArray) {}\n}\n",
        ];
        for source in rows {
            assert!(fixtures::clean(&KOTLIN, source), "{source:?}");
        }
    }

    #[test]
    fn kotlin_lexer_infers_statement_ends() {
        let kinds = fixtures::tokens(&KOTLIN, "val a = 1\nval b = 2 + 3\n");
        assert_eq!(kinds.iter().filter(|kind| **kind == "line_end").count(), 2);
        let kinds = fixtures::tokens(&KOTLIN, "foo(\n  a,\n  b\n)\n");
        assert_eq!(kinds.iter().filter(|kind| **kind == "line_end").count(), 1);
        assert!(fixtures::clean(&KOTLIN, "fun f() = 1\n"));
        assert!(!fixtures::clean(&KOTLIN, "fun f( { }\n"));
    }

    /// How many statements the lines are: a break ends one only where the line
    /// is complete and the next one cannot go on from it.
    #[test]
    fn a_line_break_ends_a_complete_statement_only() {
        let rows = [
            ("a\n-b", 2),
            ("a {}\n-b {}", 2),
            ("a\n!b", 2),
            ("a\n++b", 2),
            ("a\n// why\n.b()", 1),
            ("a\n/* why */ ?: b", 1),
            ("a\nas B", 1),
            ("a\n&& b", 1),
            ("a or\nb", 1),
            ("a!!\nb", 2),
            ("Number::class\nb", 2),
            ("a to b\nc", 2),
        ];
        for (body, statements) in rows {
            let source = format!("fun f() {{\n{body}\n}}\n");
            assert!(fixtures::clean(&KOTLIN, &source), "{source:?}");
            // The last statement ends with its block, the function with a break.
            let ends = fixtures::tokens(&KOTLIN, &source).iter().filter(|kind| **kind == "line_end").count();
            assert_eq!(ends, statements, "{source:?}");
        }
    }

    #[test]
    fn declarations_parse_in_every_form() {
        let rows = [
            "class A {\n    constructor(a: Int) :\n        this(a, 1)\n}\n",
            "class A internal constructor\n(val out: Int)\n",
            "class V {\n    companion {\n        fun of(x: Int) = V(x)\n    }\n}\n",
            "companion fun V.mark() = 1\n",
            "class C {\n    val items: List<R>\n        field = ArrayList()\n}\n",
            "class C {\n    val e: Env\n        get() = key?.let { it as Env } ?: other\n}\n",
            "fun <T, E> get(point: E): List<T>\n    where T : Any, E : P<T> = f()\n",
            "fun send(out: Writer, suspend: Int) = 1\n",
            "typealias H = suspend context(A, B)\n    Route.() -> Unit\n",
            "val f: @Composable () -> Unit = {}\n",
            "val l = object : Logger by Factory.get(\"x\") {}\n",
            "context(log: Logger) fun f() = 1\n",
            "#!/usr/bin/env kotlin\nval a = 1\n",
        ];
        for source in rows {
            assert!(fixtures::clean(&KOTLIN, source), "{source:?}");
        }
    }

    #[test]
    fn statements_and_expressions_parse_in_every_form() {
        let rows = [
            "for (n in names)\n    use(n)",
            "while (more())\n    ++count",
            "while (more());",
            "for ((a, b: Int) in pairs) use(a)",
            "@Suppress(\"X\")\nfor (n in names) use(n)",
            "(val name, val size = length) = file",
            "val [a, b] = pair",
            "val x = look(n) ?: continue",
            "val y = f(x) ?: break",
            "if (a) b\n;else c",
            "if (c !is Base) wrap(c)\nelse (this as F<T, Any?>).invoke(c)",
            "when (@A val x = f()) {\n    is A if x.ok -> 1\n    B, C,\n        -> 2\n    else -> 3\n}",
            "try {} catch (@A e: E) {} finally {}",
            "flow.catch { }",
            "super<Base>.run()",
            "dsl.(extension.block)()",
            "check(List<*>::size, Any?::toString, Array<Any?>::class)",
            "run(suspend { 1 })",
        ];
        for body in rows {
            let source = format!("fun f() {{\n{body}\n}}\n");
            assert!(fixtures::clean(&KOTLIN, &source), "{source:?}");
        }
    }

    /// `$$"…"`: two dollars start a template and one is text. A raw string has
    /// no escapes, and may end in quotes of its own.
    #[test]
    fn a_string_says_what_starts_a_template_in_it() {
        let count = |source: &str, kind: &str| fixtures::tokens(&KOTLIN, source).iter().filter(|name| **name == kind).count();
        assert_eq!(count("$$\"\"\"{\"$ref\": $$name}\"\"\"\n", "template_name"), 1);
        assert_eq!(count("$$\"$${a.b} ${c}\"\n", "template_open"), 1);
        assert_eq!(count("\"$5 and $a\"\n", "template_name"), 1);
        assert!(fixtures::clean(&KOTLIN, "val a = \"\"\"C:\\dir\\\"\"\"\nval b = 1\n"));
        assert!(fixtures::clean(&KOTLIN, "val a = \"\"\"src=\"x\"\"\"\"\nval b = 1\n"));
    }

    /// The bytes of each template field, as the tokens the string mode split
    /// them into. A field that is code again is `template_open`, the expression
    /// tokens, then `template_close`.
    #[test]
    fn a_string_template_is_a_tree_with_fields_as_code() {
        let kinds = fixtures::tokens(&KOTLIN, "\"n=${items.size}\"\n");
        assert_eq!(
            kinds,
            [
                "string_start",
                "string_text",
                "template_open",
                "identifier",
                ".",
                "identifier",
                "template_close",
                "string_end",
                "line_end"
            ],
            "a field's bytes are code, not string text"
        );
        let kinds = fixtures::tokens(&KOTLIN, "\"$name and ${f(x)}\"\n");
        assert_eq!(
            kinds,
            [
                "string_start",
                "template_name",
                "string_text",
                "template_open",
                "identifier",
                "(",
                "identifier",
                ")",
                "template_close",
                "string_end",
                "line_end"
            ]
        );
    }

    /// A call written in a template is an ordinary call node with its own span,
    /// so the grammar sees through the interpolation.
    #[test]
    fn a_template_field_holds_a_call_node() {
        let src = "val s = \"x${f(a, 1)}y\"\n";
        let mut workspace = crate::deep::Workspace::default();
        workspace.parse(src.as_bytes(), &KOTLIN, &crate::deep::Budget::default()).unwrap();
        let dump = workspace.tree.sexp(&KOTLIN, true);
        assert!(dump.contains("(interpolation"), "{dump}");
        assert!(dump.contains("(call_expression"), "{dump}");
        let f = src.find("f(a, 1)").unwrap() as u32;
        let nodes = &workspace.tree.nodes;
        let call = (0..nodes.len())
            .find(|&index| KOTLIN.name(nodes[index].kind) == "call_expression")
            .unwrap_or_else(|| panic!("no call node in {dump}"));
        assert_eq!((nodes[call].start, nodes[call].end), (f, f + 7), "the call's span is its own bytes:\n{dump}");
    }

    /// A raw string spans lines and still splits its templates.
    #[test]
    fn a_raw_string_spans_lines_and_keeps_its_fields() {
        let src = "fun f(t: String) = \"\"\"\n|$t\n\"\"\".trimMargin()\n";
        assert!(fixtures::clean(&KOTLIN, src));
        let kinds = fixtures::tokens(&KOTLIN, src);
        assert!(kinds.iter().any(|kind| *kind == "template_name"), "{kinds:?}");
    }

    /// An `if` expression or statement may break the line before its branch.
    #[test]
    fn if_statement_allows_line_break_before_branch() {
        let src = "class C {\n    fun writeReplace(): Any =\n        if (isReadOnly)\n            SerializedCollection(this)\n        else\n            throw Exception()\n}\n";
        assert!(fixtures::clean(&KOTLIN, src));
    }

    /// Unsigned long integer literals (`uL` / `UL`) are a single number token.
    #[test]
    fn unsigned_long_literals_parse_cleanly() {
        let src = "class C {\n    private val Uuid.isIetfVariant: Boolean\n        get() = toULongs { _, leastSignificantBits -> (leastSignificantBits shr 62) == 2uL }\n    private val mask = 0xFuL + 10UL\n}\n";
        assert!(fixtures::clean(&KOTLIN, src));
    }

    /// Top-level control statements in `.kts` build scripts parse cleanly.
    #[test]
    fn script_top_level_control_statements_parse_cleanly() {
        let src = "if (enabled) {\n    project(\":a\").projectDir = File(\"$rootDir/a\")\n}\nfor (x in list) {\n    include(x)\n}\n";
        assert!(fixtures::clean(&KOTLIN, src));
    }

    /// Malformed and truncated input must give a tree with the error inside it,
    /// never a panic and never a hang: every prefix of every corpus file at a
    /// character boundary is parsed here.
    #[test]
    fn every_prefix_of_a_corpus_file_still_builds_its_tree() {
        let dir = fixtures::fixtures().join("kotlin_corpus");
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in &names {
            let src = std::fs::read_to_string(dir.join(name)).unwrap();
            let cuts: Vec<usize> = src.char_indices().map(|(at, _)| at).filter(|at| at % 5 == 0).chain(std::iter::once(src.len())).collect();
            for at in cuts {
                let head = &src[..at];
                let mut workspace = crate::deep::Workspace::default();
                let outcome = workspace.parse(head.as_bytes(), &KOTLIN, &crate::deep::Budget::default()).unwrap_or_else(|_| panic!("{name} at {at}: too large"));
                assert!(outcome.complete(), "{name} at {at}: a truncated file must still finish");
                assert_eq!(KOTLIN.name(workspace.tree.root().kind), "kotlin_file", "{name} at {at}: the root must survive");
            }
        }
    }

    /// Real files, not the eight hand-written fixtures: every one in
    /// `fixtures/kotlin_corpus` must parse with no error node. The count is the
    /// measurement the report quotes.
    #[test]
    fn kotlin_corpus_is_clean() {
        let dir = fixtures::fixtures().join("kotlin_corpus");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|error| panic!("{dir:?}: {error}"))
            .filter(|entry| entry.as_ref().map(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false)).unwrap_or(false))
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert!(names.len() >= 8, "the corpus is at least eight realistic files, not {}", names.len());
        let mut dirty = Vec::new();
        for name in &names {
            let src = std::fs::read(dir.join(name)).unwrap();
            let src = std::str::from_utf8(&src).unwrap();
            if !fixtures::clean(&KOTLIN, src) {
                dirty.push(name.clone());
            }
        }
        println!("kotlin_corpus: {}/{} clean", names.len() - dirty.len(), names.len());
        if !dirty.is_empty() {
            let mut text = String::new();
            for name in &dirty {
                let src = std::fs::read(dir.join(name)).unwrap();
                let src = std::str::from_utf8(&src).unwrap();
                let mut workspace = crate::deep::Workspace::default();
                workspace.parse(src.as_bytes(), &KOTLIN, &crate::deep::Budget::default()).unwrap();
                text.push_str(&format!("\n{dname}:{dump}\n", dname = name, dump = workspace.tree.sexp(&KOTLIN, true)));
            }
            panic!("{} of {} corpus files are not clean:\n{}", dirty.len(), names.len(), text);
        }
    }

}
