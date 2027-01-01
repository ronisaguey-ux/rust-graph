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
        ELLIPSIS = "...",
        COLON = ":",
        COLONCOLON = "::",
        ASSIGN = "=",
        EQ = "==",
        NE = "!=",
        IDENTICAL = "===",
        NOT_IDENTICAL = "!==",
        LE = "<=",
        GE = ">=",
        LT = "<",
        GT = ">",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        POW = "**",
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
        /// An identifier followed by a same-line argument (parenless command call
        /// or attribute value): `get path, opts`, `test "x" do`, `@opts [a: 1]`.
        CMD_NAME = "command_name",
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
        KW_QUOTE = "quote",
        /// Bitwise operators, which are three-character runs the shorter
        /// operator tokens would otherwise split.
        BIT_AND = "&&&",
        BIT_OR = "|||",
        BIT_XOR = "^^^",
        BIT_LSHIFT = "<<<",
        BIT_RSHIFT = ">>>",
        BIT_NOT = "~~~",
        RANGE_STEP = "//",
    }

    program: _statement*,

    _statement:
        &("defmodule" | "defprotocol" | "defimpl") module_definition
        | pipe_continuation
        | &("def" | "defp" | "defmacro" | "defmacrop") definition
        | &("defguard" | "defguardp") defguard_definition
        | &("defdelegate") defdelegate_definition
        | &("import" | "use" | "alias" | "require") import_statement
        | expression_statement,
    // `defguard foo(x) when is_integer(x)` and `defguard unquote(name)(x) when ...`.
    defguard_definition: ("defguard" | "defguardp") _expression@assoc [do_body],
    // `defdelegate foo(x), to: Bar, as: :baz` is a head and a keyword list.
    defdelegate_definition: "defdelegate" _expression@assoc "," _macro_arguments,
    /// A parenless call whose first argument starts on the same line:
    /// `test "x" do ... end`, `get path, ctrl, :show, opts`,
    /// `raise ArgumentError, "x"`, `config :app, key: 1`, `defstruct a: 1`.
    /// `when` after the arguments is the guard of `assert_received x when g`.
    command_call: CMD_NAME _macro_arguments ["when" _expression@assoc],
    _macro_arguments: _macro_argument ("," _macro_argument)*,
    _macro_argument: _expression@assoc,
    /// `x = quote do ... end`: a quote with its block is an expression, not
    /// only a statement. The predicate keeps it ahead of the bare name.
    quote_expression: "quote" [_macro_arguments] [do_body],

    body: _statement*,
    /// A do block, with the `rescue`/`catch`/`after`/`else` clauses a
    /// definition body may carry directly (`def f do ... rescue ... end`).
    do_body: "do" body try_tail* "end",
    /// A pipeline stage written at the start of its line, under the expression
    /// it continues: `|> Enum.map(...)`, `|> bar do ... end`.
    pipe_continuation: "|>" _expression [do_body],

    // `@spec f(t) :: t` has a same-line value (`CMD_NAME`); bare `@opts` is
    // an attribute read that stops at end of line without eating the next statement.
    attribute:
        "@" CMD_NAME _macro_arguments ["when" keyword_argument ("," keyword_argument)*]
        | "@" (NAME | VARIABLE | keyword_name | NUMBER | tuple_literal),
    module_definition: ("defmodule" | "defprotocol" | "defimpl") module_head,
    /// The block form, or the call form `defmodule(Name, do: nil)` / `defmodule(Temp, unquote(block))`.
    module_head: &(module_call) module_call | _expression@assoc ["," _macro_arguments] [do_body],
    module_call: "(" [(argument %? ",")] ")",
    module_name: ATOM | _alias module_segment*,
    /// A dotted step, which may be a whole `{...}` group:
    /// `alias Phoenix.Socket.{Broadcast, Message, Reply}` imports them all.
    module_segment: "." (_alias | module_group),
    module_group: "{" [(argument %? ",")] "}",
    _alias: NAME | VARIABLE | keyword_name,
    /// Every reserved word, as a name: after a dot (`MixTest.Case`,
    /// `Kernel.require`) and in module paths, Elixir reads them as identifiers.
    keyword_name:
        "defmodule" | "def" | "defp" | "defmacro" | "defmacrop" | "with" | "do" | "end" | "if" | "unless"
        | "else" | "case" | "cond" | "when" | "fn" | "import" | "use" | "alias" | "require" | "true"
        | "false" | "nil" | "and" | "or" | "not" | "in" | "try" | "rescue" | "catch" | "after" | "for"
        | "receive" | "defprotocol" | "defimpl" | "defguard" | "defguardp" | "defdelegate" | "quote",

    /// The body is optional: a head with defaults (`def f(x \\\\ [])`) is written
    /// alone, then the clauses that use it follow. The head is any expression
    /// (`def left &&& right`, `defmacro ^var`, `def unquote(name)(args)`).
    definition: definition_head _expression@assoc [(do_body | "," _macro_arguments)],
    definition_head: "def" | "defp" | "defmacro" | "defmacrop",

    /// The tail is optional so the parenthesised call form `if(x, do: y)`
    /// parses; the condition is optional for piped `expr |> if do ... end`.
    if_expression: "if" [_expression] [(_do_block | "," _macro_arguments)],
    unless_expression: "unless" [_expression] [(_do_block | "," _macro_arguments)],
    _do_block: "do" body [else_clause] "end",
    else_clause: "else" body,
    case_expression: "case" [_expression] ("do" case_clause* "end" | "," _macro_arguments),
    /// `with pat <- expr, ... do ... [else pat -> expr ...] end` or `with ..., do: ...`.
    with_expression: "with" (_expression % ",") ["do" body ["else" with_else_clause*] "end"],
    with_else_clause:
        &("->") "->" _clause_body
        | &("when") ("when" _expression@match)+ "->" _clause_body
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* ["->" _clause_body]
        | _expression@match ("," _expression@match)* ("when" _expression@match)* ["->" _clause_body],
    cond_expression: "cond" ("do" case_clause* "end" | _macro_arguments),
    case_clause:
        &("->") "->" _clause_body
        | &("when") ("when" _expression@match)+ "->" _clause_body
        // The tail of a multi-pattern head the previous body absorbed up to
        // its comma: `:ok, _ ->` after a body that ended with `:ok`.
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* ["->" _clause_body]
        | _expression@match ("," _expression@match)* ("when" _expression@match)* ["->" _clause_body],
    /// A clause body: a run of statements and expressions (a newline is
    /// whitespace, so the line-separated form reads too). Each expression
    /// enters at `match`: `->` is a looser operator, so a following clause head
    /// ends the run instead of being absorbed into a function type.
    _clause_body: _clause_statement ([";"] _clause_statement)*,
    _clause_statement:
        &("defmodule" | "defprotocol" | "defimpl") module_definition
        | &("def" | "defp" | "defmacro" | "defmacrop") definition
        | &("defguard" | "defguardp") defguard_definition
        | &("defdelegate") defdelegate_definition
        | &("import" | "use" | "alias" | "require") import_statement
        | _expression@match [do_body],

    import_statement: ("import" | "use" | "alias" | "require") _expression@assoc [import_options],
    /// `use ExUnit.Case, async: true`, `import unquote(mod), unquote(opts)`.
    import_options: "," _macro_arguments,

    expression_statement: _expression [do_body],

    _expression: precedence _primary {
        // Typespec function type `(a, b -> c)` and stab clause inside parens.
        arrow: right "->" => function_type,
        // `%{key => value}`: the pair of a map with a non-atom key.
        assoc: left "=>" => assoc_pair,
        // Typespecs: `@spec f(t) :: t`, looser than `=` so patterns and matches bind inside.
        ts: left "::" => type_spec,
        // `<-`: `with`/`for` generator; `\\\\`: default argument (`_ \\\\ default = 1`).
        left "<-" => generator,
        left "\\\\" => default_arg,
        // `when`: guards in `with`/`def`/`defguard`/`@spec` (`x when g <- expr`).
        right "when" => when_expression,
        // `&foo/1`, `& &1.app`: a capture binds loosely. `^app`: a pin.
        prefix "&" => capture,
        prefix "^" => pin,
        match: right "=" => match,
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
        left "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">=" | "=~" => comparison,
        left "|>" => pipe_expression,
        left "<>" => concatenation,
        left "++" | "--" => list_operator,
        right "|" => cons,
        left "+" | "-" => arithmetic,
        left "*" | "/" => arithmetic,
        left "**" => arithmetic,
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
        // `Elixir.{List, unquote(:String)}`, `List.{}`: dotted alias group in expression.
        postfix "." module_group => member_group,
        // `IO.puts "hi"`, `Kernel.defp f(x) when g(x) do ... end`: qualified parenless call.
        postfix "." (CMD_NAME | "def" | "defp" | "defmacro" | "defmacrop") _macro_arguments ["when" _expression@assoc] => member_command_call,
        // `Calendar.ISO`, `Date.Range.t()`: a member is a function (`map`) or
        // an alias segment (`Enum`), and Elixir spells both after the dot.
        postfix "." _member_name => member,
    },

    call_arguments: "(" ("," | ";" | _statement)* ")",
    access_arguments: "[" [(argument %? ",")] "]",
    /// `key: value` is also a plain expression (`%{map | key: value}` is a
    /// cons whose right side is one), so `argument` is just an expression.
    argument: _expression [do_body],
    keyword_argument: KEYWORD_KEY _expression,
    /// Members include quoted names (`:erlang."=:="(a, b)`) and operator functions.
    /// `def`/`defp`/`defmacro`/`defmacrop` only lex as keywords when followed by a
    /// same-line argument (a `member_command_call`); plain member uses lex as `NAME`.
    _member_name:
        NAME | VARIABLE | _member_keyword | STRING
        | "++" | "--" | "+" | "-" | "*" | "**" | "/" | "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">=" | "<>" | "|>"
        | "||" | "&&" | "!" | "^" | "&" | "@" | "=~" | "<-" | "->" | "::" | "//" | "<<<" | ">>>" | "~~~" | "|" | "=",
    _member_keyword:
        "defmodule" | "with" | "do" | "end" | "if" | "unless"
        | "else" | "case" | "cond" | "when" | "fn" | "import" | "use" | "alias" | "require" | "true"
        | "false" | "nil" | "and" | "or" | "not" | "in" | "try" | "rescue" | "catch" | "after" | "for"
        | "receive" | "defprotocol" | "defimpl" | "defguard" | "defguardp" | "defdelegate" | "quote",

    _primary:
        NAME
        | command_call
        | VARIABLE
        | &("quote") quote_expression
        | &(_capture_op "/") operator_ref
        | &("." ".") range_literal
        | keyword_argument
        | ATOM
        | NUMBER
        | STRING
        | SIGIL
        | ELLIPSIS
        | "true"
        | "false"
        | "nil"
        | paren_expression
        | paren_arrow_type
        | list_literal
        | tuple_literal
        | map_literal
        | module_definition
        | definition
        | defguard_definition
        | defdelegate_definition
        | import_statement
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

    paren_expression: "(" ("," | ";" | _statement)* ")",
    /// `&>=/2`, `& &&/2`, `h(== / 2)`: an operator named as a function/arity target.
    operator_ref: _capture_op,
    _capture_op:
        ">=" | ">" | "<=" | "<" | "==" | "!=" | "===" | "!==" | "=~"
        | "&&" | "||" | "and" | "or" | "in" | "<>" | "++" | "--"
        | "*" | "**" | "&&&" | "|||" | "^^^" | "<<<" | ">>>"
        | "|" | "=" | "<-" | "\\\\" | "::" | "//",
    /// `..`: the nullary range expression (`0..-1//1`).
    range_literal: "." ".",
    /// `(-> any)`: a typespec function type with no arguments.
    paren_arrow_type: "(" "->" _expression ")",
    list_literal: "[" [(argument %? ",")] "]",
    tuple_literal: "{" [(argument %? ",")] "}",
    map_literal: "%" [map_name] map_body,
    // `%Ecto.Query{}`, `%URI.t(){}`, `%^struct{}`, `%@struct{}`: struct names.
    map_name: "^" (NAME | keyword_name) | "@" (NAME | keyword_name) | module_name [call_arguments],
    map_body: "{" [(argument %? ",")] "}",
    fn_literal: "fn" fn_clause+ "end",
    /// `try do ... rescue e -> ... after ... end` or `try do: ...`.
    try_expression: "try" ("do" body try_tail* "end" | keyword_argument ("," keyword_argument)*),
    /// `rescue` and `catch` hold clauses like `case`, not plain statements:
    /// `rescue e in RuntimeError -> ...`, `catch kind, reason -> ...`.
    try_tail: "rescue" rescue_clause* | "catch" case_clause* | "after" body | "else" body,
    rescue_clause:
        &("->") "->" _clause_body
        | &("when") ("when" _expression@match)+ "->" _clause_body
        | &(",") "," _expression@match ("," _expression@match)* ("when" _expression@match)* ["->" _clause_body]
        | _expression@match ("," _expression@match)* ["in" _expression] ("when" _expression@match)* ["->" _clause_body],
    /// `for x <- xs, into: %{}, do: x`: generators and keyword options, then an optional block.
    for_expression: "for" _expression ("," _expression)* ["do" body "end"],
    receive_expression:
        "receive" (
            "do" case_clause* ("after" case_clause*)* "end"
            | _macro_arguments
        ),
    bitstring_literal: "<<" [(argument % ",")] ">>",
    // `fn -> x end`: a clause may have no head at all. The bare arrow is its
    // own alternative because `->` can also start an expression (a typespec
    // function type), so the optional head would swallow it.
    fn_clause:
        &("->") "->" _clause_body
        | &("when") ("when" _expression@match)+ "->" _clause_body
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
                if heredoc_interpolated(c, b"\"\"\"", true, 0) { STRING } else { BAD_STRING }
            } else if quoted_interpolated(c, b'"', 0) {
                if eat_kw_colon(c) { KEYWORD_KEY } else { STRING }
            } else {
                BAD_STRING
            }
        }
        b'\'' => {
            if c.peek_at(1) == b'\'' && c.peek_at(2) == b'\'' {
                if heredoc_interpolated(c, b"'''", true, 0) { STRING } else { BAD_STRING }
            } else if quoted_interpolated(c, b'\'', 0) {
                if eat_kw_colon(c) { KEYWORD_KEY } else { STRING }
            } else {
                BAD_STRING
            }
        }
        b'~' if c.starts_with(b"~~~") => {
            c.bump_n(3);
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                BIT_NOT
            }
        }
        b'~' => {
            // `~r/.../iu`, `~w[a b]a`, `~S"""..."""`: the sigil letter opens a
            // literal whose body is opaque. Lowercase sigils interpolate `#{...}`;
            // paired delimiters do not nest (only `\` escapes the close).
            if !c.peek_at(1).is_ascii_alphabetic() {
                c.bump();
                return UNKNOWN;
            }
            if scan_sigil(c, 0) { SIGIL } else { BAD_STRING }
        }
        b':' => {
            if c.peek_at(1) == b':' { c.bump_n(2); return COLONCOLON; }
            c.bump();
            // `:"a b"`, `:'a b'`: a quoted atom is one token.
            if matches!(c.peek(), b'"' | b'\'') {
                let quote = c.peek();
                let _ = quoted_interpolated(c, quote, 0);
                return ATOM;
            }
            // Non-ASCII bytes too: `:olá` is one atom. Must start with an
            // identifier byte so `:!=` and `:!==` stay operator atoms.
            let named = if matches!(c.peek(), b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xFF) {
                c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte >= 0x80 || matches!(byte, b'_' | b'@' | b'?' | b'!'))
            } else {
                0
            };
            if named == 0 {
                // `:==`, `:\\`, `:!=`, `:{}`, `:%{}`: an atom named by punctuation
                // or a balanced bracket group is one token.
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
                        b'|' | b'&' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'=' | b'!' | b'~' | b'^' | b'%' | b'?' | b'@' | b'.' | b'\\' => c.bump(),
                        _ => break,
                    }
                }
            }
            ATOM
        }
        b'0'..=b'9' => { lex::number(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xFF => {
            let start = c.rest();
            let mut length = c.eat_while(|byte| {
                byte.is_ascii_alphanumeric() || byte >= 0x80 || matches!(byte, b'_' | b'?' | b'!')
            });
            // `foo?` and `save!` are one name in Elixir.
            if matches!(c.peek(), b'?' | b'!') && !matches!(c.peek_at(1), b'=') {
                c.bump();
                length += 1;
            }
            // `@` is allowed inside keyword keys (`[ól@: 0]`, `[ó@@!: 0]`), not in bare variables.
            if c.peek() == b'@' {
                let tail = c.rest();
                let mut k = 0usize;
                while k < tail.len()
                    && (tail[k].is_ascii_alphanumeric()
                        || tail[k] >= 0x80
                        || matches!(tail[k], b'_' | b'@' | b'?' | b'!'))
                {
                    k += 1;
                }
                if tail.get(k) == Some(&b':') && tail.get(k + 1) != Some(&b':') {
                    c.bump_n(k + 1);
                    return KEYWORD_KEY;
                }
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
                if kind == KW_NOT && followed_by_arity(c.rest()) {
                    return NAME;
                }
                if is_soft_keyword(kind) {
                    let rest = c.rest();
                    let keep = if matches!(kind, KW_DEFMODULE | KW_DEFPROTOCOL | KW_DEFIMPL) && rest.starts_with(b"(") {
                        true
                    } else {
                        same_line_kw_follows(rest)
                    };
                    if !keep {
                        return NAME;
                    }
                }
                return kind;
            }
            if same_line_arg_follows(c.rest()) {
                return CMD_NAME;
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
        b'\\' if c.peek_at(1) == b'\\' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BACKSLASH }
        }
        b'\\' => { c.bump(); BACKSLASH }
        b'.' if c.peek_at(1) == b'.' && c.peek_at(2) == b'.' => { c.bump_n(3); ELLIPSIS }
        b'.' => { c.bump(); DOT }
        b'=' if c.peek_at(1) == b'=' && c.peek_at(2) == b'=' => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { IDENTICAL }
        }
        b'=' if c.peek_at(1) == b'~' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { MATCH_OP }
        }
        b'=' if c.peek_at(1) == b'>' => { c.bump_n(2); FATARROW }
        b'=' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { EQ }
        }
        b'=' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { ASSIGN }
        }
        b'!' if c.peek_at(1) == b'=' && c.peek_at(2) == b'=' => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { NOT_IDENTICAL }
        }
        b'!' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { NE }
        }
        b'!' => {
            c.bump();
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                BANG
            }
        }
        b'<' if c.peek_at(1) == b'-' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { ARROW_LEFT }
        }
        b'<' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { LE }
        }
        b'<' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { CONCAT }
        }
        b'<' if c.starts_with(b"<<<") => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BIT_LSHIFT }
        }
        b'<' if c.peek_at(1) == b'<' && c.peek_at(2) != b'<' => { c.bump_n(2); LSHIFT }
        b'<' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { LT }
        }
        b'>' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { GE }
        }
        b'>' if c.starts_with(b">>>") => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BIT_RSHIFT }
        }
        b'>' if c.peek_at(1) == b'>' && c.peek_at(2) != b'>' => { c.bump_n(2); RSHIFT }
        b'>' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { GT }
        }
        b'+' if c.peek_at(1) == b'+' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { LIST_CONCAT }
        }
        b'+' => {
            c.bump();
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                PLUS
            }
        }
        b'-' if c.peek_at(1) == b'>' => { c.bump_n(2); ARROW }
        b'-' if c.peek_at(1) == b'-' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { LIST_SUB }
        }
        b'-' => {
            c.bump();
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                MINUS
            }
        }
        b'*' if c.peek_at(1) == b'*' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { POW }
        }
        b'*' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { STAR }
        }
        b'/' if c.peek_at(1) == b'/' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { RANGE_STEP }
        }
        b'/' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { SLASH }
        }
        b'|' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                PIPE
            }
        }
        b'|' if c.starts_with(b"|||") => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BIT_OR }
        }
        b'|' if c.peek_at(1) == b'|' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { OR }
        }
        b'|' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { PIPE_SEP }
        }
        b'&' if c.starts_with(b"&&&") => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BIT_AND }
        }
        b'&' if c.peek_at(1) == b'&' => {
            c.bump_n(2);
            if eat_kw_colon(c) { KEYWORD_KEY } else { AND }
        }
        b'&' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { AMP }
        }
        b'^' if c.peek_at(1) == b'^' && c.peek_at(2) == b'^' => {
            c.bump_n(3);
            if eat_kw_colon(c) { KEYWORD_KEY } else { BIT_XOR }
        }
        b'^' => {
            c.bump();
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                CARET
            }
        }
        b'%' if c.starts_with(b"%{}")
            && c.peek_at(3) == b':'
            && matches!(c.peek_at(4), b' ' | b'\t' | b'\r' | b'\n') =>
        {
            c.bump_n(4);
            KEYWORD_KEY
        }
        b'%' => {
            c.bump();
            if eat_kw_colon(c) { KEYWORD_KEY } else { PERCENT }
        }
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
        b'@' => {
            c.bump();
            if eat_kw_colon(c) {
                KEYWORD_KEY
            } else if followed_by_arity(c.rest()) {
                NAME
            } else {
                AT
            }
        }
        _ => UNKNOWN,
    }
}

