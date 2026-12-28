//! PHP: types, functions, statements and expressions, and the markup around
//! them.
//!
//! `php_tokens` decides what each token is where it stands: what a `{` opens,
//! whether a `:` ends a case or names a type, and which words are names. The
//! lexer-side reader cuts with the same file, and the grammar is left with no
//! choice that takes more than a few tokens.
//!
//! Shapes worth knowing:
//!
//! - **A string with code in it is a `gstring`**: pieces, references and
//!   `interpolation`s. Any other string is one token.
//! - **What names nothing that runs is one token**: a type, `instanceof A`, a
//!   label, `use A\b`, `global $a`, the captures of a closure.
//! - **An assignment is a step behind its target**, as `->a` is: `!$a = b()` and
//!   `$a && $b = c()` store what is called.
//! - **What stands before a statement is a sibling of it**: modifiers, labels,
//!   attributes and the `case` of a `switch`.
//! - **A block between `:` and `endif` is a `colon_block`.**
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::php_scan::Level;
use super::php_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { PHP {
    name = "php";
    lex = lex_php;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        ARMS_OPEN = "arms_open" open arms,
        ARMS_CLOSE = "arms_close" close arms,
        HOOKS_OPEN = "hooks_open" open hooks,
        HOOKS_CLOSE = "hooks_close" close hooks,
        ATTRIBUTE_OPEN = "#[" open attributes,
        ATTRIBUTE_CLOSE = "attribute_close" close attributes,
        CODE_OPEN = "code_open" open codes,
        CODE_CLOSE = "code_close" close codes,
        QUOTE_OPEN = "quote_open" open quotes,
        QUOTE_CLOSE = "quote_close" close quotes,

        TAG = "<?php",
        MARKUP = "inline_html",
        COMMA = ",",
        /// `;` and `?>`
        LINE_END = "line_end",
        COLON = ":",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ARROW = "=>",
        ASSIGN = "assignment_operator",
        LATE = "word_operator",
        NULL = "??",
        EITHER = "||",
        BOTH = "&&",
        OR = "|",
        XOR = "^",
        AND = "&",
        EQUAL = "equality_operator",
        COMPARE = "comparison_operator",
        CONCAT = "string_operator",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = "->",

        VARIABLE = "variable_name",
        IDENT = "name",
        KEY = "argument_name",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PIECE = "string_content",
        REFERENCE = "reference",
        MODIFIER = "modifier",
        LABEL = "label",
        TYPE = "type",
        DECLARED = "declared_name",
        ROUTINE = "function_name",
        ITEM = "case_name",
        DIRECTIVE = "directive_text",
        NAMESPACE = "namespace_name",
        IMPORT = "use_clause",
        TRAITS = "trait_names",

        KW_CLASS = "class",
        KW_INTERFACE = "interface",
        KW_TRAIT = "trait",
        KW_ENUM = "enum",
        /// Also `implements`.
        KW_EXTENDS = "extends",
        KW_FUNCTION = "function",
        KW_FN = "fn",
        KW_CONST = "const",
        KW_STATIC = "static",
        KW_IF = "if",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_ENDIF = "endif",
        KW_FOR = "for",
        KW_ENDFOR = "endfor",
        KW_FOREACH = "foreach",
        KW_ENDFOREACH = "endforeach",
        KW_AS = "as",
        KW_WHILE = "while",
        KW_ENDWHILE = "endwhile",
        KW_DO = "do",
        KW_SWITCH = "switch",
        KW_ENDSWITCH = "endswitch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_MATCH = "match",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        /// Also `<?=`.
        KW_ECHO = "echo",
        KW_RETURN = "return",
        KW_YIELD = "yield",
        KW_THROW = "throw",
        KW_NEW = "new",
        KW_UNSET = "unset",
        /// Also `require` and the `_once` of both.
        KW_INCLUDE = "include",
    }

    program: _lines,
    _lines: (_statement | _before | "line_end" | "," | TAG | MARKUP)*,
    block: LBRACE _lines RBRACE,
    class_body: MEMBERS_OPEN _lines MEMBERS_CLOSE,
    colon_block: COLON _lines,
    /// What a clause holds: `if (a) b;`, `else { ... }`, `else: ...`.
    _body: _before+ [_bodied] | _bodied,
    _bodied: _statement | colon_block | "line_end",

    /// What stands before a statement and is none.
    _before: MODIFIER | LABEL | attributes | case_label | default_label,
    attributes: ATTRIBUTE_OPEN _items ATTRIBUTE_CLOSE,

    _statement:
        block
        | namespace_declaration
        | use_declaration
        | trait_use
        | directive_statement
        | class_declaration
        | interface_declaration
        | trait_declaration
        | enum_declaration
        | &(KW_CASE ITEM) enum_case
        | &(KW_FUNCTION ROUTINE | KW_FUNCTION MODIFIER ROUTINE) function_declaration
        | const_declaration
        | &(DECLARED | TYPE DECLARED) property_declaration
        | static_statement
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | foreach_statement
        | switch_statement
        | try_statement
        | return_statement
        | echo_statement
        | unset_statement
        | expression_statement,

    namespace_declaration: NAMESPACE [block],
    use_declaration: IMPORT,
    trait_use: TRAITS,
    directive_statement: DIRECTIVE [COLON],

    class_declaration: "class" _typed,
    interface_declaration: "interface" _typed,
    trait_declaration: "trait" _typed,
    enum_declaration: "enum" _typed,
    _typed: [DECLARED] (MODIFIER | bases)* [class_body],
    bases: "extends" (TYPE | ",")*,
    enum_case: "case" ITEM [ASSIGN [_expression]],
    function_declaration: "function" [MODIFIER] ROUTINE [parameters] MODIFIER* [block],
    const_declaration: "const" [TYPE] [_listed],
    property_declaration: _listed [hooks],
    hooks: HOOKS_OPEN (hook | MODIFIER | attributes | "line_end")* HOOKS_CLOSE,
    hook: ROUTINE [parameters] [block | _value],
    _value: ARROW [_expression@value],

    static_statement: "static" [_listed] "line_end",
    if_statement: "if" [head] [_body] elseif_clause* [else_clause] ["endif"],
    elseif_clause: "elseif" [head] [_body],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body] ["endwhile"],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head] [_body] ["endfor"],
    foreach_statement: "foreach" [head] [_body] ["endforeach"],
    switch_statement: "switch" [head] [block | colon_block] ["endswitch"],
    case_label: "case" [_expression] [":"],
    default_label: "default" [":"],
    try_statement: "try" [block] catch_clause* [finally_clause],
    catch_clause: "catch" [head] [block],
    finally_clause: "finally" [block],
    return_statement: "return" attributes* [_expression] "line_end",
    echo_statement: "echo" [_listed] "line_end",
    unset_statement: "unset" [call_arguments],
    expression_statement: _listed "line_end",
    _listed: _expression ("," [_expression])*,

    head: HEAD_OPEN (&(TYPE HEAD_CLOSE) TYPE | _expression | "line_end" | "as" | ",")* HEAD_CLOSE,
    parameters: PARAMS_OPEN (_expression | MODIFIER | attributes | hooks | ",")* PARAMS_CLOSE,

    _expression: precedence _primary {
        left ARROW => pair,
        left LATE => binary,
        value: postfix CHOICE _expression OTHERWISE _expression@value => conditional,
        right NULL => binary,
        left EITHER => binary,
        left BOTH => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left EQUAL => binary,
        left COMPARE => binary,
        left CONCAT => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        postfix ASSIGN attributes* _expression@value => assignment,
        postfix POSTFIX => update,
        postfix DOT _key => member,
        postfix call_arguments => call,
        postfix index_arguments => index,
    },

    /// `a`, `$a` and `{$a}` behind a `->` or a `::`.
    _key: IDENT | VARIABLE | parenthesized_expression | variable_key,
    /// `A::$$b`
    variable_key: PREFIX _key,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" _items ")",
    list: "[" _items "]",
    _items: (argument | _expression | attributes | ",")*,
    argument: KEY [_expression],

    function_expression: "function" [MODIFIER] [parameters] MODIFIER* [block],
    arrow_function: "fn" [MODIFIER] [parameters] MODIFIER* [_value],
    match_expression: "match" [head] [arms],
    arms: ARMS_OPEN (match_arm | ",")* ARMS_CLOSE,
    match_arm: _condition ("," [_condition])* [_value],
    _condition: _expression@value | "default",
    throw_expression: "throw" [_expression@value],
    include_expression: "include" [_expression@value],
    yield_expression: "yield" [_expression@value] [_value],
    new_expression: "new" (MODIFIER | attributes)* [anonymous_class | _made],
    anonymous_class: "class" [call_arguments] bases* [class_body],
    _made: (IDENT | VARIABLE | parenthesized_expression) _step* [call_arguments],
    _step: DOT _key | index_arguments,

    declaration: TYPE MODIFIER* [DECLARED],
    gstring: QUOTE_OPEN (PIECE | REFERENCE | interpolation)* QUOTE_CLOSE,
    interpolation: CODE_OPEN _items CODE_CLOSE,

    _primary:
        VARIABLE
        | IDENT
        | CONSTANT
        | DECLARED
        | STRING
        | gstring
        | declaration
        | function_expression
        | arrow_function
        | match_expression
        | throw_expression
        | include_expression
        | yield_expression
        | new_expression
        | parenthesized_expression
        | list,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_php(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            (*tokens, *at) = (cut(c.source()), 0);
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
        Class::Tag => TAG,
        Class::Markup => MARKUP,
        Class::End => LINE_END,
        Class::Variable => VARIABLE,
        Class::Name => IDENT,
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Quote => QUOTE_OPEN,
        Class::Unquote => QUOTE_CLOSE,
        Class::Piece => PIECE,
        Class::Reference => REFERENCE,
        Class::Keyword => keyword(text),
        Class::Namespace => NAMESPACE,
        Class::Import => IMPORT,
        Class::Directive => DIRECTIVE,
        Class::Modifier => MODIFIER,
        Class::Label => LABEL,
        Class::Type => TYPE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Item => ITEM,
        Class::Traits => TRAITS,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Colon => COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Arrow => ARROW,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Dot => DOT,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Arms => (ARMS_OPEN, ARMS_CLOSE),
        Bracket::Hooks => (HOOKS_OPEN, HOOKS_CLOSE),
        Bracket::Attribute => (ATTRIBUTE_OPEN, ATTRIBUTE_CLOSE),
        Bracket::Code => (CODE_OPEN, CODE_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Late => LATE,
        Level::Null => NULL,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
        Level::Equal => EQUAL,
        Level::Compare => COMPARE,
        Level::Concat => CONCAT,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
    }
}

