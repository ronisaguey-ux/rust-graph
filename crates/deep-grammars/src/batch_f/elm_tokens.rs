//! Where each Elm token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! A declaration starts in the first column. The lines of a `let` and the
//! branches of a `case` start in the column of the first of them, and end where
//! a line starts before it or where a token cannot go on with them: `in`,
//! `then`, a closing bracket. The cutter keeps for each block what is still
//! open in it, so it can tell which `let` an `in` belongs to.
//!
//! Where a block opens or closes and where a line of it ends stand tokens with
//! no bytes, right after the token before. [`Cutter::owes`] says how many of
//! them come next.

use std::collections::VecDeque;

use super::elm_scan::{
    character_end, fields_end, is_symbol, name_end, operator_end, shader_end, starts_variable, string_end, trivia_end,
};
use super::haskell_scan::{at, character, column_after, number_end, quoted_end, starts_word, word_end};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// Ends a line of a block. It has no bytes.
    Semicolon,
    /// A variable, with the modules before it and the fields after it.
    Name,
    /// A name with a capital letter, with the modules before it.
    Constructor,
    /// A number, a character, a text, `_`, `.name`.
    Constant,
    /// Text that never closes.
    Broken,
    Keyword,
    /// The `if` right after an `else`.
    ElseIf,
    /// The `effect` or the `port` before `module`.
    Modifier,
    Open(Bracket),
    Close(Bracket),
    Operator,
    /// The `-` of a value.
    Minus,
    /// The `.name` after a bracket.
    Field,
    Comma,
    Equals,
    Bar,
    Arrow,
    Colon,
    Lambda,
    Dots,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    List,
    Record,
    /// The lines after `let` or `of`.
    Block,
}

struct Frame {
    bracket: Bracket,
    /// Where the lines stand; 0 in a bracket.
    column: u32,
    /// The `if` without an `else`, the `case` without an `of` and the `let`
    /// without an `in`.
    ifs: u32,
    cases: u32,
    lets: u32,
    /// A line starts here.
    start: bool,
}

impl Frame {
    fn new(bracket: Bracket, column: u32) -> Frame {
        Frame { bracket, column, ifs: 0, cases: 0, lets: 0, start: true }
    }
}

/// Past this many open brackets and blocks a word opens no block any more.
const MAX_FRAMES: usize = 512;

pub struct Cutter {
    /// The file, and what is open in it.
    frames: Vec<Frame>,
    /// Tokens with no bytes that stand before the next one.
    queue: VecDeque<Class>,
    /// The last word opens a block.
    opening: bool,
    /// A line of the head of the file: `module`, `import`.
    header: bool,
    /// The last word was an `else`.
    other: bool,
    /// The last token ends a value.
    operand: bool,
    /// The last token closes a bracket.
    closed: bool,
    /// A blank stands before the next token.
    spaced: bool,
    column: u32,
}

impl Default for Cutter {
    fn default() -> Self {
        let mut frames = Vec::with_capacity(16);
        frames.push(Frame::new(Bracket::Block, 0));
        Cutter {
            frames,
            queue: VecDeque::with_capacity(8),
            opening: false,
            header: false,
            other: false,
            operand: false,
            closed: false,
            spaced: true,
            column: 1,
        }
    }
}

impl Cutter {
    /// Resets state for a new file while reusing existing heap buffers.
    pub fn reset(&mut self) {
        self.frames.clear();
        self.frames.push(Frame::new(Bracket::Block, 0));
        self.queue.clear();
        self.opening = false;
        self.header = false;
        self.other = false;
        self.operand = false;
        self.closed = false;
        self.spaced = true;
        self.column = 1;
    }
}

