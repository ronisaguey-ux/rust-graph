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

    /// `IF parts then ELSE other`
    pub(crate) fn chosen(self, mut parts: Vec<Part>, then: Expr, other: Option<Expr>) -> Expr {
        let mut items = copies(&mut parts);
        let line = self.line;
        let test = Expr::list(values(parts), false, line, line);
        let arms = std::iter::once((Some(test), then)).chain(other.map(|other| (None, other))).collect();
        items.push(self.expr(Node::Branch(arms)));
        Expr::list(items, true, self.line, self.end)
    }

    /// `EVALUATE of WHEN a WHEN b ... WHEN OTHER ...`, and `SEARCH`, whose
    /// phrase is the arm for what is not found.
    pub(crate) fn selected(self, mut of: Vec<Part>, whens: Vec<(At, Vec<Part>, Vec<Expr>)>, missing: Vec<Expr>) -> Expr {
        let mut items = copies(&mut of);
        let line = self.line;
        items.push(Expr::list(values(of), false, line, line));
        let mut arms: Vec<(Option<Expr>, Expr)> = Vec::new();
        let mut tests: Vec<Expr> = Vec::new();
        let last = whens.len();
        for (at, (when, mut parts, body)) in whens.into_iter().enumerate() {
            items.append(&mut copies(&mut parts));
            let other = parts.iter().any(|part| matches!(part, Part::Word(word) if word == "OTHER"));
            tests.append(&mut values(parts));
            // Conditions that follow each other share the statements.
            if at + 1 < last && body.is_empty() {
                continue;
            }
            let test = Expr::list(std::mem::take(&mut tests), false, when.line, when.line);
            if other {
                items.push(test);
                arms.push((None, when.body(body)));
            } else {
                arms.push((Some(test), when.body(body)));
            }
        }
        arms.extend(missing.into_iter().map(|phrase| (None, phrase)));
        if !arms.is_empty() {
            items.push(self.expr(Node::Branch(arms)));
        }
        Expr::list(items, true, self.line, self.end)
    }

    /// `COPY a`: `text` is the name as it is written, as files have one.
    pub(crate) fn copied(self, text: &[u8]) -> Expr {
        let path = String::from_utf8_lossy(text).trim_matches(['"', '\'']).trim().to_string();
        if path.is_empty() {
            return self.nothing();
        }
        self.expr(Node::Import(vec![Module { path, open: true, ..Module::default() }]))
    }

    /// `EXEC parts END-EXEC`; the first part is the language.
    pub(crate) fn executed(self, mut parts: Vec<Part>) -> Expr {
        let mut items = copies(&mut parts);
        let sql = matches!(parts.first(), Some(Part::Word(word)) if word.starts_with("SQL"));
        parts.drain(..parts.len().min(1));
        items.push(if sql { self.queried(parts) } else { self.commanded(parts) });
        Expr::list(items, true, self.line, self.end)
    }

    /// `EXEC SQL SELECT A INTO :b FROM C WHERE D = :e END-EXEC`
    fn queried(self, parts: Vec<Part>) -> Expr {
        let said = |at: usize| match parts.get(at) {
            Some(Part::Word(word)) => word.as_str(),
            _ => "",
        };
        let first = said(0).to_string();
        match first.as_str() {
            "INCLUDE" => return self.copied(said(1).as_bytes()),
            "WHENEVER" => {
                let at = (1..parts.len()).rev().find(|at| matches!(said(*at), "TO" | "GOTO" | "PERFORM"));
                let name = at.map(|at| said(at + 1)).filter(|name| !name.is_empty());
                let called = name.map(|name| self.call(self.expr(Node::Name(name.to_lowercase())), Vec::new()));
                return called.unwrap_or_else(|| self.nothing());
            }
            _ => {}
        }
        let callee = (first == "CALL").then(|| said(1).to_lowercase()).filter(|name| !name.is_empty());
        let sets = matches!(first.as_str(), "SET" | "GET");
        let (mut into, mut from) = (Vec::new(), Vec::new());
        let mut writes = sets;
        for part in joined(parts) {
            match part {
                Part::Word(word) => writes = word == "INTO" || (writes && word == "DIAGNOSTICS"),
                Part::Mark(mark) if mark == "=" => writes = false,
                part if writes => into.append(&mut values(vec![part])),
                part => from.append(&mut values(vec![part])),
            }
        }
        match callee {
            Some(name) => self.call(self.expr(Node::Name(name)), from),
            None => self.assign(into, from, false),
        }
    }

    /// `EXEC CICS READ FILE(a) INTO(b) RESP(c) END-EXEC`: each value has a name.
    fn commanded(self, parts: Vec<Part>) -> Expr {
        let command = match parts.first() {
            Some(Part::Word(word)) => word.clone(),
            _ => String::new(),
        };
        let mut options: Vec<(String, Vec<Expr>)> = Vec::new();
        for part in parts {
            match (part, options.last_mut()) {
                (Part::Word(word), _) => options.push((word, Vec::new())),
                (part, Some((_, held))) => held.append(&mut values(vec![part])),
                _ => {}
            }
        }
        let mut take = |is: &dyn Fn(&str) -> bool| -> Vec<Expr> {
            options.iter_mut().filter(|(name, _)| is(name)).flat_map(|(_, held)| std::mem::take(held)).collect()
        };
        let states = take(&|name| matches!(name, "RESP" | "RESP2" | "NOHANDLE"));
        let done = match command.as_str() {
            "LINK" | "XCTL" => {
                let program = take(&|name| name == "PROGRAM");
                let args = take(&|name| matches!(name, "COMMAREA" | "CHANNEL" | "INPUTMSG"));
                match program.into_iter().next() {
                    Some(program) => self.call(program, args),
                    None => self.nothing(),
                }
            }
            "HANDLE" => Expr::list(self.calls(take(&|_| true)).collect(), true, self.line, self.end),
            "RETURN" => {
                let given = take(&|_| true);
                self.leave((!given.is_empty()).then(|| self.merge(given)))
            }
            "ASSIGN" | "INQUIRE" | "ADDRESS" | "ASKTIME" => self.assign(take(&|_| true), Vec::new(), false),
            "FORMATTIME" => {
                let from = take(&|name| name == "ABSTIME");
                self.assign(take(&|_| true), from, false)
            }
            _ => {
                let into = take(&|name| matches!(name, "INTO" | "SET"));
                self.assign(into, take(&|_| true), false)
            }
        };
        if states.is_empty() {
            return done;
        }
        self.body(vec![done, self.assign(states, Vec::new(), false)])
    }
}

