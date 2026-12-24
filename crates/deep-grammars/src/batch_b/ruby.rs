//! Ruby through `grammar!`: one of Field 6's four languages (Ruby, PHP, Swift,
//! Scala).
//!
//! The grammar is statement-oriented and `end`-delimited, so no layout rule is
//! needed: a line break is whitespace, and a block ends at the keyword that
//! closes it (`end`, `}`, `]`, `)`). Node names follow Tree-sitter's Ruby where
//! that costs nothing; the tree is not the same tree.
//!
//! What the DSL covers here:
//!
//! - **Blocks and bodies.** `body: _statement*` stops at whatever cannot start
//!   a statement, which is exactly the closing keyword, so `def`, `class` and
//!   `if` bodies are plain sequences of statements. `begin ... rescue ...
//!   ensure ... end` and `case ... when ... else ... end` are ordinary rules
//!   with optional clauses, and a block is its own `begin` (`do ... rescue ...
//!   end`).
//! - **Expression statements do the assignment.** Assignment is the loosest
//!   row of one precedence table and postfix calls, members, indexes and
//!   blocks are the tightest, so `a = b = 1`, `a += 1`, `x.y = 1` and
//!   `xs.each { |x| ... }` all parse without special statement forms.
//!   Multiple assignment (`a, b = 1, 2`, `target, *rest = xs`, `encoding, =`)
//!   is its own statement rule, because its left side is a list.
//! - **Blocks are postfix operators.** `xs.each { |x| ... }` and `xs.each do
//!   |x| ... end` are `call_with_block` rows, because a `{` after an operand
//!   is a block and at the start of a statement it is a hash.
//! - **A call is `arguments`; a command call is a statement.** `foo(1, a: 2)`
//!   is a `call` node. A command call (`raise ArgumentError, "no"`,
//!   `FileUtils.mv a, b, **opts`) is also a `call`, taken when a comma proves
//!   the list is arguments. A single literal argument (`raise "no"`,
//!   `foo :sym`, `rand 1000`) is a postfix row, so `print ' ' * w` stays a
//!   product of a call and `w`. A bare name argument (`puts x`) is still two
//!   statements: no token tells "a name, then a statement" from "a name, then
//!   an argument".
//! - **A string's fields are code.** A double-quoted string or a backtick is
//!   an `interpolated_string` over `string_start`, its text and one
//!   `interpolation` per `#{...}` field, and a field is ordinary code again --
//!   so a call written in a field is an ordinary `call` node, a brace closes
//!   at its own depth, and a nested string opens its own frames. `%q(...)`,
//!   `%w[...]` and heredocs stay one token each.
//!
//! What the DSL cannot express, and how it is handled here instead:
//!
//! - **Line breaks are lexer state.** Ruby decides by the line break alone
//!   whether `if` opens a statement or modifies one, and whether a `(` after a
//!   method name is a parameter list or the body's own parenthesis. The step
//!   lexer keeps a line-start flag and a def-header flag and hands the parser
//!   two different tokens, so no grammar rule has to guess: `if` after an
//!   operand is `if_modifier`, at a line start it is `if`, and after `=` it is
//!   `if_value` (the same statement shape, used as a value).
//! - **Heredocs are a lexer state.** The terminator is a line that equals the
//!   delimiter, and it arrives after the token that started the heredoc. The
//!   step lexer scans `<<~EOS` to its terminator, deciding heredoc against
//!   `<<` from the delimiter's shape and from [`Cursor::previous`]: after an
//!   operand it is a heredoc only when the rest of the line is blank
//!   (`abort <<MESSAGE`), and otherwise it shifts.
//! - **Regex against division.** `/` starts a regex where an operand cannot
//!   end or a line starts, and divides elsewhere. A regex whose closing slash
//!   exists anywhere in the file may hold line breaks, which is what an
//!   extended `/x` pattern needs and what keeps a division from running away.
//!   One regex is one token; its groups are not a tree.
//! - **A symbol and a label share `:`.** `:name` is one `symbol` token, and
//!   `key: value` is a label. The lexer tells them apart by the space before
//!   the colon, so `attr_reader :name` is a symbol while `{a: 1}` is a label.
//! - **A constant is its own token.** The lexer separates `Foo` from `foo`,
//!   which is what makes `rescue Foo` an exception list and `rescue` followed
//!   by a body starting with a name an empty list.
//! - **A decision sees three tokens.** `&(...)` predicates start the
//!   alternatives that share a prefix: a hash/argument label (`&(_name ":")`)
//!   against an expression, and a multiple assignment or command call against
//!   a plain expression statement.
//! - **One kind per rule**, so `if` and `unless` are two rules, not one
//!   labelled alternative, and an operator row names a kind no rule already
//!   owns.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { RUBY {
    name = "ruby";
    lex = lex;

    /// A double-quoted string or a backtick is text with `#{...}` fields, and a
    /// field is code again. `BODY` is the text between fields; `FIELD` is the
    /// code inside one, and it ends at the `}` that matches its own `#{` at the
    /// field's bracket depth, so `"#{ {a: 1}[:a] }"` closes at its own brace
    /// and a nested string opens its own frames.
    modes {
        BODY = lex_string_body,
        FIELD = lex_interpolation,
    }
    switch STRING_START => push BODY;
    switch STRING_END => pop;
    switch BAD_STRING => pop BODY;
    switch INTERPOLATION_START => push FIELD;
    switch INTERPOLATION_END => pop;

    tokens {
        LPAREN = "(" open parens,
        /// The `(` of a `def` header: a `(` on the def's own line and after its
        /// name is the parameter list, while one on a later line belongs to the
        /// body. Ruby decides this question by the line break, and so does the
        /// lexer, which keeps the two apart as two tokens.
        PARAMETERS_OPEN = "parameters_paren",
        /// The `=` of a Ruby 3.0 parameterless endless method (`def self.name = "X"`),
        /// preceded by horizontal space so setter names (`def name=(v)`) keep `=`.
        ENDLESS_ASSIGN = "endless_eq",
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        IDENT = "identifier",
        /// A name that starts uppercase: a constant, and the only thing that can
        /// name an exception in `rescue Foo`. The lexer tells the two apart, so
        /// `rescue` followed by `raise` is a body, not an exception list.
        CONST = "constant",
        NUMBER = "number",
        STRING = "string",
        SYMBOL = "simple_symbol",
        /// `[]`: an empty array, or the name of an index method.
        INDEX_NAME = "[]",
        INSTANCE_VAR = "instance_variable",
        CLASS_VAR = "class_variable",
        GLOBAL_VAR = "global_variable",
        REGEX = "regex",
        /// A string, symbol, regex or heredoc with no end.
        BAD_LITERAL = "bad_literal" bad,
        /// The opening quote of a string whose `#{...}` fields are code.
        STRING_START = "string_start",
        /// The bytes between two fields.
        STRING_CONTENT = "string_content",
        /// The `#{` that opens a field: code again until its own `}`.
        INTERPOLATION_START = "#{" open interpolation,
        /// The `}` that closes a field at the field's own bracket depth.
        INTERPOLATION_END = "interpolation_end" close interpolation,
        /// The closing quote of such a string.
        STRING_END = "string_end",
        /// A string that cannot close before the end of the file.
        BAD_STRING = "bad_string" bad,

        KW_ALIAS = "alias",
        KW_BEGIN = "begin",
        KW_BREAK = "break",
        KW_CASE = "case",
        KW_CLASS = "class",
        KW_DEF = "def",
        KW_DO = "do",
        /// `defined?` is a keyword operator, not a method called `defined`.
        KW_DEFINED = "defined?",
        KW_ELSE = "else",
        KW_ELSIF = "elsif",
        KW_END = "end",
        KW_ENSURE = "ensure",
        KW_FALSE = "false",
        KW_FOR = "for",
        KW_IF = "if",
        /// `if` after an expression on the same line: `x = 1 if y`. The lexer
        /// tells the two apart by whether a line break came before the word,
        /// because a Ruby line break ends the statement unless a modifier
        /// follows it.
        MOD_IF = "if_modifier",
        /// `if` where a value is wanted: `x = if cond ... end`, `f(if a then b end)`.
        IF_VALUE = "if_value",
        MOD_UNLESS = "unless_modifier",
        MOD_WHILE = "while_modifier",
        MOD_UNTIL = "until_modifier",
        MOD_RESCUE = "rescue_modifier",
        /// `begin ... end` as a value: `x = begin ... end`.
        MOD_BEGIN = "begin_modifier",
        /// `or return`, `and next`: a jump in operand position.
        MOD_RETURN = "return_modifier",
        MOD_BREAK = "break_modifier",
        MOD_NEXT = "next_modifier",
        KW_IN = "in",
        KW_MODULE = "module",
        KW_NEXT = "next",
        KW_NIL = "nil",
        KW_RESCUE = "rescue",
        KW_RETURN = "return",
        KW_SELF = "self",
        KW_SUPER = "super",
        KW_THEN = "then",
        KW_TRUE = "true",
        KW_UNDEF = "undef",
        KW_UNLESS = "unless",
        KW_UNTIL = "until",
        KW_WHEN = "when",
        KW_WHILE = "while",
        KW_YIELD = "yield",
        /// `and`, `or` and `not`: word operators.
        KW_AND = "and",
        KW_OR = "or",
        KW_NOT = "not",
        /// Methods that take a path: `require`, `load`, `include`.
        KW_REQUIRE = "require",
        KW_REQUIRE_RELATIVE = "require_relative",
        /// `load` only where a statement starts: `x = load(...)` and
        /// `load.setup` are method calls, and `load "f.rb"` is a require.
        KW_LOAD = "load",
        KW_INCLUDE = "include",
        KW_EXTEND = "extend",
        KW_PREPEND = "prepend",

        SEMI = ";",
        COMMA = ",",
        DOT = ".",
        SAFE_DOT = "&.",
        COLON = ":",
        COLONCOLON = "::",
        QUESTION = "?",
        FATARROW = "=>",
        ARROW = "->",
        ASSIGN = "=",
        PLUS_EQ = "+=",
        MINUS_EQ = "-=",
        STAR_EQ = "*=",
        SLASH_EQ = "/=",
        PERCENT_EQ = "%=",
        STARSTAR_EQ = "**=",
        AMP_EQ = "&=",
        PIPE_EQ = "|=",
        CARET_EQ = "^=",
        ANDAND_EQ = "&&=",
        OROR_EQ = "||=",
        SHL_EQ = "<<=",
        SHR_EQ = ">>=",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        STARSTAR = "**",
        SLASH = "/",
        PERCENT = "%",
        PIPE = "|",
        AMP = "&",
        CARET = "^",
        TILDE = "~",
        BANG = "!",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        CMP = "<=>",
        EQ = "==",
        TEQ = "===",
        NE = "!=",
        MATCH = "=~",
        NMATCH = "!~",
        ANDAND = "&&",
        OROR = "||",
        SHL = "<<",
        SHR = ">>",
        DOTDOT = "..",
        ELLIPSIS = "...",
    }