/// A double- or single-quoted literal (which may span multiple lines in Elixir),
/// with `#{...}` interpolation read as part of it.
fn quoted_interpolated(c: &mut Cursor, quote: u8, nest: u32) -> bool {
    c.bump();
    loop {
        if c.at_end() {
            return false;
        }
        let byte = c.peek();
        if byte == b'\\' {
            c.bump();
            c.bump_char();
        } else if byte == quote {
            c.bump();
            return true;
        } else if byte == b'#' && c.peek_at(1) == b'{' && nest < 32 {
            if !eat_interpolation(c, nest + 1) {
                return false;
            }
        } else {
            c.bump_char();
        }
    }
}

/// A `"""..."""` or `'''...'''` heredoc, optionally handling `#{...}` interpolation
/// (which may itself contain nested heredocs, strings, or sigils).
fn heredoc_interpolated(c: &mut Cursor, delim: &[u8], interp: bool, nest: u32) -> bool {
    c.bump_n(3);
    loop {
        if c.at_end() {
            return false;
        }
        if c.peek() == b'\\' {
            c.bump();
            c.bump_char();
            continue;
        }
        if interp && c.peek() == b'#' && c.peek_at(1) == b'{' && nest < 32 {
            if !eat_interpolation(c, nest + 1) {
                return false;
            }
            continue;
        }
        if c.starts_with(delim) {
            c.bump_n(3);
            return true;
        }
        c.bump_char();
    }
}

