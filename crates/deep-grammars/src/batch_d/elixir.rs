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
        KW_DEFPROTOCOL = "defprotocol",
        KW_DEFIMPL = "defimpl",
        KW_DEFGUARD = "defguard",
        KW_DEFGUARDP = "defguardp",
        KW_DEFDELEGATE = "defdelegate",
        KW_TEST = "test",
        KW_DESCRIBE = "describe",
        KW_SETUP = "setup",
        KW_SETUP_ALL = "setup_all",
        KW_QUOTE = "quote",
        KW_CONFIG = "config",
        KW_DEFSTRUCT = "defstruct",
        KW_DEFEXCEPTION = "defexception",
        KW_RAISE = "raise",
        KW_ASSERT = "assert",
        KW_REFUTE = "refute",
        KW_USING = "using",
        KW_RERAISE = "reraise",
        /// Bitwise operators, which are three-character runs the shorter
        /// operator tokens would otherwise split.
        BIT_AND = "&&&",
        BIT_OR = "|||",
        BIT_XOR = "^^^",
        BIT_LSHIFT = "<<<",
        BIT_RSHIFT = ">>>",
        BIT_NOT = "~~~",
        KW_FIELD = "field",
        KW_TIMESTAMPS = "timestamps",
        KW_BELONGS_TO = "belongs_to",
        KW_HAS_MANY = "has_many",
        KW_HAS_ONE = "has_one",
        KW_MANY_TO_MANY = "many_to_many",
        KW_SCHEMA = "schema",
        KW_EMBEDDED_SCHEMA = "embedded_schema",
        KW_TABLE = "table",
        KW_PRIMARY_KEY = "primary_key",
        KW_ADD = "add",
        KW_INDEX = "index",
        KW_CREATE = "create",
        KW_ALTER = "alter",
        KW_EXECUTE = "execute",
        KW_DEFOVERRIDABLE = "defoverridable",
        KW_DOCTEST = "doctest",
        KW_ON_EXIT = "on_exit",
        KW_ASSERT_FORMAT = "assert_format",
        KW_CHECK = "check",
        KW_PROPERTY = "property",
        KW_ASSERT_RAISE = "assert_raise",
        KW_ASSERT_SAME = "assert_same",
        KW_ASSERT_RECEIVED = "assert_received",
        KW_ASSERT_RECEIVE = "assert_receive",
        KW_REFUTE_RECEIVED = "refute_received",
        KW_REFUTE_RECEIVE = "refute_receive",
        RANGE_STEP = "//",
    }

    program: _statement*,

    _statement:
        module_definition
        | pipe_continuation
        | definition
        | defguard_definition
        | defdelegate_definition
        | &(macro_keyword _macro_first) macro_statement
        | import_statement
        | expression_statement,
    // `defguard foo(x) when is_integer(x)` has a guard and no block.
    defguard_definition: ("defguard" | "defguardp") call_head "when" _expression,
    // `defdelegate foo(x), to: Bar, as: :baz` is a head and a keyword list.
    defdelegate_definition: "defdelegate" call_head "," keyword_argument ("," keyword_argument)*,
    /// A macro written in command form, with or without a `do` block:
    /// `test "x" do ... end`, `setup context do ... end`, `quote do ... end`,
    /// `raise ArgumentError, "x"`, `config :app, key: 1`, `defstruct a: 1`.
    /// The names stay usable as plain identifiers (`config = ...`): the
    /// predicate that enters this rule only accepts a name followed by
    /// something an argument or a `do` can start with.
    /// `when` after the arguments is the guard of `assert_received x when g`.
    macro_statement: macro_keyword [_macro_arguments] ["when" _expression] [do_body],
    macro_keyword:
        "test" | "describe" | "setup" | "setup_all" | "quote" | "config" | "defstruct" | "defexception"
        | "raise" | "assert" | "refute" | "using" | "reraise"
        | "field" | "timestamps" | "belongs_to" | "has_many" | "has_one" | "many_to_many" | "schema"
        | "embedded_schema" | "table" | "primary_key" | "add" | "index" | "create" | "alter" | "execute"
        | "defoverridable" | "doctest" | "on_exit" | "assert_format" | "check" | "property"
        | "assert_raise" | "assert_same"
        | "assert_received" | "assert_receive" | "refute_received" | "refute_receive",
    /// The first token of an expression, plus `do`: what may follow a macro
    /// name for it to be a command. Kept one token deep so the predicate in
    /// `_statement` is a lookahead, not a second parse.
    _macro_first: "do" | _primary | KEYWORD_KEY | "&" | "^" | "!" | "-" | "+" | "not",
    _macro_arguments: _macro_argument ("," _macro_argument)*,
    _macro_argument: _expression,
    /// `x = quote do ... end`: a quote with its block is an expression, not
    /// only a statement. The predicate keeps it ahead of the bare name.
    quote_expression: "quote" [_macro_arguments] [do_body],

    body: _statement*,
    /// A do block, with the `rescue`/`catch`/`after`/`else` clauses a
    /// definition body may carry directly (`def f do ... rescue ... end`).
    do_body: "do" body try_tail* "end",
    /// A pipeline stage written at the start of its line, under the expression
    /// it continues: `|> Enum.map(...)`.
    pipe_continuation: "|>" _expression,

    // `@spec f(t) :: t` is an expression; `@doc since: "1.0"` is a keyword list.
    // A typespec may end with `when` constraints: `@spec f(t) :: t when a: b`.
    attribute: "@" (NAME | macro_keyword) [(_expression % ",")] ["when" keyword_argument ("," keyword_argument)*],
    module_definition: ("defmodule" | "defprotocol" | "defimpl") module_head,
    /// The block form, or the call form `defmodule(Name, do: nil)`.
    module_head: &(module_call) module_call | module_name ["," keyword_argument] "do" body "end",
    module_call: "(" module_name ["," keyword_argument ("," keyword_argument)*] ")",
    module_name: _alias module_segment*,
    /// A dotted step, which may be a whole `{...}` group:
    /// `alias Phoenix.Socket.{Broadcast, Message, Reply}` imports them all.
    module_segment: "." (_alias | module_group),
    module_group: "{" _alias % "," "}",
    _alias: NAME | VARIABLE | keyword_name,
    /// Every reserved word, as a name: after a dot (`MixTest.Case`,
    /// `Kernel.require`) and in module paths, Elixir reads them as identifiers.
    keyword_name:
        "defmodule" | "def" | "defp" | "defmacro" | "defmacrop" | "with" | "do" | "end" | "if" | "unless"
        | "else" | "case" | "cond" | "when" | "fn" | "import" | "use" | "alias" | "require" | "true"
        | "false" | "nil" | "and" | "or" | "not" | "in" | "try" | "rescue" | "catch" | "after" | "for"
        | "receive" | "defprotocol" | "defimpl" | "defguard" | "defguardp" | "defdelegate" | "test"
        | "describe" | "setup" | "setup_all" | "quote" | "config" | "defstruct" | "defexception"
        | "raise" | "assert" | "refute" | "using" | "field" | "timestamps" | "belongs_to" | "has_many"
        | "has_one" | "many_to_many" | "schema" | "embedded_schema" | "table" | "primary_key" | "add"
        | "index" | "create" | "alter" | "execute" | "defoverridable" | "doctest" | "on_exit"
        | "assert_format" | "check" | "property" | "assert_raise" | "assert_same",

    /// The body is optional: a head with defaults (`def f(x \\\\ []) `) is written
    /// alone, then the clauses that use it follow.
    definition: definition_head call_head [guard_clause] [(do_body | "," _expression)],
    definition_head: "def" | "defp" | "defmacro" | "defmacrop",
    call_head: (NAME | keyword_name) [parameters],
    parameters: "(" [parameter ("," parameter)*] ")",
    parameter: _expression ["\\\\" _expression],
    guard_clause: "when" _expression,

    /// The tail is optional so the parenthesised call form `if(x, do: y)`
    /// parses: the group is the condition and nothing follows it.
    if_expression: "if" _expression [(_do_block | "," keyword_argument ("," keyword_argument)*)],
    unless_expression: "unless" _expression [(_do_block | "," keyword_argument ("," keyword_argument)*)],
    _do_block: "do" body [else_clause] "end",
    else_clause: "else" body,
    case_expression: "case" [_expression] "do" case_clause* "end",
    /// `with pat <- expr, ... do ... [else pat -> expr ...] end`.
    with_expression: "with" (_expression % ",") "do" body ["else" with_else_clause*] "end",
    with_else_clause:
        &("->") "->" _clause_body
        | &("when") "when" _expression@match "->" _clause_body
        | _expression@match "->" _clause_body,
    cond_expression: "cond" "do" case_clause* "end",
    case_clause:
        &("->") "->" _clause_body
        | &("when") "when" _expression@match "->" _clause_body
        // The tail of a multi-pattern head the previous body absorbed up to
        // its comma: `:ok, _ ->` after a body that ended with `:ok`.
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* "->" _clause_body
        | _expression@match ("," _expression@match)* ("when" _expression@match)* "->" _clause_body,
    /// A clause body: a run of command statements and expressions (a newline
    /// is whitespace, so the line-separated form reads too). Each is entered at
    /// the match level: `->` is a looser operator, so a following clause head
    /// ends the run instead of being absorbed into a function type.
    _clause_body: _clause_statement ([";"] _clause_statement)*,
    _clause_statement: &(macro_keyword _macro_first) macro_statement | _expression@match,

    import_statement: ("import" | "use" | "alias" | "require") module_name [import_options],
    /// `use ExUnit.Case, async: true`, `import Kernel, except: [...]`: the keys
    /// lex as one `name:` token, so the option is a keyword argument. Only
    /// keyword options: a bare expression after the comma is the next
    /// statement, since a line break is whitespace here.
    import_options: "," keyword_argument ("," keyword_argument)*,

    expression_statement: _expression,

    _expression: precedence _primary {
        // `%{key => value}`: the pair of a map with a non-atom key.
        assoc: left "=>" => assoc_pair,
        // Typespecs: `@spec f(t) :: t` and `(a, b -> c)`, the weakest
        // operators in the language. A clause head enters at `match` so the
        // `->` that ends the head is still the clause's.
        ts: left "::" => type_spec,
        arrow: right "->" => function_type,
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
        // `0..4//2`: a range with a step.
        left "//" => stepped_range,
        left "==" | "!=" | "===" | "<" | ">" | "<=" | ">=" | "=~" => comparison,
        left "|>" => pipe_expression,
        left "<>" => concatenation,
        left "++" | "--" => list_operator,
        right "|" => cons,
        left "+" | "-" => arithmetic,
        left "*" | "/" => arithmetic,
        left "|||" => bitwise_or,
        left "&&&" => bitwise_and,
        left "^^^" => bitwise_xor,
        left "<<<" | ">>>" => bitwise_shift,
        prefix "~~~" => bitwise_not,
        prefix "!" | "not" | "-" | "+" => unary,
        // `opts[:cache]`, `list[i]`: access by subscript.
        postfix access_arguments => access,
        postfix call_arguments => call,
        // `fun.(x)`: calling an anonymous function is a dot and an argument list.
        postfix "." call_arguments => dot_call,
        // `Calendar.ISO`, `Date.Range.t()`: a member is a function (`map`) or
        // an alias segment (`Enum`), and Elixir spells both after the dot.
        postfix "." _member_name => member,
    },

    call_arguments: "(" [(argument %? ",")] ")",
    access_arguments: "[" [(argument %? ",")] "]",
    /// `key: value` is also a plain expression (`%{map | key: value}` is a
    /// cons whose right side is one), so `argument` is just an expression.
    argument: _expression,
    keyword_argument: KEYWORD_KEY _expression,
    /// Members include operator functions: `Kernel.++(a, b)`, `Enum.into(list, %{})`.
    _member_name:
        NAME | VARIABLE | keyword_name
        | "++" | "--" | "+" | "-" | "*" | "/" | "==" | "!=" | "===" | "<" | ">" | "<=" | ">=" | "<>" | "|>"
        | "||" | "&&" | "!" | "^" | "&" | "=~" | "<-" | "->" | "::" | "//" | "<<<" | ">>>" | "~~~" | "|" | "=",

    _primary:
        NAME
        | VARIABLE
        | &("quote") quote_expression
        | macro_keyword
        | keyword_argument
        | ATOM
        | NUMBER
        | STRING
        | SIGIL
        | "true"
        | "false"
        | "nil"
        | paren_expression
        | paren_arrow_type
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
    /// `(-> any)`: a typespec function type with no arguments.
    paren_arrow_type: "(" "->" _expression ")",
    list_literal: "[" [(argument %? ",")] "]",
    tuple_literal: "{" [(argument %? ",")] "}",
    map_literal: "%" [map_name] map_body,
    // `%Ecto.Query{}`, `%Mix.NoTaskError{}`: a struct is named by an alias path.
    map_name: ATOM | module_name,
    map_body: "{" [(argument %? ",")] "}",
    fn_literal: "fn" fn_clause+ "end",
    /// `try do ... rescue e -> ... after ... end`: the clause bodies read as statements.
    try_expression: "try" "do" body try_tail* "end",
    /// `rescue` and `catch` hold clauses like `case`, not plain statements:
    /// `rescue e in RuntimeError -> ...`, `catch kind, reason -> ...`.
    try_tail: "rescue" rescue_clause* | "catch" case_clause* | "after" body | "else" body,
    rescue_clause:
        &("->") "->" _clause_body
        | &("when") "when" _expression@match "->" _clause_body
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* "->" _clause_body
        | _expression@match ("," _expression@match)* ["in" _expression] ("when" _expression@match)* "->" _clause_body,
    /// `for x <- xs, into: %{}, do: x`: generators and keyword options, then an optional block.
    for_expression: "for" _expression ("," _expression)* ["do" body "end"],
    receive_expression: "receive" "do" case_clause* ("after" case_clause+ "end" | "end"),
    bitstring_literal: "<<" [(argument % ",")] ">>",
    // `fn -> x end`: a clause may have no head at all. The bare arrow is its
    // own alternative because `->` can also start an expression (a typespec
    // function type), so the optional head would swallow it.
    fn_clause:
        &("->") "->" _clause_body
        | &("when") "when" _expression@match "->" _clause_body
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* "->" _clause_body
        | _expression@match ("," _expression@match)* ("when" _expression@match)* "->" _clause_body,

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
                    // An escaped quote does not close the heredoc: a script
                    // inside one may end a line with `\"""`.
                    if c.peek() == b'\\' {
                        c.bump();
                        c.bump_char();
                        continue;
                    }
                    if c.starts_with(b"\"\"\"") { c.bump_n(3); return STRING; }
                    c.bump_char();
                }
            }
            if quoted_interpolated(c) { STRING } else { BAD_STRING }
        }
        b'\'' => if lex::quoted(c, b'\'') { STRING } else { BAD_STRING },
        b'~' if c.starts_with(b"~~~") => { c.bump_n(3); BIT_NOT }
        b'~' => {
            // `~r/.../iu`, `~w[a b]a`, `~S"""..."""`: the sigil letter opens a
            // literal whose body is opaque. A paired delimiter nests, any other
            // delimiter closes on itself, a backslash escapes the next byte, and
            // the modifiers are the letters just after the close.
            if !c.peek_at(1).is_ascii_alphabetic() {
                c.bump();
                return UNKNOWN;
            }
            // A sigil name is every letter after the `~` (`~r`, `~MAT`), then
            // the delimiter.
            c.bump();
            c.eat_while(|byte| byte.is_ascii_alphabetic());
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
                    if c.peek() == b'\\' {
                        c.bump();
                        c.bump_char();
                        continue;
                    }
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
            // `:"a b"`, `:'a b'`: a quoted atom is one token.
            if matches!(c.peek(), b'"' | b'\'') {
                let quote = c.peek();
                c.bump();
                while !c.at_end() {
                    match c.peek() {
                        b'\\' => { c.bump(); c.bump_char(); }
                        byte if byte == quote => { c.bump(); break; }
                        _ => c.bump_char(),
                    }
                }
                return ATOM;
            }
            // Non-ASCII bytes too: `:olá` is one atom.
            let named = c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte >= 0x80 || matches!(byte, b'_' | b'@' | b'?' | b'!'));
            if named == 0 {
                // `:==`, `:{}`, `:%{}`: an atom named by punctuation or a
                // balanced bracket group is one token.
                let mut close = 0u8;
                let mut depth = 0u32;
                while !c.at_end() {
                    let byte = c.peek();
                    if depth > 0 {
                        c.bump();
                        if byte == b'\\' {
                            c.bump_char();
                        } else if byte == close {
                            depth -= 1;
                        } else if matches!(byte, b'{' | b'[' | b'(') {
                            depth += 1;
                        }
                        continue;
                    }
                    match byte {
                        b'{' => { close = b'}'; depth = 1; c.bump(); }
                        b'[' => { close = b']'; depth = 1; c.bump(); }
                        b'(' => { close = b')'; depth = 1; c.bump(); }
                        b'|' | b'&' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'=' | b'!' | b'~' | b'^' | b'%' | b'?' | b'@' | b'.' => c.bump(),
                        _ => break,
                    }
                }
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
            // `name:` is one key token, which is what a keyword list and a map
            // hold. It comes before the reserved-word table because `do:`,
            // `else:` and `after:` are keys too: `def f(x), do: x` is a
            // definition, not a `do` block, and `quote(do: x)` is an argument.
            // It also comes before the upper-case check: `[Foo: 1]` is a
            // keyword with the atom key `:Foo`.
            if c.peek() == b':' && c.peek_at(1) != b':' {
                c.bump();
                return KEYWORD_KEY;
            }
            if text.first().is_some_and(u8::is_ascii_uppercase) {
                return VARIABLE;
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
        b'<' if c.starts_with(b"<<<") => { c.bump_n(3); BIT_LSHIFT }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) != b'<' => { c.bump_n(2); LSHIFT }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' if c.starts_with(b">>>") => { c.bump_n(3); BIT_RSHIFT }
        b'>' if c.peek_at(1) == b'>' && c.peek_at(2) != b'>' => { c.bump_n(2); RSHIFT }
        b'>' => { c.bump(); GT }
        b'+' if c.peek_at(1) == b'+' => { c.bump_n(2); LIST_CONCAT }
        b'+' => { c.bump(); PLUS }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'-' => { c.bump_n(2); LIST_SUB }
        b'-' => { c.bump(); MINUS }
        b'*' => { c.bump(); STAR }
        b'/' if c.peek_at(1) == b'/' => { c.bump_n(2); RANGE_STEP }
        b'/' => { c.bump(); SLASH }
        b'|' if c.peek_at(1) == b'>' => { c.bump_n(2); PIPE }
        b'|' if c.starts_with(b"|||") => { c.bump_n(3); BIT_OR }
        b'|' if c.peek_at(1) == b'|' => { c.bump_n(2); OR }
        b'|' => { c.bump(); PIPE_SEP }
        b'&' if c.starts_with(b"&&&") => { c.bump_n(3); BIT_AND }
        b'&' if c.peek_at(1) == b'&' => { c.bump_n(2); AND }
        b'&' => { c.bump(); AMP }
        b'^' if c.peek_at(1) == b'^' && c.peek_at(2) == b'^' => { c.bump_n(3); BIT_XOR }
        b'^' => { c.bump(); CARET }
        b'%' => { c.bump(); PERCENT }
        b'?' if !matches!(c.peek_at(1), b' ' | b'\t' | b'\r' | b'\n' | 0) => {
            // `?a`, `?\n`, `?\x41`: a character literal is one number.
            c.bump();
            if c.peek() == b'\\' {
                c.bump();
                let escape = c.peek();
                c.bump_char();
                if matches!(escape, b'x' | b'u') {
                    if c.peek() == b'{' {
                        while !c.at_end() && c.peek() != b'}' {
                            c.bump_char();
                        }
                        c.eat(b'}');
                    } else {
                        c.eat_while(|byte| byte.is_ascii_hexdigit());
                    }
                }
            } else {
                c.bump_char();
            }
            NUMBER
        }
        b'?' => { c.bump(); QUESTION }
        b'@' => { c.bump(); AT }
        _ => UNKNOWN,
    }
}

