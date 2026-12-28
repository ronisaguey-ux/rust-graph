//! PowerShell: statements, pipelines, commands, expressions and classes.
//!
//! `powershell_tokens` decides what each token is where it stands: whether a
//! word is a command, a parameter or an operator and what a bracket opens. The
//! lexer-side reader cuts with the same file, and the grammar is left with no
//! choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **An expression is flat**: its values, operators, members, indexes and
//!   casts are siblings. No operator binds tighter than another here.
//! - **`$a = b` is a `pipeline`** whose last child is the statement `b`, since
//!   anything may stand there: `$a = if (b) { c }`.
//! - **A word with code in it is an `argument` with parts**: pieces, references
//!   and `subexpression`s, as in an `expandable_string`.
//! - **An attribute is a sibling of the statement** it stands before.
//! - **A class and an enum have the same `member`s**.

use std::cell::RefCell;

use super::powershell_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { POWERSHELL {
    name = "powershell";
    lex = lex_powershell;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CODE_OPEN = "$(" open codes,
        CODE_CLOSE = "code_close" close codes,
        SPLICE_OPEN = "splice_open" open splices,
        SPLICE_CLOSE = "splice_close" close splices,
        LIST_OPEN = "@(" open lists,
        LIST_CLOSE = "list_close" close lists,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        GIVEN_OPEN = "given_open" open givens,
        GIVEN_CLOSE = "given_close" close givens,
        SWITCH_OPEN = "switch_open" open switches,
        SWITCH_CLOSE = "switch_close" close switches,
        TABLE_OPEN = "@{" open tables,
        TABLE_CLOSE = "table_close" close tables,
        INDEX_OPEN = "[" open indexes,
        INDEX_CLOSE = "]" close indexes,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        MARK_OPEN = "mark_open" open marks,
        MARK_CLOSE = "mark_close" close marks,
        EACH_OPEN = "each_open" open heads,
        EACH_CLOSE = "each_close" close heads,
        QUOTE_OPEN = "quote_open" open quotes,
        QUOTE_CLOSE = "quote_close" close quotes,
        INNER_OPEN = "inner_open" open inners,
        INNER_CLOSE = "inner_close" close inners,

        END = "statement_end",
        COMMA = ",",
        SEPARATOR = "separator",
        COLON = ":",
        DOT = ".",
        ASSIGN = "assignment_operator",
        OPERATOR = "operator",
        PREFIX = "prefix_operator",
        STEP = "step_operator",
        PIPE = "|",
        CHAIN = "chain_operator",
        INVOKE = "invoke_operator",
        REDIRECT = "redirect_operator",
        REJOIN = "merge_operator",

        PROGRAM = "command_name",
        WORD = "word",
        IDENT = "identifier",
        MODIFIER = "modifier",
        PARAMETER = "parameter",
        LABEL = "label",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PIECE = "string_content",
        REFERENCE = "reference",
        VARIABLE = "variable",
        SPLAT = "splat",
        TYPE = "type_literal",

        KW_IF = "if",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_UNTIL = "until",
        KW_DO = "do",
        KW_FOR = "for",
        KW_FOREACH = "foreach",
        KW_IN = "in",
        KW_SWITCH = "switch",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_TRAP = "trap",
        /// Also `filter`, `workflow` and `configuration`.
        KW_FUNCTION = "function",
        KW_CLASS = "class",
        KW_ENUM = "enum",
        KW_PARAM = "param",
        /// `begin`, `process`, `end`, `clean` and `dynamicparam`.
        KW_SECTION = "section",
        KW_DATA = "data",
        KW_USING = "using",
        KW_RETURN = "return",
        KW_THROW = "throw",
        KW_EXIT = "exit",
        /// `break` and `continue`
        KW_LEAVE = "leave",
    }

    script: _lines,
    _lines: (_statement | END | LABEL | attribute)*,
    script_block: LBRACE _lines RBRACE,

    _statement:
        param_declaration
        | function_definition
        | class_definition
        | enum_definition
        | using_statement
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | foreach_statement
        | switch_statement
        | try_statement
        | trap_statement
        | named_block
        | data_statement
        | return_statement
        | throw_statement
        | exit_statement
        | leave_statement
        | pipeline,

    attribute: MARK_OPEN IDENT [call_arguments] MARK_CLOSE,
    param_declaration: KW_PARAM parameters,
    parameters: PARAMS_OPEN (parameter_declaration | attribute | TYPE | SEPARATOR)* PARAMS_CLOSE,
    /// Its type is a sibling, as are its attributes.
    parameter_declaration: VARIABLE [ASSIGN expression],
    function_definition: KW_FUNCTION IDENT [parameters] script_block,

    class_definition: KW_CLASS _titled,
    enum_definition: KW_ENUM _titled,
    _titled: IDENT [COLON IDENT (SEPARATOR IDENT)*] class_body,
    class_body: LBRACE (member | attribute | END)* RBRACE,
    member: _typed+ [_held] | _held,
    _typed: MODIFIER | TYPE,
    _held: VARIABLE [ASSIGN _statement] | IDENT [ASSIGN _statement | parameters [COLON IDENT call_arguments] script_block],

    using_statement: KW_USING argument+,
    if_statement: KW_IF _test elseif_clause* [else_clause],
    elseif_clause: KW_ELSEIF _test,
    else_clause: KW_ELSE script_block,
    _test: parenthesized_expression script_block,
    while_statement: KW_WHILE _test,
    do_statement: KW_DO script_block [(KW_WHILE | KW_UNTIL) parenthesized_expression],
    for_statement: KW_FOR _test,
    foreach_statement: KW_FOREACH (PARAMETER | argument)* foreach_head script_block,
    foreach_head: EACH_OPEN expression KW_IN _statement EACH_CLOSE,
    switch_statement: KW_SWITCH (PARAMETER | argument)* switch_body,
    switch_body: SWITCH_OPEN (switch_clause | END)* SWITCH_CLOSE,
    switch_clause: argument script_block,
    try_statement: KW_TRY script_block catch_clause* [finally_clause],
    catch_clause: KW_CATCH (TYPE | COMMA)* script_block,
    finally_clause: KW_FINALLY script_block,
    trap_statement: KW_TRAP TYPE* script_block,
    named_block: KW_SECTION script_block,
    data_statement: KW_DATA (WORD | PARAMETER | COMMA)* script_block,
    return_statement: KW_RETURN [_statement],
    throw_statement: KW_THROW [_statement],
    exit_statement: KW_EXIT [_statement],
    leave_statement: KW_LEAVE [argument],

    pipeline: _part (PIPE _part)* [(CHAIN | ASSIGN) _statement],
    _part: command | expression,
    command: (INVOKE argument | PROGRAM _glued*) (argument | option | redirection | REJOIN)*,
    option: PARAMETER _glued*,
    redirection: REDIRECT argument,
    argument: _word (COMMA _word)*,
    _word: (WORD | _primary _step*) _glued*,

    expression: _operand ((OPERATOR | COMMA) _operand)* (redirection | REJOIN)*,
    _operand: PREFIX _operand | TYPE [_operand | _step+ [STEP]] | (WORD | _primary) _step* [STEP],
    _step: DOT _name | index_arguments | call_arguments | given_block,
    _name: IDENT | VARIABLE | STRING | expandable_string | parenthesized_expression | subexpression | script_block,
    index_arguments: INDEX_OPEN (expression | SEPARATOR)* INDEX_CLOSE,
    call_arguments: CALL_OPEN (named_value | SEPARATOR)* CALL_CLOSE,
    /// `a` and `a = b`
    named_value: expression [ASSIGN expression],
    given_block: GIVEN_OPEN _lines GIVEN_CLOSE,
    finally_clause: "finally" block,
    return_statement: "return" [pipeline],
    throw_statement: "throw" [pipeline],
    break_statement: "break" [_name],
    continue_statement: "continue" [_name],

    paren_expression: "(" _nl pipeline _nl ")",

    pipeline: _expression ("," _nl _expression)* ("|" _nl _expression)* redirection*,
    /// A bare command name with at least one argument is an expression here:
    /// `$x = Get-Item -Path "."` is an assignment whose right side is this node.
    command_expression: _command_name _command_argument+,
    _command_name: IDENT | "string" | "int" | "bool" | "object" | "module" | "namespace" | "assembly" | "default" | "trap" | "until" | "extends",
    _command_argument: &(_param_token) parameter_argument | _expression | redirection,
    _param_token:
        PARAM | "-not" | "-bnot" | "-match" | "-notmatch" | "-in" | "-notin"
        | "-contains" | "-notcontains" | "-like" | "-notlike" | "-replace"
        | "-split" | "-join" | "-eq" | "-ne" | "-lt" | "-gt" | "-le" | "-ge"
        | "-and" | "-or" | "-xor" | "-is" | "-isnot" | "-as" | "-f"
        | "-band" | "-bor" | "-bxor" | "-shl" | "-shr",
    parameter_argument: _param_token [COLON _expression],
    /// `> $null`, `>> log`, `2>&1`: a stream redirect, which is an argument to
    /// the command it follows.
    redirection: REDIRECT [AMP] _expression | APPEND _expression,
    /// `& $exe -args` runs a path held in a variable or an expression.
    amp_call: AMP _command_argument+,
    /// `? { ... }` (`Where-Object`) and `% { ... }` (`ForEach-Object`) aliases.
    alias_command: (QUESTION | PERCENT) _command_argument+,

    _expression: precedence _primary {
        right "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=" => assignment,
        postfix QUESTION _expression ":" _expression => ternary_expression,
        left "??" => null_coalesce_expression,
        left "-or" => logical_or,
        left "-and" => logical_and,
        left "-eq" | "-ne" | "-lt" | "-gt" | "-le" | "-ge" | "-like" | "-notlike" | "-match" | "-notmatch" | "-contains" | "-notcontains" | "-in" | "-notin" | "-replace" | "-is" | "-isnot" | "-as" => comparison,
        left "-xor" | "-band" | "-bor" | "-bxor" | "-shl" | "-shr" => bitwise,
        left "-split" | "-join" => comparison,
        left "-f" => format,
        left ".." => range_expression,
        left "+" | "-" => additive,
        left "*" | "/" | "%" => multiplicative,
        prefix "!" | "-not" | "-bnot" | "-" | "+" | "," => unary,
        postfix "++" | "--" => update,
        prefix "++" | "--" => update,
        postfix argument_list => call,
        postfix script_block => call,
        postfix "." _member_name => member_access,
        postfix "?." _member_name => member_access,
        postfix index_expression => index,
        postfix NULL_INDEX index_expression => index,
        postfix static_access => static_member,
    },

    argument_list: "(" _nl [_argument ("," _nl _argument)*] _nl ")",
    /// `$x.Name`, `$x."test-results"`, `$x.$prop`, `$x.($k)`: a member is a name,
    /// a quoted key, a computed name or a parenthesized one.
    _member_name: _soft_name | string_literal | VARIABLE | parenthesized_expression,
    _argument: pipeline,
    index_expression: "[" _nl [pipeline] _nl "]",
    static_access: "::" _member_name,

    _primary:
        type_expression
        | amp_call
        | alias_command
        | if_statement
        | foreach_statement
        | switch_statement
        | &(IDENT _param_token) command_expression
        | &(IDENT STRING_OPEN) command_expression
        | &(IDENT STRING) command_expression
        | &(IDENT LITERAL_STRING) command_expression
        | &(IDENT NUMBER) command_expression
        | &(IDENT VARIABLE) command_expression
        | &(IDENT IDENT) command_expression
        | &(IDENT SPLAT) command_expression
        | &(IDENT AT) command_expression
        | &(IDENT SUBEXP_OPEN) command_expression
        | &(IDENT "$true") command_expression
        | &(IDENT "$false") command_expression
        | &(IDENT "$null") command_expression
        | &(IDENT DOT) command_expression
        | &(IDENT RANGE) command_expression
        | &(IDENT TYPE_NAME) command_expression
        | &(IDENT REDIRECT) command_expression
        | &(IDENT APPEND) command_expression
        | &(IDENT SLASH) command_expression
        | &(IDENT BANG) command_expression
        | _command_name
        | VARIABLE
        | NUMBER
        | "$true"
        | "$false"
        | "$null"
        | string_literal
        | splat_argument
        | array_literal
        | hashtable_literal
        | subexpression
        | static_type_member
        | parenthesized_expression
        | path_dot
        | root_path
        | script_block,

    /// `[int]$x`, `[ordered]@{}`, `[xml](Get-Content $p)` and a bare
    /// `[type]` or `[Parameter(Mandatory = $false)]`: a type name in front of
    /// the value it converts, or alone where an attribute is a statement.
    type_expression: type_annotation [_primary],
    _name: IDENT | "string" | "int" | "bool" | "object",
    _soft_name:
        IDENT | "string" | "int" | "bool" | "object"
        | "function" | "filter" | "class" | "enum" | "extends" | "using" | "param"
        | "return" | "throw" | "break" | "continue" | "if" | "elseif" | "else"
        | "foreach" | "for" | "while" | "do" | "until" | "in" | "switch" | "default"
        | "try" | "catch" | "finally" | "trap" | "begin" | "process" | "end" | "clean"
        | "namespace" | "module" | "assembly",
    /// `.` / `..` on its own is a relative path, and `. path` sources one.
    path_dot: ("." | "..") _command_argument*,
    /// `/` on its own is the root path, and `/bin/ls ...` starts an absolute path.
    root_path: SLASH _command_argument*,
    parenthesized_expression: "(" _nl pipeline _nl ")",
    script_block: "{" (_statement_end | _line_item)* "}",
    array_literal: AT array_body,
    array_body: LPAREN (_statement_end | _array_element)* RPAREN,
    _array_element: pipeline [","],
    hashtable_literal: AT hashtable_body,
    hashtable_body: LBRACE (_statement_end | hashtable_entry)* RBRACE,
    hashtable_entry: hashtable_key [ASSIGN pipeline],
    hashtable_key: _soft_name | NUMBER | string_literal | parenthesized_expression,

    /// `$($item.Name)` in code and in a string: the inside is ordinary code.
    subexpression: SUBEXP_OPEN (_statement_end | _line_item)* SUBEXP_CLOSE,
    splat_argument: SPLAT,

    string_literal: LITERAL_STRING | STRING | expanding_string,
    expanding_string: STRING_OPEN (_string_part)* (STRING_CLOSE | STRING_BAD),
    _string_part: STRING_TEXT | VARIABLE | subexpression,
} }

