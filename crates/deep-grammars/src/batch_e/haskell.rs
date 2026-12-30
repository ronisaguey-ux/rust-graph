//! Haskell: modules, declarations, equations with guards and `where`, and the
//! expressions, patterns and types in them.
//!
//! `haskell_tokens` decides what each token is where it stands, and where the
//! blocks that columns make open and close, also those that end before a token
//! they cannot go on with. The lexer-side reader cuts with the same file, and
//! the grammar is left with no choice that depends on a column.
//!
//! Shapes worth knowing:
//!
//! - **An expression is flat**: values and operators are siblings. A program
//!   declares how tightly its operators hold, often in another module, so no
//!   tree that this file alone gives is the right one. A call is two values
//!   next to each other.
//! - **A pattern is an expression**, as it is for the compiler, which finds out
//!   at the `<-`, the `->` or the `=` after it.
//! - **An equation is every line that is no other declaration**: a signature, a
//!   clause of a function, a value, a splice.
//! - **The items of a bracket are flat** as well, with what separates them.

use std::cell::RefCell;

use super::haskell_tokens::{Bracket, Class, Cutter};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { HASKELL {
    name = "haskell";
    lex = lex_haskell;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        LBRACE = "{" open records,
        RBRACE = "}" close records,
        QUOTE_OPEN = "[|" open quotes,
        QUOTE_CLOSE = "|]" close quotes,
        /// The columns that open and close a block, or the braces.
        INDENT = "indent" open blocks,
        DEDENT = "dedent" close blocks,

        SEMI = ";",
        COMMA = ",",
        ASSIGN = "=",
        BAR = "|",
        ARROW = "->",
        LARROW = "<-",
        FATARROW = "=>",
        COLONS = "::",
        BACKSLASH = "\\",
        DOTS = "..",
        AS = "@",
        TYPE_AT = "type_at",

        OPERATOR = "operator",
        PREFIX = "prefix_operator",
        NAME = "variable",
        CONSTRUCTOR = "constructor",
        CONSTANT = "constant",
        BAD_LITERAL = "bad_literal" bad,

        KW_MODULE = "module",
        KW_IMPORT = "import",
        KW_SAFE = "safe",
        KW_QUALIFIED = "qualified",
        KW_AS = "as",
        KW_HIDING = "hiding",
        KW_DATA = "data",
        KW_NEWTYPE = "newtype",
        KW_TYPE = "type",
        KW_CLASS = "class",
        KW_INSTANCE = "instance",
        KW_DERIVING = "deriving",
        KW_DEFAULT = "default",
        KW_FOREIGN = "foreign",
        KW_PATTERN = "pattern",
        KW_INFIX = "infix",
        KW_FORALL = "forall",
        KW_WHERE = "where",
        KW_LET = "let",
        KW_IN = "in",
        KW_DO = "do",
        KW_CASE = "case",
        /// The word after the `\` of `\case`.
        KW_CASES = "cases",
        KW_OF = "of",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_PROC = "proc",
    }

    module: _lines,
    _lines: [_line] (";" [_line])*,
    _line:
        module_header
        | import_declaration
        | data_declaration
        | newtype_declaration
        | type_declaration
        | class_declaration
        | instance_declaration
        | deriving_declaration
        | default_declaration
        | foreign_declaration
        | pattern_declaration
        | fixity_declaration
        | equation,
    declarations: INDENT _lines DEDENT,

    module_header: "module" [CONSTRUCTOR] [group] ["where" [declarations]],
    /// The branches of an `#if` can place an alternate import list or a `module` header's `() where` after an `import`.
    import_declaration: "import" ("safe" | "qualified" | "as" | "hiding" | CONSTRUCTOR | CONSTANT | NAME)* group* [where_clause],

    data_declaration: "data" ["instance"] [type] [_constructors] [where_clause] deriving_clause*,
    newtype_declaration: "newtype" ["instance"] [type] [_constructors] [where_clause] deriving_clause*,
    _constructors: "=" data_constructor ("|" data_constructor)*,
    data_constructor: _type_piece+,
    deriving_clause: "deriving" ("newtype" | "instance" | type)*,
    deriving_declaration: "deriving" ("newtype" | "instance" | type)*,
    type_declaration: "type" ["instance" | "data"] [type] ["=" type ("|" type)*] [where_clause] deriving_clause*,
    class_declaration: "class" [type] [dependencies] [where_clause],
    dependencies: "|" (type | ",")*,
    instance_declaration: "instance" [type] [where_clause],
    default_declaration: "default" expression [type_annotation] [assigned],
    foreign_declaration: "foreign" ["import"] (NAME | CONSTANT)* [type_annotation],
    pattern_declaration: "pattern" expression ("," expression)* [type_annotation] [assigned | matched] [where_clause],
    fixity_declaration: "infix" (CONSTANT | OPERATOR | NAME | "," | "->" | "type" | "data")*,

    /// The branches of an `#if` can give it more than one right side.
    equation: expression ("," expression)* [type_annotation] (assigned | guarded)* [where_clause],
    assigned: "=" _typed,
    matched: "<-" _typed,
    reached: "->" _typed,
    guarded: "|" statement ("," statement)* ("=" | "->") _typed,
    where_clause: "where" [declarations],

    statements: INDENT [statement] (";" [statement])* DEDENT,
    statement: _typed [matched],
    alternatives: INDENT [alternative] (";" [alternative])* DEDENT,
    alternative: _typed [reached | guarded+] [where_clause],
    guards: INDENT (guarded | ";")* DEDENT,

    _typed: expression [type_annotation],
    type_annotation: "::" type,

    /// Values and what stands between them, with no level to it.
    expression: _piece+,
    _piece:
        NAME
        | CONSTRUCTOR
        | CONSTANT
        | OPERATOR
        | PREFIX
        | "@"
        | TYPE_AT
        | group
        | list
        | record
        | quote
        | lambda_expression
        | arrow_procedure
        | let_expression
        | if_expression
        | case_expression
        | do_expression,

    lambda_expression: "\\" ("cases" [alternatives] | [expression] "->" _typed),
    arrow_procedure: "proc" expression "->" _typed,
    /// Without an `in` it is a line of a `do`, or stands in a guard.
    let_expression: "let" [declarations] ["in" _typed],
    if_expression: "if" (guards | _typed _then _typed _else _typed),
    _then: "then" | ";" "then",
    _else: "else" | ";" "else",
    case_expression: "case" _typed "of" [alternatives],
    do_expression: "do" [statements],

    group: "(" _items ")",
    list: "[" _items "]",
    quote: "[|" (_item | declarations)* "|]",
    record: "{" _items "}",
    _items: _item*,
    _item:
        expression
        | type_annotation
        | ","
        | "|"
        | ".."
        | "="
        | "->"
        | "=>"
        | "<-"
        | ";"
        | "forall"
        | "module"
        | "type"
        | "data"
        | "pattern",

    type: _type_piece+,
    _type_piece:
        NAME
        | CONSTRUCTOR
        | CONSTANT
        | OPERATOR
        | PREFIX
        | "@"
        | TYPE_AT
        | "->"
        | "=>"
        | "::"
        | "forall"
        | group
        | list
        | record,
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

/// One token at the cursor.
pub fn lex_haskell(c: &mut Cursor) -> Kind {
    let (class, end, owes) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if c.pos() == 0 {
            *cutter = Cutter::default();
        }
        let (class, end) = cutter.next(c.source(), c.pos());
        (class, end, cutter.owes())
    });
    let text = &c.source()[c.pos()..end];
    let lambda = c.previous() == BACKSLASH;
    c.bump_n(end - c.pos());
    c.owe(owes);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Semicolon => SEMI,
        Class::Name => NAME,
        Class::Constructor => CONSTRUCTOR,
        Class::Constant => CONSTANT,
        Class::Broken => BAD_LITERAL,
        Class::Keyword if lambda && text.starts_with(b"case") => KW_CASES,
        Class::Keyword => keyword(text),
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Operator => OPERATOR,
        Class::Prefix => PREFIX,
        Class::TypeAt => TYPE_AT,
        Class::As => AS,
        Class::Comma => COMMA,
        Class::Equals => ASSIGN,
        Class::Bar => BAR,
        Class::Arrow => ARROW,
        Class::LeftArrow => LARROW,
        Class::DoubleArrow => FATARROW,
        Class::Colons => COLONS,
        Class::Lambda => BACKSLASH,
        Class::Dots => DOTS,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Record => (LBRACE, RBRACE),
        Bracket::Quote => (QUOTE_OPEN, QUOTE_CLOSE),
        Bracket::Block => (INDENT, DEDENT),
    }
}