/// The kind of a keyword, which may be written in any case: `yield from` and
/// `static fn` are one.
fn keyword(text: &[u8]) -> Kind {
    let text = text.to_ascii_lowercase();
    let end = text.iter().position(|byte| !byte.is_ascii_alphabetic()).unwrap_or(text.len());
    match &text[..end] {
        b"class" => KW_CLASS,
        b"interface" => KW_INTERFACE,
        b"trait" => KW_TRAIT,
        b"enum" => KW_ENUM,
        b"function" => KW_FUNCTION,
        b"fn" => KW_FN,
        b"static" if text.ends_with(b"function") => KW_FUNCTION,
        b"static" if text.ends_with(b"fn") => KW_FN,
        b"static" => KW_STATIC,
        b"const" => KW_CONST,
        b"if" => KW_IF,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"endif" => KW_ENDIF,
        b"for" => KW_FOR,
        b"endfor" => KW_ENDFOR,
        b"foreach" => KW_FOREACH,
        b"endforeach" => KW_ENDFOREACH,
        b"as" => KW_AS,
        b"while" => KW_WHILE,
        b"endwhile" => KW_ENDWHILE,
        b"do" => KW_DO,
        b"switch" => KW_SWITCH,
        b"endswitch" => KW_ENDSWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"match" => KW_MATCH,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"" | b"echo" => KW_ECHO,
        b"return" => KW_RETURN,
        b"yield" => KW_YIELD,
        b"throw" => KW_THROW,
        b"new" => KW_NEW,
        b"unset" => KW_UNSET,
        b"include" | b"require" => KW_INCLUDE,
        _ => KW_EXTENDS,
    }
}

        (b'=', b'=', _) => (EQ, 2),
        (b'!', b'=', _) => (NE, 2),
        (b'<', b'>', _) => (ANGLE_NE, 2),
        (b'<', b'=', _) => (LE, 2),
        (b'>', b'=', _) => (GE, 2),
        (b'&', b'&', _) => (ANDAND, 2),
        (b'|', b'|', _) => (OROR, 2),
        (b'?', b'?', _) => (NULLISH, 2),
        (b'+', b'+', _) => (INCREMENT, 2),
        (b'-', b'-', _) => (DECREMENT, 2),
        (b'+', b'=', _) => (PLUS_EQ, 2),
        (b'-', b'=', _) => (MINUS_EQ, 2),
        (b'*', b'=', _) => (STAR_EQ, 2),
        (b'/', b'=', _) => (SLASH_EQ, 2),
        (b'.', b'=', _) => (DOT_EQ, 2),
        (b'%', b'=', _) => (PERCENT_EQ, 2),
        (b'&', b'=', _) => (AMP_EQ, 2),
        (b'|', b'=', _) => (PIPE_EQ, 2),
        (b'^', b'=', _) => (CARET_EQ, 2),
        (b'(', ..) => match cast(c) {
            Some(kind) => (kind, 0),
            None => (LPAREN, 1),
        },
        (b')', ..) => (RPAREN, 1),
        (b'[', ..) => (LBRACKET, 1),
        (b']', ..) => (RBRACKET, 1),
        (b'{', ..) => (LBRACE, 1),
        (b'}', ..) => (RBRACE, 1),
        (b';', ..) => (SEMI, 1),
        (b',', ..) => (COMMA, 1),
        (b':', ..) => (COLON, 1),
        (b'.', ..) => (DOT, 1),
        (b'\\', ..) => (BACKSLASH, 1),
        (b'?', ..) => (QUESTION, 1),
        (b'@', ..) => (AT, 1),
        (b'=', ..) => (ASSIGN, 1),
        (b'+', ..) => (PLUS, 1),
        (b'-', ..) => (MINUS, 1),
        (b'*', ..) => (STAR, 1),
        (b'/', ..) => (SLASH, 1),
        (b'%', ..) => (PERCENT, 1),
        (b'|', ..) => (PIPE, 1),
        (b'&', ..) => (AMP, 1),
        (b'^', ..) => (CARET, 1),
        (b'~', ..) => (TILDE, 1),
        (b'!', ..) => (BANG, 1),
        (b'<', ..) => (LT, 1),
        (b'>', ..) => (GT, 1),
        _ => {
            c.bump_char();
            return UNKNOWN;
        }
    };
    c.bump_n(width);
    kind
}