/// What one open frame is: a string's mode state, or a `$( ... )` whose `)`
/// closes it at its own bracket depth.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    String,
    Subexpression,
}

struct Frame {
    kind: FrameKind,
    /// Openers minus closers inside a subexpression.
    depth: u32,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

fn with_frames<T>(action: impl FnOnce(&mut Vec<Frame>) -> T) -> T {
    FRAMES.with(|frames| action(&mut frames.borrow_mut()))
}

fn push_frame(kind: FrameKind) {
    with_frames(|frames| frames.push(Frame { kind, depth: 0 }));
}

fn pop_frame() {
    with_frames(|frames| {
        frames.pop();
    });
}

fn top_kind() -> Option<FrameKind> {
    with_frames(|frames| frames.last().map(|frame| frame.kind))
}

fn adjust_depth(change: i32) {
    with_frames(|frames| {
        if let Some(frame) = frames.last_mut() {
            if frame.kind == FrameKind::Subexpression {
                frame.depth = if change < 0 { frame.depth.saturating_sub(1) } else { frame.depth + 1 };
            }
        }
    });
}

pub fn lex_powershell(c: &mut Cursor) -> Kind {
    use super::super::batch_d::lex;
    if c.pos() == 0 {
        with_frames(|frames| frames.clear());
    }
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\x0c'));
            WHITESPACE
        }
        b'\r' => {
            let continues = continues_line(c.previous());
            c.bump();
            c.eat(b'\n');
            if continues { WHITESPACE } else { NEWLINE }
        }
        b'\n' => {
            let continues = continues_line(c.previous());
            c.bump();
            if continues { WHITESPACE } else { NEWLINE }
        }
        b'`' if matches!(c.peek_at(1), b'\n' | b'\r') => {
            c.bump();
            c.eat(b'\r');
            c.eat(b'\n');
            WHITESPACE
        }
        b'#' => {
            lex::line_comment(c);
            COMMENT
        }
        b'<' if c.peek_at(1) == b'#' => {
            lex::block_comment(c, b"<#", b"#>", false);
            COMMENT
        }
        b'\'' => single_quoted(c),
        b'"' => expanding_string(c),
        b'@' if matches!(c.peek_at(1), b'"' | b'\'') && here_string_opener(c) => here_string(c),
        // `@(`, `@{`: the sigil is its own token and the delimiter after it is
        // the ordinary one, so the delimiter pass pairs it like any other.
        b'@' if matches!(c.peek_at(1), b'(' | b'{') => {
            c.bump();
            AT
        }
        b'@' if is_word_start(c.peek_at(1)) => {
            c.bump();
            c.eat_while(is_name_byte);
            SPLAT
        }
        b'$' => variable(c),
        b'(' => {
            c.bump();
            adjust_depth(1);
            LPAREN
        }
        b')' => {
            if top_kind() == Some(FrameKind::Subexpression) && frame_depth() == 0 {
                c.bump();
                pop_frame();
                SUBEXP_CLOSE
            } else {
                c.bump();
                adjust_depth(-1);
                RPAREN
            }
        }
        b'1'..=b'6' if c.peek_at(1) == b'>' && matches!(c.behind(1), 0 | b' ' | b'\t' | b'\n' | b'\r' | b';' | b'(' | b'{') => {
            c.bump();
            if c.peek_at(1) == b'>' {
                c.bump_n(2);
                APPEND
            } else {
                c.bump();
                REDIRECT
            }
        }
        b'0'..=b'9' => {
            lex::number(c);
            NUMBER
        }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xff => word(c),
        b'[' => {
            // `[Severity]::Low`: a bracketed type immediately followed by `::`
            // is one token, so a declaration's `[` stays distinct from it.
            if type_before_static(c) {
                while !c.at_end() && c.peek() != b']' && c.peek() != b'\n' {
                    c.bump_char();
                }
                c.eat(b']');
                return TYPE_NAME;
            }
            c.bump();
            LBRACKET
        }
        b']' => {
            c.bump();
            RBRACKET
        }
        b'{' => {
            c.bump();
            LBRACE
        }
        b'}' => {
            c.bump();
            RBRACE
        }
        b',' => {
            c.bump();
            COMMA
        }
        b';' => {
            c.bump();
            SEMI
        }
        b'.' if c.peek_at(1) == b'.' => {
            c.bump_n(2);
            RANGE
        }
        b'.' => {
            c.bump();
            DOT
        }
        b'|' if c.peek_at(1) == b'|' => {
            c.bump_n(2);
            OR
        }
        b'|' => {
            c.bump();
            PIPE
        }
        b'&' if c.peek_at(1) == b'&' => {
            c.bump_n(2);
            AND
        }
        b'&' => {
            c.bump();
            AMP
        }
        // A backslash outside a string is a path separator; PowerShell never
        // uses it as an operator, so it reads as space between the words of
        // `C:\Program Files` or `$root\src`. Git-style escapes live in strings.
        b'\\' => {
            c.bump();
            WHITESPACE
        }
        b'~' if matches!(c.peek_at(1), b'\\' | b'/') => {
            c.bump();
            WHITESPACE
        }
        b'>' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            APPEND
        }
        b'>' => {
            c.bump();
            REDIRECT
        }
        b'+' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            PLUS_ASSIGN
        }
        b'+' if c.peek_at(1) == b'+' => {
            c.bump_n(2);
            INCR
        }
        b'+' => {
            c.bump();
            PLUS
        }
        b'-' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            MINUS_ASSIGN
        }
        b'-' if c.peek_at(1) == b'-' => {
            c.bump_n(2);
            DECR
        }
        b'-' => dash_word(c),
        b'=' => {
            c.bump();
            ASSIGN
        }
        b'*' if c.peek_at(1) == b'>' => {
            c.bump();
            if c.peek_at(1) == b'>' {
                c.bump_n(2);
                APPEND
            } else {
                c.bump();
                REDIRECT
            }
        }
        b'*' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            STAR_ASSIGN
        }
        b'*' | b'?' if wildcard(c) => wildcard_word(c),
        b'*' => {
            c.bump();
            STAR
        }
        b'?' if c.peek_at(1) == b'?' && c.peek_at(2) == b'=' => {
            c.bump_n(3);
            NULL_COALESCE_ASSIGN
        }
        b'?' if c.peek_at(1) == b'?' => {
            c.bump_n(2);
            NULL_COALESCE
        }
        b'?' if c.peek_at(1) == b'.' => {
            c.bump_n(2);
            NULL_DOT
        }
        b'?' if c.peek_at(1) == b'[' => {
            c.bump();
            NULL_INDEX
        }
        b'?' => {
            c.bump();
            QUESTION
        }
        b'/' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            SLASH_ASSIGN
        }
        b'/' => {
            c.bump();
            SLASH
        }
        b'%' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            PERCENT_ASSIGN
        }
        b'%' => {
            c.bump();
            PERCENT
        }
        b'!' => {
            c.bump();
            BANG
        }
        b':' if c.peek_at(1) == b':' => {
            c.bump_n(2);
            DOUBLE_COLON
        }
        // A colon is `-Param:Value` right after a parameter, or the `:` of a
        // ternary expression when separated by whitespace; `TESTDRIVE:$x` and
        // `C:\dir` are provider paths where the colon acts as whitespace.
        b':' if is_param_kind(c.previous()) || matches!(c.behind(1), b' ' | b'\t' | b'\n' | b'\r') => {
            c.bump();
            COLON
        }
        b':' => {
            c.bump();
            WHITESPACE
        }
        _ => UNKNOWN,
    }
}

