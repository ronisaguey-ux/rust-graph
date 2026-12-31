//! Where each Groovy token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Groovy token is depends on what stands around it: a line ends a
//! statement or goes on in the next, `a b` calls `a` and `A b` declares `b`,
//! `{` opens statements, a type or a closure, `[` a list or an index. The
//! cutter has the whole file with its brackets paired, so it looks at what
//! follows and decides each of these once. Neither reader has to, and both cut a
//! file at the same places.
//!
//! What names nothing that runs is one token: a type with its arguments, `as T`,
//! a cast, a label, `throws A, B`, an import.

use super::groovy_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A `;`, or the end of a line that ends a statement.
    End,
    Name,
    /// The `a` of `a: b`, and of `a = b` in an annotation.
    Key,
    /// A number, `null`, a basic type, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a.b`
    Reference,
    Keyword,
    Package,
    Import,
    /// `static`, `def`, `throws A`: what stands before a declaration or after
    /// its parameters.
    Modifier,
    Label,
    /// `@A.B`
    Annotation,
    /// Before the name it declares, after `new`, and what a type extends.
    Type,
    /// The name of a variable, a parameter or a type.
    Declared,
    /// The name of a method.
    Routine,
    /// A value of an `enum`.
    Item,
    /// The `a` of `a b, c`: what follows are its arguments.
    Caller,
    /// The `c` of `a(b) c d`, a method of what stands before it.
    Link,
    /// The `c` of `a b c d`.
    Chain,
    /// The `a` of `a -> b`.
    Parameter,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// After a `case`, in an `assert`, and the `in` of a `for`.
    Colon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, also a cast.
    Prefix,
    /// `++`, `as T`, `instanceof T`
    Postfix,
    /// What stands before a member: `.`, `?.`, `*.`, `.&`, `::`.
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    /// The arguments of an annotation.
    Given,
    List,
    Index,
    /// The parameters of a method, of a record or of a lambda.
    Params,
    /// What a statement tests, goes through or catches.
    Head,
    Block,
    /// The body of a type.
    Members,
    /// The body of a type without a name, and of a value of an `enum`.
    Nested,
    Closure,
    /// A closure that names its parameters.
    Taking,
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
    /// After the name of a method, before its body.
    Signature,
    /// After `class` and its like, before the body.
    Header,
    Case,
    Assert,
    /// The `while` after the body of a `do`.
    Until,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement or a parameter begins here.
    start: bool,
    mode: Mode,
    /// A modifier has been read, so a name may be declared without a type.
    storage: bool,
    /// A name that stands alone is declared: `(a, b) -> c`, `catch (a)`.
    lone: bool,
    /// The statement declares, so a name after a comma is declared too.
    declares: bool,
    /// The arguments of a call without brackets are being read.
    command: bool,
    /// The values of an `enum` are being read.
    values: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The name that is declared, and how.
    name: Option<(usize, Class)>,
    /// The `in` or the `:` of a `for`, the `->` of a closure.
    turn: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        Frame {
            bracket,
            open,
            start: !matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Given | Bracket::List | Bracket::Index),
            mode: Mode::Plain,
            storage: false,
            lone: matches!(bracket, Bracket::Params | Bracket::Taking),
            declares: false,
            command: false,
            values: false,
            choices: 0,
            name: None,
            turn: None,
        }
    }

    /// The next statement or the next parameter begins.
    fn begin(&mut self) {
        (self.start, self.mode, self.name, self.choices) = (true, Mode::Plain, None, 0);
        (self.storage, self.declares, self.command) = (false, false, false);
    }

    fn holds_statements(&self) -> bool {
        let takes = self.bracket == Bracket::Taking && self.turn.is_none();
        takes || matches!(self.bracket, Bracket::Block | Bracket::Members | Bracket::Nested | Bracket::Closure | Bracket::Code)
    }

    fn holds_members(&self) -> bool {
        matches!(self.bracket, Bracket::Members | Bracket::Nested)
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
    /// True for the first token of a line.
    fresh: Vec<bool>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// A line that ends here ends the statement.
    done: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// The `{` of a type without a name, after the arguments of its `new`.
    nested: Option<usize>,
    /// The `while` after each `do { ... }`.
    untils: Vec<usize>,
    found: Vec<Token>,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let raw = scan(src);
    let half = raw.len() / 2 + 1;
    let (mut code, mut gaps, mut fresh, mut line) = (
        Vec::with_capacity(half),
        Vec::with_capacity(half),
        Vec::with_capacity(half),
        true,
    );
    for token in raw {
        if matches!(token.sort, Sort::Blank | Sort::Comment) {
            line |= token.sort == Sort::Blank && src[token.start..token.end].contains(&b'\n');
            gaps.push(token);
        } else {
            code.push(token);
            fresh.push(std::mem::take(&mut line));
        }
    }
    let code_len = code.len();
    let mates = pairs(src, &code);
    let mut cutter = Cutter {
        src,
        generics: vec![None; code.len()],
        code,
        mates,
        fresh,
        frames: vec![Frame::new(Bracket::Block, usize::MAX)],
        last: Class::End,
        operand: false,
        done: false,
        head: None,
        nested: None,
        untils: Vec::new(),
        found: Vec::with_capacity(code_len),
    };
    cutter.pair_generics();
    let (mut index, mut ends) = (0, Vec::with_capacity(code_len / 8 + 4));
    while index < cutter.code.len() {
        if cutter.breaks(index) {
            ends.push(cutter.code[index].start);
            cutter.top().values = false;
            cutter.top().begin();
            (cutter.operand, cutter.last) = (false, Class::End);
        }
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        cutter.found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index);
        index += count;
    }
    join(src, cutter.found, gaps, ends)
}

