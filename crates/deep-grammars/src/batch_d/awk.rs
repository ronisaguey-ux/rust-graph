//! Awk: rules, functions, statements, expressions, and what gawk adds:
//! directives, qualified names, calls through a name, `switch`, `|&`.
//!
//! `awk_tokens` decides what each token is where it stands: whether a line end
//! closes a statement, a `(` calls the name before it, a `>` compares or names
//! a file, a `/` divides or begins a pattern. The lexer-side reader cuts with
//! the same file, and the grammar is left with no choice that takes more than
//! one token.
//!
//! Shapes worth knowing:
//!
//! - **A directive is one token** with its text: `@include "a"`.
//! - **Values that stand side by side** are a `concatenation`.
//! - **What stands left of an assignment is only the last operand**: `a && b = c`
//!   assigns to `b`, as it does in Awk.
//! - **The labels of a `switch`** are among its statements.
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::awk_scan::Level;
use super::awk_tokens::{cut_into, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { AWK {
    name = "awk";
    lex = lex_awk;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        EACH_OPEN = "each_open" open eachs,
        EACH_CLOSE = "each_close" close eachs,
        LBRACKET = "[" open indexes,
        RBRACKET = "]" close indexes,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,

        COMMA = ",",
        END = "statement_end",
        WITHIN = "in",
        COLON = ":",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ASSIGN = "assignment_operator",
        EITHER = "||",
        BOTH = "&&",
        IN = "membership_operator",
        MATCH = "~",
        COMPARE = "comparison_operator",
        PIPE = "|",
        INPUT = "<",
        REDIRECT = "redirection_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        POWER = "^",
        PREFIX = "prefix_operator",
        FIELD = "$",
        POSTFIX = "postfix_operator",

        IDENT = "identifier",
        BARE = "bare_call",
        DECLARED = "declared_name",
        ROUTINE = "routine_name",
        CONSTANT = "constant",
        BAD_STRING = "bad_string" bad,
        DIRECTIVE = "directive",

        KW_BEGIN = "BEGIN",
        KW_END = "END",
        KW_BEGINFILE = "BEGINFILE",
        KW_ENDFILE = "ENDFILE",
        KW_FUNCTION = "function",
        KW_IF = "if",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_DO = "do",
        KW_FOR = "for",
        KW_SWITCH = "switch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_PRINT = "print",
        KW_GETLINE = "getline",
        KW_DELETE = "delete",
        KW_EXIT = "exit",
        KW_RETURN = "return",
    }

    source_file: (_item | END)*,
    _item: DIRECTIVE | function_definition | begin_block | end_block | beginfile_block | endfile_block | _clause | pattern_rule,

    function_definition: "function" [ROUTINE] [parameters] [block],
    parameters: PARAMS_OPEN (DECLARED | ",")* PARAMS_CLOSE,
    begin_block: "BEGIN" [block],
    end_block: "END" [block],
    beginfile_block: "BEGINFILE" [block],
    endfile_block: "ENDFILE" [block],
    /// `a, b { ... }`: from where `a` holds to where `b` does.
    pattern_rule: _list [block],

    block: LBRACE (_statement | END)* RBRACE,
    /// What a clause holds: `if (a) b;`, `else { ... }`.
    _body: _statement [END] | END,

    _statement: _clause | expression_statement,
    _clause:
        block
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | switch_statement
        | case_label
        | print_statement
        | delete_statement
        | exit_statement
        | return_statement,

    if_statement: "if" [head] [_body] [else_clause],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head | each_head] [_body],
    switch_statement: "switch" [head] [block],
    case_label: _case [COLON],
    _case: "case" [_expression] | "default",
    print_statement: "print" [_given] redirection*,
    _given: call_arguments | _list,
    redirection: REDIRECT [_expression],
    delete_statement: "delete" [_list],
    exit_statement: "exit" [_expression],
    return_statement: "return" [_expression],
    expression_statement: _list [block],
    _list: _expression ("," [_expression])*,

    head: HEAD_OPEN (_statement | END)* HEAD_CLOSE,
    each_head: EACH_OPEN (_expression | "," | WITHIN)* EACH_CLOSE,

    _expression: precedence _primary {
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        left EITHER => binary,
        left BOTH => binary,
        left IN => binary,
        left MATCH => binary,
        left COMPARE => binary,
        postfix PIPE getline_expression => pipe_getline,
        concat: postfix &(_begins) _expression@add => concatenation,
        add: left PLUS => binary,
        left TIMES => binary,
        right POWER => binary,
        prefix PREFIX => unary,
        postfix POSTFIX => update,
        postfix ASSIGN _expression@choice => assignment,
        field: prefix FIELD => field_expression,
        postfix call_arguments => call,
        postfix index_arguments => index,
    },

    _begins: IDENT | BARE | CONSTANT | BAD_STRING | parenthesized_expression | PREFIX | FIELD | KW_GETLINE,

    getline_expression: "getline" [_target] [INPUT _expression@add],
    _target: &(IDENT) _expression@field | &(FIELD) _expression@field,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: "[" _items "]",
    parenthesized_expression: "(" _items ")",
    _items: (_expression | ",")*,

    _primary:
        IDENT
        | BARE
        | CONSTANT
        | getline_expression
        | parenthesized_expression,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_awk(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            cut_into(c.source(), tokens);
            *at = 0;
        }
        *at += 1;
        tokens.get(*at - 1).copied()
    });
    let Some(Token { class, start, end }) = token else { return UNKNOWN };
    let text = &c.source()[start..end];
    c.bump_n(end - start);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Directive => DIRECTIVE,
        Class::Name => IDENT,
        Class::Bare => BARE,
        Class::Constant => CONSTANT,
        Class::Broken => BAD_STRING,
        Class::Keyword => keyword(text),
        Class::Getline => KW_GETLINE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::End => END,
        Class::Within => WITHIN,
        Class::Colon => COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Pipe => PIPE,
        Class::Input => INPUT,
        Class::Redirect => REDIRECT,
        Class::Prefix => PREFIX,
        Class::Field => FIELD,
        Class::Postfix => POSTFIX,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Each => (EACH_OPEN, EACH_CLOSE),
        Bracket::Index => (LBRACKET, RBRACKET),
        Bracket::Block => (LBRACE, RBRACE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::In => IN,
        Level::Match => MATCH,
        Level::Compare => COMPARE,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"BEGIN" => KW_BEGIN,
        b"END" => KW_END,
        b"BEGINFILE" => KW_BEGINFILE,
        b"ENDFILE" => KW_ENDFILE,
        b"function" | b"func" => KW_FUNCTION,
        b"if" => KW_IF,
        b"else" => KW_ELSE,
        b"while" => KW_WHILE,
        b"do" => KW_DO,
        b"for" => KW_FOR,
        b"switch" => KW_SWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"print" | b"printf" => KW_PRINT,
        b"delete" => KW_DELETE,
        b"exit" => KW_EXIT,
        _ => KW_RETURN,
    }
}