impl Cutter {
    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if let Some(class) = self.queue.pop_front() {
            return (class, start);
        }
        if let Some((end, remark)) = trivia_end(src, start) {
            self.column = column_after(self.column, &src[start..end]);
            self.spaced = true;
            return (if remark { Class::Comment } else { Class::Blank }, end);
        }
        if self.frames[0].column == 0 {
            self.frames[0].column = self.column;
        }
        let (class, end) = self.cut(src, start);
        self.follow(class, &src[start..end]);
        self.column = column_after(self.column, &src[start..end]);
        self.spaced = false;
        self.settle(src, end);
        (class, end)
    }

    /// How many tokens with no bytes come next.
    pub fn owes(&self) -> usize {
        self.queue.len()
    }

    fn top(&mut self) -> &mut Frame {
        // The file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    /// The nearest open bracket that is no block.
    fn bracket(&self) -> Option<usize> {
        self.frames.iter().rposition(|frame| frame.bracket != Bracket::Block)
    }

    /// The open bracket that the text at `start` closes.
    fn closes(&self, src: &[u8], start: usize) -> Option<usize> {
        let bracket = match at(src, start) {
            b')' => Bracket::Group,
            b']' => Bracket::List,
            b'}' => Bracket::Record,
            _ => return None,
        };
        // The nearest one, or one that something else was left open in.
        let from = self.frames.len().saturating_sub(64);
        self.frames[from..].iter().rposition(|frame| frame.bracket == bracket).map(|found| from + found)
    }

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let one = start + 1;
        if let Some(found) = self.closes(src, start) {
            return (Class::Close(self.frames[found].bracket), one);
        }
        match at(src, start) {
            b'(' => (Class::Open(Bracket::Group), one),
            b'{' => (Class::Open(Bracket::Record), one),
            b'[' => match shader_end(src, start) {
                Some((end, closed)) => (if closed { Class::Constant } else { Class::Broken }, end),
                None => (Class::Open(Bracket::List), one),
            },
            b',' => (Class::Comma, one),
            b'\\' => (Class::Lambda, one),
            b'"' => {
                let (end, closed) = string_end(src, start);
                (if closed { Class::Constant } else { Class::Broken }, end)
            }
            b'\'' => character_end(src, start).map_or((Class::Other, one), |end| (Class::Constant, end)),
            // The older `` a `max` b ``.
            b'`' => quoted_end(src, start).map_or((Class::Other, one), |end| (Class::Operator, end)),
            b'0'..=b'9' => (Class::Constant, number_end(src, start)),
            b'.' if starts_variable(src, one) => {
                let after = self.closed && !self.spaced;
                (if after { Class::Field } else { Class::Constant }, fields_end(src, start))
            }
            _ if starts_word(src, start) => self.word(src, start),
            byte if is_symbol(byte) => self.operator(src, start),
            _ => (Class::Other, character(src, start).1),
        }
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = word_end(src, start);
        let after = end + src[end..].iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count();
        let begins = self.frames.len() == 1 && self.top().start;
        let next = &src[after..];
        let declares = begins && !matches!(at(src, after), b'=' | b':');
        let class = match &src[start..end] {
            b"_" => Class::Constant,
            b"if" if self.other => Class::ElseIf,
            b"if" | b"then" | b"else" | b"case" | b"of" | b"let" | b"in" | b"as" => Class::Keyword,
            b"effect" | b"port" if begins && next.starts_with(b"module") => Class::Modifier,
            b"module" | b"import" | b"type" | b"port" | b"infix" | b"infixl" | b"infixr" if declares => Class::Keyword,
            b"module" | b"where" | b"exposing" if self.header => Class::Keyword,
            // `type alias A = B`
            b"alias" if self.header && starts_word(src, after) => Class::Keyword,
            _ => {
                let (end, capital) = name_end(src, start);
                return (if capital { Class::Constructor } else { Class::Name }, end);
            }
        };
        (class, end)
    }

    fn operator(&self, src: &[u8], start: usize) -> (Class, usize) {
        let end = operator_end(src, start);
        let tight = self.operand && !self.spaced;
        let touches = !matches!(at(src, end), b' ' | b'\t' | b'\n' | b'\r' | b')' | b',' | b']' | 0);
        let class = match &src[start..end] {
            b"=" => Class::Equals,
            b"|" => Class::Bar,
            b"->" => Class::Arrow,
            b":" => Class::Colon,
            b".." => Class::Dots,
            b"-" if !tight && touches => Class::Minus,
            _ => Class::Operator,
        };
        (class, end)
    }

    /// What the token changes about what is open.
    fn follow(&mut self, class: Class, text: &[u8]) {
        let begins = std::mem::replace(&mut self.top().start, false) && self.frames.len() == 1;
        match class {
            Class::Modifier => self.header = true,
            Class::Keyword => {
                self.header |= begins;
                self.opening = matches!(text, b"let" | b"of");
                let top = self.top();
                match text {
                    b"if" => top.ifs += 1,
                    b"else" => top.ifs = top.ifs.saturating_sub(1),
                    b"case" => top.cases += 1,
                    b"of" => top.cases = top.cases.saturating_sub(1),
                    b"let" => top.lets += 1,
                    b"in" => top.lets = top.lets.saturating_sub(1),
                    _ => {}
                }
            }
            Class::ElseIf => self.top().ifs += 1,
            Class::Open(bracket) => self.frames.push(Frame::new(bracket, 0)),
            Class::Close(bracket) => {
                if let Some(found) = self.frames.iter().rposition(|frame| frame.bracket == bracket) {
                    self.frames.truncate(found.max(1));
                }
            }
            _ => {}
        }
        self.other = class == Class::Keyword && text == b"else";
        self.closed = matches!(class, Class::Close(_));
        self.operand = self.closed || matches!(class, Class::Name | Class::Constructor | Class::Constant | Class::Field);
    }

    /// Closes the innermost block, or forgets a bracket that was left open.
    fn shut(&mut self) {
        if self.top().bracket == Bracket::Block {
            self.queue.push_back(Class::Close(Bracket::Block));
        }
        self.frames.pop();
    }

    /// Ends a line of the innermost block.
    fn line(&mut self) {
        self.queue.push_back(Class::Semicolon);
        let column = self.top().column;
        *self.top() = Frame::new(Bracket::Block, column);
        self.header &= self.frames.len() > 1;
    }

    /// Opens, closes and goes on with blocks before the token after `end`.
    fn settle(&mut self, src: &[u8], end: usize) {
        let (mut start, mut column, mut fresh) = (end, self.column, false);
        while let Some((end, _)) = trivia_end(src, start) {
            fresh |= src[start..end].contains(&b'\n');
            column = column_after(column, &src[start..end]);
            start = end;
        }
        let over = start >= src.len();
        if std::mem::take(&mut self.opening) {
            self.queue.push_back(Class::Open(Bracket::Block));
            let around = self.frames.iter().rfind(|frame| frame.bracket == Bracket::Block).map_or(0, |frame| frame.column);
            if !over && column > around && self.frames.len() < MAX_FRAMES {
                self.frames.push(Frame::new(Bracket::Block, column));
                fresh = false;
            } else {
                self.queue.push_back(Class::Close(Bracket::Block));
            }
        }
        if over {
            while self.frames.len() > 1 {
                self.shut();
            }
            return;
        }
        if fresh {
            self.lines(column, joins(src, start));
        }
        self.interrupted(src, start);
    }

    /// The next token is the first of its line, and stands in `column`.
    fn lines(&mut self, column: u32, joins: bool) {
        // Nothing but the file goes on there: a bracket has been left open.
        if column <= self.frames[0].column && !joins {
            while self.frames.len() > 1 {
                self.shut();
            }
            return self.line();
        }
        while self.frames.len() > 1 && self.top().bracket == Bracket::Block && column < self.top().column {
            self.shut();
        }
        if self.top().bracket == Bracket::Block && column == self.top().column && !joins {
            self.line();
        }
    }

    /// Closes the blocks that the token at `start` cannot go on with.
    fn interrupted(&mut self, src: &[u8], start: usize) {
        if let Some(found) = self.closes(src, start) {
            while self.frames.len() > found + 1 {
                self.shut();
            }
            return;
        }
        match at(src, start) {
            b',' => {
                if let Some(found) = self.bracket() {
                    while self.frames.len() > found + 1 {
                        self.shut();
                    }
                }
            }
            b't' | b'e' | b'o' | b'i' => match &src[start..word_end(src, start)] {
                b"then" | b"else" => self.until(|frame| frame.ifs > 0),
                b"of" => self.until(|frame| frame.cases > 0),
                b"in" => self.until(|frame| frame.lets > 0),
                _ => {}
            },
            _ => {}
        }
    }

    /// Closes the blocks above the nearest one that `wanted` holds for, if no
    /// bracket stands between.
    fn until(&mut self, wanted: impl Fn(&Frame) -> bool) {
        let around = self.bracket().unwrap_or(0);
        let from = around.max(self.frames.len().saturating_sub(64));
        if let Some(found) = self.frames[from..].iter().rposition(wanted) {
            while self.frames.len() > from + found + 1 {
                self.shut();
            }
        }
    }
}

