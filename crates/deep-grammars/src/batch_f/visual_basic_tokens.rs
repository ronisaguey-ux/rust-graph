//! Where each Visual Basic token ends and what it is, for the grammar and for
//! the lexer-side reader. Std only.
//!
//! What a Visual Basic token is depends on what stands around it. A line break
//! ends a statement, opens a block or means nothing; `=` assigns or compares;
//! `<` compares, opens an attribute or starts XML; `If` opens a block or stands
//! on one line; a `Sub` has a body or only a head. The cutter decides each of
//! these once, so neither reader has to and both cut a file at the same places.
//!
//! The break behind the head of a block is the token that opens it, and `End
//! If`, `Next` or `Loop` is the one that closes it. Where a block is left open
//! a token with no bytes closes it; [`Cutter::owes`] says how many come next.
//! Of two branches of an `#If` that open or close a different number of
//! blocks, only the first is read.

use super::visual_basic_scan::{
    at, attribute_end, blanks_end, block_comment_end, branches_end, break_end, code, continuation, directive, directive_end, ends_branch,
    ends_line, escaped_string_end, group_end, interpolated, is, is_break, line_end, lower, number_end, rank_end, starts_branch, starts_word,
    string_end, word_end, xml_end,
};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// Ends a statement: a line break or a `:`.
    Newline,
    /// The `:` between the statements of an `If` on one line.
    Also,
    /// `name:`, `10`, and the `Assembly:` of an attribute.
    Label,
    Name,
    /// A number, a date, `Nothing`, `True`, an XML literal.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// A word that opens a statement or a clause of one.
    Keyword,
    /// `ElseIf`, `Else If`
    ElseIf,
    /// The first word of a statement that names only labels and words.
    Jump,
    /// `Public`, `Dim`, `ByVal`, `Async`
    Modifier,
    /// `Sub`, `Property`, `Event`, `Get` and what else has a head like theirs.
    Routine,
    /// `Class`, `Module`, `Structure`, `Interface`, `Enum`
    Type,
    /// `Sub` and `Function` in an expression.
    Lambda,
    /// A word that starts a query or a clause of one.
    Query,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// The space before the arguments of a call without parentheses.
    Argument,
    /// Between those.
    ArgumentComma,
    /// `.`, `!`, `?.`
    Dot,
    /// The `=` that stores.
    Assign,
    /// `+=`
    Update,
    /// `:=`
    Named,
    Infix(Level),
    /// The `Is` of `TypeOf a Is B`.
    TypeTest,
    Not,
    Prefix,
    /// The `?` of `Integer?`.
    Nullable,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// `(a)`
    Group,
    /// `f(a)`
    Call,
    /// `Byte()`, `New Byte(4) {}`
    Bounds,
    /// `a[i]`
    Index,
    /// `(Of T)`
    Types,
    Params,
    /// `{a, b}`
    Array,
    /// `With {.a = b}`
    Members,
    /// `<a(b)>`
    Attribute,
    /// The lines of a body.
    Block,
}

/// How tightly an infix operator holds its sides, loosest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// `To`, `Step`
    Range,
    Xor,
    Or,
    And,
    Compare,
    Shift,
    Join,
    Plus,
    Modulo,
    Quotient,
    Times,
    Power,
}

/// What a block is the body of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    If,
    Select,
    Try,
    For,
    Do,
    While,
    With,
    Using,
    SyncLock,
    Lambda,
    Routine,
    Accessor,
    Property,
    Event,
    Type,
    Interface,
    Enum,
    Namespace,
}

impl Block {
    /// What closes a block closes the ones left open in it, but none of a
    /// higher rank.
    fn rank(self) -> u8 {
        match self {
            Block::Lambda | Block::Routine | Block::Accessor => 1,
            Block::Property | Block::Event => 2,
            Block::Type | Block::Interface | Block::Enum => 3,
            Block::Namespace => 4,
            _ => 0,
        }
    }
}

/// What the words of a statement are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// It may store or call: `a.b = c`, `a.b c`.
    Expression,
    /// A keyword and its operands.
    Plain,
    /// `Dim a As B = c, d = e`
    Names,
    If,
    For,
    Do,
    Case,
    Catch,
    /// The head of a routine or a type.
    Head,
    ReDim,
    /// Every word is only a word.
    Words,
    /// Behind `Next`.
    Next,
}

/// Where the reader stands in a lambda whose body has not begun.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lambda {
    None,
    Head,
    /// Behind the parameters.
    Body,
    /// Behind the `If` of a body on one line.
    If,
}

/// What stands behind a word of a query.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clause {
    /// `Where`, `On`, `In`
    Values,
    /// `Let a = b`, `Select a = b`
    Stores,
    /// Another word of the query may follow: `Group By`, `Distinct Select`.
    Words,
    /// The same, and the clause may end here: `Distinct`.
    Ends,
}

/// What is known between two brackets, or in a statement outside of them.
#[derive(Clone, Copy)]
struct Place {
    bracket: Bracket,
    /// The next `=` stores.
    assigns: bool,
    /// A type is being read.
    typing: bool,
    /// `TypeOf` waits for its `Is`.
    testing: bool,
    query: bool,
    /// Behind `New`, whose brackets hold arguments or the bounds of an array.
    creating: bool,
    /// The lambda is a `Sub`, and where it is being read.
    procedure: bool,
    lambda: Lambda,
    /// The attribute stands before a statement.
    leads: bool,
}

impl Place {
    fn new(bracket: Bracket) -> Place {
        Place {
            bracket,
            assigns: matches!(bracket, Bracket::Params | Bracket::Members),
            typing: bracket == Bracket::Types,
            testing: false,
            query: false,
            creating: false,
            procedure: false,
            lambda: Lambda::None,
            leads: false,
        }
    }
}

struct Statement {
    base: Place,
    brackets: Vec<Place>,
    mode: Mode,
    /// No word of it has been read.
    fresh: bool,
    /// It is part of an `If` on one line.
    inline: bool,
    /// It has a modifier, so it declares something.
    modified: bool,
    /// It has a head and no body: `MustOverride`, `Declare`, `Delegate`.
    bare: bool,
    dim: bool,
    custom: bool,
    /// The next word names what is declared.
    naming: bool,
    /// The parameters of the head have been read, or there are none.
    headed: bool,
    /// The block that begins on the next line.
    opens: Option<Block>,
    /// Nothing but `a.b` has been read.
    path: bool,
    /// The arguments of a call without parentheses are being read.
    commanded: bool,
    /// The next `{` holds members, or values.
    members: bool,
    holds: bool,
    queried: bool,
}

