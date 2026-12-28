//! Where each Dart token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Dart token is depends on what stands around it: `a b` declares `b`,
//! `(a) {` opens a closure and `(a)` a group, `{` opens statements, a type, a
//! map or the arms of a `switch`, `<` compares or opens the arguments of a
//! type, and most of the words of the language are names where they can be. The
//! cutter has the whole file with its brackets paired, so it looks at what
//! follows and decides each of these once. Neither reader has to, and both cut a
//! file at the same places.
//!
//! What names nothing that runs is one token: a type with its arguments, `as T`,
//! `is T`, a label, an import, a `typedef`.

use super::dart_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A `;`
    End,
    /// Also `.a`, a member of the type that is expected there.
    Name,
    /// The `a` of `a: b` in a call, a record or a pattern.
    Key,
    /// A number, `null`, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a`
    Reference,
    Keyword,
    /// The `switch` that has a value.
    Select,
    /// `import`, `export`, `part` and `library`, up to the `;`.
    Directive,
    /// What stands before a declaration, after its parameters or its name.
    Modifier,
    Label,
    /// `@A.b`
    Annotation,
    /// Before the name it declares, and in the header of a type.
    Type,
    /// The name of a variable, a parameter or a type.
    Declared,
    /// The name of a function: `a`, `A.b`, `operator ==`.
    Routine,
    /// A value of an `enum`.
    Item,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// After a `case`, before the initializers of a constructor, and the `in` of
    /// a `for`.
    Colon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, also `const`, and what stands before a part of
    /// a pattern: `var`, `:`.
    Prefix,
    /// `++`, `!`, `as T`, `is T`, `<T>`
    Postfix,
    /// `.`, `?.`
    Dot,
    /// `..a`
    Implied,
    /// The `..` of `..[0]`.
    Cascade,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// A value, or a record.
    Group,
    Call,
    /// The arguments of an annotation.
    Given,
    /// `A(a: b)` in a pattern.
    Fields,
    List,
    /// A map or a set.
    Table,
    Index,
    Params,
    /// `{a, b}` and `[a, b]` among parameters.
    Named,
    /// What a statement tests, goes through or catches.
    Head,
    Block,
    /// The body of a function without a name.
    Closure,
    /// The body of a type.
    Members,
    /// The arms of a `switch` that has a value.
    Cases,
    /// `${a}`
    Code,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What the statement being read has begun with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    /// After the name of a function, before its body.
    Signature,
    /// After the `:` of a constructor, before its body.
    Initial,
    /// After `class` and its like, before the body.
    Header,
    /// Before the `:` or the `=>` of a case.
    Case,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement, a parameter or a pattern begins here.
    start: bool,
    mode: Mode,
    /// A modifier has been read, so a name may be declared without a type.
    storage: bool,
    /// A pattern is being read, and one is at the start of each item.
    pattern: bool,
    patterns: bool,
    /// A name that stands alone is declared: `(a, b) => c`, `var (a, b)`. The
    /// second is for the start of each item.
    lone: bool,
    lones: bool,
    /// The statement declares, so a name after a comma is declared too.
    declares: bool,
    /// The values of an `enum` are being read.
    values: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The name that is declared, and how.
    name: Option<(usize, Class)>,
    /// The `in` of a `for`.
    turn: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        let takes = matches!(bracket, Bracket::Params | Bracket::Named);
        let mut frame = Frame {
            bracket,
            open,
            start: false,
            mode: Mode::Plain,
            storage: false,
            pattern: false,
            patterns: bracket == Bracket::Cases,
            lone: false,
            lones: takes,
            declares: false,
            values: false,
            choices: 0,
            name: None,
            turn: None,
        };
        if takes || frame.patterns || frame.holds_statements() {
            frame.begin();
        }
        frame
    }

    /// The next statement, parameter or pattern begins.
    fn begin(&mut self) {
        (self.start, self.name, self.choices) = (true, None, 0);
        (self.storage, self.declares) = (false, false);
        (self.pattern, self.lone) = (self.patterns, self.lones);
        self.mode = if self.bracket == Bracket::Cases { Mode::Case } else { Mode::Plain };
    }

    fn holds_statements(&self) -> bool {
        matches!(self.bracket, Bracket::Block | Bracket::Closure | Bracket::Members)
    }

    fn holds_params(&self) -> bool {
        matches!(self.bracket, Bracket::Params | Bracket::Named)
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// The index after the arguments of a type, at each `<` that opens some.
    generics: Vec<Option<usize>>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// The parameters of a function without a name have been read.
    closure: bool,
    /// The `{` before the arms of a `switch` that has a value.
    cases: Option<usize>,
    /// The next body is that of an `enum`.
    enumerates: bool,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let (mut code, mut gaps) = (Vec::new(), Vec::new());
    for token in scan(src) {
        if matches!(token.sort, Sort::Blank | Sort::Comment) { gaps.push(token) } else { code.push(token) }
    }
    let mates = pairs(src, &code);
    let mut cutter = Cutter {
        src,
        generics: vec![None; code.len()],
        code,
        mates,
        frames: vec![Frame::new(Bracket::Block, usize::MAX)],
        last: Class::End,
        operand: false,
        head: None,
        closure: false,
        cases: None,
        enumerates: false,
    };
    cutter.pair_generics();
    let (mut index, mut found) = (0, Vec::new());
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index);
        index += count;
    }
    join(found, gaps)
}