/// Scan a sigil starting at `~`: lowercase sigils interpolate `#{...}`,
/// uppercase sigils are raw, and paired delimiters do not nest.
fn scan_sigil(c: &mut Cursor, nest: u32) -> bool {
    let interp = c.peek_at(1).is_ascii_lowercase();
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
        if !heredoc_interpolated(c, triple, interp, nest) {
            return false;
        }
    } else {
        if c.at_end() {
            return false;
        }
        let open = c.peek();
        let close = match open {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            b'<' => b'>',
            other => other,
        };
        c.bump();
        loop {
            if c.at_end() {
                return false;
            }
            let byte = c.peek();
            if byte == b'\\' {
                c.bump();
                c.bump_char();
                continue;
            }
            if interp && byte == b'#' && c.peek_at(1) == b'{' && nest < 32 {
                if !eat_interpolation(c, nest + 1) {
                    return false;
                }
                continue;
            }
            c.bump_char();
            if byte == close {
                break;
            }
        }
    }
    c.eat_while(|byte| byte.is_ascii_alphabetic());
    true
}

/// Consume `#{...}` interpolation body, handling nested braces, strings,
/// heredocs, sigils, char literals, and `#` line comments.
fn eat_interpolation(c: &mut Cursor, nest: u32) -> bool {
    c.bump_n(2);
    let mut depth = 1u32;
    let mut prev_id = false;
    while !c.at_end() && depth > 0 {
        let byte = c.peek();
        match byte {
            b'{' => {
                depth += 1;
                c.bump();
                prev_id = false;
            }
            b'}' => {
                depth -= 1;
                c.bump();
                prev_id = false;
            }
            b'#' if c.peek_at(1) == b'{' => {
                depth += 1;
                c.bump_n(2);
                prev_id = false;
            }
            b'#' => {
                while !c.at_end() && c.peek() != b'\n' {
                    c.bump_char();
                }
                prev_id = false;
            }
            b'"' if c.starts_with(b"\"\"\"") => {
                if !heredoc_interpolated(c, b"\"\"\"", true, nest) {
                    return false;
                }
                prev_id = false;
            }
            b'\'' if c.starts_with(b"'''") => {
                if !heredoc_interpolated(c, b"'''", true, nest) {
                    return false;
                }
                prev_id = false;
            }
            b'"' => {
                if !quoted_interpolated(c, b'"', nest) {
                    return false;
                }
                prev_id = false;
            }
            b'\'' => {
                if !quoted_interpolated(c, b'\'', nest) {
                    return false;
                }
                prev_id = false;
            }
            b'~' if c.peek_at(1).is_ascii_alphabetic() => {
                if !scan_sigil(c, nest) {
                    return false;
                }
                prev_id = false;
            }
            b'?' if !prev_id && !matches!(c.peek_at(1), b' ' | b'\t' | b'\r' | b'\n' | 0) => {
                c.bump();
                if c.peek() == b'\\' {
                    c.bump();
                }
                c.bump_char();
                prev_id = false;
            }
            _ => {
                prev_id = byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
                c.bump_char();
            }
        }
    }
    depth == 0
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
        b"quote" => KW_QUOTE,
        _ => NAME,
    }
}

