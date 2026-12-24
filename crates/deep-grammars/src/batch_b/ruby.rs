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

    program: _statement*,

    _statement:
        &(_left_target ",") multiple_assignment
        | &("*" _name "=") splat_assignment
        | &(_callable _command_argument ",") command_call
        | require_statement
        | alias_statement
        | undef_statement
        | include_statement
        | singleton_class_definition
        | module_definition
        | class_definition
        | method_definition
        | if_statement
        | unless_statement
        | while_statement
        | until_statement
        | for_statement
        | case_statement
        | begin_statement
        | return_statement
        | break_statement
        | next_statement
        | ";"
        | expression_statement,

    // ---- top-level statements ----

    require_statement: ("require" | "require_relative" | "load") _expression _modifier*,
    /// `alias new old`, with both sides a name, a symbol or a global.
    alias_statement: "alias" _alias_target _alias_target,
    _alias_target: SYMBOL | GLOBAL_VAR | INSTANCE_VAR | setter_name | _method_ident,
    undef_statement: "undef" (_alias_target % ","),
    include_statement: ("include" | "extend" | "prepend") (_constant_path | parenthesized_expression) ("," _constant_path)*,

    /// `class << self`: reopening the singleton class.
    singleton_class_definition: "class" "<<" _expression body "end" _modifier*,
    module_definition: "module" _constant_path body "end" _modifier*,
    class_definition: "class" _constant_path ["<" _expression] body "end" _modifier*,
    method_definition: "def" method_name [parameters] (ENDLESS_ASSIGN _expression _modifier* | method_body),
    method_body: body rescue_clause* [else_clause] [ensure_clause] "end" _modifier*,
    /// `def foo`, `def self.foo` and `def IRB.start`: the receiver is taken only
    /// when a dot really follows it, so a plain `def foo` never reads the body
    /// as a receiver.
    method_name:
        "self" ("." | "::") _method_name_tail
        | &(_name ("." | "::")) _name ("." | "::") _method_name_tail
        | _method_name_tail,
    _method_name_tail: setter_name | index_method_name | _method_ident,
    setter_name: IDENT "=",
    index_method_name: "[]" ["="],
    /// `def +(other)`, `def <=>(other)`, `def ~`: an operator is a method name.
    _method_ident: IDENT | CONST | "~" | "+" | "-" | "*" | "/" | "%" | "**" | "==" | "===" | "!=" | "!"
        | "<" | ">" | "<=" | ">=" | "<=>" | "=~" | "!~" | "<<" | ">>" | "&" | "|" | "^",
    parameters: PARAMETERS_OPEN [_parameter_list] ")",
    _parameter_list: _parameter %? ",",
    _parameter:
        double_splat_parameter
        | splat_parameter
        | block_parameter
        | destructured_parameter
        | keyword_parameter
        | _name ["=" _expression@assign],
    splat_parameter: "*" [_name],
    double_splat_parameter: "**" [_name | "nil"],
    block_parameter: "&" _name,
    keyword_parameter: _name ":" [_expression],
    destructured_parameter: "(" [_parameter_list] ")",
    _constant_path: CONST ("::" _name)*,

    /// Statements up to whatever closes the construct: a keyword such as `end`,
    /// or the bracket of a block.
    body: _statement*,

    if_statement: "if" _expression [then_token] body elsif_clause* [else_clause] "end",
    elsif_clause: "elsif" _expression [then_token] body,
    else_clause: "else" body,
    then_token: "then",
    unless_statement: "unless" _expression [then_token] body [else_clause] "end",
    while_statement: "while" _expression ["do"] body "end",
    until_statement: "until" _expression ["do"] body "end",
    for_statement: "for" (_name % ",") "in" _expression ["do"] body "end",

    case_statement: "case" [_expression] when_clause+ [else_clause] "end",
    when_clause: "when" (_argument % ",") [then_token] body,

    begin_statement: "begin" body rescue_clause* [else_clause] [ensure_clause] "end",
    rescue_clause: "rescue" [_exception_list] ["=>" _name] body,
    _exception_list: _constant_path ("," _constant_path)*,
    ensure_clause: "ensure" body,

    return_statement: "return" [_return_arguments] _modifier*,
    _return_arguments: (_return_argument ("," _return_argument)*),
    _return_argument: splat_argument | _expression,
    break_statement: "break" _modifier*,
    next_statement: "next" _modifier*,
    expression_statement: _expression _modifier*,

    /// `a, b = 1, 2`, `a, *rest = xs`, `encoding, = split(:)`: one `=` with a
    /// list on each side. The comma in the left list is what tells it apart
    /// from a plain assignment, so the two rules cannot both match.
    multiple_assignment: _left_list "=" _right_list,
    splat_assignment: splat_argument "=" _right_list,
    _right_list: (splat_argument | _expression) ("," (splat_argument | _expression))*,
    splat_argument: "*" _expression,
    _left_list: _left_target ("," [_left_target | splat_target])+,
    splat_target: "*" [_left_target],
    _left_target: precedence _primary {
        index: postfix subscript => element_reference,
        member: postfix "." _property => member,
        safe_member: postfix "&." _property => member,
        scope: postfix "::" _property => scope,
    },

    /// A call without parentheses: `raise ArgumentError, "no"`, `load(a, **opts)`.
    /// It takes the comma list as its arguments, which is what tells it apart
    /// from two statements on one line; a single argument stays an ordinary
    /// expression statement, which costs the tree a `call` node and no error.
    command_call: _callable _command_arguments _modifier*,
    /// A call with one literal argument and no comma: `raise "no"`, `foo :sym`.
    _bare_argument: STRING | interpolated_string | SYMBOL | NUMBER,
    _callable: _name ("." _property | "::" _property)*,
    _command_arguments: _command_argument ("," _command_argument)+,
    _command_argument:
        double_splat_argument
        | splat_argument
        | block_argument
        | &(_expression@bor "=>") arrow_pair
        | &(_name ":") label_argument
        | _expression,

    /// What follows a statement on its own line: `x if y`, `x while y`,
    /// `value rescue fallback`.
    _modifier: if_modifier | unless_modifier | while_modifier | until_modifier | rescue_modifier,
    if_modifier: "if_modifier" _expression,
    unless_modifier: "unless_modifier" _expression,
    while_modifier: "while_modifier" _expression,
    until_modifier: "until_modifier" _expression,
    rescue_modifier: "rescue_modifier" _expression,

    // ---- blocks ----

    brace_block: "{" [block_parameters] _block_body "}",
    do_block: "do" [block_parameters] _block_body "end",
    /// A block is its own `begin`: `do ... rescue ... ensure ... end`.
    _block_body: _statement* rescue_clause* [else_clause] [ensure_clause],
    block_parameters: "|" [_parameter_list] "|",

    // ---- expressions ----

    _expression: precedence _primary {
        assign: right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**=" | "&=" | "|=" | "^=" | "&&=" | "||=" | "<<=" | ">>=" => assignment,
        cond: postfix "?" _expression ":" _expression@assign => conditional,
        word_or: left "or" => binary,
        word_and: left "and" => binary,
        range: left ".." | "..." => range,
        or: left "||" => binary,
        and: left "&&" => binary,
        bor: left "|" => binary,
        xor: left "^" => binary,
        band: left "&" => binary,
        eq: left "==" | "!=" | "===" | "=~" | "!~" | "<=>" => binary,
        cmp: left "<" | ">" | "<=" | ">=" => binary,
        shift: left "<<" | ">>" => binary,
        add: left "+" | "-" => binary,
        mul: left "*" | "/" | "%" => binary,
        exp: right "**" => binary,
        unary: prefix "!" | "-" | "+" | "~" | "not" => unary,
        range_from: prefix ".." | "..." => range,
        block: postfix brace_block => call_with_block,
        do_block: postfix do_block => call_with_block,
        call: postfix arguments => call,
        call_through: postfix "." arguments => call,
        bare_call: postfix _bare_argument => call,
        index: postfix subscript => element_reference,
        member: postfix "." _property => member,
        safe_member: postfix "&." _property => member,
        scope: postfix "::" _property => scope,
    },

    _primary:
        _literal
        | _variable
        | _name
        | "self"
        | parenthesized_expression
        | array
        | hash
        | super_call
        | yield_expression
        | lambda
        | absolute_constant
        | interpolated_string
        | conditional_value
        | begin_value
        | jump_expression
        | defined_expression
        | "[]",

    _literal: NUMBER | STRING | SYMBOL | REGEX | "nil" | "true" | "false",
    /// `x = begin ... end`: the same clauses as `begin`, in operand position.
    begin_value: "begin_modifier" body rescue_clause* [else_clause] [ensure_clause] "end",
    /// `block_given? or return enum_for(...)`: a jump where a value is wanted.
    jump_expression: "return_modifier" [_return_arguments] | "break_modifier" | "next_modifier",
    /// `defined?(x)` and `defined? x`, which are keywords in Ruby.
    defined_expression: "defined?" [defined_parentheses] [_expression],
    defined_parentheses: "(" _expression ")",
    /// `x = if cond then 1 else 2 end`: an `if` that is not at a line start is
    /// a value, and its `end` closes it rather than a statement.
    conditional_value: "if_value" _expression [then_token] body elsif_clause* [else_clause] "end",
    /// A double-quoted string or a backtick: its fields are expressions.
    interpolated_string: STRING_START _string_body STRING_END,
    _string_body: (STRING_CONTENT | interpolation)*,
    interpolation: "#{" _expression _modifier* INTERPOLATION_END,
    _name: IDENT | CONST,
    _variable: INSTANCE_VAR | CLASS_VAR | GLOBAL_VAR,
    super_call: "super" [arguments],
    yield_expression: "yield" [arguments],
    parenthesized_expression: "(" _expression _modifier* ")",
    lambda: "->" [lambda_parameters | parameters] (brace_block | do_block),
    lambda_parameters: "(" [_parameter_list] ")",
    absolute_constant: "::" _constant_path,
    array: "[" [_argument %? ","] "]",
    hash: "{" [_hash_entry %? ","] "}",
    _hash_entry: &(_name ":") label_pair | double_splat_hash | arrow_pair,
    label_pair: _name ":" _expression,
    arrow_pair: _expression@bor "=>" _expression,
    double_splat_hash: "**" _expression,
    arguments: "(" [_argument %? ","] ")",
    _argument:
        double_splat_argument
        | splat_argument
        | block_argument
        | &(_expression@bor "=>") arrow_pair
        | &(_name ":") label_argument
        | _expression,
    double_splat_argument: "**" _expression,
    block_argument: "&" _expression,
    label_argument: _name ":" _expression,
    subscript: "[" [_argument %? ","] "]",

    /// After `.` and `::` every keyword is a method name too: `x.class`.
    _property:
        IDENT | CONST | "class" | "then" | "begin" | "end" | "nil" | "self" | "true" | "false"
        | "not" | "and" | "or" | "in" | "do" | "case" | "when" | "if" | "unless" | "while"
        | "return" | "yield" | "def" | "module" | "require" | "super" | "alias" | "undef"
        | "break" | "next" | "rescue" | "ensure" | "for" | "else" | "elsif"
        | "begin_modifier" | "return_modifier" | "break_modifier" | "next_modifier"
        | "if_modifier" | "unless_modifier" | "while_modifier" | "until_modifier" | "rescue_modifier"
        | "==" | "===" | "!=" | "=~" | "!~" | "<=>" | "<" | ">" | "<=" | ">=" | "+" | "-"
        | "*" | "/" | "%" | "**" | "<<" | ">>" | "&" | "|" | "^" | "~" | "!" | "[]",
} }