/// The tokens with what stands between them. `ends` are the tokens before which
/// a line ends the statement.
fn join(src: &[u8], found: Vec<Token>, gaps: Vec<Raw>, ends: Vec<usize>) -> Vec<Token> {
    let (mut all, mut gaps, mut ends) = (Vec::with_capacity(found.len() + gaps.len()), gaps.into_iter().peekable(), ends.into_iter().peekable());
    for token in found {
        let mut ended = ends.next_if_eq(&token.start).is_none();
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.end) {
            // A comment in `Map<A, /* b */ B>` is part of that token.
            if gap.start < token.start {
                let class = match gap.sort {
                    Sort::Comment => Class::Comment,
                    _ if !ended && src[gap.start..gap.end].contains(&b'\n') => Class::End,
                    _ => Class::Blank,
                };
                ended |= class == Class::End;
                all.push(Token { class, start: gap.start, end: gap.end });
            }
        }
        all.push(token);
    }
    all.extend(gaps.map(|gap| {
        let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
        Token { class, start: gap.start, end: gap.end }
    }));
    all
}

fn is_basic(word: &[u8]) -> bool {
    matches!(
        word,
        b"void" | b"boolean" | b"byte" | b"char" | b"short" | b"int" | b"long" | b"float" | b"double"
    )
}

fn is_known(word: &[u8]) -> bool {
    matches!(word, b"true" | b"false" | b"null")
}

fn is_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"def" | b"private" | b"protected" | b"public" | b"static" | b"final" | b"abstract" | b"synchronized" | b"transient"
            | b"volatile" | b"native" | b"strictfp" | b"default"
    )
}

/// The words between two values.
fn is_infix(word: &[u8]) -> bool {
    matches!(word, b"in" | b"as" | b"instanceof")
}

/// The words only a statement begins with, or a part of one.
fn is_statement(word: &[u8]) -> bool {
    matches!(
        word,
        b"package" | b"import" | b"class" | b"interface" | b"enum" | b"if" | b"else" | b"while" | b"do" | b"for" | b"case" | b"try"
            | b"catch" | b"finally" | b"return" | b"throw" | b"break" | b"continue" | b"assert" | b"extends" | b"implements"
            | b"throws"
    )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_basic(word)
        || is_known(word)
        || is_modifier(word)
        || is_infix(word)
        || is_statement(word)
        || matches!(word, b"switch" | b"new" | b"this" | b"super")
}