/// True when horizontal whitespace + `/` + horizontal whitespace + digit follows,
/// identifying an operator-arity reference (`&+/2`, `&!/1`, `&not/1`, `h(+ / 2)`).
fn followed_by_arity(rest: &[u8]) -> bool {
    let mut i = 0usize;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
        i += 1;
    }
    if rest.get(i) != Some(&b'/') {
        return false;
    }
    i += 1;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
        i += 1;
    }
    rest.get(i).is_some_and(u8::is_ascii_digit)
}

/// Consume a trailing `:` followed by whitespace (keyword-list key after
/// a quoted string or operator, e.g. `"~~~": 1`, `&&&: 2`), leaving `:atom`
/// tokens like `x=:ok` untouched.
fn eat_kw_colon(c: &mut Cursor) -> bool {
    if c.peek() == b':' && matches!(c.peek_at(1), b' ' | b'\t' | b'\r' | b'\n') {
        c.bump();
        true
    } else {
        false
    }
}

/// True for Elixir macro keywords that are valid variable names and
/// parenthesised calls (`case = ...`, `[alias]`, `with(...)`, `import(:lists)`).
fn is_soft_keyword(kind: Kind) -> bool {
    matches!(
        kind,
        KW_DEFMODULE
            | KW_DEFPROTOCOL
            | KW_DEFIMPL
            | KW_DEF
            | KW_DEFP
            | KW_DEFMACRO
            | KW_DEFMACROP
            | KW_DEFGUARD
            | KW_DEFGUARDP
            | KW_DEFDELEGATE
            | KW_IMPORT
            | KW_USE
            | KW_ALIAS
            | KW_REQUIRE
            | KW_IF
            | KW_UNLESS
            | KW_CASE
            | KW_COND
            | KW_WITH
            | KW_FOR
            | KW_TRY
            | KW_RECEIVE
            | KW_QUOTE
    )
}

