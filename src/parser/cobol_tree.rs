//! What the statements of COBOL mean, for both of its readers: `cobol.rs` from
//! tokens and `src/deep_facts/cobol.rs` from the CST.
//!
//! A reader hands over the words, names and operators of a statement in order.
//! Which of the names are written is known by the words between them, which each
//! verb has its own of.

use super::d_tree::{Expr, Module, Node, Routine};
use std::collections::HashMap;

/// One of the things a statement is made of.
pub(crate) enum Part {
    /// A word of the language, in capitals. Also what is a name in SQL.
    Word(String),
    Value(Expr),
    /// `(a b)`: a subscript, a condition or the value of an option.
    Group(Vec<Part>, u32, u32),
    Mark(String),
    /// A `COPY` between the others.
    Copy(Expr),
}

pub(crate) fn name(text: &[u8]) -> String {
    String::from_utf8_lossy(text).to_lowercase()
}

pub(crate) fn word(text: &[u8]) -> String {
    String::from_utf8_lossy(text).to_uppercase()
}

/// What stands in the quotes of `'ABC'`. Only a program or a method is meant by
/// it, so the case of its letters says nothing.
pub(crate) fn literal(text: &[u8]) -> Node {
    let open = text.iter().position(|byte| matches!(byte, b'"' | b'\'')).unwrap_or(0);
    let inner = text.get(open + 1..text.len().saturating_sub(1)).unwrap_or_default();
    Node::Text(name(inner.trim_ascii()))
}

/// `f OF b OF a (i) (1:2)`: the path is `a.b.f`.
pub(crate) fn reference(names: &[String], groups: Vec<Vec<Part>>, line: u32, end: u32) -> Expr {
    let mut path = names.iter().rev();
    let first = Node::Name(path.next().cloned().unwrap_or_default());
    let whole = path.fold(Expr::new(first, line, line), |owner, name| Expr::new(Node::Member(Box::new(owner), name.clone(), line), line, line));
    groups.into_iter().fold(whole, |base, group| Expr::new(Node::Index(Box::new(base), values(group)), line, end))
}

/// `FUNCTION MAX (a b + 1)`, and the part of its result that `(1:4)` takes.
pub(crate) fn function(name: String, groups: Vec<Vec<Part>>, line: u32, end: u32) -> Expr {
    let mut groups = groups.into_iter().peekable();
    let is_part = |group: &Vec<Part>| group.iter().any(|part| matches!(part, Part::Mark(mark) if mark == ":"));
    let args = groups.next_if(|group| !is_part(group)).map_or_else(Vec::new, combined);
    let callee = Expr::new(Node::Name(name), line, line);
    let called = Expr::new(Node::Call(Box::new(callee), args), line, end);
    groups.fold(called, |base, group| Expr::new(Node::Index(Box::new(base), values(group)), line, end))
}

/// The values among the parts, each for itself.
fn values(parts: Vec<Part>) -> Vec<Expr> {
    let value = |part| match part {
        Part::Value(value) | Part::Copy(value) => Some(value),
        Part::Group(parts, line, end) => Some(Expr::list(values(parts), false, line, end)),
        Part::Word(_) | Part::Mark(_) => None,
    };
    parts.into_iter().filter_map(value).collect()
}

/// The values among the parts; an operator makes one of its two sides.
fn combined(parts: Vec<Part>) -> Vec<Expr> {
    let mut found: Vec<Expr> = Vec::new();
    let mut joins = false;
    for part in parts {
        if let Part::Mark(_) = part {
            joins = true;
            continue;
        }
        for value in values(vec![part]) {
            match found.pop_if(|_| joins) {
                Some(left) => found.push(Expr::infix(left, value)),
                None => found.push(value),
            }
            joins = false;
        }
    }
    found
}