/// `:A.B` in SQL is `B OF A`.
fn joined(parts: Vec<Part>) -> Vec<Part> {
    let mut found: Vec<Part> = Vec::with_capacity(parts.len());
    for part in parts {
        let dot = matches!(found.last(), Some(Part::Mark(mark)) if mark == ".");
        match part {
            Part::Value(Expr { node: Node::Name(name), line, end, .. }) if dot && found.len() > 1 => {
                found.pop();
                match found.pop() {
                    Some(Part::Value(owner)) => found.push(Part::Value(Expr::new(Node::Member(Box::new(owner), name, line), line, end))),
                    other => found.extend(other),
                }
            }
            part => found.push(part),
        }
    }
    found
}

/// Takes what each `COPY` between the parts brings out of them.
fn copies(parts: &mut Vec<Part>) -> Vec<Expr> {
    if !parts.iter().any(|part| matches!(part, Part::Copy(_))) {
        return Vec::new();
    }
    let (found, rest): (Vec<Part>, Vec<Part>) = std::mem::take(parts).into_iter().partition(|part| matches!(part, Part::Copy(_)));
    *parts = rest;
    values(found)
}

/// The program a name or a text means.
fn said(of: &Expr) -> Option<String> {
    match &of.node {
        Node::Text(text) => Some(text.clone()),
        _ => of.path(),
    }
}

fn declared(names: Vec<Expr>) -> Vec<Expr> {
    names.iter().filter_map(|name| Some(Expr::declared(name.path()?.as_bytes(), name.line))).collect()
}

/// A program, a section or a paragraph that is read.
struct Unit {
    kind: Kind,
    name: String,
    line: u32,
    params: Vec<Expr>,
    result: Option<Expr>,
    body: Vec<Expr>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Program,
    Section,
    Paragraph,
}