impl Statement {
    fn new(inline: bool) -> Statement {
        let mut base = Place::new(Bracket::Block);
        base.assigns = true;
        Statement {
            base,
            brackets: Vec::new(),
            mode: Mode::Expression,
            fresh: true,
            inline,
            modified: false,
            bare: false,
            dim: false,
            custom: false,
            naming: false,
            headed: false,
            opens: None,
            path: true,
            commanded: false,
            members: false,
            holds: false,
            queried: false,
        }
    }

    fn reset(&mut self, inline: bool) {
        self.base = Place::new(Bracket::Block);
        self.base.assigns = true;
        self.brackets.clear();
        self.mode = Mode::Expression;
        self.fresh = true;
        self.inline = inline;
        self.modified = false;
        self.bare = false;
        self.dim = false;
        self.custom = false;
        self.naming = false;
        self.headed = false;
        self.opens = None;
        self.path = true;
        self.commanded = false;
        self.members = false;
        self.holds = false;
        self.queried = false;
    }

    fn starts(&mut self, mode: Mode, opens: Option<Block>) {
        (self.mode, self.opens) = (mode, opens);
        self.base.assigns = matches!(mode, Mode::Names | Mode::For | Mode::Head);
    }

    /// The innermost bracket, or what is outside of all.
    fn place(&mut self) -> &mut Place {
        self.brackets.last_mut().unwrap_or(&mut self.base)
    }
}

pub struct Cutter {
    /// The open blocks, and the statement each of them stands in.
    frames: Vec<(Block, Statement)>,
    now: Statement,
    /// What closes before the next token, the last of it first.
    owed: Vec<Bracket>,
    /// How many blocks were open at each `#If`.
    branches: Vec<usize>,
    last: Class,
    /// The last word that starts a clause of a query.
    clause: Clause,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// The next token is the first of its line.
    first: bool,
    /// The body of a `Sub` in an expression starts with the next token.
    starting: bool,
    /// The last token has begun a statement itself.
    keep: bool,
    /// Something in the file never closed: a text ends with its line now.
    broken: bool,
}

impl Default for Cutter {
    fn default() -> Self {
        Cutter {
            frames: Vec::new(),
            now: Statement::new(false),
            owed: Vec::new(),
            branches: Vec::new(),
            last: Class::Newline,
            clause: Clause::Values,
            operand: false,
            first: true,
            starting: false,
            keep: false,
            broken: false,
        }
    }
}