/// `M.do` is a `do` as well.
fn keyword(text: &[u8]) -> Kind {
    match text {
        b"module" => KW_MODULE,
        b"import" => KW_IMPORT,
        b"safe" => KW_SAFE,
        b"qualified" => KW_QUALIFIED,
        b"as" => KW_AS,
        b"hiding" => KW_HIDING,
        b"data" => KW_DATA,
        b"newtype" => KW_NEWTYPE,
        b"type" => KW_TYPE,
        b"class" => KW_CLASS,
        b"instance" => KW_INSTANCE,
        b"deriving" => KW_DERIVING,
        b"default" => KW_DEFAULT,
        b"foreign" => KW_FOREIGN,
        b"pattern" => KW_PATTERN,
        b"infix" | b"infixl" | b"infixr" => KW_INFIX,
        b"where" => KW_WHERE,
        b"let" => KW_LET,
        b"in" => KW_IN,
        b"case" => KW_CASE,
        b"of" => KW_OF,
        b"if" => KW_IF,
        b"then" => KW_THEN,
        b"else" => KW_ELSE,
        b"proc" => KW_PROC,
        b"forall" | b"\xe2\x88\x80" => KW_FORALL,
        _ => KW_DO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::syntax::ERROR;
    use crate::deep::{Budget, Workspace};

    fn assert_reads(src: &str) {
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &HASKELL, &Budget::default()).unwrap_or_else(|_| panic!("haskell: input too large"));
        let errors = workspace.tree.nodes.iter().filter(|node| node.kind == ERROR).count();
        assert_eq!(errors, 0, "error nodes in {src:?}");
    }

    #[test]
    fn items_of_imports_and_exports() {
        assert_reads("module A\n  ( Foldable1(..)\n  , (&&)\n  , not, module B, type (+), pattern P\n  ) where\n\nimport Data.S (Dual (..), (<>), not)\n");
        assert_reads("import safe qualified \"base\" Data.Map as M hiding (map)\nimport Data.Map qualified as M\n");
    }

    #[test]
    fn a_block_ends_before_what_it_cannot_go_on_with() {
        for src in [
            "f = let x = 1; y = 2 in x\n",
            "f = (case x of A -> 1, let y = 2 in y)\n",
            "f = [y | x <- xs, let y = g x, y > 1]\n",
            "f x | let y = g x, y > 1 = y\n    | let z = 1 = z\n",
            "f x = case x of\n  Just a | let b = a -> b\n  _ | a, b -> c\n",
            "f = if do a then do b else do c\n",
            "f = do\n  a\n  <|> b\n",
            "f = do\n  a\n  where a = 1\n",
            "f = do\n  if a\n  then b\n  else c\n  d\n",
            "f = g $ \\x -> do\n  a\n where\n  a = 1\n",
        ] {
            assert_reads(src);
        }
    }

    #[test]
    fn braces_and_guards_open_blocks_too() {
        assert_reads("module Main where {\nimport A;\nf = do { a; b <- c; let { d = 1 }; e }\n}\n");
        assert_reads("f x = if | x > 1 -> a\n         | b, c -> d\n");
        assert_reads("f = \\case\n  A -> 1\n  B -> 2\n");
    }

    #[test]
    fn a_literate_file_is_read_for_its_code() {
        assert_reads("Some text, isn't it (\n\n\\begin{code}\nmodule A where\nf = 1\n\\end{code}\nmore )\n\\begin{code}\ng = 2\n\\end{code}\n");
        assert_reads("Some text (\n\n> module A where\n> f = do\n>   a\n>   b\n\nmore )\n");
    }
}