#[cfg(test)]
mod real_world {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::PHP;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    fn php_files(root: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                php_files(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "php") {
                out.push(path);
            }
        }
    }

    fn errors_of(src: &[u8]) -> Vec<(usize, usize)> {
        let mut workspace = Workspace::default();
        let Ok(outcome) = workspace.parse(src, &PHP, &Budget::default()) else { return Vec::new() };
        assert!(outcome.complete(), "the parse did not finish");
        let nodes = &workspace.tree.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0)
            .map(|index| (nodes[index].start as usize, nodes[index].end as usize))
            .collect()
    }

    /// `(clean files, total files, one sample per bucket, buckets by the first
    /// word of a failing file's first error)`.
    fn census(root: &Path) -> (usize, usize, Vec<String>, Vec<(usize, String, String)>) {
        let mut files = Vec::new();
        php_files(root, &mut files);
        files.sort();
        let mut clean = 0usize;
        let mut samples = Vec::new();
        let mut histogram: BTreeMap<String, (usize, String)> = BTreeMap::new();
        for path in &files {
            let Ok(src) = fs::read(path) else { continue };
            let text = String::from_utf8_lossy(&src);
            let errors = errors_of(&src);
            if errors.is_empty() {
                clean += 1;
                continue;
            }
            let (start, end) = errors[0];
            let snippet: String = text.get(start..end).unwrap_or("").chars().take(70).collect();
            let key = snippet.split_whitespace().next().unwrap_or("<empty>").to_string();
            let entry = histogram.entry(key).or_insert((0, format!("{}: {:?}", path.display(), snippet)));
            entry.0 += 1;
            if samples.len() < 30 {
                samples.push(format!("{}: {:?}", path.display(), snippet));
            }
        }
        let mut rows: Vec<(usize, String, String)> = histogram.into_iter().map(|(key, (count, sample))| (count, key, sample)).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        (clean, files.len(), samples, rows)
    }

    /// The real-world measure: how many files of a PHP corpus parse with no
    /// error node, and what the first error of each remaining file is.
    ///
    /// `PHP_CORPUS=<dir> cargo test -p deep-grammars -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn census_of_a_real_php_corpus() {
        let root = std::env::var("PHP_CORPUS").unwrap_or_else(|_| "/tmp/opencode/php-corpus".to_string());
        let (clean, total, _samples, rows) = census(Path::new(&root));
        println!("php corpus {root}: {clean}/{total} files parse with no error node");
        for (count, key, sample) in rows.iter().take(25) {
            println!("{count:5}  {key:28} first: {:?}", sample.replace('\n', "\\n"));
        }
        assert!(total > 0, "{root}: no PHP files");
    }

    /// One file, its error nodes and the path that leads to each, with the line
    /// each starts on: `PHP_TRACE=<file> cargo test ... --ignored --nocapture`.
    #[test]
    #[ignore]
    fn trace_one_file() {
        let Ok(path) = std::env::var("PHP_TRACE") else { return };
        let src = fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&src).into_owned();
        let mut workspace = Workspace::default();
        workspace.parse(&src, &PHP, &Budget::default()).unwrap();
        let nodes = &workspace.tree.nodes;
        let mut parent = vec![0usize; nodes.len()];
        let mut open: Vec<usize> = vec![0];
        for index in 1..nodes.len() {
            while open.len() > 1 && nodes[*open.last().unwrap()].subtree_end as usize <= index {
                open.pop();
            }
            parent[index] = *open.last().unwrap();
            open.push(index);
        }
        let line_of = |at: usize| text[..at.min(text.len())].bytes().filter(|byte| *byte == b'\n').count() + 1;
        let mut shown = 0;
        for (index, node) in nodes.iter().enumerate() {
            if !(node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0) {
                continue;
            }
            let mut ancestors = Vec::new();
            let mut at = index;
            while at != 0 {
                at = parent[at];
                ancestors.push(PHP.name(nodes[at].kind));
            }
            ancestors.reverse();
            println!(
                "line {}: {:?} in [{}]",
                line_of(node.start as usize),
                text.get(node.start as usize..node.end as usize).unwrap_or("").chars().take(120).collect::<String>(),
                ancestors.join(" > ")
            );
            shown += 1;
            if shown == 25 {
                break;
            }
        }
        println!("{shown} error nodes in {} nodes", nodes.len());
    }

    #[test]
    fn the_census_reads_an_empty_directory_as_zero() {
        assert_eq!(census(Path::new("/nonexistent/php")).1, 0);
    }
}