impl Cutter {
    /// Reset state for a new file while retaining allocated scratch buffers.
    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.frames.clear();
        self.now.reset(false);
        self.owed.clear();
        self.branches.clear();
        self.last = Class::Newline;
        self.clause = Clause::Values;
        self.operand = false;
        self.first = true;
        self.starting = false;
        self.keep = false;
        self.broken = false;
    }

    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if let Some(bracket) = self.owed.pop() {
            (self.last, self.operand) = (Class::Close(bracket), false);
            return (self.last, start);
        }
        let (class, end) = self.cut(src, start);
        if !matches!(class, Class::Blank | Class::Comment) {
            self.follow(class);
            self.finish(src, end);
        }
        if end >= src.len() {
            self.abandon(self.frames.len());
        }
        (class, end)
    }

    /// How many tokens with no bytes come next.
    pub fn owes(&self) -> usize {
        self.owed.len()
    }

    /// Closes the statement and the `count` innermost blocks around it, with the
    /// brackets that are open in each.
    fn abandon(&mut self, count: usize) {
        let mut closes = Vec::new();
        for _ in 0..count {
            closes.extend(self.now.brackets.iter().rev().map(|place| place.bracket));
            let Some((_, outer)) = self.frames.pop() else { break };
            closes.push(Bracket::Block);
            self.now = outer;
        }
        if self.frames.is_empty() || count > 0 {
            closes.extend(self.now.brackets.iter().rev().map(|place| place.bracket));
            self.now.reset(false);
        }
        closes.reverse();
        self.owed = closes;
    }

    /// Closes the brackets that the statement leaves open, when its line ends at
    /// `end` and the next one does not go on with it.
    fn finish(&mut self, src: &[u8], end: usize) {
        if self.now.brackets.is_empty() || self.now.place().lambda != Lambda::None {
            return;
        }
        let blanks = blanks_end(src, end);
        let line = if at(src, blanks) == b'\'' { line_end(src, blanks) } else { blanks };
        if !is_break(at(src, line)) || self.joins(src, break_end(src, line)) {
            return;
        }
        let leads = self.now.brackets[0].leads;
        self.owed.clear();
        self.owed.extend(self.now.brackets.drain(..).map(|place| place.bracket));
        self.now.queried = false;
        (self.now.fresh, self.now.path) = (leads, leads);
    }

    fn top(&self) -> Option<Block> {
        self.frames.last().map(|(block, _)| *block)
    }

    /// Closes the innermost block. What a lambda stood in goes on.
    fn leave(&mut self) {
        let Some((block, outer)) = self.frames.pop() else { return };
        self.operand = block == Block::Lambda;
        if self.operand {
            self.now = outer;
            return;
        }
        self.now.reset(outer.inline);
        self.now.fresh = false;
        self.now.mode = match block {
            Block::For => Mode::Next,
            Block::Do => Mode::Do,
            _ => Mode::Plain,
        };
    }

    /// How many blocks are open in the nearest of `blocks`, if words that close
    /// one or go on with one can reach it.
    fn above(&self, blocks: &[Block]) -> Option<usize> {
        let rank = blocks[0].rank();
        let mut open = self.frames.iter().rev().map(|(block, _)| *block).enumerate();
        open.find(|(_, block)| blocks.contains(block) || block.rank() > rank).filter(|(_, block)| blocks.contains(block)).map(|(above, _)| above)
    }

    /// Closes the blocks that the statement behind `end` cannot stand in.
    fn settle(&mut self, src: &[u8], end: usize) {
        if self.frames.is_empty() {
            return;
        }
        let (next, branch) = code(src, end);
        if branch {
            return;
        }
        let (text, length) = lower(src, next);
        let within = match &text[..length] {
            b"else" | b"elseif" => self.above(&[Block::If]),
            b"case" => self.above(&[Block::Select]),
            b"catch" | b"finally" => self.above(&[Block::Try]),
            _ => match closer(src, next) {
                Some((blocks, _)) => self.above(blocks),
                None if declares(src, next) => {
                    let outer = self.frames.iter().rposition(|(block, _)| block.rank() > 2).map_or(0, |at| at + 1);
                    let routine = self.frames[outer..].iter().any(|(block, _)| block.rank() > 0);
                    routine.then(|| self.frames.len() - outer)
                }
                None => None,
            },
        };
        if let Some(count) = within.filter(|count| *count > 0) {
            self.abandon(count);
        }
    }

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let one = start + 1;
        let blanks = blanks_end(src, start);
        if blanks > start {
            return (if self.takes(src, blanks) { Class::Argument } else { Class::Blank }, blanks);
        }
        if let Some(end) = continuation(src, start) {
            return (Class::Blank, end);
        }
        let (byte, next) = (at(src, start), at(src, one));
        match byte {
            b'\n' | b'\r' => return self.line(src, start),
            b'\'' => return (Class::Comment, line_end(src, start)),
            b'/' if next == b'\'' => return (Class::Comment, block_comment_end(src, start)),
            _ => {}
        }
        if self.now.place().lambda == Lambda::Body {
            let place = self.now.place();
            place.lambda = Lambda::None;
            place.assigns = place.procedure;
            self.starting = place.procedure;
        }
        let starting = std::mem::take(&mut self.starting);
        if self.last == Class::Dot && matches!(byte, b'@' | b'<') {
            let width = src[start..line_end(src, start)].iter().position(|byte| *byte == b'>').map_or(1, |close| close + 1);
            return (Class::Name, if byte == b'@' { word_end(src, one) } else { start + width });
        }
        if self.operand && byte == b'[' {
            return self.open(src, start);
        }
        if byte == b']' && self.now.place().bracket == Bracket::Index {
            return (self.close(src, byte, one), one);
        }
        if starts_word(src, start) {
            return self.word(src, start, starting);
        }
        if std::mem::take(&mut self.now.naming) && byte != b'(' {
            // `Operator <>(a As T, b As T)`
            let width = src[start..].iter().take_while(|byte| !matches!(byte, b' ' | b'(' | b'\r' | b'\n')).count();
            return (Class::Name, start + width.max(1));
        }
        let assigns = self.now.place().assigns;
        match byte {
            b'"' if self.last == Class::Text => match self.text(src, start, start) {
                (Class::Text, end) => (Class::Blank, end),
                other => other,
            },
            b'"' => self.text(src, start, start),
            b'$' if next == b'"' => self.text(src, start, one),
            b'!' if self.last == Class::Text && next == b'"' => match self.escaped_text(src, start) {
                (Class::Text, end) => (Class::Blank, end),
                other => other,
            },
            b'!' if !self.operand && next == b'"' => self.escaped_text(src, start),
            b'0'..=b'9' => {
                let end = number_end(src, start);
                let label = self.first && self.now.fresh && !self.now.modified;
                (if label { Class::Label } else { Class::Constant }, end)
            }
            b'&' if !self.operand && matches!(next, b'h' | b'H' | b'o' | b'O' | b'b' | b'B') => (Class::Constant, number_end(src, start)),
            b'.' if !self.operand && next.is_ascii_digit() => (Class::Constant, number_end(src, start)),
            b'.' if src[start..].starts_with(b"...") => (Class::Dot, start + 3),
            b'.' => (Class::Dot, one),
            b'-' if self.operand && next == b'>' => (Class::Dot, start + 2),
            b'!' if self.operand && starts_word(src, one) => (Class::Dot, one),
            b'?' if self.now.fresh && self.now.brackets.is_empty() => {
                self.now.starts(Mode::Plain, None);
                self.now.fresh = false;
                (Class::Blank, one)
            }
            b'?' if self.operand && next == b'.' => (Class::Dot, start + 2),
            b'?' if self.operand && next == b'(' => self.open(src, one),
            b'?' if self.operand => (Class::Nullable, one),
            b'(' | b'{' => self.open(src, start),
            b')' | b'}' => (self.close(src, byte, one), one),
            b'<' if self.leads(src, one) => {
                let leads = self.now.fresh;
                self.now.brackets.push(Place { leads, ..Place::new(Bracket::Attribute) });
                (Class::Open(Bracket::Attribute), one)
            }
            b'<' if !self.operand && (next.is_ascii_alphabetic() || matches!(next, b'!' | b'?' | b'_') || (next == b'<' && at(src, start + 2) == b'%')) => self.xml(src, start),
            b'>' if self.now.place().bracket == Bracket::Attribute => (self.close(src, byte, one), one),
            // Trailing `;` or command `,` at end of line on `Print` never continues.
            b';' if ends_line(src, one) => (Class::Blank, one),
            b',' if self.now.commanded && ends_line(src, one) => (Class::Blank, one),
            // `Print a; b` divides what it prints.
            b',' | b';' => (self.comma(), one),
            b':' if next == b'=' => (Class::Named, start + 2),
            b':' if self.now.fresh || self.last == Class::Label => (Class::Blank, one),
            b':' if !self.now.brackets.is_empty() => (Class::Other, one),
            b':' => (self.separate(src, one, false), one),
            b'=' if assigns => {
                self.now.place().assigns = false;
                (Class::Assign, one)
            }
            b'#' => self.hash(src, start),
            b'@' if !self.operand => (Class::Prefix, one),
            _ => self.operator(src, start, assigns),
        }
    }

    /// A string at `quote`, which may be interpolated.
    fn text(&mut self, src: &[u8], start: usize, quote: usize) -> (Class, usize) {
        let src = if self.broken { &src[..line_end(src, start)] } else { src };
        match if quote > start { interpolated(src, start).0 } else { string_end(src, start) } {
            Ok(end) => (Class::Text, end),
            Err(end) => {
                self.broken = true;
                (Class::Broken, end)
            }
        }
    }

    /// A `!"..."` escaped string literal.
    fn escaped_text(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let src = if self.broken { &src[..line_end(src, start)] } else { src };
        match escaped_string_end(src, start) {
            Ok(end) => (Class::Text, end),
            Err(end) => {
                self.broken = true;
                (Class::Broken, end)
            }
        }
    }

    fn xml(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let line = line_end(src, start);
        let found = match src[start..line].starts_with(b"<xmlns") {
            true => src[start..line].iter().position(|byte| *byte == b'>').map(|close| start + close + 1),
            false if self.broken => None,
            false => xml_end(src, start),
        };
        self.broken |= found.is_none();
        found.map_or((Class::Other, start + 1), |end| (Class::Constant, end))
    }

    /// A `#`: the line of a directive, or a date.
    fn hash(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let line = line_end(src, start);
        if let Some(word) = directive(src, start).filter(|_| self.first) {
            if is(src, word, b"if") {
                self.branches.push(self.frames.len());
            } else if ends_branch(src, word) {
                self.branches.pop();
            } else if starts_branch(src, word) && self.branches.last().is_some_and(|open| *open != self.frames.len()) {
                return (Class::Comment, branches_end(src, start));
            }
            return (Class::Comment, directive_end(src, start));
        }
        let text = &src[start + 1..line];
        let width = text.iter().position(|byte| !byte.is_ascii_alphanumeric() && !b"/-: ".contains(byte)).unwrap_or(0);
        match text.get(width) {
            Some(b'#') if !self.operand => (Class::Constant, start + width + 2),
            // The number of a file: `Print #1, a`, `Open(..., as #f)`.
            _ if (!self.operand || self.now.place().bracket == Bracket::Call) && at(src, start + 1).is_ascii_alphanumeric() => {
                (Class::Prefix, start + 1)
            }
            _ => (Class::Other, start + 1),
        }
    }

    fn operator(&mut self, src: &[u8], start: usize, assigns: bool) -> (Class, usize) {
        let (next, third) = (at(src, start + 1), at(src, start + 2));
        let (level, width) = match (at(src, start), next) {
            (b'<', b'<') | (b'>', b'>') => (Level::Shift, 2),
            (b'<', b'=' | b'>') | (b'>', b'=') | (b'=', b'<' | b'>') => (Level::Compare, 2),
            (b'<' | b'>' | b'=', _) => (Level::Compare, 1),
            (b'&', _) => (Level::Join, 1),
            (b'+' | b'-', _) => (Level::Plus, 1),
            (b'*' | b'/', _) => (Level::Times, 1),
            (b'\\', _) => (Level::Quotient, 1),
            (b'^', _) => (Level::Power, 1),
            _ => return (Class::Other, start + 1),
        };
        let updates = if level == Level::Shift { third == b'=' } else { level != Level::Compare && next == b'=' };
        if updates && assigns && self.operand {
            self.now.place().assigns = false;
            return (Class::Update, start + width + 1);
        }
        (if self.operand { Class::Infix(level) } else { Class::Prefix }, start + width)
    }

    /// True for the space after which the arguments of a call begin.
    fn takes(&self, src: &[u8], end: usize) -> bool {
        self.last == Class::Name
            && self.now.mode == Mode::Expression
            && self.now.path
            && !self.now.fresh
            && self.now.brackets.is_empty()
            && begins(src, end)
    }

    /// True when the `<` before `next` opens an attribute.
    fn leads(&mut self, src: &[u8], next: usize) -> bool {
        let head = self.last == Class::Keyword && self.now.place().typing;
        let place = self.now.place().bracket == Bracket::Params;
        starts_word(src, blanks_end(src, next)) && (self.now.fresh || !self.operand && (place || head))
    }

    /// The line break at `start`.
    fn line(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = break_end(src, start);
        self.first = true;
        if self.now.fresh && !self.now.inline || self.joins(src, end) {
            return (Class::Blank, end);
        }
        (self.separate(src, end, true), end)
    }

    /// True when the line at `end` goes on with the statement.
    fn joins(&mut self, src: &[u8], end: usize) -> bool {
        let unfinished = match self.last {
            // `a.Next` names a member.
            Class::Dot => return true,
            Class::Comma | Class::ArgumentComma | Class::Infix(_) | Class::Assign | Class::Update | Class::Named => true,
            Class::Prefix | Class::Not | Class::TypeTest | Class::Close(Bracket::Attribute) => true,
            Class::Open(bracket) => bracket != Bracket::Block,
            Class::Query => self.clause != Clause::Ends,
            Class::Keyword => self.now.holds || self.now.members,
            _ => false,
        };
        if unfinished {
            // Words that close a block end what was left unfinished before them.
            return closer(src, code(src, end).0).is_none();
        }
        let closes = match self.now.brackets.last().map(|place| place.bracket) {
            None if !self.now.queried => return false,
            Some(Bracket::Array | Bracket::Members) => b'}',
            Some(Bracket::Attribute) => b'>',
            Some(Bracket::Index) => b']',
            _ => b')',
        };
        let next = code(src, end).0;
        at(src, next) == closes && !self.now.brackets.is_empty() || self.now.queried && goes_on(src, next)
    }

    /// Ends the statement before `end`, at a line break or a `:`.
    fn separate(&mut self, src: &[u8], end: usize, line: bool) -> Class {
        let inline = self.now.inline && !line;
        let opens = self.opening(src, end);
        let now = Statement::new(inline && opens.is_none());
        let outer = std::mem::replace(&mut self.now, now);
        self.keep = true;
        let class = match opens {
            Some(block) => {
                self.frames.push((block, outer));
                Class::Open(Bracket::Block)
            }
            None if inline => Class::Also,
            None => Class::Newline,
        };
        self.settle(src, end);
        class
    }

    /// The block whose head ends before `end`.
    fn opening(&mut self, src: &[u8], end: usize) -> Option<Block> {
        let place = self.now.place();
        if matches!(place.lambda, Lambda::Head | Lambda::Body) {
            place.lambda = Lambda::None;
            return Some(Block::Lambda);
        }
        match self.now.opens {
            _ if !self.now.brackets.is_empty() => None,
            // One without accessors declares a field.
            Some(Block::Property) if !self.now.custom && !accessor(src, code(src, end).0) => None,
            opens => opens,
        }
    }

    fn open(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let next = blanks_end(src, start + 1);
        let head = self.now.mode == Mode::Head && self.now.brackets.is_empty() && !self.now.headed;
        let (operand, last, members) = (self.operand, self.last, std::mem::take(&mut self.now.members));
        self.now.holds = false;
        let place = self.now.place();
        let (typing, creating) = (place.typing, place.creating);
        // `New Byte(4) {}`, `New Byte()() {}`
        let array = |end: usize| {
            let next = blanks_end(src, end);
            at(src, next) == b'{' || rank_end(src, next).is_some()
        };
        let bracket = match at(src, start) {
            b'{' if members => Bracket::Members,
            b'{' => Bracket::Array,
            b'[' => Bracket::Index,
            _ if (operand || last == Class::Routine) && is(src, next, b"of") => Bracket::Types,
            _ if last == Class::Lambda || head => Bracket::Params,
            _ if !operand => Bracket::Group,
            _ if creating && group_end(src, start).is_some_and(array) => Bracket::Bounds,
            _ if typing && !creating && rank_end(src, start).is_some() => Bracket::Bounds,
            _ => Bracket::Call,
        };
        if bracket == Bracket::Call {
            (place.typing, place.creating) = (false, false);
        }
        self.now.headed |= bracket == Bracket::Params && head;
        let mut within = Place::new(bracket);
        within.typing |= bracket == Bracket::Array && typing;
        self.now.brackets.push(within);
        (Class::Open(bracket), if bracket == Bracket::Types { next + 2 } else { start + 1 })
    }

    fn close(&mut self, src: &[u8], byte: u8, end: usize) -> Class {
        let Some(place) = self.now.brackets.last().copied() else { return Class::Other };
        let closer = match place.bracket {
            Bracket::Array | Bracket::Members => b'}',
            Bracket::Attribute => b'>',
            Bracket::Index => b']',
            _ => b')',
        };
        if byte != closer {
            return Class::Other;
        }
        self.now.brackets.pop();
        if place.leads {
            (self.now.fresh, self.now.path, self.keep) = (true, true, true);
        }
        let around = self.now.place();
        if place.bracket == Bracket::Params && around.lambda == Lambda::Head {
            let next = blanks_end(src, end);
            if !ends_line(src, next) && !is(src, next, b"as") && continuation(src, next).is_none() {
                around.lambda = Lambda::Body;
            }
        }
        Class::Close(place.bracket)
    }

    fn comma(&mut self) -> Class {
        let clause = self.clause;
        let names = self.now.mode == Mode::Names;
        if self.now.brackets.is_empty() {
            if self.now.commanded {
                return Class::ArgumentComma;
            }
            // `Next i, j` closes two loops.
            if self.now.mode == Mode::Next && self.top() == Some(Block::For) {
                self.leave();
                return Class::Close(Bracket::Block);
            }
        }
        let place = self.now.place();
        place.assigns = match place.bracket {
            _ if place.query => clause == Clause::Stores,
            Bracket::Params | Bracket::Members => true,
            Bracket::Block => names,
            _ => false,
        };
        place.typing &= matches!(place.bracket, Bracket::Types | Bracket::Array);
        place.creating = false;
        Class::Comma
    }

    fn word(&mut self, src: &[u8], start: usize, starting: bool) -> (Class, usize) {
        let end = word_end(src, start);
        let (text, length) = lower(src, start);
        let word = &text[..length];
        let next = blanks_end(src, end);
        let named = at(src, next) == b':' && at(src, next + 1) == b'=';
        if std::mem::take(&mut self.now.naming) || self.last == Class::Dot || named {
            if self.last == Class::Dot && self.now.mode == Mode::Head && !self.now.headed && self.now.opens == Some(Block::Property) {
                self.now.custom = true;
            }
            return (Class::Name, end);
        }
        if word == b"rem" {
            return (Class::Comment, line_end(src, start));
        }
        // `Print Using "###"; x, y`
        if word == b"using" && self.last == Class::Argument && self.now.brackets.is_empty() {
            return (Class::Blank, end);
        }
        if self.now.fresh && self.now.brackets.is_empty() {
            if let Some(found) = self.statement(src, start, word, end) {
                return found;
            }
        } else if self.now.mode == Mode::Words {
            return (Class::Name, end);
        } else if self.now.brackets.is_empty() {
            if self.now.mode == Mode::Head
                && ((!self.now.headed
                    && matches!(word, b"cdecl" | b"stdcall" | b"pascal" | b"overload" | b"abstract" | b"virtual" | b"override"))
                    || (self.now.headed
                        && (!self.now.place().typing || self.operand)
                        && matches!(
                            word,
                            b"export" | b"static" | b"constructor" | b"destructor" | b"const" | b"naked" | b"overload" | b"override" | b"virtual"
                                | b"abstract"
                        )))
            {
                return (Class::Blank, end);
            }
            if let Some(class) = self.clause(src, word, next) {
                return (class, end);
            }
        }
        if starting {
            match word {
                b"if" => {
                    let place = self.now.place();
                    (place.lambda, place.assigns) = (Lambda::If, false);
                    return (Class::Keyword, end);
                }
                b"throw" | b"raiseevent" | b"return" => return (Class::Keyword, end),
                b"call" => return (Class::Blank, end),
                _ => {}
            }
        }
        if self.operand
            && at(src, next) == b'='
            && self.now.place().assigns
            && matches!(word, b"or" | b"and" | b"xor" | b"mod" | b"shl" | b"shr" | b"imp" | b"eqv")
        {
            self.now.place().assigns = false;
            return (Class::Update, next + 1);
        }
        (self.operand(src, word, next), end)
    }

    /// The word that starts a statement, unless it is the first of an
    /// expression.
    fn statement(&mut self, src: &[u8], start: usize, word: &[u8], end: usize) -> Option<(Class, usize)> {
        if let Some((blocks, close_end)) = closer(src, start) {
            if self.above(blocks) != Some(0) {
                if close_end == end && self.above(blocks).is_none() && self.top() == Some(Block::Type) {
                    return Some((Class::Name, end));
                }
                self.now.mode = Mode::Words;
                return Some((Class::Other, close_end));
            }
            self.leave();
            return Some((Class::Close(Bracket::Block), close_end));
        }
        let next = blanks_end(src, end);
        let label = self.first && at(src, end) == b':' && !self.now.modified && !self.now.inline;
        if self.top() == Some(Block::Enum) {
            return Some((Class::Name, end));
        }
        let within = self.top();
        let (next_text, next_length) = lower(src, next);
        let follows = starts_word(src, next) && level(&next_text[..next_length]).is_none();
        let now = &mut self.now;
        let class = match word {
            _ if modifies(word) || may_modify(word) && follows => {
                now.starts(Mode::Names, None);
                now.modified = true;
                now.bare |= matches!(word, b"mustoverride" | b"declare" | b"delegate");
                now.dim |= word == b"dim";
                now.custom |= word == b"custom";
                self.keep = true;
                Class::Modifier
            }
            b"ansi" | b"unicode" | b"auto" if now.bare => {
                self.keep = true;
                Class::Modifier
            }
            // `Property Get a() ... End Property` holds statements.
            b"property" if ["get", "let", "set"].iter().any(|part| is(src, next, part.as_bytes()))
                && starts_word(src, blanks_end(src, next + 3)) =>
            {
                now.starts(Mode::Head, Some(Block::Routine));
                now.naming = true;
                return Some((Class::Routine, next + 3));
            }
            b"sub" | b"function" | b"operator" | b"property" | b"event"
                if (word == b"operator" && !(within == Some(Block::Routine) && at(src, next) == b'=')) || starts_word(src, next) =>
            {
                let block = match word {
                    _ if now.bare || within == Some(Block::Interface) => None,
                    b"property" => Some(Block::Property),
                    b"event" => now.custom.then_some(Block::Event),
                    _ => Some(Block::Routine),
                };
                now.starts(Mode::Head, block);
                (now.naming, now.custom) = (true, word == b"event");
                Class::Routine
            }
            b"get" | b"set" | b"addhandler" | b"removehandler" | b"raiseevent"
                if matches!(within, Some(Block::Property | Block::Event)) =>
            {
                now.starts(Mode::Head, Some(Block::Accessor));
                Class::Routine
            }
            b"constructor" | b"destructor"
                if !now.dim
                    && matches!(within, None | Some(Block::Type | Block::Interface | Block::Namespace))
                    && &next_text[..next_length] != b"as"
                    && (now.bare || starts_word(src, next) || at(src, code(src, next).0) == b'(') => {
                let block = (!now.bare && within != Some(Block::Interface)).then_some(Block::Routine);
                now.starts(Mode::Head, block);
                now.naming = starts_word(src, next);
                Class::Routine
            }
            b"class" | b"module" | b"structure" | b"interface" | b"enum" | b"namespace" => {
                let block = match word {
                    b"interface" => Block::Interface,
                    b"enum" => Block::Enum,
                    b"namespace" => Block::Namespace,
                    _ => Block::Type,
                };
                now.starts(Mode::Head, Some(block));
                (now.naming, now.headed) = (true, true);
                Class::Type
            }
            b"type" if follows => {
                let after_name = blanks_end(src, word_end(src, next));
                if is(src, after_name, b"as") {
                    now.starts(Mode::Head, None);
                    (now.naming, now.headed) = (true, false);
                    Class::Type
                } else if ends_line(src, after_name) || is(src, after_name, b"field") || is(src, after_name, b"extends") {
                    now.starts(Mode::Head, Some(Block::Type));
                    (now.naming, now.headed) = (true, true);
                    Class::Type
                } else {
                    return None;
                }
            }
            b"as" if within == Some(Block::Type) && !now.modified && follows => {
                now.starts(Mode::Names, None);
                now.base.typing = true;
                Class::Keyword
            }
            _ if now.modified => return None,
            b"else" if within == Some(Block::If) && !now.inline && is(src, next, b"if") => {
                now.starts(Mode::If, None);
                return Some((Class::ElseIf, next + 2));
            }
            b"else" | b"finally" => {
                self.begin();
                Class::Keyword
            }
            b"yield" if !begins(src, next) && at(src, next) != b'(' => return None,
            // They say nothing that the rest of the statement does not.
            b"call" | b"let" | b"set" if follows => return Some((Class::Blank, end)),
            // `Line Input #1, s`: `Line` modifies the statement `Input`.
            b"line" if is(src, next, b"input") => return Some((Class::Blank, end)),
            _ if label => {
                self.keep = true;
                return Some((Class::Label, end + 1));
            }
            _ => {
                let (mode, opens) = heads(word)?;
                now.starts(mode, opens);
                now.base.typing = matches!(word, b"inherits" | b"implements");
                match mode {
                    Mode::Words => Class::Jump,
                    _ if word == b"elseif" => Class::ElseIf,
                    _ if word == b"select" && is(src, next, b"case") => {
                        let mut stop = next + 4;
                        let after = blanks_end(src, stop);
                        if is(src, after, b"as") {
                            let kind = blanks_end(src, after + 2);
                            if is(src, kind, b"const") {
                                stop = kind + 5;
                            } else if is(src, kind, b"temp") {
                                stop = kind + 4;
                            }
                        }
                        return Some((Class::Keyword, stop));
                    }
                    _ => Class::Keyword,
                }
            }
        };
        Some((class, end))
    }

    /// Another statement begins with no break before it.
    fn begin(&mut self) {
        let inline = self.now.inline;
        self.now.reset(inline);
        self.keep = true;
    }

    /// The word that starts another clause of the statement.
    fn clause(&mut self, src: &[u8], word: &[u8], next: usize) -> Option<Class> {
        let mode = self.now.mode;
        match (word, mode) {
            (b"then", Mode::If) => {
                if self.now.opens.is_none() {
                    self.begin();
                } else if !ends_line(src, next) {
                    self.now.inline = true;
                    self.begin();
                }
            }
            (b"else", Mode::Case) => {}
            (b"else", _) if self.now.inline => self.begin(),
            (b"each", Mode::For) if self.last == Class::Keyword && starts_word(src, next) => {}
            (b"in", Mode::For) if !self.now.base.query => self.now.base.assigns = false,
            (b"while" | b"until", Mode::Do) | (b"when", Mode::Catch) | (b"preserve", Mode::ReDim) => {}
            (b"lib" | b"alias", Mode::Head) => {}
            (b"handles" | b"implements", Mode::Head) => self.now.headed = true,
            _ => return None,
        }
        if !self.keep {
            self.now.base.typing = false;
        }
        Some(Class::Keyword)
    }

    /// What a word of an expression or a type is.
    fn operand(&mut self, src: &[u8], word: &[u8], next: usize) -> Class {
        let (operand, last, after) = (self.operand, self.last, at(src, next));
        let place = self.now.place();
        let bracket = place.bracket;
        let listed = matches!(last, Class::Open(_) | Class::Comma | Class::Close(Bracket::Attribute) | Class::Modifier);
        if place.lambda == Lambda::If && matches!(word, b"then" | b"else") {
            place.assigns = true;
            return Class::Keyword;
        }
        if place.query && (operand || last == Class::Query) {
            if let Some(clause) = clause(word) {
                (place.assigns, place.typing) = (clause == Clause::Stores, false);
                self.clause = clause;
                return Class::Query;
            }
        }
        if let Some(level) = level(word) {
            let is = matches!(word, b"is" | b"isnot");
            if is && std::mem::take(&mut place.testing) {
                place.typing = true;
                return Class::TypeTest;
            }
            if !operand && matches!(word, b"xor" | b"or" | b"and") {
                return Class::Name;
            }
            return if is && !operand { Class::Prefix } else { Class::Infix(level) };
        }
        match word {
            b"as" if operand || matches!(last, Class::Close(_) | Class::Modifier) => {
                place.typing = true;
                Class::Keyword
            }
            b"ptr" | b"pointer" if operand => Class::Nullable,
            b"shl" | b"shr" if operand => Class::Infix(Level::Shift),
            b"const" if place.typing && !operand => Class::Blank,
            b"with" if operand || last == Class::Keyword => {
                self.now.members = true;
                Class::Keyword
            }
            b"from" if operand && at(src, code(src, next).0) == b'{' => {
                self.now.holds = true;
                Class::Keyword
            }
            _ if operand => {
                place.typing = false;
                Class::Name
            }
            b"from" | b"aggregate" if starts_word(src, next) => {
                let word = blanks_end(src, word_end(src, next));
                if !is(src, word, b"in") && !is(src, word, b"as") {
                    return Class::Name;
                }
                (place.query, self.now.queried, self.clause) = (true, true, Clause::Stores);
                Class::Query
            }
            b"new" if !matches!(after, b',' | b'}' | b')') => {
                (place.typing, place.creating) = (true, true);
                Class::Keyword
            }
            b"typeof" => {
                place.testing = true;
                Class::Prefix
            }
            b"addressof" => Class::Prefix,
            b"await" if begins(src, next) || after == b'(' => Class::Prefix,
            b"not" => Class::Not,
            b"true" | b"false" | b"nothing" => Class::Constant,
            b"sub" | b"function" if !place.typing && after == b'(' => {
                (place.lambda, place.procedure) = (Lambda::Head, word == b"sub");
                Class::Lambda
            }
            b"async" | b"iterator" if is(src, next, b"sub") || is(src, next, b"function") => Class::Prefix,
            b"byval" | b"byref" | b"optional" | b"paramarray" if bracket == Bracket::Params && listed => Class::Modifier,
            b"in" | b"out" if bracket == Bracket::Types && starts_word(src, next) => Class::Modifier,
            b"key" if bracket == Bracket::Members && after == b'.' => Class::Modifier,
            b"assembly" | b"module" if bracket == Bracket::Attribute && after == b':' => Class::Label,
            _ => Class::Name,
        }
    }

    /// What the token asks of the ones after it.
    fn follow(&mut self, class: Class) {
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Nullable => true,
            // What a lambda stood in goes on.
            Class::Close(Bracket::Block) => self.operand,
            Class::Close(bracket) => !matches!(bracket, Bracket::Attribute | Bracket::Params),
            Class::Query => self.clause == Clause::Ends,
            _ => false,
        };
        self.first &= matches!(class, Class::Newline | Class::Open(Bracket::Block));
        self.last = class;
        if std::mem::take(&mut self.keep) {
            return;
        }
        self.now.fresh = false;
        if self.now.brackets.is_empty() {
            self.now.path &= matches!(class, Class::Name | Class::Dot | Class::Close(Bracket::Call | Bracket::Index));
        }
        let place = self.now.place();
        match class {
            Class::Argument => {
                place.assigns = false;
                self.now.commanded = true;
            }
            Class::Assign | Class::Update | Class::Named | Class::Infix(_) | Class::Not => {
                (place.typing, place.creating) = (place.bracket == Bracket::Types, false);
            }
            _ => {}
        }
    }
}

