//! Elixir: modules, `def`/`defp`/`defmacro`, the `do ... end` blocks, and
//! expressions over calls, atoms and the pipe operator.
//!
//! A statement ends where the next token cannot continue the expression, so the
//! newline is whitespace and a module body is a plain statement list. Blocks
//! (`defmodule`, `def`, `if`, `case`, `fn`) end with `end`.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **No `x[i]` subscript.** Elixir has none (access is `Access.get/2` or a
//!   map's `.key`), and leaving `[` out of the postfix set is what lets one
//!   `case` clause end where the next clause's pattern begins.
//! - **Sigils** (`~r/.../`, `~s{...}`) are not modelled: a `~` is an operator.
//! - **`|>` is left-associative here** as Elixir has it; a pipe chain is a
//!   left-deep `pipe` tree rather than a list of stages.
//! - **The one-line `def f(x), do: expr` form is not modelled**; a definition's
//!   body is a `do ... end` block.
//! - **A `case`/`fn` clause body is one expression.** The clause head cannot be
//!   told from the next clause's head without a line terminator the DSL does
//!   not have, so `-> a` is one expression; a clause with several statements
//!   is not modelled.
//! - **Guards (`when`)** after a definition head and in `case` clauses are
//!   modelled as an optional expression, not a guard node.
//! - **`fn ... -> ... end`** takes `->`-clauses only, with no guard.
//! - **Structs (`%Name{}`)** are a map with a leading `%` atom, not a struct
//!   node.
//! - **A keyword list** (`[a: 1]`) is a call-free pair through the `pair` row.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { ELIXIR {
    name = "elixir";
    lex = lex_elixir;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        COLON = ":",
        COLONCOLON = "::",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        IDENTICAL = "===",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        CONCAT = "<>",
        /// `<<` and `>>`: a bitstring's delimiters, distinct from `<` and `>` so
        /// the closing pair is not read as two comparison operators.
        LSHIFT = "<<",
        RSHIFT = ">>",
        FATARROW = "=>",
        MATCH_OP = "=~",
        LIST_CONCAT = "++",
        LIST_SUB = "--",
        ARROW = "->",
        /// `<-`: a `with` clause or a `for` generator.
        ARROW_LEFT = "<-",
        PIPE = "|>",
        PIPE_SEP = "|",
        AND = "&&",
        OR = "||",
        BANG = "!",
        QUESTION = "?",
        AT = "@",
        AMP = "&",
        CARET = "^",
        PERCENT = "%",
        BACKSLASH = "\\\\",
        ATOM = "atom",
        NAME = "identifier",
        /// `name:` — the key of a keyword list or a map, colon included.
        KEYWORD_KEY = "keyword_key",
        VARIABLE = "variable",
        NUMBER = "number",
        STRING = "string",
        /// `~r/.../i`, `~S"""..."""`: the sigil letter, its delimited body and
        /// the modifiers, read as one literal.
        SIGIL = "sigil",
        BAD_STRING = "bad_string" bad,

        KW_DEFMODULE = "defmodule",
        KW_DEF = "def",
        KW_DEFP = "defp",
        KW_DEFMACRO = "defmacro",
        KW_DEFMACROP = "defmacrop",
        KW_WITH = "with",
        KW_DO = "do",
        KW_END = "end",
        KW_IF = "if",
        KW_UNLESS = "unless",
        KW_ELSE = "else",
        KW_CASE = "case",
        KW_COND = "cond",
        KW_WHEN = "when",
        KW_FN = "fn",
        KW_IMPORT = "import",
        KW_USE = "use",
        KW_ALIAS = "alias",
        KW_REQUIRE = "require",
        KW_TRUE = "true",
        KW_FALSE = "false",
        KW_NIL = "nil",
        KW_AND = "and",
        KW_OR = "or",
        KW_NOT = "not",
        KW_IN = "in",
        KW_TRY = "try",
        KW_RESCUE = "rescue",
        KW_CATCH = "catch",
        KW_AFTER = "after",
        KW_FOR = "for",
        KW_RECEIVE = "receive",
    }

    program: _statement*,

    _statement:
        module_definition
        | definition
        | import_statement
        | expression_statement,

    body: _statement*,
    do_body: "do" body "end",

    // `@spec f(t) :: t` is an expression; `@doc since: "1.0"` is a keyword list.
    attribute: "@" NAME [((_expression | keyword_argument) % ",")],
    module_definition: "defmodule" module_name "do" body "end",
    module_name: _alias ("." _alias)*,
    _alias: NAME | VARIABLE,

    definition: definition_head call_head [guard_clause] (do_body | "," KEYWORD_KEY _expression),
    definition_head: "def" | "defp" | "defmacro" | "defmacrop",
    call_head: NAME [parameters],
    parameters: "(" [parameter ("," parameter)*] ")",
    parameter: _expression ["\\\\" _expression],
    guard_clause: "when" _expression,

    if_expression: "if" _expression (_do_block | "," keyword_argument ("," keyword_argument)*),
    unless_expression: "unless" _expression (_do_block | "," keyword_argument ("," keyword_argument)*),
    _do_block: "do" body [else_clause] "end",
    else_clause: "else" body,
    case_expression: "case" _expression "do" case_clause* "end",
    /// `with pat <- expr, ... do ... [else pat -> expr ...] end`.
    with_expression: "with" (_expression % ",") "do" body ["else" with_else_clause*] "end",
    with_else_clause: _expression@match "->" _expression,
    cond_expression: "cond" "do" case_clause* "end",
    case_clause: _expression@match ("," _expression@match)* ["when" _expression@match] "->" _expression,

    import_statement: ("import" | "use" | "alias" | "require") module_name [import_options],
    import_options: "," (NAME ":" _expression)*,

    expression_statement: _expression,

    _expression: precedence _primary {
        // `%{key => value}`: the pair of a map with a non-atom key.
        assoc: left "=>" => assoc_pair,
        // Typespecs: `@spec f(t) :: t` and `(a, b -> c)`, the weakest
        // operators in the language. A clause head enters at `match` so the
        // `->` that ends the head is still the clause's.
        ts: left "::" => type_spec,
        arrow: right "->" => function_type,
        // `(-> any)`: a typespec arrow with no left side.
        arrow_prefix: prefix "->" => function_type,
        // `&foo/1`, `& &1.app`: a capture binds loosely. `^app`: a pin.
        prefix "&" => capture,
        prefix "^" => pin,
        match: right "=" => match,
        left "<-" => generator,
        left "||" | "or" => logical_expression,
        // `x in [1, 2]`, `e in RuntimeError`: membership is an operator.
        left "in" => in_expression,
        left "not" "in" => in_expression,
        left "&&" | "and" => logical_expression,
        // `unix_start..unix_end`: a range is two dots, and the expression
        // rule had no row for them, so every range in the corpus recovered.
        left "." "." => range_expression,
        left "==" | "!=" | "===" | "<" | ">" | "<=" | ">=" | "=~" => comparison,
        left "|>" => pipe_expression,
        left "<>" => concatenation,
        left "++" | "--" => list_operator,
        right "|" => cons,
        left "+" | "-" => arithmetic,
        left "*" | "/" => arithmetic,
        prefix "!" | "not" | "-" | "+" => unary,
        postfix call_arguments => call,
        // `Calendar.ISO`, `Date.Range.t()`: a member is a function (`map`) or
        // an alias segment (`Enum`), and Elixir spells both after the dot.
        postfix "." (NAME | VARIABLE) => member,
    },

    call_arguments: "(" [(argument %? ",")] ")",
    argument: keyword_argument | _expression,
    keyword_argument: KEYWORD_KEY _expression,

    _primary:
        NAME
        | VARIABLE
        | ATOM
        | NUMBER
        | STRING
        | SIGIL
        | "true"
        | "false"
        | "nil"
        | paren_expression
        | list_literal
        | tuple_literal
        | map_literal
        | with_expression
        // `x = if c do a end`, `foo(case x do ... end)`: in Elixir these are
        // macros, so they are expressions like any other, not statements.
        | if_expression
        | unless_expression
        | case_expression
        | cond_expression
        | try_expression
        | for_expression
        | receive_expression
        | bitstring_literal
        | fn_literal
        | attribute,

    paren_expression: "(" [(argument %? ",")] ")",
    list_literal: "[" [(argument %? ",")] "]",
    tuple_literal: "{" [(argument %? ",")] "}",
    map_literal: "%" [map_name] map_body,
    // `%Ecto.Query{}`, `%Mix.NoTaskError{}`: a struct is named by an alias path.
    map_name: ATOM | module_name,
    map_body: "{" [(argument %? ",")] "}",
    fn_literal: "fn" fn_clause+ "end",
    /// `try do ... rescue e -> ... after ... end`: the clause bodies read as statements.
    try_expression: "try" "do" body ("rescue" body | "catch" body | "after" body | "else" body)* "end",
    /// `for x <- xs, into: %{}, do: x`: generators and keyword options, then an optional block.
    for_expression: "for" _expression ("," (_expression | keyword_argument))* ["do" body "end"],
    receive_expression: "receive" "do" case_clause* ("after" case_clause+ "end" | "end"),
    bitstring_literal: "<<" [(argument % ",")] ">>",
    // `fn -> x end`: a clause may have no head at all.
    fn_clause: [_expression@match ("," _expression@match)*] "->" _expression,

} }

