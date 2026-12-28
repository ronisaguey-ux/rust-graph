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

    /// True for the word that a type before it declares.
    fn is_declarable(&mut self, index: usize) -> bool {
        let pattern = self.top().pattern;
        match self.text(index) {
            b"this" | b"super" => self.top().holds_params() && self.text(index + 1) == b".",
            b"as" => self.top().bracket == Bracket::Members && self.text(self.arguments(index + 1)) == b"(",
            b"when" => !pattern,
            _ => self.is_name(index) && !self.suspends(index),
        }
    }

    /// True when a value may start at `index`.
    fn starts_value(&self, index: usize) -> bool {
        let word = self.text(index);
        match self.sort(index) {
            Sort::Word => !matches!(word, b"as" | b"is" | b"in"),
            Sort::Number | Sort::Text | Sort::Quote => true,
            Sort::Operator => matches!(word, b"(" | b"[" | b"{" | b"!" | b"-" | b"~") || word == b"<" && self.generics[index].is_some(),
            _ => false,
        }
    }

    /// What the token at `index` is, and how many it takes together.
    fn class(&mut self, index: usize) -> (Class, usize) {
        if let Some((_, class)) = self.top().name.take_if(|(name, _)| *name == index) {
            return self.named(index, class);
        }
        let paired = self.mates[index] != index;
        let class = match self.sort(index) {
            Sort::Word if self.last == Class::Dot => Class::Name,
            Sort::Word => return self.word(index),
            Sort::Operator => return self.operator(index),
            Sort::Number => Class::Constant,
            Sort::Text => Class::Text,
            Sort::Quote if paired => Class::Quote,
            Sort::Unquote if paired => Class::Unquote,
            Sort::Piece => Class::Piece,
            Sort::Reference => Class::Reference,
            Sort::Code if paired => {
                self.frames.push(Frame::new(Bracket::Code, index));
                return (Class::Open(Bracket::Code), 1);
            }
            Sort::CodeEnd => self.close(index),
            Sort::Other => Class::Other,
            _ => Class::Broken,
        };
        self.top().start = false;
        (class, 1)
    }

    /// The name that a declaration has been waiting for.
    fn named(&mut self, index: usize, class: Class) -> (Class, usize) {
        let dotted = self.text(index + 1) == b".";
        let pattern = self.top().pattern;
        match class {
            // `get a`, `set a`
            Class::Modifier => {
                self.top().name = Some((index + 1, Class::Routine));
                (class, 1)
            }
            Class::Routine => {
                let length = self.operator_end(index).map_or(if dotted { 3 } else { 1 }, |end| end - index);
                self.top().mode = Mode::Signature;
                (class, length)
            }
            // `this.a`
            Class::Declared if dotted && is_reserved(self.text(index)) => (class, 3),
            Class::Declared if pattern && self.last != Class::Type && self.text(index) == b"_" => (Class::Constant, 1),
            _ => (class, 1),
        }
    }

    /// The index after `operator ==`, which declares one.
    fn operator_end(&self, index: usize) -> Option<usize> {
        if self.text(index) != b"operator" || self.text(index + 1) == b"=" {
            return None;
        }
        let mut end = index + 1;
        while end < index + 5 && self.sort(end) == Sort::Operator && self.text(end) != b"(" {
            end += 1;
        }
        (end > index + 1 && self.text(end) == b"(").then_some(end)
    }

    /// `a: b` in a call, a record or a pattern.
    fn is_key(&mut self, index: usize) -> bool {
        self.text(index + 1) == b":"
            && matches!(self.last, Class::Open(_) | Class::Comma)
            && matches!(self.top().bracket, Bracket::Call | Bracket::Given | Bracket::Group | Bracket::Fields)
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let (word, after, operand) = (self.text(index), self.text(index + 1), self.operand);
        if self.top().turn == Some(index) {
            return (Class::Colon, 1);
        }
        if self.is_key(index) {
            self.top().start = false;
            return (Class::Key, 1);
        }
        if matches!(word, b"else" | b"catch" | b"finally") {
            if !self.top().holds_statements() {
                return (Class::Keyword, 1);
            }
            self.top().begin();
        }
        if self.top().start {
            if let Some(found) = self.opening(index) {
                return found;
            }
        }
        if let Some(found) = self.trailer(index) {
            return found;
        }
        let collects = matches!(self.top().bracket, Bracket::List | Bracket::Table);
        let pattern = self.top().pattern;
        let class = match word {
            b"is" | b"as" if operand => {
                let of = index + 1 + usize::from(after == b"!");
                return (Class::Postfix, self.type_end(of).map_or(1, |end| end - index));
            }
            b"case" if operand => {
                let top = self.top();
                (top.start, top.pattern, top.lone) = (true, true, false);
                Class::Infix(Level::Match)
            }
            b"when" if operand && pattern => {
                self.top().pattern = false;
                Class::Infix(Level::Match)
            }
            b"if" | b"for" if collects && after == b"(" => {
                self.head = Some(Bracket::Head);
                Class::Keyword
            }
            b"await" if collects && after == b"for" => {
                self.head = Some(Bracket::Head);
                return (Class::Keyword, 2);
            }
            b"switch" if after == b"(" => {
                (self.head, self.cases) = (Some(Bracket::Head), Some(self.past(index + 1)));
                Class::Select
            }
            b"throw" => Class::Keyword,
            b"const" | b"new" | b"assert" => Class::Prefix,
            b"await" if self.starts_value(index + 1) => Class::Prefix,
            b"_" if pattern => Class::Constant,
            b"this" | b"super" | b"true" | b"false" => Class::Name,
            _ if self.is_name(index) => Class::Name,
            _ => Class::Constant,
        };
        (class, 1)
    }

    /// The words after the parameters of a function or in the header of a type.
    fn trailer(&mut self, index: usize) -> Option<(Class, usize)> {
        let word = self.text(index);
        let mode = self.top().mode;
        match mode {
            _ if (self.closure || mode == Mode::Signature) && self.suspends(index) => {
                Some((Class::Modifier, 1 + usize::from(self.text(index + 1) == b"*")))
            }
            Mode::Signature if word == b"native" => Some((Class::Modifier, 1 + usize::from(self.sort(index + 1) == Sort::Text))),
            Mode::Header if matches!(word, b"extends" | b"implements" | b"with" | b"on") => Some((Class::Keyword, 1)),
            Mode::Header => self.type_end(index).map(|end| (Class::Type, end - index)),
            _ => None,
        }
    }

    /// The word a statement, a parameter or a pattern begins with.
    fn opening(&mut self, index: usize) -> Option<(Class, usize)> {
        let word = self.text(index);
        if self.top().holds_statements() {
            if self.top().values && self.is_name(index) {
                self.top().start = false;
                return Some((Class::Item, 1));
            }
            if let Some(found) = self.statement(index) {
                return Some(found);
            }
        }
        if self.top().pattern {
            if matches!(word, b"var" | b"final") {
                self.top().lone = true;
                return Some((Class::Prefix, 1));
            }
        } else if self.modifies(index) {
            let destructures = matches!(word, b"var" | b"final") && self.destructures(index + 1);
            let top = self.top();
            (top.storage, top.pattern, top.lone) = (true, destructures, top.lone || destructures);
            return Some((Class::Modifier, 1));
        }
        let storage = self.top().storage;
        if let Some((name, class)) = self.declared(index, storage) {
            let top = self.top();
            (top.start, top.declares) = (false, class == Class::Declared && !top.pattern);
            if name == index {
                return Some(self.named(index, class));
            }
            top.name = Some((name, class));
            return Some((Class::Type, name - index));
        }
        self.top().start = false;
        None
    }

    /// True for the words before a declaration, which are names elsewhere.
    fn modifies(&mut self, index: usize) -> bool {
        let next = index + 1;
        let after = self.text(next);
        match self.text(index) {
            b"var" | b"final" => true,
            b"const" => {
                let takes = self.top().holds_params() || self.top().bracket == Bracket::Members;
                takes || self.declared(next, true).is_some()
            }
            b"mixin" => after == b"class",
            b"static" | b"abstract" | b"external" | b"late" | b"covariant" | b"required" | b"factory" | b"sealed" | b"base" | b"interface"
            | b"augment" => match after {
                b"class" | b"const" | b"final" | b"var" | b"void" | b"enum" | b"this" | b"super" => true,
                b"(" => self.is_name(self.past(next)),
                b"as" => false,
                _ => self.is_name(next),
            },
            _ => false,
        }
    }

    /// True for the pattern of `var (a, b) = c` and `final A(:b) = c`.
    fn destructures(&self, index: usize) -> bool {
        let open = match self.text(index) {
            b"(" | b"[" | b"{" => index,
            b"<" => self.arguments(index),
            _ => self.type_end(index).filter(|end| self.text(*end) == b"(").unwrap_or(usize::MAX),
        };
        let end = self.past(open);
        end > open && matches!(self.text(end), b"=" | b"in")
    }

    /// The name that is declared at `index` or after the type there.
    fn declared(&mut self, index: usize, storage: bool) -> Option<(usize, Class)> {
        let top = self.top();
        let (statement, members, takes) = (top.holds_statements(), top.bracket == Bracket::Members, top.holds_params());
        let (lone, pattern, turn) = (top.lone, top.pattern, top.turn);
        if matches!(self.text(index), b"await" | b"yield") && !members {
            return None;
        }
        let end = self.type_end(index);
        if statement {
            for at in std::iter::once(index).chain(end) {
                let third = self.text(at + 2);
                let named = self.is_name(at + 1);
                let read = named && self.text(at) == b"get" && (matches!(third, b"=>" | b"{" | b";" | b"native") || self.suspends(at + 2));
                if read || named && self.text(at) == b"set" && third == b"(" {
                    return Some((at, Class::Modifier));
                }
                if self.operator_end(at).is_some() {
                    return Some((at, Class::Routine));
                }
            }
        }
        // The index after the parameters of the function `name`.
        let runs = |cutter: &Self, name: usize| {
            let open = cutter.arguments(name + 1);
            Some(cutter.past(open)).filter(|end| cutter.text(open) == b"(" && *end > open)
        };
        // The body of a constructor whose parameters follow the name of the type.
        if members && self.text(index) == b"this" && matches!(self.text(index + 1), b"{" | b":") {
            return Some((index, Class::Routine));
        }
        if members && self.is_name(index) {
            let dotted = self.text(index + 1) == b"." && (self.is_name(index + 2) || self.text(index + 2) == b"new");
            if runs(self, index + if dotted { 2 } else { 0 }).is_some() && end != Some(self.past(index + 1)) {
                return Some((index, Class::Routine));
            }
        }
        if let Some(name) = end.filter(|end| self.is_declarable(*end)) {
            return match self.text(name + 1) {
                _ if statement && runs(self, name).is_some() => Some((name, Class::Routine)),
                b":" if statement && !pattern => None,
                _ => Some((name, Class::Declared)),
            };
        }
        if !self.is_declarable(index) {
            return None;
        }
        let after = self.text(index + 1);
        if let Some(end) = runs(self, index).filter(|_| statement) {
            // `const A();` in a block makes an `A`.
            let storage = storage && (members || self.text(index - 1) != b"const");
            let body = matches!(self.text(end), b"{" | b"=>") || self.suspends(end) || storage && self.text(end) == b";";
            return body.then_some((index, Class::Routine));
        }
        // `const a.B();` declares nothing.
        let bare = match after {
            b"." => matches!(self.text(index), b"this" | b"super"),
            b"(" | b"<" => !pattern,
            _ => true,
        };
        ((storage || lone) && bare || turn == Some(index + 1) || takes && lone).then_some((index, Class::Declared))
    }

    fn statement(&mut self, index: usize) -> Option<(Class, usize)> {
        let (word, after, third) = (self.text(index), self.text(index + 1), self.text(index + 2));
        let (mut mode, mut start, mut class, mut count) = (Mode::Plain, false, Class::Keyword, 1);
        let outer = self.frames.len() == 1;
        let rest = || (index..self.code.len()).find(|at| self.text(*at) == b";").unwrap_or(self.code.len()) - index;
        let next = self.sort(index + 1);
        match word {
            b"import" | b"export" | b"part" if outer && (next == Sort::Text || matches!(after, b"of" | b"augment")) => {
                (class, count) = (Class::Directive, rest());
            }
            b"library" if outer && (next == Sort::Word || after == b";") => (class, count) = (Class::Directive, rest()),
            b"typedef" if next == Sort::Word || after == b"(" => (class, count) = (Class::Modifier, rest()),
            b"class" => mode = Mode::Header,
            b"enum" => (mode, self.enumerates) = (Mode::Header, true),
            b"mixin" if self.is_name(index + 1) && matches!(third, b"{" | b"on" | b"implements" | b"<") => mode = Mode::Header,
            b"extension" if self.is_name(index + 1) || after == b"<" => {
                mode = Mode::Header;
                if after == b"type" && (self.is_name(index + 2) && third != b"on" || third == b"const") {
                    count = if third == b"const" { 3 } else { 2 };
                }
            }
            b"if" | b"while" | b"for" | b"switch" | b"catch" if after == b"(" => self.head = Some(Bracket::Head),
            b"await" if after == b"for" => (count, self.head) = (2, Some(Bracket::Head)),
            b"else" | b"finally" | b"try" | b"do" => start = true,
            b"on" => {
                let end = self.type_end(index + 1).filter(|end| matches!(self.text(*end), b"catch" | b"{"))?;
                (start, count) = (true, end - index);
            }
            b"case" => (mode, start) = (Mode::Case, true),
            b"default" if after == b":" => mode = Mode::Case,
            b"return" => {}
            b"yield" if after == b"*" => count = 2,
            b"yield" if self.starts_value(index + 1) => {}
            b"break" | b"continue" => {
                class = Class::Constant;
                count += usize::from(self.is_name(index + 1));
            }
            _ if after == b":" && self.is_name(index) => return Some((Class::Label, 2)),
            _ => return None,
        }
        let name = index + count;
        // `extension on A` has no name.
        let unnamed = word == b"extension" && self.text(name) == b"on" && self.text(name + 1) != b"on";
        let named = mode == Mode::Header && self.is_name(name) && !unnamed;
        let top = self.top();
        (top.start, top.mode, top.name) = (start, mode, named.then_some((name, Class::Declared)));
        top.pattern = word == b"case";
        Some((class, count))
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let (op, after, operand) = (self.text(index), self.text(index + 1), self.operand);
        let (mode, pattern, choices) = (self.top().mode, self.top().pattern, self.top().choices);
        if op == b"@" && self.sort(index + 1) == Sort::Word {
            return self.annotation(index);
        }
        // `(int, int) a`
        if op == b"(" && self.top().start && self.head.is_none() {
            let found = self.opening(index);
            self.top().start |= found.is_none();
            if let Some(found) = found {
                return found;
            }
        }
        let begins = std::mem::replace(&mut self.top().start, false);
        let class = match op {
            b"<" if self.generics[index].is_some() => match self.typed(index, mode) {
                Some(found) => return found,
                None => Class::Infix(Level::Compare),
            },
            // `int a(int b)` among parameters
            b"(" if self.last == Class::Declared && self.top().holds_params() => {
                let end = self.past(index).max(index + 1);
                return (Class::Postfix, end + usize::from(self.text(end) == b"?") - index);
            }
            b"(" | b"[" | b"{" => self.open(index, begins),
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" if after == b"else" => Class::Blank,
            b";" => Class::End,
            b":" if choices > 0 => Class::Otherwise,
            b":" if mode == Mode::Signature => {
                self.top().mode = Mode::Initial;
                Class::Colon
            }
            b":" if pattern && !operand && self.last != Class::Key => Class::Prefix,
            b":" if mode == Mode::Case => Class::Colon,
            b":" if self.top().holds_params() => Class::Assign,
            b":" => Class::Pair,
            b"?" if !operand => Class::Prefix,
            // `a?[0]`
            b"?" if after == b"[" && self.touches(index) && self.touches(index - 1) => Class::Postfix,
            b"?" if pattern || matches!(after, b":" | b")" | b"," | b"]" | b"}" | b";" | b"=>") => Class::Postfix,
            b"?" => Class::Choice,
            b"=>" => Class::Arrow,
            // What makes the object in place of this constructor.
            b"=" if mode == Mode::Signature => Class::Arrow,
            b"=" if mode == Mode::Header => Class::Keyword,
            b".." | b"?.." if self.sort(index + 1) == Sort::Word => return (Class::Implied, 2),
            b".." | b"?.." => Class::Cascade,
            b"." if mode == Mode::Header => return (Class::Modifier, 2),
            b"." | b"?." if operand => Class::Dot,
            b"." if self.sort(index + 1) == Sort::Word => return (Class::Name, 2),
            b"..." | b"...?" if matches!(after, b"]" | b"," | b"}") => Class::Constant,
            b"!" | b"++" | b"--" if operand => Class::Postfix,
            b"!" | b"~" | b"+" | b"-" | b"++" | b"--" | b"..." | b"...?" if !operand => Class::Prefix,
            b"<" | b">" | b"<=" | b">=" | b"==" | b"!=" if pattern && !operand => Class::Prefix,
            b">" => return self.closer(index),
            _ => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
        };
        (class, 1)
    }

    /// The arguments of a type that open at `index`, unless `<` compares there.
    fn typed(&mut self, index: usize, mode: Mode) -> Option<(Class, usize)> {
        let end = self.arguments(index);
        let after = self.text(end);
        if matches!(mode, Mode::Signature | Mode::Header) {
            return Some((Class::Modifier, end - index));
        }
        if !self.operand {
            // `<A>[]`, `<A, B>{}`, `<A>(a) { ... }`
            return matches!(after, b"[" | b"{" | b"(").then(|| (self.open(end, false), end + 1 - index));
        }
        let ends = matches!(
            after,
            b"" | b"(" | b")" | b"]" | b"}" | b":" | b";" | b"," | b"." | b"?." | b"==" | b"!=" | b".." | b"?.." | b"?" | b"??" | b"&&" | b"||"
                | b"=>" | b"is" | b"as"
        );
        ends.then_some((Class::Postfix, end - index))
    }

    /// `>`, `>>`, `>>>`, `>>=`
    fn closer(&self, index: usize) -> (Class, usize) {
        let mut last = index;
        while last < index + 2 && self.touches(last) && self.text(last + 1) == b">" {
            last += 1;
        }
        if self.touches(last) && self.text(last + 1) == b">=" {
            return (Class::Assign, last + 2 - index);
        }
        let level = if last > index { Level::Shift } else { Level::Compare };
        (Class::Infix(level), last + 1 - index)
    }

    /// `@A.b(c)`. A record that is declared may follow, after a blank.
    fn annotation(&mut self, index: usize) -> (Class, usize) {
        let mut end = index + 2;
        while self.text(end) == b"." && self.sort(end + 1) == Sort::Word {
            end += 2;
        }
        let end = self.arguments(end);
        self.head = (self.text(end) == b"(" && self.touches(end - 1)).then_some(Bracket::Given);
        (Class::Annotation, end - index)
    }

    /// True when the bracket at `index` holds the parameters of a function
    /// without a name.
    fn takes(&self, index: usize, mode: Mode) -> bool {
        let end = self.past(index);
        match self.text(end) {
            _ if end == index => false,
            b"=>" => mode != Mode::Case,
            // There the body of the constructor begins.
            b"{" => mode != Mode::Initial,
            _ => self.suspends(end),
        }
    }

    fn open(&mut self, index: usize, begins: bool) -> Class {
        let operand = self.operand;
        let (head, closure) = (self.head.take(), std::mem::take(&mut self.closure));
        let cases = self.cases.take_if(|cases| *cases == index).is_some();
        let top = self.top();
        let (mode, pattern, lone) = (top.mode, top.pattern, top.lone);
        let (statements, params) = (top.holds_statements(), top.holds_params());
        let bracket = match self.text(index) {
            b"[" | b"{" if params && begins => Bracket::Named,
            b"[" if operand => Bracket::Index,
            b"[" => Bracket::List,
            b"(" => match head {
                Some(head) => head,
                None if matches!(mode, Mode::Signature | Mode::Header) => Bracket::Params,
                // `A(:b) = c`
                None if operand && (pattern || statements && self.text(self.past(index)) == b"=") => Bracket::Fields,
                None if operand => Bracket::Call,
                None if !pattern && self.takes(index, mode) => Bracket::Params,
                None => Bracket::Group,
            },
            _ if closure => Bracket::Closure,
            _ if mode == Mode::Signature || mode == Mode::Initial && operand => Bracket::Block,
            _ if mode == Mode::Header => Bracket::Members,
            _ if cases => Bracket::Cases,
            _ if statements && begins && !pattern => Bracket::Block,
            _ => Bracket::Table,
        };
        let mut frame = Frame::new(bracket, index);
        match bracket {
            Bracket::Given => self.top().start = begins,
            Bracket::Group | Bracket::Fields | Bracket::List | Bracket::Table if pattern || bracket == Bracket::Fields => {
                (frame.patterns, frame.lones) = (true, lone);
                frame.begin();
            }
            Bracket::Head => match self.text(index.wrapping_sub(1)) {
                b"for" => {
                    frame.turn = self.turn(index);
                    frame.begin();
                    let destructures = frame.turn.is_some() && self.past(index + 1) == frame.turn.unwrap_or(0);
                    (frame.pattern, frame.lone) = (destructures, destructures);
                }
                b"catch" => {
                    frame.lones = true;
                    frame.begin();
                }
                _ => {}
            },
            Bracket::Members => frame.values = std::mem::take(&mut self.enumerates),
            _ => {}
        }
        self.frames.push(frame);
        Class::Open(bracket)
    }

    /// The `in` of the `for` whose head opens at `index`.
    fn turn(&self, index: usize) -> Option<usize> {
        let (mut at, end) = (index + 1, self.past(index).saturating_sub(1));
        while at < end {
            match self.text(at) {
                b"in" => return Some(at),
                b";" | b"=" => return None,
                _ => at = self.past(at).max(at + 1),
            }
        }
        None
    }

    fn close(&mut self, index: usize) -> Class {
        let open = self.mates[index];
        match self.frames.iter().rposition(|frame| frame.open == open && open != index) {
            Some(at) => {
                let bracket = self.frames[at].bracket;
                self.frames.truncate(at);
                let mode = self.top().mode;
                self.closure = bracket == Bracket::Params && !matches!(mode, Mode::Signature | Mode::Header);
                Class::Close(bracket)
            }
            None => Class::Other,
        }
    }

    /// Remembers what the token at `index` means for the next one.
    fn follow(&mut self, class: Class, index: usize) {
        let another = class == Class::Comma && self.is_name(index + 1);
        let word = self.text(index);
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Unquote | Class::Postfix => true,
            Class::Declared | Class::Item | Class::Implied | Class::Cascade => true,
            Class::Close(bracket) => {
                !matches!(bracket, Bracket::Head | Bracket::Block | Bracket::Members | Bracket::Params | Bracket::Named | Bracket::Given)
            }
            _ => false,
        };
        self.last = class;
        if !matches!(class, Class::Close(Bracket::Params) | Class::Modifier) {
            self.closure = false;
        }
        let top = self.frames.last_mut().expect("the file has a frame");
        let statements = top.holds_statements();
        match class {
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Close(Bracket::Block | Bracket::Members) if statements => top.begin(),
            Class::Close(Bracket::Head) => top.start = statements,
            Class::Arrow => (top.mode, top.pattern) = (Mode::Plain, false),
            Class::Assign => (top.pattern, top.lone) = (false, top.lones),
            Class::Label => top.begin(),
            Class::Colon if top.mode == Mode::Case => top.begin(),
            Class::Colon => (top.pattern, top.start) = (false, false),
            Class::End => {
                top.values = false;
                top.begin();
            }
            Class::Prefix if top.pattern => top.start = matches!(word, b"var" | b"final" | b":" | b"..."),
            Class::Pair | Class::Infix(Level::Both | Level::Either) if top.pattern => top.start = true,
            Class::Comma if top.patterns || top.holds_params() || top.values || top.lones => top.begin(),
            Class::Comma if top.declares && another => top.name = Some((index + 1, Class::Declared)),
            Class::Comma => top.choices = 0,
            _ => {}
        }
    }
}