/// The blocks that the words at `start` close, and where the words end.
fn closer(src: &[u8], start: usize) -> Option<(&'static [Block], usize)> {
    let (text, length) = lower(src, start);
    let end = start + length;
    let what = blanks_end(src, end);
    let (blocks, end): (&[Block], usize) = match &text[..length] {
        b"next" => (&[Block::For], end),
        b"loop" => (&[Block::Do], end),
        b"wend" => (&[Block::While], end),
        b"endif" => (&[Block::If], end),
        b"end" => {
            let (text, length) = lower(src, what);
            let blocks: &[Block] = match &text[..length] {
                b"if" => &[Block::If],
                b"select" => &[Block::Select],
                b"try" => &[Block::Try],
                b"while" => &[Block::While],
                b"with" => &[Block::With],
                b"using" => &[Block::Using],
                b"synclock" => &[Block::SyncLock],
                b"sub" | b"function" => &[Block::Lambda, Block::Routine],
                b"operator" | b"constructor" | b"destructor" => &[Block::Routine],
                b"get" | b"set" | b"addhandler" | b"removehandler" | b"raiseevent" => &[Block::Accessor],
                b"property" => &[Block::Property, Block::Routine],
                b"event" => &[Block::Event],
                b"class" | b"module" | b"structure" | b"type" => &[Block::Type],
                b"interface" => &[Block::Interface],
                b"enum" => &[Block::Enum],
                b"namespace" => &[Block::Namespace],
                _ => return None,
            };
            (blocks, what + length)
        }
        _ => return None,
    };
    Some((blocks, end))
}

