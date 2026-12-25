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
    at, attribute_end, blanks_end, branches_end, break_end, code, continuation, directive, ends_branch, ends_line, group_end, interpolated, is,
    is_break, line_end, lower, number_end, rank_end, starts_branch, starts_word, string_end, word_end, xml_end,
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