/// True if the token at `start` goes on with the line before it.
fn joins(src: &[u8], start: usize) -> bool {
    match at(src, start) {
        b',' | b')' | b']' | b'}' => true,
        b'-' | b'.' => at(src, operator_end(src, start)) == b' ',
        byte if is_symbol(byte) => true,
        _ if starts_word(src, start) => matches!(&src[start..word_end(src, start)], b"then" | b"else" | b"of" | b"in" | b"exposing"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tokens of `src` as text, with `{`, `;` and `}` for those without bytes.
    fn cut(src: &str) -> String {
        let (mut cutter, mut start, mut found) = (Cutter::default(), 0, Vec::new());
        while start < src.len() || cutter.owes() > 0 {
            let (class, end) = cutter.next(src.as_bytes(), start);
            match class {
                Class::Blank | Class::Comment => {}
                Class::Open(Bracket::Block) => found.push("{"),
                Class::Close(Bracket::Block) => found.push("}"),
                Class::Semicolon => found.push(";"),
                _ => found.push(&src[start..end]),
            }
            start = end;
        }
        found.join(" ")
    }

    #[test]
    fn a_block_ends_with_its_column_or_before_what_cannot_go_on() {
        assert_eq!(cut("f =\n    let\n        a = 1\n        b = 2\n    in\n    a\ng = 1"), "f = let { a = 1 ; b = 2 } in a ; g = 1");
        assert_eq!(cut("f = let a = let b = 1 in b in a"), "f = let { a = let { b = 1 } in b } in a");
        assert_eq!(cut("f = [ case x of A -> 1, 2 ]"), "f = [ case x of { A -> 1 } , 2 ]");
        assert_eq!(cut("f = if a then case x of A -> 1 else 2"), "f = if a then case x of { A -> 1 } else 2");
        assert_eq!(cut("f = (case x of\n    A ->\n        1\n    B -> 2\n    )"), "f = ( case x of { A -> 1 ; B -> 2 } )");
    }

    #[test]
    fn a_bracket_left_open_ends_with_its_declaration() {
        assert_eq!(cut("f = (a\ng = 1"), "f = ( a ; g = 1");
        assert_eq!(cut("f = g (\\x ->\n  x\n)\nh = 1"), "f = g ( \\ x -> x ) ; h = 1");
    }

    #[test]
    fn names_keep_their_modules_and_fields() {
        assert_eq!(cut("a = Html.Attributes.class model.user.name (f x).y .z"), "a = Html.Attributes.class model.user.name ( f x ) .y .z");
        assert_eq!(cut("a = [1..5] n-1 n -1"), "a = [ 1 .. 5 ] n - 1 n - 1");
        assert_eq!(cut("a = \"\"\"b \" \\\"\"\" c\"\"\" '\\u{00A0}' '\"'"), "a = \"\"\"b \" \\\"\"\" c\"\"\" '\\u{00A0}' '\"'");
    }
}
