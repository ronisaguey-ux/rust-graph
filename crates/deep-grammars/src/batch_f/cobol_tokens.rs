//! Decides what each word of a COBOL source is where it stands.
//!
//! Statements end where the next verb starts, a period ends all that are open,
//! and `AT END` belongs to the innermost statement that can have one. All of
//! that is settled here, so neither reader has to look ahead.

use std::collections::BTreeMap;

use super::cobol_scan::{scan, Piece, Sort};
use super::cobol_words::Group;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    /// Also what is no code: numbers of lines, directives, remarks.
    Comment,
    Period,
    /// The period that ends a `COPY`, and not the sentence around it.
    CopyEnd,

    Name,
    /// A word of the language that is none of those below.
    Word,
    Constant,
    Text,
    Broken,
    Picture,
    Pseudo,
    Operator,
    Open,
    Close,
    /// The name after `FUNCTION`.
    Function,
    /// `OF` between two names.
    Of,

    /// The word before `DIVISION`.
    Division,
    /// The name of a section or a paragraph that holds no statements.
    Heading,
    Section,
    Paragraph,
    /// `PROGRAM-ID`
    Program,
    /// The `END` of `END PROGRAM`.
    End,
    /// The number of a data item.
    Level,
    /// The first word of any other sentence without statements: `SELECT`, `FD`.
    Entry,

    Copy,
    Exec,
    EndExec,
    Verb,
    EndVerb,
    /// A verb with phrases: `READ a AT END ...`
    Phrased,
    /// The first word of a phrase that holds statements: `AT END`.
    Phrase,
    EndPhrased,
    If,
    Then,
    Else,
    EndIf,
    Evaluate,
    When,
    EndEvaluate,
    Search,
    EndSearch,
    /// `PERFORM a`
    Perform,
    /// `PERFORM ... END-PERFORM`
    Loop,
    EndLoop,
    /// A word that ends or goes on with nothing.
    Stray,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// The tokens cover all of the source.
pub struct Cut {
    pub tokens: Vec<Token>,
    /// What the names that go on in another line say, by their start.
    pub joined: BTreeMap<usize, Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Division {
    Unknown,
    Identification,
    Environment,
    Data,
    Procedure,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    If,
    Else,
    Evaluate,
    Search,
    Loop,
    Verb,
    Phrased,
}

struct Open {
    what: What,
    verb: &'static str,
    token: usize,
}

struct Cutter {
    pieces: Vec<Piece>,
    at: usize,
    fixed: bool,
    tokens: Vec<Token>,
    division: Division,
    /// Nothing of the sentence is read yet.
    starts: bool,
    /// A `COPY` ended here, and what it brings may have ended the sentence.
    copied: bool,
    /// A statement must start here.
    fresh: bool,
    /// The sentence holds no statements.
    plain: bool,
    open: Vec<Open>,
    /// The tokens of the brackets that are open.
    groups: Vec<usize>,
    /// The verb of the statement that is read.
    verb: &'static str,
}

const HEADINGS: [&str; 9] =
    ["CONFIGURATION", "INPUT-OUTPUT", "FILE", "WORKING-STORAGE", "LOCAL-STORAGE", "LINKAGE", "COMMUNICATION", "REPORT", "SCREEN"];

const REMARKS: [&str; 7] = ["AUTHOR", "INSTALLATION", "DATE-WRITTEN", "DATE-COMPILED", "SECURITY", "REMARKS", "FILE-CONTROL"];

const SETTINGS: [&str; 8] =
    ["SOURCE-COMPUTER", "OBJECT-COMPUTER", "SPECIAL-NAMES", "REPOSITORY", "FILE-CONTROL", "I-O-CONTROL", "OBJECT", "FACTORY"];

/// What may follow the number of a data item in place of its name.
const CLAUSES: [&str; 13] =
    ["FILLER", "PIC", "PICTURE", "VALUE", "VALUES", "REDEFINES", "OCCURS", "USAGE", "TYPE", "LINE", "COLUMN", "BLANK", "COPY"];

pub fn cut(src: &[u8]) -> Cut {
    let found = scan(src);
    let mut cutter = Cutter {
        at: 0,
        fixed: found.fixed,
        tokens: Vec::with_capacity(found.pieces.len()),
        pieces: found.pieces,
        division: Division::Unknown,
        starts: true,
        copied: false,
        fresh: true,
        plain: false,
        open: Vec::new(),
        groups: Vec::new(),
        verb: "",
    };
    while cutter.at < cutter.pieces.len() {
        cutter.step();
    }
    Cut { tokens: filled(src, &cutter.tokens), joined: found.joined }
}

/// Puts a token on each gap.
fn filled(src: &[u8], tokens: &[Token]) -> Vec<Token> {
    let mut all = Vec::with_capacity(tokens.len() * 2 + 1);
    let mut at = 0;
    for token in tokens.iter().copied().chain([Token { start: src.len(), end: src.len(), class: Class::Blank }]) {
        if token.start > at {
            let gap = &src[at..token.start];
            let blank = gap.iter().all(|byte| byte.is_ascii_whitespace() || matches!(byte, b',' | b';'));
            all.push(Token { start: at, end: token.start, class: if blank { Class::Blank } else { Class::Comment } });
        }
        if token.end > token.start {
            all.push(token);
        }
        at = token.end;
    }
    all
}

/// The kind of a phrase that holds statements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phrase {
    Size,
    Exception,
    Overflow,
    End,
    Page,
    Invalid,
    Data,
}

