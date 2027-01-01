//! COBOL: divisions, data items, paragraphs and statements in any format.
//!
//! `cobol_tokens` decides what each word is where it stands: whether a line is
//! code, what heads a paragraph, where a statement starts and which one `AT END`
//! and `END-READ` belong to. The lexer-side reader cuts with the same file, and
//! the grammar is left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **Headers are flat**: a paragraph is a `paragraph_header` and the
//!   statements up to the next one, as a copybook starts and ends anywhere.
//! - **A period is an item of its own** between statements, and part of what it
//!   ends everywhere else.
//! - **The operands of a statement are not split**: `MOVE a TO b` is a verb, a
//!   name, a word and a name. Each verb has its own words, and vendors add more.
//! - **`READ a AT END ...` is a `phrased_statement`**, one without a phrase is a
//!   `simple_statement`.
//! - **`EXEC ... END-EXEC` is a statement** whose operands are names only where
//!   they are of the program: `:a` in SQL, `(a)` in CICS.
//! - **`COPY` stands anywhere**, also between two operands. What it brings is
//!   not read here, and neither are the texts that `REPLACE` puts in place.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::cobol_tokens::{cut, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { COBOL {
    name = "cobol";
    lex = lex_cobol;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        PERIOD = ".",
        COPY_END = "copy_end",

        NAME = "name",
        FUNCTION = "function_name",
        OF = "of",
        WORD = "word",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PICTURE = "picture",
        PSEUDO = "pseudo_text",
        OPERATOR = "operator",

        DIVISION = "division_name",
        TITLE = "heading_name",
        SECTION = "section_name",
        PARAGRAPH = "paragraph_name",
        KW_PROGRAM = "program",
        KW_END = "end",
        LEVEL = "level_number",
        ENTRY_NAME = "entry_name",

        KW_COPY = "copy",
        KW_EXEC = "exec",
        END_EXEC = "end_exec",
        VERB = "verb",
        END_VERB = "end_verb",
        /// A verb with phrases, and the first word of each.
        PHRASED = "phrased_verb",
        PHRASE_WORD = "phrase_word",
        END_PHRASED = "end_phrased",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        END_IF = "end_if",
        KW_EVALUATE = "evaluate",
        KW_WHEN = "when",
        END_EVALUATE = "end_evaluate",
        KW_SEARCH = "search",
        END_SEARCH = "end_search",
        KW_PERFORM = "perform",
        /// A `PERFORM` that holds what it repeats.
        KW_LOOP = "perform_loop",
        END_LOOP = "end_perform",
    }

    program: _item*,
    _item:
        division_header
        | heading
        | section_header
        | paragraph_header
        | program_id
        | end_marker
        | data_description
        | entry
        | _statement
        | PERIOD,

    division_header: DIVISION _operands [PERIOD],
    heading: TITLE _operands [PERIOD],
    section_header: SECTION _operands [PERIOD],
    paragraph_header: PARAGRAPH [PERIOD],
    program_id: KW_PROGRAM [PERIOD] _operands [PERIOD],
    end_marker: KW_END _operands [PERIOD],
    data_description: LEVEL _operands [PERIOD],
    entry: ENTRY_NAME _operands [PERIOD],

    _statement:
        simple_statement
        | phrased_statement
        | if_statement
        | evaluate_statement
        | search_statement
        | perform_statement
        | perform_loop_statement
        | exec_statement
        | copy_statement,

    simple_statement: VERB _operands [END_VERB],
    phrased_statement: PHRASED _operands phrase* [END_PHRASED],
    phrase: PHRASE_WORD _operands _statement*,
    if_statement: KW_IF condition [KW_THEN] _statement* [else_clause] [END_IF],
    condition: _operands,
    else_clause: KW_ELSE _statement*,
    evaluate_statement: KW_EVALUATE _operands when_clause* [END_EVALUATE],
    when_clause: KW_WHEN _operands _statement*,
    search_statement: KW_SEARCH _operands phrase* when_clause* [END_SEARCH],
    perform_statement: KW_PERFORM _operands [END_VERB],
    perform_loop_statement: KW_LOOP _operands _statement* [END_LOOP],
    exec_statement: KW_EXEC _operands [END_EXEC],
    copy_statement: KW_COPY _piece* [COPY_END],

    _operands: (_piece | copy_statement)*,
    _piece:
        reference
        | function_call
        | group
        | WORD
        | CONSTANT
        | STRING
        | BAD_STRING
        | PICTURE
        | PSEUDO
        | OPERATOR,
    /// `a OF b (c) (1:2)`
    reference: NAME qualifier* group*,
    qualifier: OF NAME,
    function_call: FUNCTION group*,
    group: LPAREN _operands RPAREN,
} }

struct LexCache {
    tokens: Vec<Token>,
    at: usize,
    src_ptr: usize,
    src_len: usize,
    joined: Option<BTreeMap<usize, Vec<u8>>>,
}

impl LexCache {
    const fn new() -> Self {
        Self { tokens: Vec::new(), at: 0, src_ptr: 0, src_len: 0, joined: None }
    }
}

thread_local! {
    /// The tokens (and continued-token map) of the file being lexed, and how
    /// many have been handed out. A file is lexed in one pass from its first
    /// byte, where it is cut anew.
    static TOKENS: RefCell<LexCache> = const { RefCell::new(LexCache::new()) };
}