/// What stands behind a word that starts a statement, and the block it opens.
fn heads(word: &[u8]) -> Option<(Mode, Option<Block>)> {
    Some(match word {
        b"if" => (Mode::If, Some(Block::If)),
        b"elseif" => (Mode::If, None),
        b"for" => (Mode::For, Some(Block::For)),
        b"do" => (Mode::Do, Some(Block::Do)),
        b"while" => (Mode::Plain, Some(Block::While)),
        b"select" => (Mode::Plain, Some(Block::Select)),
        b"case" => (Mode::Case, None),
        b"try" => (Mode::Plain, Some(Block::Try)),
        b"catch" => (Mode::Catch, None),
        b"with" => (Mode::Plain, Some(Block::With)),
        b"using" => (Mode::Names, Some(Block::Using)),
        b"synclock" => (Mode::Plain, Some(Block::SyncLock)),
        b"imports" => (Mode::Names, None),
        b"redim" => (Mode::ReDim, None),
        b"inherits" | b"implements" | b"return" | b"throw" | b"yield" | b"erase" | b"error" | b"addhandler"
        | b"removehandler" | b"raiseevent" => (Mode::Plain, None),
        b"exit" | b"continue" | b"goto" | b"gosub" | b"resume" | b"on" | b"option" | b"stop" | b"end" => (Mode::Words, None),
        _ => return None,
    })
}