/// A double-quoted literal, with `#{...}` interpolation read as part of it:
/// the interpolated expression may hold strings of its own
/// (`"#{foo("x")}"`), and a plain scan would end the literal at the first
/// inner quote.
fn quoted_interpolated(c: &mut Cursor) -> bool {
    c.bump();
    loop {
        if c.at_end() {
            return false;
        }
        match c.peek() {
            b'\n' | b'\r' => return false,
            b'\\' => {
                c.bump();
                c.bump_char();
            }
            b'"' => {
                c.bump();
                return true;
            }
            b'#' if c.peek_at(1) == b'{' => {
                c.bump_n(2);
                let mut depth = 1u32;
                while !c.at_end() && depth > 0 {
                    match c.peek() {
                        b'{' => {
                            depth += 1;
                            c.bump();
                        }
                        b'}' => {
                            depth -= 1;
                            c.bump();
                        }
                        b'#' if c.peek_at(1) == b'{' => {
                            depth += 1;
                            c.bump_n(2);
                        }
                        b'"' => {
                            if !quoted_interpolated(c) {
                                return false;
                            }
                        }
                        _ => c.bump_char(),
                    }
                }
            }
            _ => c.bump_char(),
        }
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
        b"defprotocol" => KW_DEFPROTOCOL,
        b"defimpl" => KW_DEFIMPL,
        b"defguard" => KW_DEFGUARD,
        b"defguardp" => KW_DEFGUARDP,
        b"defdelegate" => KW_DEFDELEGATE,
        b"field" => KW_FIELD,
        b"timestamps" => KW_TIMESTAMPS,
        b"belongs_to" => KW_BELONGS_TO,
        b"has_many" => KW_HAS_MANY,
        b"has_one" => KW_HAS_ONE,
        b"many_to_many" => KW_MANY_TO_MANY,
        b"schema" => KW_SCHEMA,
        b"embedded_schema" => KW_EMBEDDED_SCHEMA,
        b"table" => KW_TABLE,
        b"primary_key" => KW_PRIMARY_KEY,
        b"add" => KW_ADD,
        b"index" => KW_INDEX,
        b"create" => KW_CREATE,
        b"alter" => KW_ALTER,
        b"execute" => KW_EXECUTE,
        b"defoverridable" => KW_DEFOVERRIDABLE,
        b"doctest" => KW_DOCTEST,
        b"on_exit" => KW_ON_EXIT,
        b"assert_format" => KW_ASSERT_FORMAT,
        b"check" => KW_CHECK,
        b"property" => KW_PROPERTY,
        b"assert_raise" => KW_ASSERT_RAISE,
        b"assert_same" => KW_ASSERT_SAME,
        b"assert_received" => KW_ASSERT_RECEIVED,
        b"assert_receive" => KW_ASSERT_RECEIVE,
        b"refute_received" => KW_REFUTE_RECEIVED,
        b"refute_receive" => KW_REFUTE_RECEIVE,
        b"test" => KW_TEST,
        b"describe" => KW_DESCRIBE,
        b"setup" => KW_SETUP,
        b"setup_all" => KW_SETUP_ALL,
        b"quote" => KW_QUOTE,
        b"config" => KW_CONFIG,
        b"defstruct" => KW_DEFSTRUCT,
        b"defexception" => KW_DEFEXCEPTION,
        b"raise" => KW_RAISE,
        b"assert" => KW_ASSERT,
        b"refute" => KW_REFUTE,
        b"using" => KW_USING,
        b"reraise" => KW_RERAISE,
        _ => NAME,
    }
}
