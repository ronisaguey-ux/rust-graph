//! Decides what each word of a COBOL source is where it stands.
//!
//! Statements end where the next verb starts, a period ends all that are open,
//! and `AT END` belongs to the innermost statement that can have one. All of
//! that is settled here, so neither reader has to look ahead.

use std::collections::BTreeMap;

#[allow(unused_imports)]
pub use super::cobol_scan::joined;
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

    fn open_plain(&mut self, class: Class) {
        self.sentence();
        self.push(class);
        self.plain = true;
    }

    /// `PROCEDURE DIVISION USING a.`
    fn division(&mut self, word: &str) -> bool {
        self.division = match word {
            "ENVIRONMENT" => Division::Environment,
            "DATA" => Division::Data,
            "PROCEDURE" => Division::Procedure,
            "IDENTIFICATION" => Division::Identification,
            _ if self.starts || self.is_name(self.at) => Division::Identification,
            _ => return false,
        };
        self.open_plain(Class::Division);
        self.push(Class::Word);
        true
    }

    fn section(&mut self, word: &str) -> bool {
        let heads = HEADINGS.contains(&word) || matches!(self.division, Division::Data | Division::Environment);
        self.division = match word {
            _ if !heads => Division::Procedure,
            "CONFIGURATION" | "INPUT-OUTPUT" => Division::Environment,
            _ => Division::Data,
        };
        self.open_plain(if heads { Class::Heading } else { Class::Section });
        self.push(Class::Word);
        true
    }

    /// `AUTHOR. ANY TEXT.`: up to the next word that is in its place.
    fn remark(&mut self, word: &str, ends: bool) -> bool {
        let from = self.at;
        if REMARKS.contains(&word) && ends {
            self.push(Class::Heading);
            self.push(Class::Period);
        }
        while let Some(piece) = self.pieces.get(self.at) {
            let next = self.word(self.at + 1);
            let heads = matches!(next, "DIVISION" | "SECTION")
                || REMARKS.contains(&piece.word)
                || matches!(piece.word, "PROGRAM-ID" | "COPY" | "REPLACE" | "EXEC" | "END");
            if piece.first && (heads || (self.fixed && piece.margin < 4)) {
                break;
            }
            self.at += 1;
        }
        self.sentence();
        // A word that is at the margin and heads nothing is of a remark too.
        if self.at < self.pieces.len() && self.is_name(self.at) && !REMARKS.contains(&self.word(self.at)) {
            let known = matches!(self.word(self.at + 1), "DIVISION" | "SECTION") || self.word(self.at) == "PROGRAM-ID";
            self.at += usize::from(!known);
        }
        // `PROCEDURE.` stands in its place and is no header either.
        self.at += usize::from(self.at == from);
        true
    }

    fn is_level(&self) -> bool {
        let Piece { start, end, sort, .. } = self.pieces[self.at];
        sort == Sort::Number && end - start <= 2
    }

    /// `01`, and the name after it.
    fn level(&mut self) -> bool {
        self.open_plain(Class::Level);
        if self.sort(self.at) == Some(Sort::Word) && !CLAUSES.contains(&self.word(self.at)) {
            self.push(Class::Name);
        }
        true
    }

    fn entry(&mut self, word: &str, ends: bool) -> bool {
        if self.is_level() {
            return self.level();
        }
        if self.pieces[self.at].sort != Sort::Word {
            return false;
        }
        let heads = ends && SETTINGS.contains(&word);
        self.open_plain(if heads { Class::Heading } else { Class::Entry });
        true
    }

    fn paragraph(&mut self, piece: Piece, ends: bool) -> bool {
        let names = piece.sort == Sort::Number || self.is_name(self.at);
        if piece.sort == Sort::Number && !ends && self.is_level() {
            return self.level();
        }
        // A copybook starts with any part of a sentence.
        let part = piece.group == Some(Group::Plain) && !piece.word.starts_with("END") && !matches!(piece.word, "ELSE" | "WHEN" | "NEXT" | "NOT");
        if self.division == Division::Unknown && part {
            return self.entry(piece.word, ends);
        }
        if !names {
            return false;
        }
        if self.division == Division::Unknown {
            if ends && SETTINGS.contains(&piece.word) {
                self.division = Division::Environment;
                return self.entry(piece.word, ends);
            }
            if !ends && matches!(piece.word, "FD" | "SD" | "RD" | "CD") {
                return self.entry(piece.word, ends);
            }
        }
        // `FINISH.` is a statement where statements are.
        let alone = matches!(piece.word, "COMMIT" | "ROLLBACK" | "FINISH") && self.fixed && piece.margin >= 4;
        let unended = self.is_verb(self.at + 1) && self.pieces[self.at + 1].first;
        if (!ends && !unended) || alone {
            return false;
        }
        self.sentence();
        self.push(Class::Paragraph);
        if ends {
            self.push(Class::Period);
        }
        self.sentence();
        true
    }

    /// A word in a sentence.
    fn name(&mut self) {
        let word = self.word(self.at);
        let next = self.word(self.at + 1);
        match word {
            "COPY" | "REPLACE" => return self.copy(),
            "EXEC" | "EXECUTE" if self.sort(self.at + 1) == Some(Sort::Word) => return self.exec(),
            "FUNCTION" if self.sort(self.at + 1) == Some(Sort::Word) && !matches!(next, "ALL" | "TO") => {
                self.push(Class::Word);
                return self.push(Class::Function);
            }
            "OF" | "IN" if self.tokens.last().is_some_and(|last| last.class == Class::Name) && self.is_name(self.at + 1) => {
                return self.push(Class::Of);
            }
            _ => {}
        }
        if self.plain && !self.is_verb(self.at) || (self.plain && self.division != Division::Procedure) {
            return self.part();
        }
        self.plain = false;
        self.statement(word, next);
    }

    /// Ends what is open in the statement at the top of `open`, up to `at`.
    fn back_to(&mut self, at: usize) {
        self.open.truncate(at + 1);
    }

    fn innermost(&self, is: impl Fn(&Open) -> bool) -> Option<usize> {
        self.open.iter().rposition(is)
    }

    fn begin(&mut self, what: What, verb: &'static str, class: Class) {
        self.unclosed();
        if self.open.last().is_some_and(|open| open.what == What::Verb) {
            self.open.pop();
        }
        self.open.push(Open { what, verb, token: self.tokens.len() });
        self.push(class);
        self.verb = verb;
    }

    fn statement(&mut self, word: &'static str, next: &'static str) {
        match word {
            "IF" => self.begin(What::If, word, Class::If),
            "EVALUATE" => self.begin(What::Evaluate, word, Class::Evaluate),
            "SEARCH" => self.begin(What::Search, word, Class::Search),
            "THEN" if self.open.last().is_some_and(|open| open.what == What::If) => {
                self.push(Class::Then);
                self.fresh = true;
            }
            "ELSE" => {
                let found = self.innermost(|open| open.what == What::If);
                if let Some(at) = found {
                    self.back_to(at);
                    self.open[at].what = What::Else;
                }
                self.push(if found.is_some() { Class::Else } else { Class::Stray });
                self.fresh = true;
            }
            // `XML GENERATE a FROM b SUPPRESS c WHEN SPACES`
            "SUPPRESS" if matches!(self.verb, "XML" | "JSON") => {
                self.part();
                self.verb = word;
            }
            "WHEN" if self.verb == "SUPPRESS" && self.open.last().is_some_and(|open| open.what == What::Verb) => self.part(),
            "WHEN" => {
                let found = self.innermost(|open| matches!(open.what, What::Evaluate | What::Search));
                if let Some(at) = found {
                    self.back_to(at);
                }
                self.push(if found.is_some() { Class::When } else { Class::Stray });
            }
            "PERFORM" => self.perform(),
            "ENTRY" if !self.fresh && self.sort(self.at + 1) != Some(Sort::Text) => self.part(),
            "USE" if !self.fresh => self.part(),
            "NEXT" if next == "SENTENCE" => self.begin(What::Verb, word, Class::Verb),
            "XML" | "JSON" if matches!(next, "PARSE" | "GENERATE") => {
                self.begin(What::Verb, word, Class::Verb);
                self.push(Class::Word);
            }
            "EXIT" => {
                self.begin(What::Verb, word, Class::Verb);
                if matches!(self.word(self.at), "PERFORM" | "SECTION" | "PROGRAM" | "FUNCTION") || self.is_name(self.at) {
                    self.push(Class::Word);
                }
            }
            _ if word.starts_with("END-") && word != "END-OF-PAGE" => self.end(&word[4..]),
            _ if self.phrase() => {}
            _ if self.is_verb(self.at) || (self.fresh && self.is_name(self.at)) => self.begin(What::Verb, word, Class::Verb),
            // `MOVE A TO` and nothing more.
            "TO" | "BY" | "FROM" | "INTO" | "GIVING"
                if self.verb != "GO" && next != "ENTRY" && (self.is_verb(self.at + 1) || self.sort(self.at + 1) == Some(Sort::Period)) =>
            {
                self.push(Class::Stray);
            }
            _ => self.part(),
        }
    }

    /// `END-READ`
    fn end(&mut self, verb: &str) {
        let found = self.innermost(|open| match open.what {
            What::Verb | What::Phrased | What::Search | What::Loop | What::Evaluate => open.verb == verb,
            What::If | What::Else => verb == "IF",
        });
        let class = found.map_or(Class::Stray, |at| match self.open[at].what {
            What::If | What::Else => Class::EndIf,
            What::Evaluate => Class::EndEvaluate,
            What::Search => Class::EndSearch,
            What::Loop => Class::EndLoop,
            What::Phrased => Class::EndPhrased,
            What::Verb if at + 1 == self.open.len() => Class::EndVerb,
            What::Verb => Class::Word,
        });
        if let Some(at) = found {
            self.open.truncate(at);
        }
        self.push(class);
        self.fresh = true;
    }

    /// `PERFORM a THRU b`, or one with the statements it repeats.
    fn perform(&mut self) {
        let mut at = self.at + 1;
        let first = self.word(at);
        let is_named = |at: usize| matches!(self.sort(at), Some(Sort::Word | Sort::Number));
        // `PERFORM a OF b (1) TIMES`
        while matches!(self.word(at + 1), "OF" | "IN") {
            at += 2;
        }
        if self.sort(at + 1) == Some(Sort::Open) {
            at += self.pieces[at..].iter().position(|piece| piece.sort == Sort::Close).unwrap_or(0);
        }
        let repeats = self.word(at + 1) == "TIMES";
        if repeats || self.is_verb(at) || !is_named(at) && at == self.at + 1 || matches!(first, "UNTIL" | "VARYING" | "WITH" | "TEST" | "FOREVER") {
            return self.begin(What::Loop, "PERFORM", Class::Loop);
        }
        self.begin(What::Verb, "PERFORM", Class::Perform);
        self.push(Class::Name);
    }

    /// The pieces of the phrase that starts here, and what it is.
    fn phrase_at(&self) -> Option<(usize, Phrase)> {
        let mut at = self.at + usize::from(self.word(self.at) == "NOT");
        at += usize::from(matches!(self.word(at), "ON" | "AT" | "WITH" | "NO"));
        let (phrase, length) = match (self.word(at), self.word(at + 1)) {
            ("SIZE", "ERROR") => (Phrase::Size, 2),
            ("EXCEPTION" | "ESCAPE", _) => (Phrase::Exception, 1),
            ("OVERFLOW", _) => (Phrase::Overflow, 1),
            ("END", _) => (Phrase::End, 1),
            ("END-OF-PAGE" | "EOP", _) => (Phrase::Page, 1),
            ("INVALID", "KEY") => (Phrase::Invalid, 2),
            ("INVALID", _) => (Phrase::Invalid, 1),
            ("DATA", _) => (Phrase::Data, 1),
            _ => return None,
        };
        Some((at + length, phrase))
    }

    fn phrase(&mut self) -> bool {
        let Some((end, phrase)) = self.phrase_at() else { return false };
        let is = |open: &Open| matches!(open.what, What::Verb | What::Phrased | What::Search) && phrase.follows(open.verb);
        let Some(at) = self.innermost(is) else { return false };
        self.back_to(at);
        let Open { what, token, .. } = self.open[at];
        if what == What::Verb {
            self.open[at].what = What::Phrased;
            self.tokens[token].class = Class::Phrased;
        }
        self.push(Class::Phrase);
        while self.at < end {
            self.push(Class::Word);
        }
        self.fresh = true;
        true
    }

    /// `COPY a OF b REPLACING ==c== BY ==d==.`
    fn copy(&mut self) {
        let (starts, fresh) = (self.starts, self.fresh);
        let all = self.word(self.at) == "REPLACE";
        self.push(Class::Copy);
        let mut parts = 0;
        while let Some(piece) = self.pieces.get(self.at).copied() {
            let goes_on = all || parts == 0 || matches!(piece.word, "OF" | "IN" | "REPLACING" | "SUPPRESS" | "PREFIXING" | "SUFFIXING");
            match piece.sort {
                Sort::Period => {
                    self.push(Class::CopyEnd);
                    break;
                }
                _ if !goes_on => break,
                Sort::Word if parts == 0 && !all => self.push(Class::Name),
                _ if matches!(piece.word, "OF" | "IN") => {
                    self.push(Class::Word);
                    if self.sort(self.at) == Some(Sort::Word) {
                        self.push(Class::Name);
                    }
                }
                _ if piece.word == "REPLACING" => {
                    while self.sort(self.at).is_some_and(|sort| sort != Sort::Period) {
                        self.part();
                    }
                }
                _ => self.part(),
            }
            parts += 1;
        }
        (self.starts, self.fresh, self.copied) = (starts, fresh, true);
    }

    /// `EXEC SQL ... END-EXEC`: only what the program holds is a name in it.
    fn exec(&mut self) {
        if self.open.last().is_some_and(|open| open.what == What::Verb) {
            self.open.pop();
        }
        let sql = self.word(self.at + 1).starts_with("SQL");
        self.push(Class::Exec);
        self.push(Class::Word);
        self.unclosed();
        let mut host = false;
        while let Some(piece) = self.pieces.get(self.at).copied() {
            // `:A.B` is of the program, `C.D` is of the tables.
            let joins = self.pieces[self.at - 1].end == piece.start;
            host = match piece.sort {
                Sort::Colon => true,
                _ => host && joins,
            };
            let held = if sql { host } else { !self.groups.is_empty() };
            match piece.sort {
                Sort::Period => break,
                _ if piece.word == "END-EXEC" => {
                    self.push(Class::EndExec);
                    break;
                }
                Sort::Word if !held => self.push(Class::Word),
                _ => self.part(),
            }
        }
        self.unclosed();
        self.fresh = true;
        self.plain = false;
        // `EXEC SQL INCLUDE a END-EXEC` among the data needs no period.
        self.copied = matches!(self.division, Division::Environment | Division::Data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Class‹text›` for all but blanks and comments.
    fn read(src: &str) -> String {
        let found = cut(src.as_bytes());
        let mut at = 0;
        let mut out = Vec::new();
        for token in &found.tokens {
            assert_eq!(token.start, at, "a token starts where the one before it ends");
            at = token.end;
            if !matches!(token.class, Class::Blank | Class::Comment) {
                out.push(format!("{:?}‹{}›", token.class, &src[token.start..token.end]));
            }
        }
        assert_eq!(at, src.len());
        out.join(" ")
    }

    /// The statements of a program, in fixed form.
    fn body(statements: &str) -> String {
        let head = "       PROCEDURE DIVISION.\n       A-1.\n           ";
        let found = read(&format!("{head}{statements}\n"));
        found.split_once("Paragraph‹A-1› Period‹.› ").map(|(_, rest)| rest.to_string()).unwrap_or(found)
    }

    #[test]
    fn a_verb_in_a_name_is_no_verb() {
        assert_eq!(body("MOVE MOVE-A TO B."), "Verb‹MOVE› Name‹MOVE-A› Word‹TO› Name‹B› Period‹.›");
    }

    #[test]
    fn a_phrase_belongs_to_the_verb_before_it() {
        let read = body("READ F AT END STOP RUN NOT AT END ADD 1 TO N END-READ.");
        assert_eq!(read.matches("Phrased‹READ›").count(), 1, "{read}");
        assert_eq!(read.matches("Phrase‹").count(), 2, "{read}");
        assert!(read.contains("EndPhrased‹END-READ›"), "{read}");
    }

    #[test]
    fn a_perform_holds_statements_or_names_a_paragraph() {
        assert!(body("PERFORM A-1 UNTIL X = 1.").starts_with("Perform‹"));
        assert!(body("PERFORM UNTIL X = 1 ADD 1 TO X END-PERFORM.").starts_with("Loop‹"));
    }

    #[test]
    fn host_names_in_sql_are_names() {
        let read = body("EXEC SQL SELECT A.B INTO :C FROM D END-EXEC.");
        assert!(read.contains("Operator‹:› Name‹C›"), "{read}");
        assert!(!read.contains("Name‹B›"), "{read}");
    }

    #[test]
    fn a_literal_goes_on_in_the_next_line() {
        let first = format!("{:<72}", "           MOVE 'ONE");
        let src = format!("       PROCEDURE DIVISION.\n{first}\n      -    ' TWO' TO B.\n");
        let read = read(&src);
        assert_eq!(read.matches("Text‹").count(), 1, "{read}");
        assert!(read.ends_with("Word‹TO› Name‹B› Period‹.›"), "{read}");
    }

    #[test]
    fn a_word_out_of_place_among_remarks_is_passed_over() {
        for word in ["PROCEDURE.", "MOVE SECTION.", "END.", "DATA DIV."] {
            let read = read(&format!("       PROGRAM-ID. A.\n       {word}\n       PROCEDURE DIVISION.\n"));
            assert!(read.ends_with("Division‹PROCEDURE› Word‹DIVISION› Period‹.›"), "{read}");
        }
    }

    #[test]
    fn a_bracket_ends_with_its_statement() {
        let found = body("COMPUTE A = (B + 1 MOVE C (1) TO D.");
        assert!(found.starts_with("Verb‹COMPUTE› Name‹A› Operator‹=› Stray‹(› Name‹B›"), "{found}");
        assert!(found.ends_with("Verb‹MOVE› Name‹C› Open‹(› Constant‹1› Close‹)› Word‹TO› Name‹D› Period‹.›"), "{found}");
    }

    #[test]
    fn an_unclosed_quote_in_sql_does_not_swallow_the_bracket_after_it() {
        let found = body("EXEC SQL SELECT REPLACE('sometext, ',', '.') END-EXEC.");
        assert!(!found.contains("Broken‹"), "{found}");
        assert!(!found.contains("Stray‹"), "{found}");
        assert!(found.ends_with("Close‹)› EndExec‹END-EXEC› Period‹.›"), "{found}");
    }

    #[test]
    fn what_xml_suppresses_starts_no_statement() {
        let found = body("EVALUATE A WHEN 1 XML GENERATE B FROM C SUPPRESS D WHEN SPACES END-XML WHEN 2 STOP RUN END-EVALUATE.");
        assert_eq!(found.matches("When‹").count(), 2, "{found}");
        assert!(found.contains("Word‹SUPPRESS› Name‹D› Word‹WHEN› Constant‹SPACES› EndVerb‹END-XML›"), "{found}");
    }

    #[test]
    fn a_picture_is_one_token() {
        let read = read("       DATA DIVISION.\n       WORKING-STORAGE SECTION.\n       01 A PIC S9(4)V9(2).\n");
        assert!(read.ends_with("Picture‹S9(4)V9(2)› Period‹.›"), "{read}");
    }

    #[test]
    fn free_form_starts_anywhere() {
        let read = read("identification division.\nprogram-id. a.\nprocedure division.\nmain.\n  display 'x'.\n");
        assert!(read.ends_with("Paragraph‹main› Period‹.› Verb‹display› Text‹'x'› Period‹.›"), "{read}");
    }

    #[test]
    fn acucobol_terminal_debug_lines_produce_no_stray_tokens() {
        let src = "* ACU terminal format\nIDENTIFICATION DIVISION.\nPROGRAM-ID. P.\nPROCEDURE DIVISION.\n\\D    DISPLAY 'DBG'.\n\\d    STOP RUN.\n";
        let out = read(src);
        assert!(!out.contains("Stray"), "{out}");
        assert!(out.contains("Verb‹DISPLAY› Text‹'DBG'›"), "{out}");
        assert!(out.contains("Verb‹STOP› Word‹RUN›"), "{out}");
        assert!(joined(src.as_bytes()).is_empty());
    }

    #[test]
    fn a_decimal_number_continues_across_lines() {
        let src = "000100 PROCEDURE DIVISION.                                              T1
000200 MAIN.                                                            T2
000300     MOVE 99                                                      T3
000400-         .                                                       T4
000500-         75 TO CONT-B.                                           T5
";
        let out = read(src);
        assert!(!out.contains("Stray"), "{out}");
        assert_eq!(out.matches("Constant‹").count(), 1, "{out}");
        assert!(out.ends_with("Word‹TO› Name‹CONT-B› Period‹.›"), "{out}");
        let map = joined(src.as_bytes());
        assert!(map.values().any(|v| v == b"99.75"), "{map:?}");
    }

    #[test]
    fn a_digit_prefixed_word_still_continues_across_lines() {
        let src = "000100 PROCEDURE DIVISION.                                              T1
000200 MAIN.                                                            T2
000300     PERFORM 100                                                  T3
000400-           -WORK.                                                T4
";
        let out = read(src);
        assert!(out.contains("Perform‹PERFORM› Name‹100"), "{out}");
        let map = joined(src.as_bytes());
        assert!(map.values().any(|v| v == b"100-WORK"), "{map:?}");
    }
}