#[cfg(test)]
mod tests {
    use super::AWK;
    use crate::deep::syntax::ERROR;
    use crate::deep::{Budget, Workspace};

    fn parse(source: &[u8]) -> (usize, String) {
        let mut workspace = Workspace::default();
        workspace.parse(source, &AWK, &Budget::default()).expect("input too large");
        let errors = workspace.tree.nodes.iter().filter(|node| node.kind == ERROR).count();
        (errors, workspace.tree.sexp(&AWK, false))
    }

    /// The tree of `source`, which has to be whole.
    fn tree(source: &str) -> String {
        let (errors, tree) = parse(source.as_bytes());
        assert_eq!(errors, 0, "{source}\n{tree}");
        tree
    }

    /// How often `kind` stands in the tree of `source`.
    fn count(source: &str, kind: &str) -> usize {
        tree(source).matches(&format!("({kind}")).count()
    }

    #[test]
    fn rules_and_functions() {
        for source in [
            "BEGIN { FS = \":\" }\n/a/, /b/ { print; next }\nNR == 1\nEND { exit 1 }",
            "BEGIN\n{ a }\nfunction f(a, b,\n  c)\n\n{\n return a b\n}\n$1 ~ /b/ { f($1, 2) } END { }",
            "@include \"a.awk\"\n@namespace \"b\"\nfunction b::c(d) { return awk::NR; };\nBEGINFILE { a } ENDFILE { b }",
            "",
            "# only a comment",
        ] {
            tree(source);
        }
        assert_eq!(count("a\n{ b }\nc { d }", "pattern_rule"), 2);
    }