/// Does a keyword form continue on the same line (with an argument or `do`)?
fn same_line_kw_follows(rest: &[u8]) -> bool {
    if same_line_arg_follows(rest) {
        return true;
    }
    let mut i = 0usize;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
        i += 1;
    }
    if i == 0 || i >= rest.len() {
        return false;
    }
    let tail = &rest[i..];
    tail.starts_with(b"do")
        && !tail.get(2).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b':' || *b == b'?' || *b == b'!')
}

/// Does a parenless call argument begin on the same line after horizontal space?
/// Matches Elixir's own rule: `foo bar`, `foo "x"`, `foo -1`, `@opts [a: 1]`
/// start a command call, while `foo\nbar`, `foo + bar`, `foo = bar`, `foo do`,
/// `foo end`, `foo when g`, and `foo in xs` do not.
fn same_line_arg_follows(rest: &[u8]) -> bool {
    let mut i = 0usize;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t') {
        i += 1;
    }
    if i == 0 || i >= rest.len() {
        return false;
    }
    let tail = &rest[i..];
    match tail[0] {
        b'"' | b'\'' | b'0'..=b'9' | b'%' | b'{' | b'[' | b'(' | b'@' => true,
        b'?' => tail.get(1).is_some_and(|b| !b.is_ascii_whitespace()),
        b':' => tail.get(1) != Some(&b':'),
        b'<' => tail.get(1) == Some(&b'<') && tail.get(2) != Some(&b'<'),
        b'!' => tail.get(1) != Some(&b'='),
        b'^' => !(tail.get(1) == Some(&b'^') && tail.get(2) == Some(&b'^')),
        b'&' => tail.get(1) != Some(&b'&'),
        b'~' => tail.get(1).is_some_and(u8::is_ascii_alphabetic) || tail.starts_with(b"~~~"),
        b'-' => tail.get(1).is_some_and(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'-' | b'>')),
        b'+' => tail.get(1).is_some_and(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'+')),
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xFF => {
            let mut j = 1usize;
            while j < tail.len()
                && (tail[j].is_ascii_alphanumeric() || tail[j] >= 0x80 || matches!(tail[j], b'_' | b'?' | b'!'))
            {
                j += 1;
            }
            if tail.get(j) == Some(&b':') && tail.get(j + 1) != Some(&b':') {
                return true;
            }
            let word = &tail[..j];
            if matches!(
                word,
                b"do" | b"end" | b"else" | b"rescue" | b"catch" | b"after" | b"when" | b"and" | b"or" | b"in"
            ) {
                return false;
            }
            if word == b"not" {
                let mut k = j;
                while k < tail.len() && matches!(tail[k], b' ' | b'\t') {
                    k += 1;
                }
                if tail[k..].starts_with(b"in")
                    && !tail.get(k + 2).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::ELIXIR;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    fn error_count(src: &str) -> usize {
        let mut ws = Workspace::default();
        let _ = ws.parse(src.as_bytes(), &ELIXIR, &Budget::default());
        ws.tree
            .nodes
            .iter()
            .filter(|n| n.kind == ERROR || (n.flags & HAS_ERROR != 0 && n.flags & TOKEN != 0))
            .count()
    }

    #[test]
    fn parenless_commands_do_blocks_and_attr_boundaries() {
        let src = r#"
defmodule Demo do
  @opts [migrate: true]

  def check do
    assert_format "<<foo::binary()>>", "<<foo::binary>>", @opts
    assert_same "<<foo::binary>>", @opts
  end

  def routes(actions, path, ctrl, opts) do
    Enum.each(actions, fn
      :show ->
        get path, ctrl, :show, opts
      :update ->
        patch path, ctrl, :update, opts
        put path, ctrl, :update, Keyword.put(opts, :as, nil)
    end)
  end

  test "custom do block" do
    test_module do
      @type my_type :: integer()
    end
  end

  stderr_test "--help smoke test", %{cli: cli} do
    assert cli == :ok
  end
end
"#;
        assert_eq!(error_count(src), 0);
    }

    #[test]
    fn operator_defs_clause_modules_guards_soft_keywords_and_unicode() {
        let src = r#"
defmodule FormsAndGuards do
  defmacro unquote(:{})(args), do: error!([args])
  defmacro ^var, do: error!([var])
  defmacro left = right, do: error!([left, right])
  def left &&& right, do: :erlang.band(left, right)

  defguard unquote(:is_ok)(x) when x === :ok and x !== :error

  @spec foo(...) :: [integer, ...]
  def foo(x \\ (
    default = 1
    default
  )), do: x

  def inspect_pid(pid) do
    with info when is_list(info) <- Process.info(pid, [:dictionary]),
         dict when not is_nil(dict) <- List.keyfind(info, :dictionary, 0) do
      dict
    end
  end

  def misc(ref) do
    assert with(x when x < 2 when x == 1 <- 1, do: :ok) == :ok
    assert [List, String] = import(Elixir.{List, unquote(:String)})
    assert [] = import(List.{})
    assert :lists = import(:lists)
    assert :erlang."=:="(1, 1)
    receive do: ({:DOWN, ^ref, _, _, _} -> :ok)
    ops = ["~~~": 1, &&&: 2, |||: 2, "^^^": 2, <<<: 2, >>>: 2]
    case = [ólá: 0, ólá?: 1, ól@: 2, こんにちは世界: 3]
    alias = case
    {ops, alias}
  end

  def dynamic do
    {:module, _, bytecode, _} =
      defmodule Inner do
        @type my_type :: %URI.t(){}
        use ExUnit.Case
        def foo, do: :bar
      end
    assert_raise ArgumentError, fn ->
      defmodule Broken do
        def test(_ \\ default = 1), do: default
      end
    end
    write_beam(defmodule Inline do
      def a, do: 1
    end)
    bytecode
  end
end
"#;
        assert_eq!(error_count(src), 0);
    }

    #[test]
    fn heredoc_sigil_interp_op_atoms_pow_and_special_kw_keys() {
        let src = r##"
defmodule LexerForms do
  for verb <- [:get, :head] do
    @doc """
    Route for #{verb}.
    #{if verb == :head do
      """
      By default, `Plug.Head` is included,
      which converts HEAD requests.
      """
    end}
    """
    def route(unquote(verb)), do: :ok
  end

  @spec pow(integer, non_neg_integer) :: integer
  def pow(base, exponent), do: base ** exponent

  def literals(schema, route_base) do
    ops = [:\\, :!=, :!==, :===, :==, :<-]
    kws = [@: 1, %: :%{}, %{}: :%, **: 2]
    r1 = ~r{\n1{1\}23}
    r2 = ~r((1\)(2\)3)
    s1 = ~s|live "#{route_base}/:#{schema.opts[:primary_key] || :id}", Show|
    m1 = capture("line1
      line2")
    {ops, kws, r1, r2, s1, m1}
  end
end
"##;
        assert_eq!(error_count(src), 0);
    }

    #[test]
    fn op_captures_nullary_range_multi_guards_dynamic_imports_and_pipes() {
        let src = r##"
defmodule GrammarForms do
  defmacro @{:__aliases__, _meta, _args}, do: :ok
  defmacro (..), do: 0..-1//1

  def captures_and_ranges(xs) do
    a = Enum.max(xs, &>=/2)
    b = Enum.min(xs, &<=/2)
    c = is_function(&+/2) and is_function(& &&/2) and is_function(&and/2)
    d = Enum.intersperse(.., true)
    e = (..) == 0..-1//1
    h(== / 2)
    {a, b, c, d, e}
  end

  def guards_and_clauses(x, opts, clauses) do
    with {:ok, v} <- Map.fetch(opts, :k) do
      v
    else
      other when is_atom(other) -> :atom
      {:error, msg} when is_list(msg) when is_tuple(msg) -> :err
    end

    case x do
      :foo -> :a
      y when is_integer(y) when is_atom(y) and is_integer(y) -> :b
    end

    case x do
      unquote(clauses)
    end
  end

  def dynamic_imports_and_pipes(quoted_module, opts, args, guard, receive_clause) do
    quote do
      import unquote(quoted_module), unquote(opts)
      use ExUnit.Case, ExUnit.Case.__keys__(unquote(opts))
      import :lists, dynamic_opts()
      receive 1
    end

    _ = (@1).foo
    _ = @Upper
    args
    |> if do
      :yes
    else
      :no
    end

    Kernel.defp __select__(data) when :erlang.unquote(guard)(data) do
      receive do
        unquote(receive_clause)
      end
    end

    fn {mod, guard} ->
      Kernel.defp __inner__(data) when :erlang.unquote(guard)(data) do
        Elixir.Kernel.@(impl(true))
        "#{mod}:#{compiled?}\n"
      end
    end

    quote do
      1
      2

      (
        :foo
        :bar
      )

      3
    end
  end
end
"##;
        assert_eq!(error_count(src), 0);
    }
}