thread_local! {
    /// Whether the next token starts a line. Ruby's keywords are two-sided:
    /// `if` at a line start opens a statement, `if` after an expression on the
    /// same line modifies it. The lexer tracks the line break, so the grammar
    /// sees two different tokens and no rule has to guess.
    static LINE_START: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// `def` header stage on one line:
    /// 0 = outside, 1 = reading method name, 2 = inside `(...)` params,
    /// 3 = immediately after `)` of params (where `=` starts an endless body).
    static DEF_HEADER: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static DEF_PAREN_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// One token at the cursor, with the line-start flag the keyword choice needs.
pub fn lex(c: &mut Cursor) -> Kind {
    if c.pos() == 0 {
        LINE_START.with(|flag| flag.set(true));
        DEF_HEADER.with(|s| s.set(0));
        DEF_PAREN_DEPTH.with(|d| d.set(0));
    }
    let had_space = c.pos() > 0 && matches!(c.behind(1), b' ' | b'\t');
    let mut kind = step(c);
    let line_start = LINE_START.with(|flag| flag.get());
    if kind == WHITESPACE || kind == COMMENT {
        return kind;
    }
    let stage = DEF_HEADER.with(|s| s.get());
    match kind {
        KW_DEF => {
            DEF_HEADER.with(|s| s.set(1));
            DEF_PAREN_DEPTH.with(|d| d.set(0));
        }
        LPAREN if stage == 1 && !line_start => {
            DEF_HEADER.with(|s| s.set(2));
            DEF_PAREN_DEPTH.with(|d| d.set(1));
            kind = PARAMETERS_OPEN;
        }
        LPAREN if stage == 2 => {
            DEF_PAREN_DEPTH.with(|d| d.set(d.get() + 1));
        }
        RPAREN if stage == 2 => {
            let next = DEF_PAREN_DEPTH.with(|d| {
                let v = d.get().saturating_sub(1);
                d.set(v);
                v
            });
            if next == 0 {
                DEF_HEADER.with(|s| s.set(3));
            }
        }
        ASSIGN if stage == 1 && !line_start && had_space => {
            DEF_HEADER.with(|s| s.set(0));
            kind = ENDLESS_ASSIGN;
        }
        ASSIGN if stage == 3 && !line_start => {
            DEF_HEADER.with(|s| s.set(0));
            kind = ENDLESS_ASSIGN;
        }
        SEMI => DEF_HEADER.with(|s| s.set(0)),
        _ => {
            if stage == 3
                || (stage == 1
                    && (line_start
                        || (!matches!(c.previous(), KW_DEF | DOT | COLONCOLON)
                            && !matches!(kind, DOT | COLONCOLON | ASSIGN))))
            {
                DEF_HEADER.with(|s| s.set(0));
            }
        }
    }