/// True for a word that only modifies what is declared behind it.
fn modifies(word: &[u8]) -> bool {
    exposes(word)
        || matches!(
            word,
            b"dim" | b"const" | b"static" | b"shared" | b"shadows" | b"readonly" | b"writeonly" | b"withevents" | b"overrides"
                | b"overridable" | b"notoverridable" | b"mustoverride" | b"mustinherit" | b"notinheritable" | b"overloads"
                | b"default" | b"widening" | b"narrowing"
        )
}

fn exposes(word: &[u8]) -> bool {
    matches!(word, b"public" | b"private" | b"protected" | b"friend")
}

/// True for a word that modifies only when another word follows.
fn may_modify(word: &[u8]) -> bool {
    matches!(word, b"async" | b"iterator" | b"custom" | b"partial" | b"delegate" | b"declare" | b"global" | b"var")
}

/// The first word at or after `start` that is no modifier and stands in no
/// attribute, and whether a modifier before it says who sees what it declares.
fn declared(src: &[u8], start: usize) -> (usize, bool) {
    let (mut word, mut exposed) = (start, false);
    loop {
        if at(src, word) == b'<' {
            let Some(end) = attribute_end(src, word) else { return (word, exposed) };
            word = code(src, end).0;
            continue;
        }
        let (text, length) = lower(src, word);
        if length == 0 || !modifies(&text[..length]) && !may_modify(&text[..length]) {
            return (word, exposed);
        }
        exposed |= exposes(&text[..length]);
        word = blanks_end(src, word + length);
    }
}