fn frame_depth() -> u32 {
    with_frames(|frames| frames.last().map_or(0, |frame| frame.depth))
}

/// Whether a line break after `previous` continues the statement: PowerShell
/// ends a line only where the expression is complete, so a break after an
/// operator, a pipe or a comma is inside the statement.
fn continues_line(previous: Kind) -> bool {
    matches!(
        previous,
        PIPE | COMMA | DOT | NULL_DOT | RANGE | AMP | REDIRECT | APPEND
            | ASSIGN | PLUS_ASSIGN | MINUS_ASSIGN | STAR_ASSIGN | SLASH_ASSIGN | PERCENT_ASSIGN
            | NULL_COALESCE_ASSIGN | NULL_COALESCE | QUESTION
            | PLUS | MINUS | STAR | SLASH | PERCENT
            | EQ | NE | LT | GT | LE | GE | LIKE | NOTLIKE | MATCH_OP | NOTMATCH
            | CONTAINS | NOTCONTAINS | IN | NOTIN | AND | OR | XOR | NOT | BNOT
            | BAND | BOR | BXOR | SHL | SHR | REPLACE | SPLIT_OP | JOIN_OP
            | IS_OP | ISNOT_OP | AS_OP
    )
}

fn is_param_kind(kind: Kind) -> bool {
    matches!(
        kind,
        PARAM | NOT | BNOT | MATCH_OP | NOTMATCH | IN | NOTIN | CONTAINS | NOTCONTAINS
            | LIKE | NOTLIKE | REPLACE | SPLIT_OP | JOIN_OP | EQ | NE | LT | GT | LE | GE
            | AND | OR | XOR | IS_OP | ISNOT_OP | AS_OP | FMT | BAND | BOR | BXOR | SHL | SHR
    )
}