impl Phrase {
    fn follows(self, verb: &str) -> bool {
        match self {
            Phrase::Size => matches!(verb, "ADD" | "SUBTRACT" | "MULTIPLY" | "DIVIDE" | "COMPUTE"),
            Phrase::Exception => matches!(verb, "CALL" | "ACCEPT" | "DISPLAY" | "INVOKE" | "XML" | "JSON" | "READ" | "WRITE"),
            Phrase::Overflow => matches!(verb, "STRING" | "UNSTRING" | "CALL"),
            Phrase::End => matches!(verb, "READ" | "RETURN" | "SEARCH"),
            Phrase::Page => verb == "WRITE",
            Phrase::Invalid => matches!(verb, "READ" | "WRITE" | "REWRITE" | "DELETE" | "START"),
            Phrase::Data => verb == "RECEIVE",
        }
    }
}

impl Cutter {
    fn word(&self, at: usize) -> &'static str {
        self.pieces.get(at).map_or("", |piece| piece.word)
    }

    fn sort(&self, at: usize) -> Option<Sort> {
        self.pieces.get(at).map(|piece| piece.sort)
    }

    /// True for a word that says nothing to the language.
    fn is_name(&self, at: usize) -> bool {
        self.pieces.get(at).is_some_and(|piece| piece.sort == Sort::Word && matches!(piece.group, None | Some(Group::Soft)))
    }

    fn is_verb(&self, at: usize) -> bool {
        self.pieces.get(at).is_some_and(|piece| piece.group == Some(Group::Verb))
    }

    fn push(&mut self, class: Class) {
        let Piece { start, end, .. } = self.pieces[self.at];
        self.tokens.push(Token { start, end, class });
        self.at += 1;
        (self.starts, self.copied, self.fresh) = (false, false, false);
    }

    /// Pushes the next piece as what it is without anything around it.
    fn part(&mut self) {
        let piece = self.pieces[self.at];
        let class = match piece.sort {
            Sort::Number => Class::Constant,
            Sort::Text => Class::Text,
            Sort::Broken => Class::Broken,
            Sort::Picture => Class::Picture,
            Sort::Pseudo => Class::Pseudo,
            Sort::Period => Class::Period,
            Sort::Word => match piece.group {
                Some(Group::Constant) => Class::Constant,
                Some(Group::Plain | Group::Verb) => Class::Word,
                _ => Class::Name,
            },
            Sort::Mark | Sort::Colon => Class::Operator,
            Sort::Stray => Class::Stray,
            Sort::Open => {
                self.groups.push(self.tokens.len());
                Class::Open
            }
            Sort::Close if self.groups.pop().is_none() => Class::Stray,
            Sort::Close => Class::Close,
        };
        self.push(class);
    }

    /// The period that ends the sentence, and all that is open in it.
    fn period(&mut self) {
        self.push(Class::Period);
        self.sentence();
    }

    fn sentence(&mut self) {
        self.open.clear();
        self.unclosed();
        (self.starts, self.fresh, self.plain, self.verb) = (true, true, false, "");
    }

    /// No bracket goes on in another statement.
    fn unclosed(&mut self) {
        for token in self.groups.drain(..) {
            self.tokens[token].class = Class::Stray;
        }
    }

    fn step(&mut self) {
        if (self.starts || self.copied || self.word(self.at + 1) == "DIVISION") && self.header() {
            return;
        }
        match self.pieces[self.at].sort {
            Sort::Period => self.period(),
            Sort::Word => self.name(),
            _ => self.part(),
        }
    }

    /// Reads what can only stand at the start of a sentence. False if nothing
    /// of the kind stands here.
    fn header(&mut self) -> bool {
        let piece = self.pieces[self.at];
        let (word, next) = (piece.word, self.word(self.at + 1));
        let ends = self.sort(self.at + 1) == Some(Sort::Period);
        if next == "DIVISION" {
            return self.division(word);
        }
        // `END PROGRAM a`, `END METHOD a`
        if word == "END" && (next == "PROGRAM" || next == "FUNCTION" || self.is_name(self.at + 1)) {
            self.open_plain(Class::End);
            return true;
        }
        if matches!(word, "COPY" | "REPLACE" | "EXEC" | "EXECUTE") {
            return false;
        }
        if matches!(word, "PROGRAM-ID" | "FUNCTION-ID" | "CLASS-ID" | "METHOD-ID" | "INTERFACE-ID") {
            self.division = Division::Identification;
            self.open_plain(Class::Program);
            if ends {
                self.push(Class::Period);
            }
            if self.sort(self.at) == Some(Sort::Word) {
                self.push(Class::Name);
            }
            return true;
        }
        if next == "SECTION" && piece.sort != Sort::Period && !self.is_verb(self.at) {
            return self.section(word);
        }
        if word == "DECLARATIVES" && ends {
            self.open_plain(Class::Heading);
            return true;
        }
        match self.division {
            Division::Identification => self.remark(word, ends),
            Division::Environment | Division::Data => self.entry(word, ends),
            Division::Unknown | Division::Procedure => self.paragraph(piece, ends),
        }
    }
}