/// The tokens with what stands between them.
fn join(found: Vec<Token>, gaps: Vec<Raw>) -> Vec<Token> {
    let kept = |gap: Raw| {
        let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
        Token { class, start: gap.start, end: gap.end }
    };
    let (mut all, mut gaps) = (Vec::new(), gaps.into_iter().peekable());
    for token in found {
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.end) {
            // A comment in `Map<A, /* b */ B>` is part of that token.
            if gap.start < token.start {
                all.push(kept(gap));
            }
        }
        all.push(token);
    }
    all.extend(gaps.map(kept));
    all
}

/// The words that are never names.
fn is_reserved(word: &[u8]) -> bool {
    matches!(
        word,
        b"assert" | b"break" | b"case" | b"catch" | b"class" | b"const" | b"continue" | b"default" | b"do" | b"else" | b"enum"
            | b"extends" | b"false" | b"final" | b"finally" | b"for" | b"if" | b"in" | b"is" | b"new" | b"null" | b"rethrow"
            | b"return" | b"super" | b"switch" | b"this" | b"throw" | b"true" | b"try" | b"var" | b"void" | b"while" | b"with"
    )
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn sort(&self, index: usize) -> Sort {
        self.code.get(index).map_or(Sort::Other, |token| token.sort)
    }

    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    fn is_name(&self, index: usize) -> bool {
        self.sort(index) == Sort::Word && !is_reserved(self.text(index))
    }

    /// The index after the bracket at `index`, or `index` if none opens there.
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |mate| if *mate > index { mate + 1 } else { index })
    }

    /// True when the tokens at `index` and after it touch.
    fn touches(&self, index: usize) -> bool {
        self.code.get(index + 1).is_some_and(|next| next.start == self.code[index].end)
    }

    /// True for the `async` or `sync*` between parameters and a body.
    fn suspends(&self, index: usize) -> bool {
        matches!(self.text(index), b"async" | b"sync") && matches!(self.text(index + 1), b"{" | b"=>" | b"*")
    }

    /// Finds the `<` and the `>` around the arguments of a type: nothing stands
    /// between them that no type holds.
    fn pair_generics(&mut self) {
        let (mut open, mut next): (Vec<usize>, usize) = (Vec::new(), 0);
        while next < self.code.len() {
            let index = next;
            next += 1;
            let word = self.text(index);
            match self.sort(index) {
                Sort::Word if !is_reserved(word) || matches!(word, b"void" | b"extends") => {}
                Sort::Operator => match word {
                    b"<" => open.push(index),
                    b">" => {
                        if let Some(start) = open.pop_if(|start| self.text(*start) == b"<") {
                            self.generics[start] = Some(index + 1);
                        }
                    }
                    b"(" | b"{" | b"[" if open.is_empty() => {}
                    // `<@A(b) C>`
                    b"(" if index > 1 && self.text(index - 2) == b"@" => next = self.past(index).max(next),
                    // `Function(A)` and `(A, B)`, but no call.
                    b"(" if self.is_name(index.wrapping_sub(1)) && !matches!(self.text(index - 1), b"Function" | b"required") => open.clear(),
                    b"(" | b"{" | b"[" => open.push(index),
                    b")" | b"}" | b"]" => {
                        let mate = open.iter().rposition(|start| *start == self.mates[index]);
                        open.truncate(mate.unwrap_or(0));
                    }
                    b"." | b"," | b"?" | b"@" => {}
                    _ => open.clear(),
                },
                _ => open.clear(),
            }
        }
    }

    /// The index after the arguments of a type, or `index` if there are none.
    fn arguments(&self, index: usize) -> usize {
        self.generics.get(index).copied().flatten().unwrap_or(index)
    }

    /// The index after the type at `index`, if one can stand there.
    fn type_end(&self, index: usize) -> Option<usize> {
        let function = |at: usize| {
            let open = self.arguments(at + 1);
            (self.text(at) == b"Function" && self.text(open) == b"(" && self.past(open) > open).then(|| self.past(open))
        };
        let mut at = match self.text(index) {
            b"void" => index + 1,
            b"(" if self.past(index) > index => self.past(index),
            _ if function(index).is_some() => index,
            _ if self.is_name(index) => {
                let mut at = self.arguments(index + 1);
                while self.text(at) == b"." && self.is_name(at + 1) {
                    at = self.arguments(at + 2);
                }
                at
            }
            _ => return None,
        };
        loop {
            // `a ? b : c` is no type.
            at += usize::from(at > index && self.text(at) == b"?" && self.touches(at - 1));
            match function(at) {
                Some(end) => at = end,
                None => return Some(at),
            }
        }
    }