fn here_string_opener(c: &Cursor) -> bool {
    let mut at = 2;
    while matches!(c.peek_at(at), b' ' | b'\t') {
        at += 1;
    }
    matches!(c.peek_at(at), b'\n' | b'\r')
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

/// `*.ps1` and `?.txt` are bare arguments, not operators: a wildcard after a
/// parameter (`-Filter *.cs`) or a command name starts a word.
fn wildcard(c: &Cursor) -> bool {
    let next = c.peek_at(1);
    let end_of_word = matches!(next, 0 | b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b')' | b'}' | b',');
    if c.peek() == b'*' && end_of_word {
        // Bare `*` after a command/parameter (`-Name *`, `Get-Item *`) or a
        // trailing glob attached directly to a word/variable (`$pkg*`, `abc.*`).
        if matches!(c.previous(), PARAM | IDENT)
            || (matches!(c.previous(), VARIABLE | IDENT) && !matches!(c.behind(1), 0 | b' ' | b'\t'))
        {
            return true;
        }
    }
    let word_shaped = matches!(next, b'.' | b'*' | b'?') || is_name_byte(next);
    word_shaped && matches!(c.previous(), PARAM | IDENT | LITERAL_STRING | STRING | VARIABLE | COMMA | LPAREN)
}

fn wildcard_word(c: &mut Cursor) -> Kind {
    while !c.at_end() {
        match c.peek() {
            b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b')' | b'}' | b',' => break,
            _ => c.bump_char(),
        }
    }
    IDENT
}

/// Whether the `[` at the cursor opens a type name that is immediately followed
/// by `::` — `[Severity]::Low` — rather than a declaration's annotation.
fn type_before_static(c: &Cursor) -> bool {
    let mut at = 1;
    while at < 128 {
        match c.peek_at(at) {
            b']' => return c.peek_at(at + 1) == b':' && c.peek_at(at + 2) == b':',
            b'\n' | b'\r' | b' ' | b'\t' | b'(' | b'[' | 0 => return false,
            _ => at += 1,
        }
    }
    false
}

/// `-eq`, `-and`, or a parameter `-Path`. The operator table is checked first,
/// so an operator name is never a parameter.
fn dash_word(c: &mut Cursor) -> Kind {
    let start = c.rest();
    c.bump();
    // `-1` is a negative number, not a parameter: the unary minus rule takes it.
    if c.peek().is_ascii_digit() {
        return MINUS;
    }
    let length = 1 + c.eat_while(|byte| byte.is_ascii_alphanumeric());
    let text = &start[..length];
    // PowerShell is case-insensitive: `-EQ` and `-Replace` are operators.
    let mut lower = [0u8; 16];
    if text.len() <= lower.len() {
        for (slot, byte) in lower.iter_mut().zip(text.iter()) {
            *slot = byte.to_ascii_lowercase();
        }
        let lower = &lower[..text.len()];
        if let Some(kind) = operator(lower) {
            return kind;
        }
        // `-ceq`, `-ieq`, `-creplace`: an explicit case prefix on an operator.
        if lower.len() > 2 && matches!(lower[1], b'c' | b'i') {
            if let Some(kind) = operator(&lower[2..]) {
                return kind;
            }
        }
        return PARAM;
    }
    match text {
        b"-eq" => EQ,
        b"-ne" => NE,
        b"-lt" => LT,
        b"-gt" => GT,
        b"-le" => LE,
        b"-ge" => GE,
        b"-like" => LIKE,
        b"-notlike" => NOTLIKE,
        b"-match" => MATCH_OP,
        b"-notmatch" => NOTMATCH,
        b"-contains" => CONTAINS,
        b"-in" => IN,
        b"-and" => AND,
        b"-or" => OR,
        b"-not" => NOT,
        b"-bnot" => BNOT,
        b"-replace" => REPLACE,
        b"-split" => SPLIT_OP,
        b"-join" => JOIN_OP,
        b"-is" => IS_OP,
        b"-isnot" => ISNOT_OP,
        b"-as" => AS_OP,
        b"-" => MINUS,
        _ => PARAM,
    }
}

/// The operator row of [`dash_word`], matched on already-lowered text.
fn operator(text: &[u8]) -> Option<Kind> {
    Some(match text {
        b"-eq" => EQ,
        b"-ne" => NE,
        b"-lt" => LT,
        b"-gt" => GT,
        b"-le" => LE,
        b"-ge" => GE,
        b"-like" => LIKE,
        b"-notlike" => NOTLIKE,
        b"-match" => MATCH_OP,
        b"-notmatch" => NOTMATCH,
        b"-contains" => CONTAINS,
        b"-notcontains" => NOTCONTAINS,
        b"-in" => IN,
        b"-notin" => NOTIN,
        b"-and" => AND,
        b"-or" => OR,
        b"-xor" => XOR,
        b"-band" => BAND,
        b"-bor" => BOR,
        b"-bxor" => BXOR,
        b"-shl" => SHL,
        b"-shr" => SHR,
        b"-not" => NOT,
        b"-bnot" => BNOT,
        b"-replace" => REPLACE,
        b"-split" => SPLIT_OP,
        b"-join" => JOIN_OP,
        b"-f" => FMT,
        b"-is" => IS_OP,
        b"-isnot" => ISNOT_OP,
        b"-as" => AS_OP,
        b"-" => MINUS,
        _ => return None,
    })
}

fn word(c: &mut Cursor) -> Kind {
    let begin = c.pos();
    let rest = c.rest();
    c.eat_while(is_name_byte);
    // A cmdlet name keeps its dash: `Get-Item`, `Write-Output`.
    while c.peek() == b'-' && c.peek_at(1).is_ascii_alphabetic() {
        c.bump();
        c.eat_while(is_name_byte);
    }
    // A provider drive like `function:\prompt` or `alias:\ls` uses `:` right
    // after the drive name: that is a path segment, never a keyword.
    if c.peek() == b':' && c.peek_at(1) != b':' {
        if is_word_start(c.peek_at(1)) {
            c.bump();
            c.eat_while(is_name_byte);
            while c.peek() == b'-' && c.peek_at(1).is_ascii_alphabetic() {
                c.bump();
                c.eat_while(is_name_byte);
            }
        }
        return IDENT;
    }
    let length = c.pos() - begin;
    let text = &rest[..length];
    // `hidden [int]$x` and `static [string]$y`: a class modifier is a token of
    // its own, so the member cannot be read as `hidden[int]`.
    if matches!(text, b"hidden" | b"static") {
        let mut at = 0;
        while matches!(c.peek_at(at), b' ' | b'\t') {
            at += 1;
        }
        if c.peek_at(at) == b'[' {
            return CLASS_MODIFIER;
        }
    }
    // `[switch]$x`: inside brackets the type name is a name, not the keyword.
    if text == b"switch" && c.peek() == b']' {
        return IDENT;
    }
    keyword(text)
}

fn keyword(text: &[u8]) -> Kind {
    // PowerShell is case-insensitive: `If`, `Param` and `Function` are keywords
    // as much as `if`, `param` and `function`.
    let mut lower = [0u8; 16];
    let length = text.len().min(lower.len());
    for (slot, byte) in lower.iter_mut().zip(text.iter()) {
        *slot = byte.to_ascii_lowercase();
    }
    let text = if text.len() <= lower.len() { &lower[..length] } else { text };
    match text {
        b"function" => KW_FUNCTION,
        b"filter" => KW_FILTER,
        b"class" => KW_CLASS,
        b"enum" => KW_ENUM,
        b"extends" => KW_EXTENDS,
        b"using" => KW_USING,
        b"param" => KW_PARAM,
        b"return" => KW_RETURN,
        b"throw" => KW_THROW,
        b"break" => KW_BREAK,
        b"continue" => KW_CONTINUE,
        b"if" => KW_IF,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"foreach" => KW_FOREACH,
        b"for" => KW_FOR,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"until" => KW_UNTIL,
        b"in" => KW_IN,
        b"switch" => KW_SWITCH,
        b"default" => KW_DEFAULT,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"trap" => KW_TRAP,
        b"begin" => KW_BEGIN,
        b"process" => KW_PROCESS,
        b"end" => KW_END,
        b"clean" => KW_CLEAN,
        b"namespace" => KW_NAMESPACE,
        b"module" => KW_MODULE,
        b"assembly" => KW_ASSEMBLY,
        b"string" => KW_STRING_TYPE,
        b"int" => KW_INT_TYPE,
        b"bool" => KW_BOOL_TYPE,
        b"object" => KW_OBJECT_TYPE,
        _ => IDENT,
    }
}

/// `$name`, `$env:PATH`, `${weird name}`, `$true`, and `$(`: a subexpression,
/// which is code again until the `)` that matches it.
fn variable(c: &mut Cursor) -> Kind {
    if c.peek_at(1) == b'(' {
        c.bump_n(2);
        push_frame(FrameKind::Subexpression);
        return SUBEXP_OPEN;
    }
    c.bump();
    if c.peek() == b'{' {
        c.bump();
        c.eat_while(|byte| byte != b'}' && byte != b'\n');
        c.eat(b'}');
        return VARIABLE;
    }
    c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'?'));
    let text = c.since(0);
    if text.eq_ignore_ascii_case(b"$true") {
        return KW_TRUE;
    }
    if text.eq_ignore_ascii_case(b"$false") {
        return KW_FALSE;
    }
    if text.eq_ignore_ascii_case(b"$null") {
        return KW_NULL;
    }
    VARIABLE
}