/// The values of a statement, cut at the words that say what they are for.
struct Clauses(Vec<(&'static str, Vec<Expr>)>);

impl Clauses {
    /// What stands before the first of `heads` is under the empty word.
    fn new(parts: Vec<Part>, heads: &[&'static str]) -> Clauses {
        let mut found = vec![("", Vec::new())];
        for part in parts {
            let said = match &part {
                Part::Word(word) | Part::Mark(word) => heads.iter().find(|head| **head == word.as_str()),
                _ => None,
            };
            match (said, found.last_mut()) {
                (Some(head), _) => found.push((head, Vec::new())),
                (None, Some((_, held))) => held.append(&mut values(vec![part])),
                (None, None) => {}
            }
        }
        Clauses(found)
    }

    fn take(&mut self, heads: &[&str]) -> Vec<Expr> {
        self.0.iter_mut().filter(|(head, _)| heads.contains(head)).flat_map(|(_, held)| std::mem::take(held)).collect()
    }

    fn has(&self, head: &str) -> bool {
        self.0.iter().any(|(found, _)| *found == head)
    }
}

/// Where a statement stands.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub line: u32,
    pub end: u32,
}

impl At {
    fn expr(self, node: Node) -> Expr {
        Expr::new(node, self.line, self.end)
    }

    fn nothing(self) -> Expr {
        Expr::nothing(self.line, self.end)
    }

    fn merge(self, items: Vec<Expr>) -> Expr {
        Expr::list(items, false, self.line, self.end)
    }

    pub(crate) fn body(self, items: Vec<Expr>) -> Expr {
        self.expr(Node::Body(items))
    }

    /// `values` into `targets`; `adds` if what they held stays in them.
    fn assign(self, mut targets: Vec<Expr>, values: Vec<Expr>, adds: bool) -> Expr {
        targets.retain(|target| !matches!(target.node, Node::Constant | Node::Text(_)));
        if targets.is_empty() {
            return self.merge(values);
        }
        self.expr(Node::Assign(Box::new(self.merge(targets)), Box::new(self.merge(values)), adds))
    }

    fn call(self, callee: Expr, args: Vec<Expr>) -> Expr {
        self.expr(Node::Call(Box::new(callee), args))
    }

    /// The call of each paragraph that is named. `a OF b` is `a`.
    fn calls(self, names: Vec<Expr>) -> impl Iterator<Item = Expr> {
        names.into_iter().filter_map(move |name| {
            let line = name.line;
            let node = match name.node {
                Node::Member(_, name, _) | Node::Name(name) => Node::Name(name),
                _ => return None,
            };
            Some(self.call(Expr::new(node, line, line), Vec::new()))
        })
    }

    fn leave(self, value: Option<Expr>) -> Expr {
        self.expr(Node::Return(value.map(Box::new)))
    }

    /// `verb parts phrases`: any statement that holds none but in its phrases.
    pub(crate) fn statement(self, verb: &str, mut parts: Vec<Part>, phrases: Vec<Expr>) -> Expr {
        let mut items = copies(&mut parts);
        items.push(self.done(verb, parts));
        if !phrases.is_empty() {
            items.push(self.expr(Node::Branch(phrases.into_iter().map(|phrase| (None, phrase)).collect())));
        }
        Expr::list(items, true, self.line, self.end)
    }

    /// `AT END statements`, with what is copied before the first of them.
    pub(crate) fn phrase(self, mut parts: Vec<Part>, statements: Vec<Expr>) -> Expr {
        self.body(copies(&mut parts).into_iter().chain(statements).collect())
    }

    fn done(self, verb: &str, parts: Vec<Part>) -> Expr {
        match verb {
            "MOVE" => {
                let mut of = Clauses::new(parts, &["TO"]);
                self.assign(of.take(&["TO"]), of.take(&[""]), false)
            }
            "ADD" | "SUBTRACT" | "MULTIPLY" | "DIVIDE" => self.computed(Clauses::new(parts, &["TO", "FROM", "BY", "INTO", "GIVING", "REMAINDER"])),
            "COMPUTE" => {
                let mut of = Clauses::new(parts, &["=", "EQUAL"]);
                self.assign(of.take(&[""]), of.take(&["=", "EQUAL"]), false)
            }
            "SET" => {
                let mut of = Clauses::new(parts, &["TO", "UP", "DOWN"]);
                let adds = !of.has("TO");
                self.assign(of.take(&[""]), of.take(&["TO", "UP", "DOWN"]), adds)
            }
            "DISPLAY" => self.merge(Clauses::new(parts, &["UPON"]).take(&[""])),
            "INITIALIZE" => self.assign(Clauses::new(parts, &["REPLACING", "WITH", "TO", "THEN"]).take(&[""]), Vec::new(), false),
            "ACCEPT" => {
                let mut of = Clauses::new(parts, &["FROM", "AT", "LINE", "WITH", "UPON"]);
                self.assign(of.take(&[""]), of.take(&["FROM"]), false)
            }
            "STRING" => {
                let mut of = Clauses::new(parts, &["INTO"]);
                self.assign(of.take(&["INTO"]), of.take(&[""]), true)
            }
            "UNSTRING" => {
                let mut of = Clauses::new(parts, &["INTO"]);
                self.assign(of.take(&["INTO"]), of.take(&[""]), false)
            }
            "INSPECT" | "EXAMINE" | "TRANSFORM" => self.inspected(Clauses::new(parts, &["TALLYING", "FOR", "REPLACING", "CONVERTING", "FROM"])),
            "READ" | "RETURN" | "RECEIVE" => {
                let mut of = Clauses::new(parts, &["INTO", "KEY"]);
                self.assign(of.take(&["INTO"]), of.take(&["", "KEY"]), false)
            }
            "WRITE" | "REWRITE" | "RELEASE" => {
                let mut of = Clauses::new(parts, &["FROM", "AFTER", "BEFORE"]);
                let (record, from) = (of.take(&[""]), of.take(&["FROM"]));
                let Some(Node::Name(name)) = record.first().filter(|_| !from.is_empty()).map(|record| &record.node) else { return self.merge(record) };
                let written = self.expr(Node::Name(name.clone()));
                self.body(vec![self.assign(record, from, false), written])
            }
            "CALL" | "INVOKE" => self.called(verb, Clauses::new(parts, &["USING", "RETURNING", "GIVING"])),
            "GO" => {
                let mut of = Clauses::new(parts, &["DEPENDING"]);
                let on = of.take(&["DEPENDING"]);
                Expr::list(on.into_iter().chain(self.calls(of.take(&[""]))).collect(), true, self.line, self.end)
            }
            "SORT" | "MERGE" => self.sorted(Clauses::new(parts, &["ON", "ASCENDING", "DESCENDING", "COLLATING", "USING", "GIVING", "PROCEDURE", "THRU", "THROUGH"])),
            "XML" | "JSON" => {
                let mut of = Clauses::new(parts, &["FROM", "INTO", "WITH", "NAME", "SUPPRESS", "PROCEDURE", "THRU", "THROUGH", "COUNT"]);
                let run: Vec<Expr> = self.calls(of.take(&["PROCEDURE", "THRU", "THROUGH"])).collect();
                let (first, from, into, count) = (of.take(&[""]), of.take(&["FROM"]), of.take(&["INTO"]), of.take(&["COUNT"]));
                // `GENERATE a FROM b COUNT IN c`, `PARSE a INTO b`
                let done = if from.is_empty() { self.assign(into, first, false) } else { self.assign(first.into_iter().chain(count).collect(), from, false) };
                Expr::list(std::iter::once(done).chain(run).collect(), true, self.line, self.end)
            }
            "EXIT" => {
                let leaves = |part: &Part| matches!(part, Part::Word(word) if matches!(word.as_str(), "PROGRAM" | "SECTION" | "PARAGRAPH" | "FUNCTION" | "METHOD"));
                if parts.iter().any(leaves) { self.leave(None) } else { self.nothing() }
            }
            "GOBACK" => {
                let given = Clauses::new(parts, &["RETURNING", "GIVING"]).take(&["RETURNING", "GIVING"]);
                self.leave((!given.is_empty()).then(|| self.merge(given)))
            }
            "STOP" if parts.iter().any(|part| matches!(part, Part::Word(word) if word == "RUN")) => self.leave(None),
            // Their names are of paragraphs and programs.
            "ALTER" | "CANCEL" | "CONTINUE" | "NEXT" | "USE" => self.nothing(),
            "ENTRY" => {
                let mut of = Clauses::new(parts, &["USING"]);
                let name = of.take(&[""]).iter().find_map(said);
                let routine = Routine { name, params: declared(of.take(&["USING"])), ..Routine::default() };
                self.expr(Node::Routine(Box::new(routine)))
            }
            _ => self.merge(values(parts)),
        }
    }

    /// `ADD a TO b GIVING c`. Without `GIVING` the last operand holds the result.
    fn computed(self, mut of: Clauses) -> Expr {
        let results = of.take(&["GIVING", "REMAINDER"]);
        let given = !results.is_empty();
        let (first, last) = (of.take(&[""]), of.take(&["TO", "FROM", "BY", "INTO"]));
        match given {
            true => self.assign(results, first.into_iter().chain(last).collect(), false),
            false => self.assign(last, first, true),
        }
    }

    /// `INSPECT a TALLYING b FOR ALL c REPLACING ALL d BY e`
    fn inspected(self, mut of: Clauses) -> Expr {
        let changes = of.has("REPLACING") || of.has("CONVERTING") || of.has("FROM");
        let (text, count) = (of.take(&[""]), of.take(&["TALLYING"]));
        let with = of.take(&["REPLACING", "CONVERTING", "FROM"]);
        let mut items = Vec::new();
        if let Some(path) = text.first().and_then(Expr::path).filter(|_| !count.is_empty()) {
            items.push(self.assign(count, vec![self.expr(Node::Name(path))], true));
        }
        if changes {
            items.push(self.assign(text, with, true));
        }
        Expr::list(items, true, self.line, self.end)
    }

    /// `CALL 'a' USING b RETURNING c`, `INVOKE a 'b' USING c`
    fn called(self, verb: &str, mut of: Clauses) -> Expr {
        let mut first = of.take(&[""]).into_iter();
        let (Some(callee), args) = (first.next(), of.take(&["USING"])) else { return self.nothing() };
        let callee = match first.next().as_ref().and_then(said).filter(|_| verb == "INVOKE") {
            Some(method) => Expr::new(Node::Member(Box::new(callee), method, self.line), self.line, self.line),
            None => callee,
        };
        let call = self.call(callee, args);
        match of.take(&["RETURNING", "GIVING"]) {
            results if results.is_empty() => call,
            results => self.assign(results, vec![call], false),
        }
    }

    /// `SORT a ON KEY b USING c GIVING d`, `SORT a INPUT PROCEDURE b OUTPUT PROCEDURE c`
    fn sorted(self, of: Clauses) -> Expr {
        let mut items = Vec::new();
        let mut file = None;
        for (head, held) in of.0 {
            match head {
                "" => {
                    file = held.iter().find_map(Expr::path);
                    items.push(self.merge(held));
                }
                "PROCEDURE" | "THRU" | "THROUGH" => items.extend(self.calls(held)),
                "USING" | "GIVING" => {
                    let Some(file) = file.clone().map(|file| vec![self.expr(Node::Name(file))]) else { continue };
                    let (into, from) = if head == "USING" { (file, held) } else { (held, file) };
                    items.push(self.assign(into, from, false));
                }
                _ => {}
            }
        }
        Expr::list(items, true, self.line, self.end)
    }

    /// `PERFORM a THRU b VARYING c FROM 1 BY 1 UNTIL d`
    pub(crate) fn performed(self, mut parts: Vec<Part>) -> Expr {
        let mut items = copies(&mut parts);
        let mut of = Clauses::new(parts, &["THRU", "THROUGH", "TIMES", "WITH", "TEST", "VARYING", "AFTER", "FROM", "BY", "UNTIL"]);
        let (mut names, mut count) = (Vec::new(), Vec::new());
        // `a THRU b n TIMES`: what follows either name is the count.
        for held in [of.take(&[""]), of.take(&["THRU", "THROUGH"])] {
            let mut held = held.into_iter();
            names.extend(held.next());
            count.extend(held);
        }
        let calls: Vec<Expr> = self.calls(names).collect();
        items.push(self.repeated(of, count, self.body(calls)));
        Expr::list(items, true, self.line, self.end)
    }

    /// `PERFORM VARYING a FROM 1 BY 1 UNTIL b ... END-PERFORM`
    pub(crate) fn looped(self, mut parts: Vec<Part>, body: Expr) -> Expr {
        let mut items = copies(&mut parts);
        let mut of = Clauses::new(parts, &["TIMES", "WITH", "TEST", "VARYING", "AFTER", "FROM", "BY", "UNTIL"]);
        let count = of.take(&[""]);
        items.push(self.repeated(of, count, body));
        Expr::list(items, true, self.line, self.end)
    }

    fn repeated(self, of: Clauses, count: Vec<Expr>, body: Expr) -> Expr {
        if !["TIMES", "VARYING", "UNTIL"].iter().any(|head| of.has(head)) {
            return body;
        }
        let (mut before, mut tests, mut turn) = (Vec::new(), count, vec![body]);
        let mut counter: Option<String> = None;
        for (head, held) in of.0 {
            let target = |path: &String| vec![self.expr(Node::Name(path.clone()))];
            match (head, &counter) {
                ("VARYING" | "AFTER", _) => counter = held.first().and_then(|name| name.path()),
                ("FROM", Some(name)) => before.push(self.assign(target(name), held, false)),
                ("BY", Some(name)) => turn.push(self.assign(target(name), held, true)),
                _ => tests.extend(held),
            }
        }
        let turn = self.body(turn);
        before.push(self.expr(Node::While(Box::new(self.merge(tests)), Box::new(turn))));
        Expr::list(before, true, self.line, self.end)
    }
}