/// True when the statement at `start` is an accessor of a property or the end
/// of one.
fn accessor(src: &[u8], start: usize) -> bool {
    let word = declared(src, start).0;
    is(src, word, b"get") || is(src, word, b"set") || is(src, start, b"end") && is(src, blanks_end(src, start + 3), b"property")
}

/// True when the statement at `start` cannot stand in a routine.
fn declares(src: &[u8], start: usize) -> bool {
    let (word, exposed) = declared(src, start);
    let (text, length) = lower(src, word);
    match &text[..length] {
        b"get" | b"set" => false,
        b"constructor" | b"destructor" => {
            let after = blanks_end(src, word + length);
            !is(src, start, b"dim") && starts_word(src, after) && !is(src, after, b"as")
        }
        b"sub" | b"function" | b"property" | b"operator" | b"class" | b"module" | b"structure"
        | b"interface" | b"enum" | b"namespace" => starts_word(src, blanks_end(src, word + length)),
        _ => exposed,
    }
}

/// True when an operand starts at `start`, and not the rest of an expression.
fn begins(src: &[u8], start: usize) -> bool {
    let next = at(src, start + 1);
    match at(src, start) {
        b'0'..=b'9' | b'"' => true,
        // `Locate , 2` leaves out the first.
        b',' => true,
        b'#' => next.is_ascii_alphanumeric(),
        b'$' | b'!' => next == b'"',
        b'@' => !is_break(next) && next != 0,
        b'&' => matches!(next, b'h' | b'H' | b'o' | b'O'),
        b'-' => !is_break(next) && next != b'=' && blanks_end(src, start + 1) == start + 1,
        _ if continuation(src, start).is_some() => false,
        _ if starts_word(src, start) => {
            let (text, length) = lower(src, start);
            level(&text[..length]).is_none()
                && !matches!(
                    &text[..length],
                    b"as" | b"in" | b"then" | b"else" | b"when" | b"handles" | b"implements" | b"rem" | b"with"
                )
        }
        _ => false,
    }
}