/// `'...'`: no expansion, and `''` is an escaped quote.
fn single_quoted(c: &mut Cursor) -> Kind {
    c.bump();
    while !c.at_end() {
        if c.peek() == b'\'' {
            c.bump();
            if c.peek() == b'\'' {
                c.bump();
                continue;
            }
            return LITERAL_STRING;
        }
        c.bump_char();
    }
    BAD_STRING
}

/// `"`: the switch enters `STRING`, so `$name` and `$( )` inside are nodes.
fn expanding_string(c: &mut Cursor) -> Kind {
    c.bump();
    push_frame(FrameKind::String);
    STRING_OPEN
}

/// The `STRING` mode's step: text, one expansion, or the closing quote.
pub fn lex_string_text(c: &mut Cursor) -> Kind {
    if top_kind() != Some(FrameKind::String) {
        // The mode stack and this stack disagree; lexing code cannot lose a
        // token, and the parser still gets a tree.
        return lex_powershell(c);
    }
    if c.at_end() {
        pop_frame();
        return STRING_BAD;
    }
    match c.peek() {
        b'"' => {
            c.bump();
            if c.peek() == b'"' {
                // `""` inside an expanding string is one literal quote.
                c.bump();
                return STRING_TEXT;
            }
            pop_frame();
            STRING_CLOSE
        }
        b'$' if c.peek_at(1) == b'(' => {
            c.bump_n(2);
            push_frame(FrameKind::Subexpression);
            SUBEXP_OPEN
        }
        b'$' if is_word_start(c.peek_at(1)) || c.peek_at(1) == b'{' => {
            string_variable(c);
            VARIABLE
        }
        _ => {
            let start = c.pos();
            while !c.at_end() {
                match c.peek() {
                    b'"' => break,
                    b'`' => c.bump_n(2),
                    b'$' if is_word_start(c.peek_at(1)) || c.peek_at(1) == b'(' || c.peek_at(1) == b'{' => break,
                    _ => c.bump_char(),
                }
            }
            if c.pos() == start {
                c.bump_char();
            }
            STRING_TEXT
        }
    }
}