/// Puts the statements into the paragraph, the section and the program that the
/// headers before them opened.
#[derive(Default)]
pub(crate) struct Items {
    done: Vec<Expr>,
    open: Vec<Unit>,
    /// The last line that belongs to what is open.
    last: u32,
    /// The text each data item starts with.
    pub fixed: HashMap<String, String>,
}

impl Items {
    fn unit(&mut self, kind: Kind, name: String, at: At) {
        self.last = at.end;
        self.open.push(Unit { kind, name, line: at.line, params: Vec::new(), result: None, body: Vec::new() });
    }

    /// Closes what is open down to a unit of `kind`, and those too.
    fn close(&mut self, kind: Kind) {
        while let Some(unit) = self.open.pop_if(|unit| unit.kind >= kind) {
            let Unit { name, line, params, result, mut body, kind } = unit;
            body.extend(result.map(|result| At { line: result.line, end: result.end }.leave(Some(result))));
            // A paragraph results in nothing, a program may.
            let routine = Routine { name: Some(name), params, body, silent: kind != Kind::Program };
            self.add(Expr::new(Node::Routine(Box::new(routine)), line, self.last));
            if kind == Kind::Program {
                break;
            }
        }
    }

    fn add(&mut self, item: Expr) {
        self.open.last_mut().map_or(&mut self.done, |unit| &mut unit.body).push(item);
    }

    pub(crate) fn push(&mut self, item: Expr) {
        self.last = self.last.max(item.end);
        if !matches!(item.node, Node::Constant) {
            self.add(item);
        }
    }

    /// `a SECTION 50.`
    pub(crate) fn section(&mut self, name: String, parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        self.other(parts, at);
        self.unit(Kind::Section, name, at);
    }

    pub(crate) fn paragraph(&mut self, name: String, at: At) {
        self.close(Kind::Paragraph);
        self.unit(Kind::Paragraph, name, at);
    }

    /// `PROGRAM-ID. a.`
    pub(crate) fn program(&mut self, parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        if let Some(name) = values(parts).iter().find_map(said) {
            self.unit(Kind::Program, name, at);
        }
    }

    /// `END PROGRAM a.`, `END DECLARATIVES.`
    pub(crate) fn end(&mut self, parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        self.last = at.end;
        let name = values(parts).iter().find_map(said);
        while name.as_ref().is_some_and(|name| self.open.iter().any(|unit| unit.name == *name)) {
            self.close(Kind::Program);
        }
    }

    /// `PROCEDURE DIVISION USING a RETURNING b.`
    pub(crate) fn division(&mut self, name: &str, mut parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
        let Some(program) = self.open.last_mut().filter(|_| name == "PROCEDURE") else { return };
        let mut of = Clauses::new(parts, &["USING", "CHAINING", "RETURNING", "GIVING"]);
        program.params = declared(of.take(&["USING", "CHAINING"]));
        program.result = of.take(&["RETURNING", "GIVING"]).into_iter().next();
    }

    /// `05 a REDEFINES b PIC X VALUE 'c'.`
    pub(crate) fn data(&mut self, mut parts: Vec<Part>, at: At) {
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
        let mut of = Clauses::new(parts, &["REDEFINES", "RENAMES", "VALUE", "PIC", "PICTURE", "OCCURS", "USAGE", "INDEXED", "DEPENDING"]);
        let (named, other, value) = (of.take(&[""]), of.take(&["REDEFINES", "RENAMES"]), of.take(&["VALUE"]));
        let Some(name) = named.first().and_then(Expr::path) else { return };
        if let Some(Expr { node: Node::Text(text), .. }) = value.first() {
            self.fixed.insert(name, text.clone());
        }
        if !other.is_empty() {
            self.push(at.assign(named, other, false));
        }
    }

    /// Any other sentence: only what it copies is of interest.
    pub(crate) fn other(&mut self, mut parts: Vec<Part>, at: At) {
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
    }

    pub(crate) fn finish(mut self, end: u32) -> (Expr, HashMap<String, String>) {
        while !self.open.is_empty() {
            self.close(Kind::Program);
        }
        (Expr::body(self.done, 1, end), self.fixed)
    }
}
