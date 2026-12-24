//! Julia: modules, functions, types, control flow and macros, with the
//! precedence table of Julia's own parser.
//!
//! `julia_tokens` decides what each token is where it stands: whether a line
//! break ends a statement, a space separates two arguments of a macro, an `end`
//! is an index. The lexer-side reader cuts with the same file, and the grammar
//! is left with no choice that depends on a blank.
//!
//! Shapes worth knowing:
//!
//! - **Everything is an expression**, as Julia has it: `x = if a b else c end`,
//!   `@inline function f() end`.
//! - **A short definition is an `assignment`** whose left side is a call:
//!   `f(x) = x + 1`.
//! - **A signature is an expression**: a call, with the `::` and the `where`
//!   around it.
//! - **The items of a bracket are flat**: elements, separators and the clauses
//!   of a comprehension are siblings.
//! - **A missing separator between two statements is accepted**: `if a b end`.

use std::cell::RefCell;

use super::julia_operators::Level;
use super::julia_tokens::{Bracket, Class, Cutter};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { JULIA {
    name = "julia";
    lex = lex_julia;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        CURLY_OPEN = "curly_open" open curlies,
        CURLY_CLOSE = "curly_close" close curlies,
        FIELD_OPEN = "$(" open fields,
        FIELD_CLOSE = "field_close" close fields,

        NEWLINE = "newline",
        /// The space between two elements of an array.
        SPACE = "space",
        /// The space before an argument of a macro.
        ARGUMENT = "argument_space",
        COMMA = ",",
        BARE_COMMA = "bare_comma",
        LAST_COMMA = "last_comma",
        SEMI = ";",
        DOT = ".",
        DOTS = "import_dots",

        ASSIGN = "assignment_operator",
        PAIR = "=>",
        ARROW = "arrow_operator",
        OR = "||",
        AND = "&&",
        COMPARE = "comparison_operator",
        PIPE = "|>",
        COLON = ":",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        RATIONAL = "//",
        SHIFT = "shift_operator",
        POWER = "^",
        PREFIX = "prefix_operator",
        TYPED = "::",
        LAMBDA = "->",
        SPLAT = "...",
        ADJOINT = "'",
        QUESTION = "?",
        OTHERWISE = "ternary_colon",
        QUOTE = "quote_colon",
        DOLLAR = "$",

        IDENT = "identifier",
        MACRO_NAME = "macro_name",
        SYMBOL = "symbol",
        CONSTANT = "constant",
        NUMBER = "number",
        COEFFICIENT = "coefficient",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        STRING_OPEN = "string_open",
        STRING_TEXT = "string_text",
        STRING_NAME = "string_name",
        STRING_CLOSE = "string_close",

        KW_MODULE = "module",
        KW_FUNCTION = "function",
        KW_STRUCT = "struct",
        KW_MUTABLE = "mutable",
        KW_ABSTRACT = "abstract",
        KW_PRIMITIVE = "primitive",
        KW_TYPE = "type",
        KW_TYPE_GROUP = "typegroup",
        KW_END = "end",
        KW_IF = "if",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_OUTER = "outer",
        KW_WHILE = "while",
        KW_BEGIN = "begin",
        KW_QUOTE = "quote",
        KW_LET = "let",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_RETURN = "return",
        KW_BREAK = "break",
        KW_CONTINUE = "continue",
        KW_USING = "using",
        KW_IMPORT = "import",
        KW_AS = "as",
        KW_EXPORT = "export",
        KW_CONST = "const",
        KW_GLOBAL = "global",
        KW_LOCAL = "local",
        KW_MACRO = "macro",
        KW_DO = "do",
        KW_WHERE = "where",
        EACH = "each",
        ONLY = "only",
    }

    program: _line*,
    _line: NEWLINE | ";" | _statement,
    _statement: &_definition_word _definition | expression_statement,
    _definition_word:
        "module"
        | "function"
        | "macro"
        | "mutable"
        | "struct"
        | "abstract"
        | "primitive"
        | "typegroup"
        | "using"
        | "import"
        | "export"
        | "const",
    expression_statement: _expression,

    _definition:
        module_definition
        | function_definition
        | macro_definition
        | struct_definition
        | abstract_type
        | primitive_type
        | type_group
        | using_statement
        | import_statement
        | export_statement
        | const_declaration,

    module_definition: "module" _expression _line* "end",
    function_definition: "function" _expression _line* "end",
    macro_definition: "macro" _expression _line* "end",
    struct_definition: ["mutable"] "struct" _expression _line* "end",
    abstract_type: "abstract" "type" _expression _line* "end",
    primitive_type: "primitive" "type" _expression _line* "end",
    type_group: "typegroup" _line* "end",
    const_declaration: "const" _expression,

    using_statement: "using" _import_list,
    import_statement: "import" _import_list,
    export_statement: "export" _import_list,
    _import_list: import_path ((BARE_COMMA | ":") import_path)*,
    import_path: [DOTS] _import_name ("." _field)* ["as" IDENT],
    _import_name: IDENT | macro_call | interpolation | group,

    if_expression: "if" _expression _line* elseif_clause* [else_clause] "end",
    elseif_clause: "elseif" _expression _line*,
    else_clause: "else" _line*,
    for_expression: "for" ["outer"] iteration (BARE_COMMA iteration)* _line* "end",
    while_expression: "while" _expression _line* "end",
    iteration: _expression@pair [ASSIGN _expression@pair],
    let_expression: "let" [binding (BARE_COMMA binding)*] _line* "end",
    binding: _expression@pair [ASSIGN _value],
    begin_block: "begin" _line* "end",
    quote_block: "quote" _line* "end",
    try_expression: "try" _line* [catch_clause] [else_clause] [finally_clause] "end",
    catch_clause: "catch" [IDENT] _line*,
    finally_clause: "finally" _line*,
    do_block: "do" [_expression] _line* "end",

    return_expression: "return" [_expression],
    declaration: ("global" | "local") _expression,

    _expression: precedence _primary {
        right ASSIGN => assignment,
        left BARE_COMMA => tuple,
        postfix LAST_COMMA => tuple,
        postfix "..." => splat_expression,
        pair: right "=>" => binary,
        postfix ternary_branches => ternary,
        right ARROW => binary,
        right "||" => binary,
        right "&&" => binary,
        compare: left COMPARE => binary,
        left "|>" => pipe_expression,
        left ":" => binary,
        left PLUS => binary,
        left TIMES => binary,
        left "//" => binary,
        left SHIFT => binary,
        prefix PREFIX => unary,
        prefix COEFFICIENT => product,
        right "^" => binary,
        postfix "where" _expression@compare => where_expression,
        postfix "->" _value => arrow_function,
        left "::" => type_assertion,
        prefix "::" => type_only,
        postfix "." _field => member,
        postfix call_arguments => call,
        postfix index_arguments => index,
        postfix type_arguments => parameterized_type,
        postfix do_block => do_call,
        postfix "'" => transpose,
    },

    /// What may assign and is never a tuple without parentheses.
    _value: _expression@pair [ASSIGN _expression],
    ternary_branches: "?" _expression OTHERWISE _value,

    _field: IDENT | SYMBOL | STRING | macro_call | quoted | interpolation | call_arguments,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _elements INDEX_CLOSE,
    type_arguments: CURLY_OPEN _items CURLY_CLOSE,
    group: "(" _items ")",
    array: "[" _elements "]",
    braces: "{" _items "}",
    _items: (_item | "," | ";")*,
    _elements: (_item | "," | ";" | SPACE | NEWLINE)*,
    _item: _expression | for_clause | if_clause,
    for_clause: EACH ["outer"] iteration ("," iteration)*,
    if_clause: ONLY _expression,

    macro_call: MACRO_NAME (ARGUMENT _expression)*,
    quoted: QUOTE _primary,
    interpolation: "$" _primary,

    interpolated_string: STRING_OPEN (STRING_TEXT | STRING_NAME | string_field)* STRING_CLOSE,
    string_field: FIELD_OPEN _items FIELD_CLOSE,

    _primary:
        IDENT
        | SYMBOL
        | CONSTANT
        | NUMBER
        | STRING
        | interpolated_string
        | macro_call
        | quoted
        | interpolation
        | group
        | array
        | braces
        | if_expression
        | for_expression
        | while_expression
        | let_expression
        | begin_block
        | quote_block
        | try_expression
        | return_expression
        | declaration
        | _definition
        | "break"
        | "continue",
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_julia(c: &mut Cursor) -> Kind {
    let (class, end) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if c.pos() == 0 {
            *cutter = Cutter::default();
        }
        cutter.next(c.source(), c.pos())
    });
    let text = &c.source()[c.pos()..end];
    c.bump_n(end - c.pos());
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Newline => NEWLINE,
        Class::Space => SPACE,
        Class::Argument => ARGUMENT,
        Class::Name => IDENT,
        Class::MacroName => MACRO_NAME,
        Class::Symbol => SYMBOL,
        Class::Constant => CONSTANT,
        Class::Number => NUMBER,
        Class::Coefficient => COEFFICIENT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Clause if text == b"for" => EACH,
        Class::Clause => ONLY,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::BareComma => BARE_COMMA,
        Class::LastComma => LAST_COMMA,
        Class::Semicolon => SEMI,
        Class::Dot => DOT,
        Class::Dots => DOTS,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Typed => TYPED,
        Class::Where => KW_WHERE,
        Class::Lambda => LAMBDA,
        Class::Splat => SPLAT,
        Class::Adjoint => ADJOINT,
        Class::Question => QUESTION,
        Class::Otherwise => OTHERWISE,
        Class::Quote => QUOTE,
        Class::Dollar => DOLLAR,
        Class::StringOpen => STRING_OPEN,
        Class::StringText => STRING_TEXT,
        Class::StringName => STRING_NAME,
        Class::StringClose => STRING_CLOSE,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Array => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Brace => (LBRACE, RBRACE),
        Bracket::Curly => (CURLY_OPEN, CURLY_CLOSE),
        Bracket::Field => (FIELD_OPEN, FIELD_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Assign => ASSIGN,
        Level::Pair => PAIR,
        Level::Arrow => ARROW,
        Level::Or => OR,
        Level::And => AND,
        Level::Compare => COMPARE,
        Level::Pipe => PIPE,
        Level::Colon => COLON,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Rational => RATIONAL,
        Level::Shift => SHIFT,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" | b"baremodule" => KW_MODULE,
        b"function" => KW_FUNCTION,
        b"struct" => KW_STRUCT,
        b"mutable" => KW_MUTABLE,
        b"abstract" => KW_ABSTRACT,
        b"primitive" => KW_PRIMITIVE,
        b"type" => KW_TYPE,
        b"typegroup" => KW_TYPE_GROUP,
        b"end" => KW_END,
        b"if" => KW_IF,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"for" => KW_FOR,
        b"outer" => KW_OUTER,
        b"while" => KW_WHILE,
        b"begin" => KW_BEGIN,
        b"quote" => KW_QUOTE,
        b"let" => KW_LET,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"return" => KW_RETURN,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"using" => KW_USING,
        b"import" => KW_IMPORT,
        b"as" => KW_AS,
        b"export" | b"public" => KW_EXPORT,
        b"const" => KW_CONST,
        b"global" => KW_GLOBAL,
        b"local" => KW_LOCAL,
        b"macro" => KW_MACRO,
        _ => KW_DO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::syntax::ERROR;
    use crate::deep::{Budget, Workspace};

    fn errors(src: &str) -> usize {
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &JULIA, &Budget::default()).unwrap_or_else(|_| panic!("julia: input too large"));
        workspace.tree.nodes.iter().filter(|node| node.kind == ERROR).count()
    }

    #[test]
    fn julia_statements_parse_cleanly() {
        for src in [
            "x = 1:10\ny = a:b:c\ns = :sym\nd = Dict(:a => 1)\n",
            "f(x::T; k=1, rest...)::Int where {T<:Real} = 2x + k\n",
            "Base.:+(a::P, b::P) = P(a.x + b.x)\n(==)(a, b) = a === b\n(p::P)(x) = p.f(x)\n",
            "@inline function f(x) x end\n@assert x == 1 \"bad\"\nBase.@time run(x)\n",
            "map(xs) do x, y\n  x\nend\nopen(p) do io; read(io) end\n",
            "import ..A: b as c, @d, +, =>\ntypegroup\n  struct A end\nend\nusing Base.C, D\nimport Base:\n  a,\n  b\nexport f, @g\n",
            "v = [a -b; c d]\nw = [f(x) for x in xs, y = 1:2 if x > y]\nz = x[end-1, :]\n",
            "a, (b, c) = x ? y : z\nd, = f()\nfor (i, j) in p, k = 1:2 end\n",
            "try\n  f()\ncatch e\n  g(e)\nelse\n  h()\nfinally\n  k()\nend\n",
            "mutable struct A{T} <: B{T}\n  const x::T\n  A(x) = new{typeof(x)}(x)\nend\nabstract type S <: T end\n",
            "s = \"a $b $(f(\"c\")) d\"\nq = :($a + $(b...))\nr = quote\n  $x = 1\nend\n",
            "let x = 1, y\n  x\nend\nif a b elseif c d else e end\nx || return y\nA' * b'\n",
        ] {
            assert_eq!(errors(src), 0, "{src}");
        }
    }
}