pub fn lex_elixir(c: &mut Cursor) -> Kind {
    use crate::deep::syntax::{COMMENT, UNKNOWN, WHITESPACE};
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'#' => { lex::line_comment(c); COMMENT }
        b'"' => {
            if c.peek_at(1) == b'"' && c.peek_at(2) == b'"' {
                c.bump_n(3);
                loop {
                    if c.at_end() { return BAD_STRING; }
                    if c.starts_with(b"\"\"\"") { c.bump_n(3); return STRING; }
                    c.bump_char();
                }
            }
            if lex::quoted(c, b'"') { STRING } else { BAD_STRING }
        }
        b'\'' => if lex::quoted(c, b'\'') { STRING } else { BAD_STRING },
        b'~' => {
            // `~r/.../iu`, `~w[a b]a`, `~S"""..."""`: the sigil letter opens a
            // literal whose body is opaque. A paired delimiter nests, any other
            // delimiter closes on itself, a backslash escapes the next byte, and
            // the modifiers are the letters just after the close.
            if !c.peek_at(1).is_ascii_alphabetic() {
                c.bump();
                return UNKNOWN;
            }
            c.bump_n(2);
            let heredoc: Option<&[u8]> = if c.starts_with(b"\"\"\"") {
                Some(b"\"\"\"")
            } else if c.starts_with(b"'''") {
                Some(b"'''")
            } else {
                None
            };
            if let Some(triple) = heredoc {
                c.bump_n(3);
                loop {
                    if c.at_end() { return BAD_STRING; }
                    if c.starts_with(triple) { c.bump_n(3); break; }
                    c.bump_char();
                }
            } else {
                let open = c.peek();
                let close = match open { b'(' => b')', b'[' => b']', b'{' => b'}', b'<' => b'>', other => other };
                c.bump();
                let mut depth = 1u32;
                loop {
                    if c.at_end() { return BAD_STRING; }
                    let byte = c.peek();
                    if byte == b'\\' { c.bump(); c.bump_char(); continue; }
                    c.bump_char();
                    if open != close && byte == open { depth += 1; }
                    if byte == close {
                        depth -= 1;
                        if depth == 0 { break; }
                    }
                }
            }
            c.eat_while(|byte| byte.is_ascii_alphabetic());
            SIGIL
        }
        b':' => {
            if c.peek_at(1) == b':' { c.bump_n(2); return COLONCOLON; }
            c.bump();
            let named = c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'@' | b'?' | b'!'));
            if named == 0 {
                // `:|`, `:==`, `:&&`: an atom named by punctuation is one token.
                c.eat_while(|byte| matches!(byte, b'|' | b'&' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'=' | b'!' | b'~' | b'^'));
            }
            ATOM
        }
        b'0'..=b'9' => { lex::number(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
            let start = c.rest();
            let mut length = c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'?' | b'!'));
            // `foo?` and `save!` are one name in Elixir.
            if matches!(c.peek(), b'?' | b'!') && !matches!(c.peek_at(1), b'=') {
                c.bump();
                length += 1;
            }
            let text = &start[..length];
            if text.first().is_some_and(u8::is_ascii_uppercase) {
                return VARIABLE;
            }
            // `name:` is one key token, which is what a keyword list and a map
            // hold. It comes before the reserved-word table because `do:`,
            // `else:` and `after:` are keys too: `def f(x), do: x` is a
            // definition, not a `do` block, and `quote(do: x)` is an argument.
            if c.peek() == b':' && c.peek_at(1) != b':' {
                c.bump();
                return KEYWORD_KEY;
            }
            let kind = keyword(text);
            if kind != NAME {
                return kind;
            }
            NAME
        }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b'[' => { c.bump(); LBRACKET }
        b']' => { c.bump(); RBRACKET }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b',' => { c.bump(); COMMA }
        b';' => { c.bump(); SEMI }
        b'\\' if c.peek_at(1) == b'\\' => { c.bump_n(2); BACKSLASH }
        b'\\' => { c.bump(); BACKSLASH }
        b'.' => { c.bump(); DOT }
        b'=' if c.peek_at(1) == b'=' && c.peek_at(2) == b'=' => { c.bump_n(3); IDENTICAL }
        b'=' if c.peek_at(1) == b'~' => { c.bump_n(2); MATCH_OP }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); FATARROW }
        b'=' if c.peek_at(1) == b'=' => { c.bump_n(2); EQ }
        b'=' => { c.bump(); ASSIGN }
        b'!' if c.peek_at(1) == b'=' => { c.bump_n(2); NE }
        b'!' => { c.bump(); BANG }
        b'<' if c.peek_at(1) == b'-' => { c.bump_n(2); ARROW_LEFT }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'>' => { c.bump_n(2); CONCAT }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) != b'<' => { c.bump_n(2); LSHIFT }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.peek_at(1) == b'>' && c.peek_at(2) != b'>' => { c.bump_n(2); RSHIFT }
        b'>' => { c.bump(); GT }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); LIST_CONCAT }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); LIST_SUB }
        b'-' => { c.bump(); MINUS }
        b'*' => { c.bump(); STAR }
        b'/' => { c.bump(); SLASH }
        b'|' if c.peek_at(1) == b'>' => { c.bump_n(2); PIPE }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); OR }
        b'|' => { c.bump(); PIPE_SEP }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); AND }
        b'&' => { c.bump(); AMP }
        b'^' => { c.bump(); CARET }
        b'%' => { c.bump(); PERCENT }
        b'?' => { c.bump(); QUESTION }
        b'@' => { c.bump(); AT }
        _ => UNKNOWN,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"defmodule" => KW_DEFMODULE,
        b"def" => KW_DEF,
        b"defp" => KW_DEFP,
        b"defmacro" => KW_DEFMACRO,
        b"defmacrop" => KW_DEFMACROP,
        b"with" => KW_WITH,
        b"do" => KW_DO,
        b"end" => KW_END,
        b"if" => KW_IF,
        b"unless" => KW_UNLESS,
        b"else" => KW_ELSE,
        b"case" => KW_CASE,
        b"cond" => KW_COND,
        b"when" => KW_WHEN,
        b"fn" => KW_FN,
        b"import" => KW_IMPORT,
        b"use" => KW_USE,
        b"alias" => KW_ALIAS,
        b"require" => KW_REQUIRE,
        b"true" => KW_TRUE,
        b"false" => KW_FALSE,
        b"nil" => KW_NIL,
        b"and" => KW_AND,
        b"or" => KW_OR,
        b"not" => KW_NOT,
        b"in" => KW_IN,
        b"try" => KW_TRY,
        b"rescue" => KW_RESCUE,
        b"catch" => KW_CATCH,
        b"after" => KW_AFTER,
        b"for" => KW_FOR,
        b"receive" => KW_RECEIVE,
        _ => NAME,
    }
}