/// The operators that a member follows.
fn is_dot(op: &[u8]) -> bool {
    matches!(op, b"." | b"?." | b"??." | b"*." | b"*?." | b".&" | b".@" | b"?.@" | b"::")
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

    /// True for what `var` and `sealed` stand before, on the same line.
    fn starts_name(&self, index: usize) -> bool {
        !self.is_fresh(index) && (self.is_name(index) || matches!(self.text(index), b"class" | b"interface" | b"("))
    }

    fn is_fresh(&self, index: usize) -> bool {
        self.fresh.get(index).copied().unwrap_or(true)
    }

    /// The index after the bracket at `index`, or `index` if none opens there.
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |mate| if *mate > index { mate + 1 } else { index })
    }

    /// True when the tokens at `index` and after it touch.
    fn touches(&self, index: usize) -> bool {
        self.code.get(index + 1).is_some_and(|next| next.start == self.code[index].end)
    }

    /// The index after the rest of the line.
    fn line_end(&self, index: usize) -> usize {
        let mut end = index + 1;
        while end < self.code.len() && !self.is_fresh(end) && !matches!(self.text(end), b";" | b"}") {
            end += 1;
        }
        end
    }

    /// Finds the `<` and the `>` around the arguments of a type: nothing stands
    /// between them that no type holds.
    fn pair_generics(&mut self) {
        let mut open = Vec::new();
        for index in 0..self.code.len() {
            let word = self.text(index);
            match self.sort(index) {
                Sort::Word if !is_reserved(word) || is_basic(word) || matches!(word, b"extends" | b"super") => {}
                Sort::Operator => match word {
                    b"<" => open.push(index),
                    b">" => {
                        if let Some(start) = open.pop() {
                            self.generics[start] = Some(index + 1);
                        }
                    }
                    b"." | b"," | b"?" | b"&" | b"[" | b"]" | b"@" => {}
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
        let mut at = index;
        if is_basic(self.text(at)) {
            at += 1;
        } else if self.is_name(at) {
            at = self.arguments(at + 1);
            while self.text(at) == b"." && self.is_name(at + 1) {
                at = self.arguments(at + 2);
            }
        } else {
            return None;
        }
        while self.text(at) == b"[" && self.mates[at] == at + 1 {
            at += 2;
        }
        Some(if self.text(at) == b"..." { at + 1 } else { at })
    }

    /// True for what only a type looks like: `int`, `Foo`, `a.Foo`, `a[]`.
    fn is_type(&self, index: usize, end: usize) -> bool {
        let last = self.code[index..end].iter().rfind(|token| token.sort == Sort::Word);
        is_basic(self.text(index))
            || matches!(self.text(end - 1), b">" | b"]" | b"...")
            || last.is_some_and(|token| self.src[token.start].is_ascii_uppercase())
    }

    /// True when a value may start at `index`, on the line of what is before.
    fn starts_value(&self, index: usize) -> bool {
        if self.is_fresh(index) {
            return false;
        }
        let word = self.text(index);
        match self.sort(index) {
            Sort::Word => !is_infix(word) && !is_statement(word) && !is_modifier(word),
            Sort::Number | Sort::Text | Sort::Quote => true,
            Sort::Operator => word == b"~" || word == b"!" && !self.negates(index),
            _ => false,
        }
    }

    /// `!in`, `!instanceof`
    fn negates(&self, index: usize) -> bool {
        self.text(index) == b"!" && self.touches(index) && matches!(self.text(index + 1), b"in" | b"instanceof")
    }

    /// True when the line before `index` ends a statement.
    fn breaks(&mut self, index: usize) -> bool {
        if !self.fresh[index] || !(self.operand || self.done) || !self.top().holds_statements() {
            return false;
        }
        let (word, mode, choices) = (self.text(index), self.top().mode, self.top().choices);
        !match self.sort(index) {
            Sort::Word => match word {
                b"else" | b"catch" | b"finally" | b"in" | b"as" | b"instanceof" => true,
                b"while" => self.untils.last() == Some(&index),
                b"throws" => mode == Mode::Signature,
                b"extends" | b"implements" | b"permits" => mode == Mode::Header,
                _ => false,
            },
            Sort::Operator => match word {
                b"{" => matches!(mode, Mode::Signature | Mode::Header),
                b"(" | b"[" | b"@" | b"+" | b"-" | b"~" | b"++" | b"--" | b"*:" => false,
                b"!" => self.negates(index),
                b"<" => self.generics[index].is_none(),
                b":" => choices > 0,
                _ => true,
            },
            Sort::CodeEnd => true,
            _ => false,
        }
    }

    /// What the token at `index` is, and how many it takes together.
    fn class(&mut self, index: usize) -> (Class, usize) {
        if let Some((_, class)) = self.top().name.take_if(|(name, _)| *name == index) {
            return (class, 1);
        }
        let paired = self.mates[index] != index;
        let begins = self.top().start;
        match self.sort(index) {
            Sort::Word if self.last == Class::Dot => (self.caller(index), 1),
            Sort::Word => self.word(index),
            Sort::Operator => self.operator(index),
            Sort::Text if self.last == Class::Dot => (Class::Name, 1),
            Sort::Text if begins && self.declaration(index) => (Class::Routine, 1),
            Sort::Number | Sort::Text if self.is_key(index) => (Class::Key, 1),
            sort => {
                self.top().start = false;
                let class = match sort {
                    Sort::Number => Class::Constant,
                    Sort::Text => Class::Text,
                    Sort::Quote if paired => Class::Quote,
                    Sort::Unquote if paired => Class::Unquote,
                    Sort::Piece => Class::Piece,
                    Sort::Reference => Class::Reference,
                    Sort::Code if paired => {
                        self.frames.push(Frame::new(Bracket::Code, index));
                        Class::Open(Bracket::Code)
                    }
                    Sort::CodeEnd => self.close(index),
                    Sort::Other => Class::Other,
                    _ => Class::Broken,
                };
                (class, 1)
            }
        }
    }

    /// `a: b`, and `a = b` in an annotation.
    fn is_key(&mut self, index: usize) -> bool {
        let after = self.text(index + 1);
        let top = self.top();
        let given = top.bracket == Bracket::Given && after == b"=";
        given || after == b":" && top.choices == 0 && top.turn != Some(index + 1) && !matches!(top.mode, Mode::Case | Mode::Assert)
    }

    /// A name, and whether it is called without brackets.
    fn caller(&mut self, index: usize) -> Class {
        let command = self.top().command || self.top().turn == Some(index + 1);
        if command || self.text(index) == b"class" || !self.starts_value(index + 1) {
            return Class::Name;
        }
        self.top().command = true;
        Class::Caller
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let (word, after) = (self.text(index), self.text(index + 1));
        let until = word == b"while" && self.untils.pop_if(|until| *until == index).is_some();
        if until || matches!(word, b"else" | b"catch" | b"finally") {
            self.top().begin();
        }
        if self.top().turn == Some(index) {
            return (Class::Colon, 1);
        }
        if self.last == Class::Keyword && self.text(index.wrapping_sub(1)) == b"new" {
            return self.type_end(index).map_or((Class::Constant, 1), |end| (Class::Type, end - index));
        }
        if self.top().start {
            if let Some(found) = self.opening(index, until) {
                return found;
            }
        }
        if let Some(found) = self.trailer(index) {
            return found;
        }
        if self.is_key(index) {
            return (Class::Key, 1);
        }
        let class = match word {
            b"in" if self.operand => Class::Infix(Level::Compare),
            b"as" | b"instanceof" if self.operand => {
                return (Class::Postfix, self.type_end(index + 1).map_or(1, |end| end - index));
            }
            b"new" => Class::Keyword,
            b"switch" if after == b"(" => {
                self.head = Some(Bracket::Head);
                Class::Keyword
            }
            _ if is_basic(word) || is_known(word) => Class::Constant,
            _ if after == b"->" && self.top().turn != Some(index + 1) && !self.operand => Class::Parameter,
            _ if self.operand && self.top().command => Class::Chain,
            _ if self.operand => {
                self.top().command = true;
                Class::Link
            }
            b"this" | b"super" => Class::Name,
            _ if self.is_name(index) => self.caller(index),
            _ => Class::Constant,
        };
        (class, 1)
    }

    /// The words after the parameters of a method or in the header of a type.
    fn trailer(&mut self, index: usize) -> Option<(Class, usize)> {
        let word = self.text(index);
        match self.top().mode {
            Mode::Signature if word == b"throws" => {
                let mut end = index + 1;
                while let Some(next) = self.type_end(end) {
                    end = next + usize::from(self.text(next) == b",");
                }
                Some((Class::Modifier, end - index))
            }
            // `String a() default "b"`
            Mode::Signature if word == b"default" => Some((Class::Modifier, self.line_end(index) - index)),
            Mode::Header if matches!(word, b"extends" | b"implements" | b"permits") => Some((Class::Keyword, 1)),
            Mode::Header => self.type_end(index).map(|end| (Class::Type, end - index)),
            _ => None,
        }
    }

    /// The word a statement or a parameter begins with.
    fn opening(&mut self, index: usize, until: bool) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        if self.top().holds_statements() {
            if self.top().values && self.is_name(index) {
                self.top().start = false;
                return Some((Class::Item, 1));
            }
            if let Some(found) = self.statement(index, until) {
                return Some(found);
            }
        }
        let modifies = is_modifier(word) && !(word == b"synchronized" && after == b"(");
        // `var`, `sealed` and `record` are names wherever they can be.
        if modifies || matches!(word, b"var" | b"sealed") && self.starts_name(index + 1) {
            self.top().storage = true;
            return Some((Class::Modifier, 1));
        }
        if self.declaration(index) {
            let name = self.top().name;
            return match self.top().name.take_if(|(name, _)| *name == index) {
                Some((_, class)) => Some((class, 1)),
                None => name.map(|(name, _)| (Class::Type, name - index)),
            };
        }
        self.top().start = false;
        None
    }

    /// Looks for the name that is declared at `index` or after the type there.
    fn declaration(&mut self, index: usize) -> bool {
        let found = self.declared(index);
        if let Some((name, class)) = found {
            // A text is taken at once.
            let waits = self.sort(index) != Sort::Text;
            let top = self.top();
            (top.start, top.name, top.declares) = (false, waits.then_some((name, class)), class == Class::Declared);
        }
        found.is_some()
    }

    fn declared(&mut self, index: usize) -> Option<(usize, Class)> {
        let top = self.top();
        let (storage, lone, turn) = (top.storage, top.lone, top.turn);
        let (statement, members) = (top.holds_statements(), top.holds_members());
        let caught = top.bracket == Bracket::Head && lone;
        let ends = |next: usize| {
            matches!(self.text(next), b"=" | b"," | b";" | b")" | b"}" | b"->" | b"") || turn == Some(next) || statement && self.is_fresh(next)
        };
        let runs = |open: usize| matches!(self.text(self.past(open)), b"{" | b"throws");
        let mut end = self.type_end(index);
        while let Some(next) = end.filter(|next| caught && self.text(*next) == b"|") {
            end = self.type_end(next + 1);
        }
        let named = |name: usize| self.is_name(name) || self.sort(name) == Sort::Text && self.text(name + 1) == b"(";
        if let Some(name) = end.filter(|name| named(*name) && !(statement && self.is_fresh(*name))) {
            let known = storage || members || !statement || self.is_type(index, name);
            return match self.text(name + 1) {
                b"(" if statement && (storage || members || known && runs(name + 1)) => Some((name, Class::Routine)),
                b"(" => None,
                _ if known && (storage || members || ends(name + 1)) => Some((name, Class::Declared)),
                _ => None,
            };
        }
        match self.text(index + 1) {
            _ if !named(index) => None,
            b"(" if statement && (storage || members && runs(index + 1)) => Some((index, Class::Routine)),
            b"(" => None,
            _ if (storage || lone) && ends(index + 1) || turn == Some(index + 1) => Some((index, Class::Declared)),
            _ => None,
        }
    }

    fn statement(&mut self, index: usize, until: bool) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        let (mut mode, mut start, mut class, mut count) = (Mode::Plain, false, Class::Keyword, 1);
        let third = self.text(index + 2);
        match word {
            b"package" | b"import" if self.is_name(index + 1) || after == b"static" => {
                class = if word == b"import" { Class::Import } else { Class::Package };
                count = self.line_end(index) - index;
            }
            b"class" | b"interface" | b"enum" => mode = Mode::Header,
            b"trait" if self.is_name(index + 1) && matches!(third, b"{" | b"extends" | b"implements" | b"<") => mode = Mode::Header,
            b"record" if self.is_name(index + 1) && third == b"(" && matches!(self.text(self.past(index + 2)), b"{" | b"implements") => {
                mode = Mode::Header;
            }
            b"while" if until => (mode, self.head) = (Mode::Until, Some(Bracket::Head)),
            b"if" | b"while" | b"for" | b"switch" | b"catch" | b"synchronized" if after == b"(" => self.head = Some(Bracket::Head),
            b"else" | b"finally" => start = true,
            b"try" => (start, self.head) = (true, (after == b"(").then_some(Bracket::Head)),
            b"do" => {
                start = true;
                let end = self.past(index + 1);
                if after == b"{" && self.text(end) == b"while" {
                    self.untils.push(end);
                }
            }
            b"case" => mode = Mode::Case,
            b"default" if matches!(after, b":" | b"->") => mode = Mode::Case,
            b"return" | b"throw" => {}
            b"assert" => mode = Mode::Assert,
            b"break" | b"continue" => {
                class = Class::Constant;
                count += usize::from(self.is_name(index + 1) && !self.is_fresh(index + 1));
            }
            _ if after == b":" && (self.is_name(index) || word == b"default") => return Some((Class::Label, 2)),
            _ => return None,
        }
        let named = mode == Mode::Header && self.is_name(index + 1);
        let top = self.top();
        (top.start, top.mode, top.name) = (start, mode, named.then_some((index + 1, Class::Declared)));
        Some((class, count))
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let (op, after, operand) = (self.text(index), self.text(index + 1), self.operand);
        if op == b"@" && self.sort(index + 1) == Sort::Word {
            return self.annotation(index);
        }
        if self.top().start && op == b"<" {
            if let Some(end) = self.generics[index] {
                self.top().storage = true;
                return (Class::Modifier, end - index);
            }
        }
        if op == b"<" && self.top().mode == Mode::Header {
            return (Class::Modifier, self.arguments(index).max(index + 1) - index);
        }
        // `f(List<A>)`
        if op == b"<" && operand && matches!(self.text(self.arguments(index)), b")" | b"," | b"." | b"]") {
            return (Class::Postfix, self.arguments(index) - index);
        }
        let begins = std::mem::replace(&mut self.top().start, false);
        let choices = self.top().choices;
        let class = match op {
            b"(" if self.casts(index) => return (Class::Prefix, self.past(index) - index),
            b"(" | b"[" | b"{" => {
                self.top().start = begins;
                self.open(index)
            }
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" => {
                self.top().start = begins;
                let goes_on = matches!(after, b"else" | b"catch" | b"finally") || self.untils.last() == Some(&(index + 1));
                if goes_on { Class::Blank } else { Class::End }
            }
            b":" if self.top().turn == Some(index) => Class::Colon,
            b":" if choices > 0 => Class::Otherwise,
            // `[:]`
            b":" if after == b"]" && !operand => Class::Constant,
            b":" if matches!(self.top().mode, Mode::Case | Mode::Assert) => Class::Colon,
            b":" => Class::Pair,
            // `a?[0]`
            b"?" if operand && after == b"[" && self.touches(index) && self.touches(index - 1) => Class::Postfix,
            b"?" if operand => Class::Choice,
            b"->" if self.top().mode == Mode::Case => Class::Colon,
            b"->" => Class::Arrow,
            _ if is_dot(op) && operand => return (Class::Dot, self.arguments(index + 1) - index),
            b"=" if self.top().bracket == Bracket::Given => Class::Pair,
            b"++" | b"--" if operand => Class::Postfix,
            b"!" if operand && self.negates(index) && after == b"in" => return (Class::Infix(Level::Compare), 2),
            b"!" if operand && self.negates(index) => {
                return (Class::Postfix, self.type_end(index + 2).map_or(2, |end| end - index));
            }
            b">" => return self.closer(index),
            b"!" | b"~" | b"+" | b"-" | b"++" | b"--" | b"*" | b"**" | b"*:" if !operand => Class::Prefix,
            _ => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
        };
        (class, 1)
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

    /// `@A.B(c)`, `@interface A { ... }`
    fn annotation(&mut self, index: usize) -> (Class, usize) {
        if self.text(index + 1) == b"interface" {
            let named = self.is_name(index + 2);
            let top = self.top();
            (top.start, top.mode, top.name) = (false, Mode::Header, named.then_some((index + 2, Class::Declared)));
            return (Class::Keyword, 2);
        }
        let mut end = index + 2;
        while self.text(end) == b"." && self.sort(end + 1) == Sort::Word {
            end += 2;
        }
        self.head = (self.text(end) == b"(").then_some(Bracket::Given);
        (Class::Annotation, end - index)
    }

    /// True for a type in brackets with a value after them.
    fn casts(&self, index: usize) -> bool {
        let (end, first) = (self.past(index), index + 1);
        let typed = self.type_end(first).is_some_and(|last| last + 1 == end && self.is_type(first, last));
        if !typed || self.head.is_some() || self.operand || self.last == Class::Routine || self.is_fresh(end) {
            return false;
        }
        let word = self.text(end);
        self.starts_value(end) || matches!(word, b"(" | b"[" | b"{") || is_basic(self.text(first)) && word == b"-"
    }

    fn open(&mut self, index: usize) -> Class {
        let (operand, last, end) = (self.operand, self.last, self.past(index));
        let (head, nested) = (self.head.take(), self.nested.take_if(|nested| *nested == index).is_some());
        let turn = if self.text(index) == b"{" { self.arrow(index) } else { None };
        let top = self.top();
        let start = std::mem::replace(&mut top.start, false);
        let begins = start && top.holds_statements();
        let (mode, values, storage) = (top.mode, top.values, top.storage);
        let bracket = match self.text(index) {
            b"[" if operand => Bracket::Index,
            b"[" => Bracket::List,
            b"(" => match head {
                Some(head) => head,
                None if matches!(mode, Mode::Signature | Mode::Header) => Bracket::Params,
                None if operand => Bracket::Call,
                None if self.text(end) == b"->" => Bracket::Params,
                None => Bracket::Group,
            },
            _ if mode == Mode::Signature => Bracket::Block,
            _ if mode == Mode::Header => Bracket::Members,
            _ if nested || values && operand => Bracket::Nested,
            _ if last == Class::Type => Bracket::List,
            _ if turn.is_some() => Bracket::Taking,
            _ if begins => Bracket::Block,
            _ => Bracket::Closure,
        };
        if bracket == Bracket::Call && last == Class::Type && self.text(end) == b"{" && !self.is_fresh(end) {
            self.nested = Some(end);
        }
        let mut frame = Frame::new(bracket, index);
        match bracket {
            Bracket::Given => self.top().start = start,
            // `def (a, b) = c`
            Bracket::Group if storage => (frame.start, frame.lone) = (true, true),
            Bracket::Head => match self.text(index.wrapping_sub(1)) {
                b"for" => frame.turn = self.turn(index),
                b"catch" => frame.lone = true,
                b"try" => {}
                _ => frame.start = false,
            },
            Bracket::Taking => frame.turn = turn,
            Bracket::Members => frame.values = self.enumerates(index),
            _ => {}
        }
        self.frames.push(frame);
        Class::Open(bracket)
    }

    /// True for the body of an `enum`: the word stands before the name, which
    /// only interfaces may follow.
    fn enumerates(&self, index: usize) -> bool {
        let mut at = index;
        while at > 0 && !matches!(self.text(at), b"enum" | b"class" | b"interface" | b"trait" | b"record" | b";" | b"}") {
            at -= 1;
        }
        self.text(at) == b"enum"
    }

    /// The `in` or the `:` of the `for` whose head opens at `index`.
    fn turn(&self, index: usize) -> Option<usize> {
        let (mut at, end) = (index + 1, self.past(index).saturating_sub(1));
        while at < end {
            match self.text(at) {
                b"in" | b":" => return Some(at),
                b";" | b"=" | b"?" => return None,
                b"<" => at = self.arguments(at).max(at + 1),
                _ => at = self.past(at).max(at + 1),
            }
        }
        None
    }

    /// The `->` of the closure that opens at `index`, if it names parameters.
    fn arrow(&self, index: usize) -> Option<usize> {
        let (mut at, end) = (index + 1, self.past(index).saturating_sub(1));
        while at < end {
            if self.is_fresh(at) && at > index + 1 && self.text(at - 1) != b"," {
                return None;
            }
            at = match (self.sort(at), self.text(at)) {
                (Sort::Operator, b"->") => return Some(at),
                (Sort::Operator, b"(" | b"[") => self.past(at).max(at + 1),
                (Sort::Operator, b"," | b"=" | b"." | b"<" | b">" | b"?" | b"..." | b"@" | b"-") => at + 1,
                (Sort::Word, word) if !is_statement(word) || word == b"extends" => at + 1,
                (Sort::Number | Sort::Text, _) => at + 1,
                _ => return None,
            };
        }
        None
    }

    fn close(&mut self, index: usize) -> Class {
        let open = self.mates[index];
        match self.frames.iter().rposition(|frame| frame.open == open && open != index) {
            Some(at) => {
                let bracket = self.frames[at].bracket;
                self.frames.truncate(at);
                Class::Close(bracket)
            }
            None => Class::Other,
        }
    }

    /// Remembers what the token at `index` means for the next one.
    fn follow(&mut self, class: Class, index: usize) {
        let made = self.last == Class::Keyword && class == Class::Type && self.text(index.wrapping_sub(1)) == b"new";
        let another = class == Class::Comma && self.is_name(index + 1);
        let word = self.text(index);
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Unquote | Class::Postfix => true,
            Class::Declared | Class::Item => true,
            Class::Link | Class::Chain => !self.starts_value(index + 1),
            Class::Close(bracket) => !matches!(bracket, Bracket::Head | Bracket::Block | Bracket::Members | Bracket::Params | Bracket::Given),
            _ => made,
        };
        self.done = match class {
            Class::Package | Class::Import => true,
            Class::Keyword => word == b"return",
            Class::Type | Class::Modifier => matches!(self.top().mode, Mode::Header | Mode::Signature),
            Class::Close(Bracket::Params) => true,
            _ => false,
        };
        self.last = class;
        let top = self.frames.last_mut().expect("the file has a frame");
        let statements = top.holds_statements();
        if class == Class::Comma {
            top.choices = 0;
        }
        match class {
            Class::Routine => top.mode = Mode::Signature,
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Close(Bracket::Block | Bracket::Members) if statements => top.begin(),
            Class::Close(Bracket::Head) if top.mode == Mode::Until => self.operand = true,
            Class::Close(Bracket::Head) => top.start = true,
            // What stands after the parameters of a closure are statements.
            Class::Arrow if top.turn == Some(index) => {
                (top.turn, top.lone) = (None, false);
                top.begin();
            }
            Class::Arrow | Class::Assign => top.command = false,
            Class::Label => top.begin(),
            Class::Colon if top.mode == Mode::Case => top.begin(),
            Class::End => {
                top.values &= word != b";";
                top.begin();
            }
            Class::Comma if matches!(top.bracket, Bracket::Params | Bracket::Taking) && !statements || top.lone => top.begin(),
            Class::Comma if top.values => top.begin(),
            Class::Comma if top.declares && another => top.name = Some((index + 1, Class::Declared)),
            _ => {}
        }
    }
}
