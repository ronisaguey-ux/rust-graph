//! The language table. A language is data: its lexical rules, how its blocks
//! close, and the words that introduce a definition. Adding one means adding a
//! row, and no new parser, unless it needs a block style nobody else has.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blocks {
    /// `{ }` with `;` or newlines between statements.
    Brace,
    /// Significant indentation (Python, Nim).
    Indent,
    /// Keyword-opened blocks closed by `end` (Ruby, Julia, MATLAB, Elixir).
    End,
    /// `procedure X; begin ... end;` (Pascal family).
    BeginEnd,
    /// `Sub X ... End Sub`: only definitions are closed by name (VB, Fortran).
    NamedEnd,
    /// A definition starts in column one and runs to the next (Haskell, SQL).
    Column,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interp {
    None,
    /// `f"{x}"`.
    PyFormat,
    /// Backtick strings with `${x}`.
    Template,
    /// `"#{x}"`.
    Hash,
    /// `"$x"` and `"${x}"`.
    Dollar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Imports {
    None,
    Python,
    Js,
    /// `#include "x"` and `#import "x"`.
    Include,
    /// `keyword a.b.c`, `a::b`, or a quoted path.
    Path,
}

#[derive(Clone, Copy)]
pub struct Language {
    pub name: &'static str,
    /// Short and stable: findings and rule ids are derived from it.
    pub tag: &'static str,
    pub extensions: &'static [&'static str],
    pub blocks: Blocks,
    pub line_comments: &'static [&'static str],
    pub block_comments: &'static [(&'static str, &'static str)],
    pub quotes: &'static [u8],
    pub triple_quotes: bool,
    /// `/* a /* b */ c */` closes at the last `*/`, not the first.
    pub nested_comments: bool,
    pub interp: Interp,
    /// `$x`, `@x`, `%x` name the same variable as `x`.
    pub sigils: bool,
    /// Bytes other than `[A-Za-z0-9_]` that may continue an identifier.
    pub ident_extra: &'static [u8],
    pub regex_literals: bool,
    pub case_insensitive: bool,
    /// A statement can only end at `;`, so a newline never terminates one.
    pub semicolons: bool,
    /// A trailing operator carries the statement onto the next line. Python's
    /// lines only continue inside brackets or after `\`, so `import *` ends.
    pub operator_continues: bool,
    /// Calls may omit parentheses at the start of a statement (`system "ls"`).
    pub command_calls: bool,
    /// Calls are juxtaposition everywhere (`f x y`).
    pub apply_calls: bool,
    /// Top-level names are visible across files without an import.
    pub global_names: bool,
    /// Words that introduce a function or method.
    pub defs: &'static [&'static str],
    /// Words that introduce a class-like container.
    pub classes: &'static [&'static str],
    /// `End`: statement-opening words that need a closer.
    pub openers: &'static [&'static str],
    pub closers: &'static [&'static str],
    /// `End`: words that open a block wherever they appear in a statement.
    pub inline_openers: &'static [&'static str],
    pub imports: Imports,
    pub import_words: &'static [&'static str],
    /// Parameters every function has implicitly (`$1`).
    pub implicit_params: &'static [&'static str],
    /// Words whose next name is called (`CALL X`, `PERFORM X`).
    pub call_words: &'static [&'static str],
    /// `<<EOF` bodies are string data.
    pub heredocs: bool,
    /// A parameter is `type name`, not `name type`.
    pub type_first: bool,
    /// Calls are written `(f x y)`.
    pub prefix_calls: bool,
    /// A bare name inside a class means a member of that class first.
    pub member_calls: bool,
}

const BASE: Language = Language {
    name: "",
    tag: "",
    extensions: &[],
    blocks: Blocks::Brace,
    line_comments: &["//"],
    block_comments: &[("/*", "*/")],
    quotes: b"\"'",
    triple_quotes: false,
    nested_comments: false,
    interp: Interp::None,
    sigils: false,
    ident_extra: b"",
    regex_literals: false,
    case_insensitive: false,
    semicolons: true,
    operator_continues: true,
    command_calls: false,
    apply_calls: false,
    global_names: false,
    defs: &[],
    classes: &["class", "struct", "interface", "enum"],
    openers: &[],
    closers: &["end"],
    inline_openers: &[],
    imports: Imports::None,
    import_words: &[],
    implicit_params: &[],
    call_words: &[],
    heredocs: false,
    type_first: false,
    prefix_calls: false,
    member_calls: false,
};