/// The level of an operator that is a word.
fn level(word: &[u8]) -> Option<Level> {
    Some(match word {
        b"to" | b"step" => Level::Range,
        b"xor" => Level::Xor,
        b"or" | b"orelse" => Level::Or,
        b"and" | b"andalso" => Level::And,
        b"is" | b"isnot" | b"like" => Level::Compare,
        b"mod" => Level::Modulo,
        _ => return None,
    })
}

/// What stands behind a word that starts a clause of a query.
fn clause(word: &[u8]) -> Option<Clause> {
    Some(match word {
        b"where" | b"on" | b"equals" | b"join" | b"in" | b"while" => Clause::Values,
        b"let" | b"select" | b"by" | b"into" | b"from" | b"aggregate" => Clause::Stores,
        b"order" | b"group" | b"skip" | b"take" => Clause::Words,
        b"distinct" | b"ascending" | b"descending" => Clause::Ends,
        _ => return None,
    })
}

/// True when a line that starts at `start` goes on with a query.
fn goes_on(src: &[u8], start: usize) -> bool {
    let (text, length) = lower(src, start);
    let next = blanks_end(src, start + length);
    let what = match &text[..length] {
        b"while" | b"ascending" | b"descending" => return false,
        word => clause(word),
    };
    match what {
        None => false,
        Some(Clause::Ends) => ends_line(src, next) || starts_word(src, next),
        Some(_) if is(src, next, b"case") => false,
        Some(_) => next > start + length && !matches!(at(src, next), b'=' | b'.' | b')') || ends_line(src, next),
    }
}