#[cfg(test)]
mod fixtures {
    use std::fs;
    use std::path::PathBuf;

    use super::PHP;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    fn read(name: &str) -> String {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let root = if root.is_dir() {
            root
        } else {
            // Compiled by `rust-graph` through `#[path]` too; see `batch_a`.
            std::path::Path::new(file!()).parent().map(|dir| dir.join("../../fixtures")).unwrap_or(root)
        };
        let path = root.join(name);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    /// The text of every node of `kind`, in tree order.
    fn spans<'s>(src: &'s str, kind: &str) -> Vec<&'s str> {
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
        let nodes = &workspace.tree.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].flags & TOKEN == 0 && PHP.name(nodes[index].kind) == kind)
            .map(|index| &src[nodes[index].start as usize..nodes[index].end as usize])
            .collect()
    }

    /// The text of every token of `kind`, in lexer order: the leaves a rule
    /// keeps for themselves, such as a heredoc's terminator or inline HTML.
    fn tokens<'s>(src: &'s str, kind: &str) -> Vec<&'s str> {
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
        let nodes = &workspace.tree.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].flags & TOKEN != 0 && PHP.name(nodes[index].kind) == kind)
            .map(|index| &src[nodes[index].start as usize..nodes[index].end as usize])
            .collect()
    }

    /// Every error node and bad-token leaf, as its text.
    fn errors(src: &str) -> Vec<String> {
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
        let nodes = &workspace.tree.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0)
            .map(|index| src[nodes[index].start as usize..nodes[index].end as usize].to_string())
            .collect()
    }

    /// An interpolated string is a tree: the literal, its text and one
    /// `interpolation` per field, with a call inside a field parsed as a call
    /// and the escaped `$` left as text.
    #[test]
    fn interpolation_is_a_tree_not_a_token() {
        let src = read("php_interpolation.php");
        assert_eq!(errors(&src), Vec::<String>::new(), "a valid file has no error node");
        assert_eq!(
            spans(&src, "interpolation"),
            ["{$obj->m()}", "{$row['k']}", "{$price}", "${name}"],
            "one node per field, braces included"
        );
        assert_eq!(spans(&src, "function_call_expression"), ["$obj->m()"], "a call in a field is a call");
        assert_eq!(spans(&src, "member_access_expression"), ["$obj->m"], "the receiver of that call is a member");
        assert_eq!(
            spans(&src, "interpolated_variable"),
            ["$name", "$obj->label", "$row[0]"],
            "the simple forms name a variable and do not run code"
        );
        assert!(
            spans(&src, "double_quoted_string").contains(&"\"call: {$obj->m()}\""),
            "the whole literal is one string node"
        );
        assert!(!spans(&src, "string_content").iter().any(|text| text.contains("{$")), "the braces are not text");
    }

    /// A heredoc body is parts; a nowdoc is one token, because nothing in it is
    /// code. The terminator keeps its own span.
    #[test]
    fn a_heredoc_is_a_tree_and_a_nowdoc_is_one_token() {
        let src = read("php_heredoc.php");
        assert_eq!(errors(&src), Vec::<String>::new(), "a valid file has no error node");
        assert_eq!(
            spans(&src, "heredoc_string"),
            [
                "<<<SQL\nSELECT * FROM t WHERE id = {$id}\nSQL",
                "<<<EOT\nhello {$user->name()}\nEOT",
                "<<<IND\n  body {$value}\n  IND",
            ],
            "the node spans the marker line to the terminator's own last byte"
        );
        assert_eq!(
            tokens(&src, "heredoc_end"),
            ["SQL", "EOT", "  IND"],
            "the terminator is a token, indentation and marker, and the `;` stays outside it"
        );
        assert_eq!(spans(&src, "interpolation"), ["{$id}", "{$user->name()}", "{$value}"]);
        assert_eq!(spans(&src, "function_call_expression"), ["$user->name()"]);
        let nowdoc = tokens(&src, "string");
        assert_eq!(nowdoc.len(), 1, "a nowdoc is one token: {nowdoc:?}");
        assert!(nowdoc[0].starts_with("<<<'TXT'") && nowdoc[0].ends_with("TXT"), "{:?}", nowdoc[0]);
    }

    /// The constructs that made real files parse: attributes, group use, trait
    /// adaptation, promoted parameters, match, arrow functions, `?>` and
    /// inline HTML.
    #[test]
    fn the_modern_syntax_fixture_keeps_its_constructs() {
        let src = read("php_modern_syntax.php");
        assert_eq!(errors(&src), Vec::<String>::new(), "a valid file has no error node");
        assert_eq!(spans(&src, "attribute_group"), ["#[Attribute(Attribute::TARGET_CLASS)]"]);
        assert_eq!(spans(&src, "use_group"), ["{User, Post as BlogPost}"]);
        assert_eq!(spans(&src, "trait_adaptations"), ["{\n        LogsActivity::log insteadof FormatsOutput;\n        FormatsOutput::log as public formatted;\n    }"]);
        assert_eq!(spans(&src, "match_expression").len(), 1);
        assert_eq!(spans(&src, "arrow_function"), ["fn(string $value): string => trim($value)"]);
        assert_eq!(spans(&src, "anonymous_function").len(), 1);
        assert_eq!(spans(&src, "enum_declaration"), Vec::<String>::new());
        assert_eq!(tokens(&src, "inline_html"), ["\n<p class=\"note\">", "</p>\n"]);
        assert_eq!(spans(&src, "echo_statement"), ["<?= $slug(\"Hello\") ?>"]);
    }

    /// Malformed input is a tree with the error inside it, never a panic and
    /// never a hang: every prefix of every fixture, and every fixture with one
    /// byte removed, still yields the language's root.
    #[test]
    fn every_truncation_and_byte_loss_still_yields_a_tree() {
        for name in ["php_interpolation.php", "php_heredoc.php", "php_modern_syntax.php"] {
            let src = read(name);
            let bytes = src.as_bytes();
            let mut inputs: Vec<Vec<u8>> = Vec::new();
            for at in (0..bytes.len()).step_by(7) {
                inputs.push(bytes[..at].to_vec());
            }
            for at in (0..bytes.len()).step_by(11) {
                let mut cut = bytes.to_vec();
                cut.remove(at);
                inputs.push(cut);
            }
            for input in inputs {
                let mut workspace = Workspace::default();
                let outcome = workspace.parse(&input, &PHP, &Budget::default()).unwrap_or_else(|_| panic!("{name}: the parse was refused"));
                assert!(outcome.complete(), "{name}: the parse did not finish on {:?}", String::from_utf8_lossy(&input));
                assert_eq!(PHP.name(workspace.tree.root().kind), "program", "{name}: the root did not survive");
            }
        }
    }

    /// The two shapes a truncation must report rather than absorb: a string
    /// that cannot close and a field that cannot close.
    #[test]
    fn an_unclosed_string_and_an_unclosed_field_report_inside_the_root() {
        for src in ["<?php\n$a = \"never closed;\n", "<?php\n$a = \"a{$b;\n", "<?php\n$a = <<<EOT\nno terminator\n"] {
            let mut workspace = Workspace::default();
            workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
            assert_eq!(PHP.name(workspace.tree.root().kind), "program");
            let nodes = &workspace.tree.nodes;
            let errors = (0..nodes.len()).filter(|&index| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0).count();
            assert!(errors > 0, "no error reported for {src:?}");
        }
    }
}