const C_LIKE: Language = Language { type_first: true, global_names: true, imports: Imports::Include, classes: &["struct", "class", "union", "namespace"], ..BASE };
const JS_LIKE: Language = Language {
    quotes: b"\"'`",
    interp: Interp::Template,
    regex_literals: true,
    semicolons: false,
    defs: &["function"],
    // `interface` is TypeScript's: in a `.js` file it is an ordinary name, and
    // a reader that opened a class symbol for it named a construct the CST
    // does not have. TypeScript's own row adds it back.
    classes: &["class"],
    imports: Imports::Js,
    ..BASE
};
const HASH_COMMENT: &[&str] = &["#"];

pub const C: Language = Language { name: "C", tag: "C", extensions: &["c"], ..C_LIKE };
pub const CPP: Language = Language {
    name: "C++",
    member_calls: true,
    tag: "CPP",
    extensions: &["cpp", "cc", "cxx", "hpp", "hh", "hxx", "ipp"],
    ..C_LIKE
};
pub const OBJC: Language = Language {
    name: "Objective-C",
    tag: "OBJC",
    extensions: &["mm"],
    classes: &["struct", "class"],
    ..C_LIKE
};
pub const MATLAB: Language = Language {
    name: "MATLAB",
    tag: "M",
    blocks: Blocks::End,
    line_comments: &["%"],
    block_comments: &[("%{", "%}")],
    quotes: b"\"",
    semicolons: false,
    defs: &["function"],
    classes: &["classdef"],
    openers: &["if", "for", "while", "switch", "try", "parfor"],
    ..BASE
};
pub const PERL: Language = Language {
    name: "Perl",
    tag: "PL",
    extensions: &["pm"],
    line_comments: HASH_COMMENT,
    block_comments: &[],
    defs: &["sub"],
    classes: &["package"],
    imports: Imports::Path,
    import_words: &["use", "require"],
    ..BASE
};