/// A `$name` inside a string: the bytes are the same as in code.
fn string_variable(c: &mut Cursor) {
    c.bump();
    if c.peek() == b'{' {
        c.bump();
        c.eat_while(|byte| byte != b'}' && byte != b'\n' && byte != b'"');
        c.eat(b'}');
        return;
    }
    c.eat_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':'));
}

/// `@"` or `@'` at a line end, through the `"@` or `'@` that starts a line.
fn here_string(c: &mut Cursor) -> Kind {
    let quote = c.peek_at(1);
    let close = if quote == b'"' { b'"' } else { b'\'' };
    c.bump_n(2);
    while !c.at_end() {
        if c.behind(1) == b'\n' && c.peek() == close && c.peek_at(1) == b'@' {
            c.bump_n(2);
            return STRING;
        }
        c.bump_char();
    }
    BAD_STRING
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::Budget;
    use std::fs;
    use std::path::{Path, PathBuf};

    const VALID: &[(&str, &[&str])] = &[
        (
            "Switch.ps1",
            &["param_declaration", "pipeline", "try_statement"],
        ),
        (
            "Build.ps1",
            &[
                "param_declaration",
                "function_definition",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "for_statement",
            ],
        ),
        ("Deploy.ps1", &["using_statement", "class_definition", "pipeline", "pipeline"]),
        (
            "Report.ps1",
            &[
                "function_definition",
                "pipeline",
                "do_statement",
                "while_statement",
                "pipeline",
                "pipeline",
            ],
        ),
        (
            "ps1_expressions.ps1",
            &[
                "param_declaration",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
            ],
        ),
        (
            "ps1_objects.ps1",
            &["using_statement", "pipeline", "enum_definition", "class_definition", "function_definition", "function_definition"],
        ),
        (
            "ps1_syntax.ps1",
            &["function_definition", "function_definition", "pipeline", "pipeline", "pipeline", "pipeline"],
        ),
        (
            "ps1_strings.ps1",
            &[
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
                "pipeline",
            ],
        ),
    ];

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/longtail3/powershell").join(name)
    }

    fn errors(src: &[u8]) -> usize {
        let mut workspace = crate::deep::Workspace::default();
        workspace.parse(src, &POWERSHELL, &Budget::default()).unwrap();
        let nodes = &workspace.tree.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0)
            .count()
    }

    #[test]
    fn valid_fixtures() {
        harness::check_valid("powershell", &POWERSHELL, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed("malformed", "powershell_broken.ps1", &POWERSHELL, &["function_definition"]);
    }

    #[test]
    fn a_subexpression_in_a_string_is_a_node_with_its_span() {
        let src: &[u8] = b"Write-Host \"version $($app.Version) on $env:COMPUTERNAME\"\n";
        let mut workspace = crate::deep::Workspace::default();
        workspace.parse(src, &POWERSHELL, &Budget::default()).unwrap();
        assert_eq!(errors(src), 0, "{}", workspace.tree.sexp(&POWERSHELL, true));
        let nodes = &workspace.tree.nodes;
        let subexpressions: Vec<&crate::deep::tree::Node> =
            nodes.iter().filter(|node| POWERSHELL.name(node.kind) == "subexpression").collect();
        assert_eq!(subexpressions.len(), 1, "{}", workspace.tree.sexp(&POWERSHELL, true));
        let node = subexpressions[0];
        assert_eq!(&src[node.start as usize..node.end as usize], b"$($app.Version)");
        assert_eq!(&src[..1], b"W");
    }

    #[test]
    fn a_subexpression_in_code_is_a_node() {
        let src: &[u8] = b"$count = $(Get-ChildItem -Path . | Measure-Object).Count\n";
        let mut workspace = crate::deep::Workspace::default();
        workspace.parse(src, &POWERSHELL, &Budget::default()).unwrap();
        assert_eq!(errors(src), 0, "{}", workspace.tree.sexp(&POWERSHELL, true));
        let nodes = &workspace.tree.nodes;
        let node = nodes.iter().find(|node| POWERSHELL.name(node.kind) == "subexpression").expect("a subexpression node");
        assert_eq!(&src[node.start as usize..node.end as usize], b"$(Get-ChildItem -Path . | Measure-Object)");
    }

    #[test]
    fn splatting_and_literals_are_nodes() {
        let src: &[u8] = b"$args = @('a', 'b')\n$map = @{ Name = 'x'; Count = 2 }\nGet-Item @args\n";
        let mut workspace = crate::deep::Workspace::default();
        workspace.parse(src, &POWERSHELL, &Budget::default()).unwrap();
        assert_eq!(errors(src), 0, "{}", workspace.tree.sexp(&POWERSHELL, true));
        let nodes = &workspace.tree.nodes;
        let names: Vec<&'static str> = nodes.iter().map(|node| POWERSHELL.name(node.kind)).collect();
        assert!(names.contains(&"array_literal"), "{:?}", workspace.tree.sexp(&POWERSHELL, true));
        assert!(names.contains(&"hashtable_literal"));
        assert!(names.contains(&"splat"));
    }

    /// Truncated and broken input must still produce a tree: never a panic and
    /// never a hang.
    #[test]
    fn truncated_input_still_produces_a_tree() {
        let cases: &[&[u8]] = &[
            b"function Test- {\n",
            b"if ($x) {\n",
            b"$x = $(Get-Date\n",
            b"$s = \"unterminated\n",
            b"$h = @\"\nunterminated\n",
            b"class C {\n",
            b"param(\n",
            b"$x = @{\n",
            b"$x = @(\n",
            b"foreach ($i in 1..10) {\n",
            b"try {\n",
            b"switch ($x) {\n",
        ];
        for src in cases {
            let mut workspace = crate::deep::Workspace::default();
            workspace.parse(src, &POWERSHELL, &Budget::default()).unwrap();
            assert_eq!(POWERSHELL.name(workspace.tree.root().kind), "script", "{:?}", String::from_utf8_lossy(src));
            assert_eq!(workspace.tree.root().end as usize, src.len());
        }
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("powershell", &POWERSHELL);
        harness::dump("malformed", &POWERSHELL);
    }

    /// The measured corpus: every `.ps1` under the directory is parsed and
    /// counted.
    #[test]
    #[ignore]
    fn real_powershell_corpus() {
        let directory = std::env::var("PS1_CORPUS")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/corpus-ps1"));
        let mut names: Vec<PathBuf> = fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("{directory:?}: {error}"))
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file() && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')))
            .collect();
        names.sort();
        let mut clean = 0;
        let mut total = 0;
        for path in &names {
            let src = fs::read(path).unwrap();
            total += 1;
            if errors(&src) == 0 {
                clean += 1;
            } else {
                println!("{}: {} error nodes", path.file_name().unwrap().to_string_lossy(), errors(&src));
            }
        }
        println!("{clean} of {total} PowerShell files parse with no error node");
    }

    #[test]
    fn lexes_a_parameter_an_operator_and_a_variable() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"Get-Item -Path $p -eq 1";
        let mut tokens = Tokens::default();
        lex(src, &POWERSHELL, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| POWERSHELL.name(tokens.kind[i]))
            .filter(|kind| *kind != "whitespace")
            .collect();
        assert_eq!(kinds, ["identifier", "parameter", "variable", "-eq", "number"]);
    }
}