/// Takes the continued-token map computed during `lex_cobol` for `src`, if it
/// matches the last lexed slice on this thread.
pub fn take_joined_for(src: &[u8]) -> Option<BTreeMap<usize, Vec<u8>>> {
    let (ptr, len) = (src.as_ptr() as usize, src.len());
    TOKENS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.src_ptr == ptr && cache.src_len == len {
            cache.joined.take()
        } else {
            None
        }
    })
}

pub fn lex_cobol(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if c.pos() == 0 {
            let src = c.source();
            let found = cut(src);
            cache.tokens = found.tokens;
            cache.at = 0;
            cache.src_ptr = src.as_ptr() as usize;
            cache.src_len = src.len();
            cache.joined = Some(found.joined);
        }
        cache.at += 1;
        cache.tokens.get(cache.at - 1).copied()
    });
    let Some(Token { class, start, end }) = token else { return UNKNOWN };
    c.bump_n(end - start);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Period => PERIOD,
        Class::CopyEnd => COPY_END,
        Class::Name => NAME,
        Class::Word => WORD,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Picture => PICTURE,
        Class::Pseudo => PSEUDO,
        Class::Operator => OPERATOR,
        Class::Open => LPAREN,
        Class::Close => RPAREN,
        Class::Function => FUNCTION,
        Class::Of => OF,
        Class::Division => DIVISION,
        Class::Heading => TITLE,
        Class::Section => SECTION,
        Class::Paragraph => PARAGRAPH,
        Class::Program => KW_PROGRAM,
        Class::End => KW_END,
        Class::Level => LEVEL,
        Class::Entry => ENTRY_NAME,
        Class::Copy => KW_COPY,
        Class::Exec => KW_EXEC,
        Class::EndExec => END_EXEC,
        Class::Verb => VERB,
        Class::EndVerb => END_VERB,
        Class::Phrased => PHRASED,
        Class::Phrase => PHRASE_WORD,
        Class::EndPhrased => END_PHRASED,
        Class::If => KW_IF,
        Class::Then => KW_THEN,
        Class::Else => KW_ELSE,
        Class::EndIf => END_IF,
        Class::Evaluate => KW_EVALUATE,
        Class::When => KW_WHEN,
        Class::EndEvaluate => END_EVALUATE,
        Class::Search => KW_SEARCH,
        Class::EndSearch => END_SEARCH,
        Class::Perform => KW_PERFORM,
        Class::Loop => KW_LOOP,
        Class::EndLoop => END_LOOP,
        Class::Stray => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;
    use super::*;
    use crate::deep::lexer::{lex, Tokens};

    const VALID: &[(&str, &[&str])] = &[
        (
            "call.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "heading",
                "data_description",
                "data_description",
                "data_description",
                "division_header",
                "paragraph_header",
                "perform_statement",
                "simple_statement",
                "simple_statement",
                "simple_statement",
                "paragraph_header",
                "simple_statement",
                "simple_statement",
            ],
        ),
        (
            "hello.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "heading",
                "data_description",
                "data_description",
                "division_header",
                "paragraph_header",
                "simple_statement",
                "simple_statement",
                "simple_statement",
                "if_statement",
                "simple_statement",
            ],
        ),
        (
            "loop.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "heading",
                "data_description",
                "data_description",
                "division_header",
                "paragraph_header",
                "perform_statement",
                "simple_statement",
                "simple_statement",
                "if_statement",
                "simple_statement",
            ],
        ),
        (
            "multiline.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "heading",
                "data_description",
                "data_description",
                "division_header",
                "paragraph_header",
                "simple_statement",
                "simple_statement",
                "simple_statement",
            ],
        ),
        (
            "report.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "division_header",
                "heading",
                "data_description",
                "data_description",
                "division_header",
                "paragraph_header",
                "simple_statement",
                "simple_statement",
                "simple_statement",
                "simple_statement",
                "perform_statement",
                "paragraph_header",
                "simple_statement",
                "simple_statement",
            ],
        ),
        (
            "thru.cob",
            &[
                "division_header",
                "program_id",
                "division_header",
                "heading",
                "data_description",
                "division_header",
                "paragraph_header",
                "perform_statement",
                "simple_statement",
                "simple_statement",
                "paragraph_header",
                "simple_statement",
                "paragraph_header",
                "if_statement",
            ],
        ),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("cobol", &COBOL, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "cobol_broken.cob",
            &COBOL,
            &[
                "division_header",
                "program_id",
                "division_header",
                "paragraph_header",
                "simple_statement",
                "ERROR",
                "simple_statement",
                "simple_statement",
            ],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("cobol", &COBOL);
        harness::dump("malformed", &COBOL);
    }

    /// The kinds of the tokens of `src`, without blanks.
    fn kinds(src: &str) -> Vec<&'static str> {
        let mut tokens = Tokens::default();
        lex(src.as_bytes(), &COBOL, &mut tokens);
        let names = (0..tokens.len()).map(|i| COBOL.name(tokens.kind[i]));
        names.filter(|kind| *kind != "whitespace").collect()
    }

    #[test]
    fn a_star_in_column_seven_makes_a_comment_line() {
        let found = kinds("       IDENTIFICATION DIVISION.\n      * a comment\n");
        assert_eq!(found, ["division_name", "word", ".", "comment"]);
    }

    #[test]
    fn the_words_of_two_sources_do_not_mix() {
        let (first, second) = ("       MOVE A TO B.\n", "       ADD 1 TO B-C.\n");
        let found = kinds(first);
        assert_eq!(kinds(second), ["verb", "constant", "word", "name", "."]);
        assert_eq!(kinds(first), found);
    }
}