    #[test]
    fn statements() {
        for source in [
            "{ if (a) b; else if (c) d; else { e } while (a) { b } do { a } while (b); do a; while (b)\n c }",
            "{ for (a in b) c; for (a = 1; a < 2; a++) { b } for (;;) break; for (print 9; 0;); while (a); }",
            "{ switch (a) { case 1: case /b/: c; break\n default: d } delete a[1], b; delete a\n exit; return\n}",
            "{\n if (a)\n\n # b\n b\n\n else\n c\n}",
            "{ ;;; {} { a } }",
            "{ if (a) { b } else { c }; d }",
        ] {
            tree(source);
        }
    }

    #[test]
    fn what_is_printed_and_where() {
        for source in [
            "{ print > \"a\" b; print a, b >> c; print(a, b) | \"c\"; printf(\"a\", b) > \"/dev/stderr\" }",
            "{ print (a)(b), c; print (a > b) ? c : d; print a |& b; print -1 \" \" -2; print a, (b in c) }",
            "{ print a > b \"c\" d; print a, > b; printf \"%s\", a > (b \"c\") }",
        ] {
            tree(source);
        }
        assert_eq!(count("{ print a > b; print a | b; print(a) >> b; a > b }", "redirection"), 3);
    }

    #[test]
    fn values() {
        for source in [
            "{ a = b ? c : d ? e : f; a = b = c; a += b ^ c ^ d; a **= 2; !a && !b || c }",
            "{ a b c + 1 d; $1 $NF $(NF - 1) $i++ $++i; -a ^ 2; a - -1; a \" \" -1 }",
            "{ (a, b) in c; a[1, 2] = 3; a[b][c]; a[1] in b; !(a in b) }",
            "{ a = b ~ c \"d\" && e !~ /f/; a && b = c; !a = b; length; length + 1; a = /b/ ? 1 : 2 }",
            "{ @a(b); @a[b](c); f(a, , b); a::b(c); g(\n a,\n b\n ) }",
            "{ print $/= b/ c /= d/ } { print /a/ + /b/ + !/c/ }",
        ] {
            tree(source);
        }
        assert_eq!(count("{ f(a) (b) }", "concatenation"), 1);
        assert_eq!(count("{ a - 1 }", "concatenation"), 0);
        // The `-` takes one from the blank, as it does in Awk.
        assert_eq!(count("{ a \" \" -1 }", "concatenation"), 1);
    }

    #[test]
    fn lines_that_are_read() {
        for source in [
            "{ while ((getline a < \"b\") > 0) c; while ((\"a\" b | getline) > 0) d; \"a\" |& getline b[1] }",
            "{ getline; getline a; getline < b; getline $1; if (getline == 0) c; x = getline < \"a\" \"b\" }",
            "{ while (\"a\" | getline b > 0) c; \"a\" \"b\" | getline; close(\"a\" \"b\"); getline a[b[1]] < c }",
        ] {
            tree(source);
        }
        assert_eq!(count("{ \"a\" \"b\" | getline c }", "pipe_getline (concatenation"), 1);
    }

    #[test]
    fn a_fault_stays_where_it_is() {
        for source in ["function a(b, c , ,) {}", "print \"a\"", "BEGIN { if::junk = 3 }"] {
            assert_eq!(parse(source.as_bytes()).0, 0, "{source}\n{}", parse(source.as_bytes()).1);
        }
        let (errors, broken) = parse(b"function f(a) { b = ) c }\nfunction g(d) { ( }\nEND { e }");
        assert!(errors > 0);
        assert_eq!(broken.matches("(function_definition").count(), 2, "{broken}");
        assert_eq!(broken.matches("(end_block").count(), 1, "{broken}");
    }

    /// Every file under `$AWK_CORPUS`, with those that have errors.
    #[test]
    #[ignore]
    fn real_awk_corpus() {
        let Ok(directory) = std::env::var("AWK_CORPUS") else { return };
        let mut names: Vec<_> = std::fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path()).collect();
        names.sort();
        let found = names.iter().map(|name| (name, parse(&std::fs::read(name).unwrap()).0));
        let broken: Vec<_> = found.filter(|(_, errors)| *errors > 0).collect();
        for (name, errors) in &broken {
            println!("{}: {errors} error nodes", name.file_name().unwrap().to_string_lossy());
        }
        println!("{} of {} Awk files parse with no error node", names.len() - broken.len(), names.len());
    }
}