/// Rows with a suffix of their own. `.h`, `.m`, `.pl` and `.ts` go through
/// `by_content` first, because the suffix does not say what they hold.
pub const LANGUAGES: &[Language] = &[
    Language {
        name: "Python",
        tag: "PY",
        extensions: &["py", "pyi"],
        blocks: Blocks::Indent,
        line_comments: HASH_COMMENT,
        block_comments: &[],
        triple_quotes: true,
        interp: Interp::PyFormat,
        semicolons: false,
        operator_continues: false,
            defs: &["def"],
        classes: &["class"],
        imports: Imports::Python,
        ..BASE
    },
    Language { name: "JavaScript", tag: "JS", extensions: &["js", "mjs", "cjs", "jsx"], ..JS_LIKE },
    Language {
        name: "TypeScript",
        tag: "TS",
        extensions: &["ts", "tsx", "mts", "cts"],
        classes: &["class", "interface"],
        ..JS_LIKE
    },
    C,
    CPP,
    OBJC,
    PERL,
    Language {
        name: "Go",
        tag: "GO",
        extensions: &["go"],
        quotes: b"\"`",
        semicolons: false,
            global_names: true,
        defs: &["func"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Rust",
        tag: "RS",
        extensions: &["rs"],
        quotes: b"\"",
            defs: &["fn"],
        classes: &["impl", "trait", "struct", "enum", "mod"],
        imports: Imports::Path,
        import_words: &["use"],
        // Rust nests block comments: `src/**/foo.rs` in a `/*!` crate doc
        // opens and closes an inner one, it does not end the outer.
        nested_comments: true,
        ..BASE
    },
    Language {
        name: "PHP",
        tag: "PHP",
        extensions: &["php", "phtml"],
        line_comments: &["//", "#"],
        interp: Interp::Dollar,
        sigils: true,
        global_names: true,
        defs: &["function"],
        classes: &["class", "interface", "trait"],
        imports: Imports::Path,
        import_words: &["use", "require", "require_once", "include", "include_once"],
        type_first: true,
        heredocs: true,
        ..BASE
    },
    Language {
        name: "Java",
        member_calls: true,
        tag: "JAVA",
        extensions: &["java"],
        classes: &["class", "interface", "enum", "record"],
        global_names: true,
        imports: Imports::Path,
        import_words: &["import"],
        type_first: true,
        // `String body = """…"""`: a Java 15 text block spans lines, and read as
        // a single-line string it ended at the first `"` and handed the literal
        // to the reader as code — every `Content-Disposition: form-data;
        // name="x"` line inside one became an `a` event targeting `name` and the
        // words of the body became names, which the CST (which sees one string)
        // never writes. spring-framework's multipart matcher tests lost five
        // rows each this way.
        triple_quotes: true,
        ..BASE
    },
    Language {
        name: "Kotlin",
        member_calls: true,
        tag: "KT",
        extensions: &["kt", "kts"],
        interp: Interp::Dollar,
        // `const val CSS = """…"""`: a raw string spans lines, and read as a
        // single-line string it ended at the first newline and handed the
        // rest of the block to the reader as code (`th {`, `border: 1px …`).
        triple_quotes: true,
        // Kotlin nests block comments, and a KDoc's code fence holds one.
        nested_comments: true,
        semicolons: false,
        global_names: true,
        defs: &["fun"],
        classes: &["class", "interface", "object"],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "C#",
        member_calls: true,
        tag: "CS",
        extensions: &["cs"],
        // `var s = """ … """;` is a C# 11 raw string, and it spans lines. Without
        // triple quotes it lexed as `""` then an open `"`, so every line of the
        // literal was read as code: `using System.Collections;` inside a test's
        // source text became an import the CST, which sees a string, never wrote.
        // Twenty xunit generator tests lost one row each this way.
        triple_quotes: true,
        global_names: true,
        classes: &["class", "struct", "interface", "namespace"],
        imports: Imports::Path,
        import_words: &["using"],
        type_first: true,
        interp: Interp::PyFormat,
        ident_extra: b"\\",
        ..BASE
    },
    Language {
        name: "Ruby",
        member_calls: true,
        tag: "RB",
        extensions: &["rb", "rake", "gemspec"],
        blocks: Blocks::End,
        line_comments: HASH_COMMENT,
        block_comments: &[("=begin", "=end")],
        interp: Interp::Hash,
        ident_extra: b"?!",
        regex_literals: true,
        semicolons: false,
            command_calls: true,
        defs: &["def"],
        classes: &["class", "module"],
        openers: &["if", "unless", "while", "until", "for", "case", "begin"],
        inline_openers: &["do"],
        imports: Imports::Path,
        import_words: &["require", "require_relative", "load"],
        heredocs: true,
        ..BASE
    },
    Language {
        name: "Swift",
        member_calls: true,
        tag: "SWIFT",
        extensions: &["swift"],
        quotes: b"\"",
        // `"""` opens a multi-line literal: its body is text, and only a `\(…)`
        // inside it is code. Read as a one-line `""`, the body's `Small(…)` was a call.
        triple_quotes: true,
        semicolons: false,
        global_names: true,
        defs: &["func"],
        classes: &["class", "struct", "enum", "protocol", "extension", "actor"],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Scala",
        member_calls: true,
        tag: "SCALA",
        extensions: &["scala", "sc"],
        interp: Interp::Dollar,
        ident_extra: b"$",
        semicolons: false,
        defs: &["def"],
        classes: &["class", "object", "trait"],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Dart",
        member_calls: true,
        tag: "DART",
        extensions: &["dart"],
        triple_quotes: true,
        interp: Interp::Dollar,
        ident_extra: b"$",
        classes: &["class", "mixin", "extension"],
        imports: Imports::Path,
        import_words: &["import"],
        type_first: true,
        ..BASE
    },
    Language {
        name: "Elixir",
        member_calls: true,
        tag: "EX",
        extensions: &["ex", "exs", "heex", "eex"],
        blocks: Blocks::End,
        line_comments: HASH_COMMENT,
        block_comments: &[],
        quotes: b"\"",
        triple_quotes: true,
        interp: Interp::Hash,
        ident_extra: b"?!",
        semicolons: false,
        defs: &["def", "defp", "defmacro"],
        classes: &["defmodule"],
        openers: &["if", "unless", "case", "cond", "with", "for"],
        inline_openers: &["fn"],
        imports: Imports::Path,
        import_words: &["alias", "import", "require", "use"],
        ..BASE
    },
    Language {
        name: "Haskell",
        tag: "HS",
        extensions: &["hs", "lhs"],
        blocks: Blocks::Column,
        line_comments: &["--"],
        block_comments: &[("{-", "-}")],
        quotes: b"\"",
        ident_extra: b"'",
        semicolons: false,
        apply_calls: true,
        classes: &[],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Lua",
        tag: "LUA",
        extensions: &["lua"],
        line_comments: &["--"],
        block_comments: &[("--[[", "]]")],
        defs: &["function"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["require"],
        ..BASE
    },
    Language {
        name: "R",
        tag: "R",
        extensions: &["r", "rmd"],
        line_comments: HASH_COMMENT,
        block_comments: &[],
        semicolons: false,
        defs: &["function"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["library", "source"],
        ..BASE
    },
    Language {
        name: "Solidity",
        member_calls: true,
        tag: "SOL",
        extensions: &["sol"],
        defs: &["function", "modifier"],
        classes: &["contract", "library", "interface"],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "SQL",
        tag: "SQL",
        extensions: &["sql", "ddl"],
        blocks: Blocks::Column,
        line_comments: &["--"],
        nested_comments: true,
        quotes: b"'",
        case_insensitive: true,
        semicolons: false,
        defs: &["procedure", "function"],
        classes: &[],
        ..BASE
    },
    Language {
        name: "Shell",
        tag: "SH",
        extensions: &["sh", "bash", "zsh", "ksh"],
        line_comments: HASH_COMMENT,
        block_comments: &[],
        interp: Interp::Dollar,
        sigils: true,
        ident_extra: b"-",
        semicolons: false,
        command_calls: true,
        defs: &["function"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["source"],
        heredocs: true,
        implicit_params: &["1", "2", "3", "4"],
        ..BASE
    },
    Language {
        name: "PowerShell",
        tag: "PS1",
        extensions: &["ps1", "psm1"],
        line_comments: HASH_COMMENT,
        block_comments: &[("<#", "#>")],
        defs: &["function", "filter"],
        classes: &["class"],
        ..BASE
    },
    Language {
        name: "Groovy",
        member_calls: true,
        tag: "GROOVY",
        extensions: &["groovy", "gradle"],
        interp: Interp::Dollar,
        // Groovy's multi-line strings are triple-quoted (`"""` and `'''`), and
        // without this flag the one-pass reader closed them at the first two
        // quotes: everything after was read as code, so it recorded symbols
        // and calls from inside a string the CST keeps as one token.
        triple_quotes: true,
        semicolons: false,
        defs: &["def"],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Julia",
        tag: "JL",
        extensions: &["jl"],
        blocks: Blocks::End,
        line_comments: HASH_COMMENT,
        block_comments: &[("#=", "=#")],
        quotes: b"\"`",
        triple_quotes: true,
        interp: Interp::Dollar,
        ident_extra: b"!",
        semicolons: false,
            defs: &["function"],
        classes: &["struct", "module"],
        openers: &["if", "for", "while", "try", "begin", "let", "quote", "macro"],
        inline_openers: &["do"],
        imports: Imports::Path,
        import_words: &["using", "import", "include"],
        member_calls: true,
        ..BASE
    },
    Language {
        name: "Visual Basic",
        tag: "VB",
        extensions: &["vb", "vbs", "bas", "cls"],
        blocks: Blocks::NamedEnd,
        line_comments: &["'"],
        block_comments: &[],
        quotes: b"\"",
        case_insensitive: true,
        semicolons: false,
        defs: &["sub", "function"],
        classes: &[],
        call_words: &["call"],
        member_calls: true,
        ..BASE
    },
    Language {
        name: "Pascal",
        tag: "PAS",
        extensions: &["pas", "dpr", "pp"],
        blocks: Blocks::BeginEnd,
        line_comments: &["//"],
        block_comments: &[("{", "}"), ("(*", "*)")],
        quotes: b"'",
        case_insensitive: true,
        defs: &["procedure", "function", "constructor", "destructor"],
        classes: &[],
        openers: &["begin", "case", "try", "repeat"],
        closers: &["end", "until"],
        imports: Imports::Path,
        import_words: &["uses"],
        ..BASE
    },
    Language {
        name: "Fortran",
        tag: "F90",
        extensions: &["f90", "f95", "f03", "f08", "for", "f"],
        blocks: Blocks::NamedEnd,
        line_comments: &["!"],
        block_comments: &[],
        case_insensitive: true,
        semicolons: false,
        global_names: true,
        defs: &["subroutine", "function"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["use"],
        ..BASE
    },
    Language {
        name: "COBOL",
        tag: "COBOL",
        extensions: &["cob", "cbl", "cpy"],
        blocks: Blocks::Column,
        line_comments: &["*>"],
        block_comments: &[],
        case_insensitive: true,
        ident_extra: b"-",
        semicolons: false,
        global_names: true,
        member_calls: true,
        classes: &[],
        ..BASE
    },
    Language {
        name: "Nim",
        tag: "NIM",
        extensions: &["nim"],
        blocks: Blocks::Indent,
        line_comments: HASH_COMMENT,
        block_comments: &[("#[", "]#")],
        quotes: b"\"",
        triple_quotes: true,
        semicolons: false,
        defs: &["proc", "func", "method", "iterator"],
        classes: &["type"],
        imports: Imports::Path,
        import_words: &["import", "include"],
        ..BASE
    },
    Language {
        name: "Crystal",
        member_calls: true,
        tag: "CR",
        extensions: &["cr"],
        blocks: Blocks::End,
        line_comments: HASH_COMMENT,
        block_comments: &[],
        quotes: b"\"",
        interp: Interp::Hash,
        ident_extra: b"?!",
        semicolons: false,
        command_calls: true,
        defs: &["def"],
        classes: &["class", "module", "struct"],
        openers: &["if", "unless", "while", "until", "case", "begin"],
        inline_openers: &["do"],
        imports: Imports::Path,
        import_words: &["require"],
        heredocs: true,
        ..BASE
    },
    Language {
        name: "Zig",
        tag: "ZIG",
        extensions: &["zig"],
        block_comments: &[],
        quotes: b"\"",
        defs: &["fn"],
        classes: &[],
        ..BASE
    },
    Language {
        name: "D",
        member_calls: true,
        tag: "D",
        extensions: &["d"],
        quotes: b"\"`",
        imports: Imports::Path,
        import_words: &["import"],
        type_first: true,
        ..BASE
    },
    Language {
        name: "F#",
        tag: "FS",
        extensions: &["fs", "fsx"],
        blocks: Blocks::Column,
        block_comments: &[("(*", "*)")],
        quotes: b"\"",
        triple_quotes: true,
        ident_extra: b"'",
        semicolons: false,
        apply_calls: true,
        defs: &["let"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["open"],
        ..BASE
    },
    Language {
        name: "OCaml",
        tag: "ML",
        extensions: &["ml", "mli"],
        blocks: Blocks::Column,
        line_comments: &[],
        block_comments: &[("(*", "*)")],
        // A doc comment's code example holds comments of its own.
        nested_comments: true,
        quotes: b"\"",
        ident_extra: b"'",
        semicolons: false,
        apply_calls: true,
        defs: &["let"],
        classes: &[],
        imports: Imports::Path,
        import_words: &["open"],
        member_calls: true,
        ..BASE
    },
    Language {
        name: "Erlang",
        tag: "ERL",
        extensions: &["erl", "hrl"],
        blocks: Blocks::Column,
        line_comments: &["%"],
        block_comments: &[],
        quotes: b"\"'",
        semicolons: false,
        classes: &[],
        ..BASE
    },
    Language {
        name: "Clojure",
        tag: "CLJ",
        extensions: &["clj", "cljs", "cljc"],
        blocks: Blocks::Column,
        line_comments: &[";"],
        block_comments: &[],
        quotes: b"\"",
        // A Clojure symbol may carry `=`, `<` and `>` inside its name
        // (`test=else?`, `not=`, `<=`-style predicates) and the deep grammar's
        // `symbol_byte` reads them all as one token. Stripped of them here, the
        // lexer split `test=else?` into `test` and `else?` and the CST's single
        // symbol had no `else?`, so the file fell back.
        ident_extra: b"-?!*'=<>",
        semicolons: false,
        defs: &["defn", "defn-", "defmacro"],
        classes: &[],
        prefix_calls: true,
        ..BASE
    },
    Language {
        name: "Elm",
        tag: "ELM",
        extensions: &["elm"],
        blocks: Blocks::Column,
        line_comments: &["--"],
        block_comments: &[("{-", "-}")],
        quotes: b"\"",
        semicolons: false,
        apply_calls: true,
        classes: &[],
        imports: Imports::Path,
        import_words: &["import"],
        ..BASE
    },
    Language {
        name: "Tcl",
        tag: "TCL",
        extensions: &["tcl"],
        line_comments: HASH_COMMENT,
        block_comments: &[],
        quotes: b"\"",
        interp: Interp::Dollar,
        sigils: true,
        semicolons: false,
        command_calls: true,
        defs: &["proc"],
        classes: &[],
        ..BASE
    },
    Language {
        name: "AWK",
        tag: "AWK",
        extensions: &["awk"],
        line_comments: HASH_COMMENT,
        block_comments: &[],
        quotes: b"\"",
        regex_literals: true,
        semicolons: false,
        global_names: true,
        defs: &["function", "func"],
        classes: &[],
        ..BASE
    },
];

fn line_starts(text: &str, prefix: &str) -> bool {
    text.lines().any(|line| line.trim_start().starts_with(prefix))
}

fn word_then(text: &str, word: &str, ok: impl Fn(&str) -> bool) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        line.strip_prefix(word).is_some_and(|rest| rest.starts_with([' ', '\t']) && ok(rest.trim_start()))
    })
}

/// An expression may go on with such a line in any language.
fn has_objc_method(text: &str) -> bool {
    ["- (", "+ ("].iter().any(|marker| line_starts(text, marker))
}

/// `= @"text"`: nothing in MATLAB has a text after its `@`.
fn has_objc_text(text: &str) -> bool {
    text.contains("@\"")
}

/// A line of a C header may start with `+ (` where an expression goes on, and
/// a header declares its methods between `@interface` or `@protocol` and `@end`.
fn is_objc_header(text: &str) -> bool {
    // `@endcode` and `@endif` end a part of a comment.
    ["#import", "@import", "@interface", "@implementation", "@protocol"].iter().any(|marker| line_starts(text, marker))
        || text.lines().any(|line| {
            let rest = line.trim_start().strip_prefix("@end");
            rest.is_some_and(|rest| !rest.starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_'))
        })
}

/// `@"text"` outside of comments and strings: C has no such value.
fn has_objc_value(text: &str) -> bool {
    text.contains("@\"")
        && text.lines().any(|line| {
            let line = line.trim_start();
            let code = &line[..line.find('"').unwrap_or(0)];
            code.ends_with('@') && !line.starts_with(['#', '*']) && !["//", "/*", "'"].iter().any(|other| code.contains(other))
        })
}

/// A header of enums and constants shows its language by what it takes from
/// Foundation, or by a block type. One with a part `#ifdef __OBJC__` is C.
fn names_foundation(text: &str) -> bool {
    !text.contains("__OBJC__")
        && (["NS_ENUM(", "NS_OPTIONS(", "NS_ERROR_ENUM(", "NS_ASSUME_NONNULL_BEGIN", "NSString *", "@available("].iter().any(|marker| text.contains(marker))
            || word_then(text, "typedef", |rest| rest.contains("(^")))
}

fn is_cpp(text: &str) -> bool {
    text.contains("std::")
        || text.contains("template <")
        || text.contains("template<")
        || word_then(text, "namespace", |rest| !rest.is_empty())
        || word_then(text, "using", |rest| rest.contains("::"))
        || word_then(text, "class", |rest| rest.contains('{') || rest.contains(':'))
        || ["public:", "private:", "protected:"].iter().any(|word| line_starts(text, word))
}

/// Whether code here is C++ and nothing else, outside of comments, strings and
/// directives. C++ reads the C beside it too, and a reader of C stops at it.
fn has_cpp_code(text: &str) -> bool {
    let (mut comment, mut directive) = (false, false);
    text.lines().any(|line| {
        let line = line.trim_start();
        if comment {
            comment = !line.contains("*/");
            return false;
        }
        let continued = directive;
        directive = (continued || line.starts_with('#')) && line.trim_end().ends_with('\\');
        let code = &line[..["//", "/*", "\""].iter().filter_map(|end| line.find(end)).min().unwrap_or(line.len())];
        comment = line.rfind("/*").is_some_and(|open| !line[open..].contains("*/"));
        !continued && !code.starts_with('#') && is_cpp_line(code.trim_end())
    })
}

fn is_cpp_line(code: &str) -> bool {
    let names = |rest: &str| rest.starts_with(|next: char| next.is_ascii_alphabetic() || next == '_');
    let begins = ["friend ", "constexpr ", "inline constexpr ", "explicit ", "virtual ", "enum class "];
    let holds = ["static_cast<", "const_cast<", "reinterpret_cast<", "= delete;", "= default;"];
    begins.iter().any(|word| code.starts_with(word))
        || holds.iter().any(|word| code.contains(word))
        || code.match_indices("::").any(|(at, _)| names(&code[at + 2..]))
        || code.strip_prefix("using ").is_some_and(names)
        // `[[noreturn]] void stop();`. C since 2023 writes `[[fallthrough]];`.
        || code.strip_prefix("[[").is_some_and(|rest| names(rest) && rest.contains("]]") && !rest.ends_with("]];"))
        // `typedef engine<uint32_t> fast;`
        || code.strip_prefix("typedef ").is_some_and(|rest| names(rest) && rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_').starts_with('<'))
        // `bool operator==(node a, node b)`
        || code.match_indices("operator").any(|(at, word)| {
            let rest = code[at + word.len()..].trim_start();
            let after = rest.trim_start_matches(|c: char| "+-*/%^&|~!=<>[]".contains(c));
            code[..at].ends_with([' ', '&', '*']) && after.len() < rest.len() && after.trim_start().starts_with('(')
        })
}

/// A module of ASN.1 has the suffix of its compiler's choice, and its first
/// words are `Name DEFINITIONS` or `Name { object identifier } DEFINITIONS`.
fn is_asn1(head: &[u8]) -> bool {
    let head = head.trim_ascii_start();
    if !head.first().is_some_and(|first| first.is_ascii_uppercase() || *first == b'-') {
        return false;
    }
    let text = String::from_utf8_lossy(head);
    let mut rest = &*text;
    while rest.starts_with("--") {
        rest = rest.split_once('\n').map_or("", |pair| pair.1).trim_start();
    }
    let named = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
    if named.len() == rest.len() || !rest.starts_with(|c: char| c.is_ascii_uppercase()) {
        return false;
    }
    let mut head = named.trim_start();
    if head.starts_with('{') {
        head = head.split_once('}').map_or("", |pair| pair.1).trim_start();
    }
    head.strip_prefix("DEFINITIONS").is_some_and(|after| after.starts_with(|c: char| c.is_ascii_whitespace() || c == ':'))
}

fn is_matlab(text: &str) -> bool {
    ["function", "classdef", "%", "##"].iter().any(|marker| line_starts(text, marker))
}

fn is_perl(text: &str) -> bool {
    (text.starts_with("#!") && text.lines().next().is_some_and(|line| line.contains("perl")))
        || word_then(text, "use", |rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
        || word_then(text, "my", |rest| rest.starts_with(['$', '@', '%', '(']))
        || word_then(text, "sub", |rest| rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
        || word_then(text, "package", |rest| rest.trim_end().ends_with(';'))
}

fn is_prolog(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        line.starts_with(":-")
            || line.contains(":- ")
            || line.ends_with(":-")
            || (line.ends_with(").") && line.starts_with(|c: char| c.is_ascii_lowercase()))
    })
}

const MPEG_SYNC: u8 = 0x47;
const MPEG_LAYOUTS: [(usize, usize); 2] = [(188, 0), (192, 4)];
const MPEG_MIN_PACKETS: usize = 4;
const MPEG_MAX_PACKETS: usize = 16;

fn is_transport_stream(head: &[u8]) -> bool {
    MPEG_LAYOUTS.iter().any(|&(size, offset)| {
        let packets = (head.len() / size).min(MPEG_MAX_PACKETS);
        packets >= MPEG_MIN_PACKETS && (0..packets).all(|index| head[index * size + offset] == MPEG_SYNC)
    })
}

fn is_qt_translation(text: &str) -> bool {
    let mut rest = text.trim_start();
    if rest.starts_with("<?xml") {
        rest = rest.split_once("?>").map_or("", |pair| pair.1).trim_start();
    }
    if let Some(after) = rest.strip_prefix("<!DOCTYPE TS>") {
        rest = after.trim_start();
    }
    rest.strip_prefix("<TS").is_some_and(|after| after.starts_with([' ', '>', '\t', '\n', '\r']))
}

fn row(tag: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|language| language.tag == tag)
}

/// Which row applies, or None for a file with no grammar here. The suffix
/// decides unless several languages share it; then the bytes do.
pub fn by_content(suffix: &str, head: &[u8]) -> Option<&'static Language> {
    let text = || String::from_utf8_lossy(head);
    match suffix {
        "h" => {
            let text = text();
            if is_objc_header(&text) {
                row("OBJC")
            } else if is_cpp(&text) || has_cpp_code(&text) {
                row("CPP")
            } else if names_foundation(&text) {
                row("OBJC")
            } else {
                row("C")
            }
        }
        "m" => {
            let text = text();
            let objc = is_objc_header(&text);
            if !objc && (is_matlab(&text) || !(has_objc_method(&text) || has_objc_text(&text) || text.contains('{') || text.trim().is_empty())) {
                Some(&MATLAB)
            } else {
                row("OBJC")
            }
        }
        "pl" => {
            let text = text();
            if !is_perl(&text) && is_prolog(&text) {
                None
            } else {
                row("PL")
            }
        }
        // Objective-C reads the C beside it too.
        "c" if has_objc_value(&text()) => row("OBJC"),
        "py" if is_asn1(head) => None,
        "ts" => {
            if is_transport_stream(head) || is_qt_translation(&text()) {
                None
            } else {
                row("TS")
            }
        }
        _ => LANGUAGES.iter().find(|language| language.extensions.contains(&suffix)),
    }
}

/// Every suffix the engine understands, for `rust-graph languages`.
pub fn all_suffixes() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut rows: Vec<(&str, &str, &str)> = LANGUAGES
        .iter()
        .flat_map(|language| language.extensions.iter().map(|ext| (*ext, language.tag, language.name)))
        .collect();
    rows.extend([("h", "C", "C"), ("m", "OBJC", "Objective-C or MATLAB, by content"), ("pl", "PL", "Perl")]);
    rows.sort_unstable();
    rows.dedup_by_key(|row| row.0);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(suffix: &str, body: &str) -> Option<&'static str> {
        by_content(suffix, body.as_bytes()).map(|language| language.tag)
    }

    #[test]
    fn shared_suffixes_are_decided_by_content() {
        assert_eq!(tag("h", "struct v { int a; };\n"), Some("C"));
        assert_eq!(tag("h", "namespace n {\n}\n"), Some("CPP"));
        assert_eq!(tag("h", "#import <F/F.h>\n@interface V\n@end\n"), Some("OBJC"));
        assert_eq!(tag("m", "function y = f(c)\nend\n"), Some("M"));
        assert_eq!(tag("m", "int f(void) { return 0; }\n"), Some("OBJC"));
        assert_eq!(tag("pl", "use strict;\nsub f { 1 }\n"), Some("PL"));
        assert_eq!(tag("pl", "parent(tom, bob).\n"), None);
        assert_eq!(tag("ts", "export const y = 1;\n"), Some("TS"));
        assert_eq!(tag("ts", "<!DOCTYPE TS>\n<TS version=\"2.1\">\n"), None);
        assert_eq!(tag("h", "/**\n  @code\n  @endcode\n*/\nclass V : public W {\n};\n"), Some("CPP"));
        assert_eq!(tag("c", "int f(void) { return run(@\"a\"); }\n"), Some("OBJC"));
        assert_ne!(tag("c", "// @\"a\"\n * @\"b\"\nchar a = '@', *b = \"@\";\n"), Some("OBJC"));
        for spec in ["A-B DEFINITIONS ::=\nBEGIN\nEND\n", "-- a\n\nAb {iso (1) b(2)} DEFINITIONS\nIMPLICIT TAGS ::=\n"] {
            assert_eq!(tag("py", spec), None);
        }
        assert_ne!(tag("py", "DEFINITIONS = 1\n"), None);
    }

    #[test]
    fn a_header_is_cpp_by_its_code_alone() {
        for code in [
            "set(&value, zone::SHORT);",
            "using node = int;",
            "constexpr int size = 4;",
            "int n = static_cast<int>(x);",
            "node(const node &) = delete;",
            "typedef engine<int> fast;",
            "bool operator==(node a, node b);",
            "[[noreturn]] void stop();",
        ] {
            assert_eq!(tag("h", &format!("{code}\n")), Some("CPP"), "{code}");
        }
        for code in [
            "/* zone::SHORT */ int a;",
            "/* a\n   using node = int;\n*/\nint a;",
            "// zone::SHORT",
            "const char *a = \"zone::SHORT\";",
            "#define SIZE zone::SHORT",
            "#define SIZE \\\n  zone::SHORT",
            "typedef struct engine fast;",
            "int operator;",
            "[[fallthrough]];",
        ] {
            assert_eq!(tag("h", &format!("{code}\n")), Some("C"), "{code}");
        }
    }

    #[test]
    fn a_line_that_goes_on_with_a_sign_is_no_objective_c_method() {
        assert_eq!(tag("m", "## Copyright\nx = {a ...\n  + (b)};\n"), Some("M"));
        assert_eq!(tag("m", "function y = f(c)\n  y = c ...\n    - (1);\nend\n"), Some("M"));
        assert_eq!(tag("m", "- (void)run {\n}\n"), Some("OBJC"));
        assert_eq!(tag("m", "// A\nNSString* a = @\"b\";\n"), Some("OBJC"));
        assert_eq!(tag("m", "@import Cocoa;\n/* A\n   function of one value. */\n"), Some("OBJC"));
    }

    #[test]
    fn a_transport_stream_needs_more_than_one_sync_byte() {
        let mut packets = Vec::new();
        for _ in 0..8 {
            packets.push(b'G');
            packets.extend([b' '; 187]);
        }
        assert_eq!(by_content("ts", &packets).map(|l| l.tag), None);
        assert_eq!(tag("ts", &"Gadget.init();\n".repeat(200)), Some("TS"));
    }

    #[test]
    fn the_table_covers_more_than_forty_languages() {
        assert!(LANGUAGES.len() + 1 >= 40, "{}", LANGUAGES.len());
    }
}
