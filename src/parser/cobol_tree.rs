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
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len());
        for &b in text {
            out.push(b.to_ascii_lowercase() as char);
        }
        return out;
    }
    String::from_utf8_lossy(text).to_lowercase()
}

pub(crate) fn word(text: &[u8]) -> String {
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len());
        for &b in text {
            out.push(b.to_ascii_uppercase() as char);
        }
        return out;
    }
    String::from_utf8_lossy(text).to_uppercase()
}

/// Numeric level of a data description (`01`, `05`, `66`, `77`, `88`).
pub(crate) fn level(text: &[u8]) -> u8 {
    text.iter().fold(0u8, |acc, &byte| {
        if byte.is_ascii_digit() {
            acc.saturating_mul(10).saturating_add(byte - b'0')
        } else {
            acc
        }
    })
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

fn value_of(part: Part) -> Option<Expr> {
    match part {
        Part::Value(value) | Part::Copy(value) => Some(value),
        Part::Group(parts, line, end) => Some(Expr::list(values(parts), false, line, end)),
        Part::Word(_) | Part::Mark(_) => None,
    }
}

/// The values among the parts, each for itself.
fn values(parts: Vec<Part>) -> Vec<Expr> {
    parts.into_iter().filter_map(value_of).collect()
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
        if let Some(value) = value_of(part) {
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
                (None, Some((_, held))) => if let Some(v) = value_of(part) { held.push(v); },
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
            "READ" | "RETURN" => {
                let mut of = Clauses::new(parts, &["INTO", "KEY"]);
                let mut into = of.take(&["INTO"]);
                let mut files = of.take(&[""]);
                let keys = of.take(&["KEY"]);
                if let Some(Node::Name(file)) = files.first().map(|f| &f.node) {
                    let file_name = file.clone();
                    into.retain(|target| !matches!(target.node, Node::Constant | Node::Text(_)));
                    let extra: Vec<Expr> = files.drain(1..).chain(keys).collect();
                    let payload = self.expr(Node::Pair(Box::new(self.merge(into)), Box::new(self.merge(extra))));
                    return self.expr(Node::Declared(Some(Box::new(payload)), file_name));
                }
                self.assign(into, files.into_iter().chain(keys).collect(), false)
            }
            "RECEIVE" => {
                let mut of = Clauses::new(parts, &["INTO", "KEY"]);
                self.assign(of.take(&["INTO"]), of.take(&["", "KEY"]), false)
            }
            "WRITE" | "REWRITE" | "RELEASE" => {
                let mut of = Clauses::new(parts, &["FROM", "AFTER", "BEFORE"]);
                let (record, from) = (of.take(&[""]), of.take(&["FROM"]));
                if let Some(Node::Name(name)) = record.first().map(|record| &record.node) {
                    let written = self.expr(Node::Declared(None, name.clone()));
                    if !from.is_empty() {
                        return self.body(vec![self.assign(record, from, false), written]);
                    }
                    return written;
                }
                self.merge(record)
            }
            "CALL" | "INVOKE" => self.called(verb, parts),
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
    fn called(self, verb: &str, parts: Vec<Part>) -> Expr {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Mode {
            Head,
            Using,
            Returning,
        }
        let (mut head, mut args, mut results, mut ref_targets) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut mode = Mode::Head;
        let mut by_ref = verb == "CALL";
        let mut length_of = false;
        for part in parts {
            if let Part::Word(ref w) = part {
                match w.as_str() {
                    "USING" => {
                        mode = Mode::Using;
                        by_ref = verb == "CALL";
                        length_of = false;
                        continue;
                    }
                    "RETURNING" | "GIVING" => {
                        mode = Mode::Returning;
                        length_of = false;
                        continue;
                    }
                    "REFERENCE" if mode == Mode::Using => {
                        by_ref = true;
                        length_of = false;
                        continue;
                    }
                    "CONTENT" | "VALUE" if mode == Mode::Using => {
                        by_ref = false;
                        length_of = false;
                        continue;
                    }
                    "LENGTH" if mode == Mode::Using => {
                        length_of = true;
                        continue;
                    }
                    "OF" if length_of => continue,
                    _ => {}
                }
            }
            if let Some(v) = value_of(part) {
                match mode {
                    Mode::Head => head.push(v),
                    Mode::Using => {
                        if by_ref && !length_of {
                            if let Some(path) = base_path(&v) {
                                ref_targets.push(Expr::new(Node::Name(path), v.line, v.end));
                            }
                        }
                        length_of = false;
                        args.push(v);
                    }
                    Mode::Returning => results.push(v),
                }
            }
        }
        let mut first = head.into_iter();
        let Some(callee) = first.next() else { return self.nothing() };
        let callee = match first.next().as_ref().and_then(said).filter(|_| verb == "INVOKE") {
            Some(method) => Expr::new(Node::Member(Box::new(callee), method, self.line), self.line, self.line),
            None => callee,
        };
        let call = self.call(callee, args);
        match (results.is_empty(), ref_targets.is_empty()) {
            (true, true) => call,
            (true, false) => self.assign(ref_targets, vec![call], true),
            (false, true) => self.assign(results, vec![call], false),
            (false, false) => self.body(vec![self.assign(results, vec![call], false), self.assign(ref_targets, Vec::new(), true)]),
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
        let body = if calls.len() == 2 {
            let mut iter = calls.into_iter();
            let first = iter.next().unwrap();
            let second = iter.next().unwrap();
            self.expr(Node::Pair(Box::new(first), Box::new(second)))
        } else {
            self.body(calls)
        };
        items.push(self.repeated(of, count, body));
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
                part if writes => {
                    if let Some(v) = value_of(part) {
                        into.push(v);
                    }
                }
                part => {
                    if let Some(v) = value_of(part) {
                        from.push(v);
                    }
                }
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
                (part, Some((_, held))) => if let Some(v) = value_of(part) { held.push(v); },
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

/// The variable path of `expr`, peeling any subscript `a(i)`.
fn base_path(expr: &Expr) -> Option<String> {
    match &expr.node {
        Node::Index(base, _) => base_path(base),
        _ => expr.path(),
    }
}

fn declared(names: Vec<Expr>) -> Vec<Expr> {
    names.iter().filter_map(|name| Some(Expr::declared(name.path()?.as_bytes(), name.line))).collect()
}

/// The finished COBOL program tree, its constant string initializers and the
/// named descendants of each data group.
pub(crate) struct CobolProgram {
    pub body: Expr,
    /// `(value, decl_line)` for each data item with a string `VALUE`, so Data
    /// Division structural links at `decl_line` do not invalidate `CALL` targets.
    pub fixed: HashMap<String, (String, u32)>,
    /// Each data item's named subordinate items, in declaration order.
    pub groups: HashMap<String, Vec<String>>,
    /// Data Division hierarchy links, which are declarations, not moves.
    pub links: HashMap<u32, Vec<String>>,
}

struct ProgramScope<'a> {
    units: &'a [String],
    unit_index: Option<HashMap<&'a str, usize>>,
    record_files: &'a HashMap<String, String>,
    file_records: &'a HashMap<String, Vec<String>>,
}

impl<'a> ProgramScope<'a> {
    fn new(
        units: &'a [String],
        record_files: &'a HashMap<String, String>,
        file_records: &'a HashMap<String, Vec<String>>,
    ) -> Self {
        let unit_index = (units.len() > 16).then(|| {
            let mut map = HashMap::with_capacity(units.len());
            for (idx, name) in units.iter().enumerate() {
                map.entry(name.as_str()).or_insert(idx);
            }
            map
        });
        Self { units, unit_index, record_files, file_records }
    }

    fn unit_pos(&self, name: &str) -> Option<usize> {
        if let Some(map) = &self.unit_index {
            map.get(name).copied()
        } else {
            self.units.iter().position(|u| u == name)
        }
    }
}

/// Expands `PERFORM a THRU b` ranges into intermediate paragraphs and links
/// `WRITE record` and `READ file` to their `FD`/`SD` file and `01` records.
fn resolve_expr(expr: &mut Expr, scope: &ProgramScope<'_>) {
    match &mut expr.node {
        Node::Pair(first, second) => {
            let (line, end) = (expr.line, expr.end);
            let start_name = match &first.node {
                Node::Call(callee, _) => callee.path(),
                _ => None,
            };
            let end_name = match &second.node {
                Node::Call(callee, _) => callee.path(),
                _ => None,
            };
            let expanded = start_name.zip(end_name).and_then(|(s, e)| {
                let i = scope.unit_pos(&s)?;
                let j = scope.unit_pos(&e)?;
                (i < j).then(|| &scope.units[i..=j])
            });
            let calls: Vec<Expr> = if let Some(slice) = expanded {
                let call_line = first.line;
                slice
                    .iter()
                    .map(|name| {
                        Expr::new(
                            Node::Call(Box::new(Expr::new(Node::Name(name.clone()), call_line, call_line)), Vec::new()),
                            line,
                            end,
                        )
                    })
                    .collect()
            } else {
                let mut f = Expr::nothing(line, end);
                let mut s = Expr::nothing(line, end);
                std::mem::swap(&mut f, first);
                std::mem::swap(&mut s, second);
                vec![f, s]
            };
            expr.node = Node::Body(calls);
        }
        Node::Declared(None, record) => {
            let (line, end) = (expr.line, expr.end);
            if let Some(file) = scope.record_files.get(record.as_str()) {
                let target = Box::new(Expr::new(Node::Name(file.clone()), line, end));
                let value = Box::new(Expr::new(Node::Name(record.clone()), line, end));
                expr.node = Node::Assign(target, value, false);
            } else {
                let name = std::mem::take(record);
                expr.node = Node::Name(name);
            }
        }
        Node::Declared(Some(payload), file) => {
            let (line, end) = (expr.line, expr.end);
            let file_name = std::mem::take(file);
            let mut into = Expr::nothing(line, end);
            let mut extra = Expr::nothing(line, end);
            if let Node::Pair(p_into, p_extra) = &mut payload.node {
                std::mem::swap(&mut into, p_into);
                std::mem::swap(&mut extra, p_extra);
            }
            let mut targets = Vec::new();
            if let Some(records) = scope.file_records.get(file_name.as_str()) {
                for rec in records {
                    targets.push(Expr::new(Node::Name(rec.clone()), line, end));
                }
            }
            if !matches!(&into.node, Node::Constant) && !matches!(&into.node, Node::Merge(v) if v.is_empty()) {
                targets.push(into);
            }
            let mut values = vec![Expr::new(Node::Name(file_name), line, end)];
            if !matches!(&extra.node, Node::Constant) && !matches!(&extra.node, Node::Merge(v) if v.is_empty()) {
                values.push(extra);
            }
            if !targets.is_empty() {
                expr.node = Node::Assign(
                    Box::new(Expr::list(targets, false, line, end)),
                    Box::new(Expr::list(values, false, line, end)),
                    false,
                );
            } else {
                expr.node = Expr::list(values, false, line, end).node;
            }
        }
        Node::Body(items) | Node::Merge(items) => {
            for item in items {
                resolve_expr(item, scope);
            }
        }
        Node::Branch(arms) => {
            for (test, arm) in arms {
                if let Some(test) = test {
                    resolve_expr(test, scope);
                }
                resolve_expr(arm, scope);
            }
        }
        Node::While(test, body) => {
            resolve_expr(test, scope);
            resolve_expr(body, scope);
        }
        Node::Routine(routine) => {
            // Nested programs (`!routine.silent`) are already resolved when closed.
            if routine.silent {
                for item in &mut routine.body {
                    resolve_expr(item, scope);
                }
            }
        }
        _ => {}
    }
}

/// A program, a section or a paragraph that is read.
struct Unit {
    kind: Kind,
    name: String,
    line: u32,
    params: Vec<Expr>,
    result: Option<Expr>,
    body: Vec<Expr>,
    /// Ordered section/paragraph names inside this program (for `PERFORM THRU`).
    units: Vec<String>,
    /// `01` record name -> `FD`/`SD` file name inside this program.
    record_files: HashMap<String, String>,
    /// `FD`/`SD` file name -> `01` record names inside this program.
    file_records: HashMap<String, Vec<String>>,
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
    /// The text each data item starts with, and its declaration line.
    pub fixed: HashMap<String, (String, u32)>,
    /// Each data group's named descendants, in declaration order.
    pub groups: HashMap<String, Vec<String>>,
    /// The names of each Data Division hierarchy link, by line.
    links: HashMap<u32, Vec<String>>,
    /// Active Data Division group hierarchy (`01`..`49`).
    levels: Vec<(u8, String)>,
    /// Immediately preceding non-88/non-66 data item (parent of level `88`).
    last_data: Option<String>,
    /// Current `FD`/`SD` file in `FILE SECTION`.
    current_file: Option<String>,
    /// Top-level sections/paragraphs outside any `PROGRAM-ID` (copybooks).
    top_units: Vec<String>,
    /// Top-level `01` record -> `FD`/`SD` file mapping outside any `PROGRAM-ID`.
    top_record_files: HashMap<String, String>,
    /// Top-level `FD`/`SD` file -> `01` record names outside any `PROGRAM-ID`.
    top_file_records: HashMap<String, Vec<String>>,
}

impl Items {
    fn reset_data_context(&mut self) {
        self.levels.clear();
        self.last_data = None;
        self.current_file = None;
    }

    fn record_unit(&mut self, name: &str) {
        if let Some(prog) = self.open.iter_mut().rev().find(|u| u.kind == Kind::Program) {
            prog.units.push(name.to_string());
        } else {
            self.top_units.push(name.to_string());
        }
    }

    fn record_file_link(&mut self, record: String, file: String) {
        if let Some(prog) = self.open.iter_mut().rev().find(|u| u.kind == Kind::Program) {
            prog.file_records.entry(file.clone()).or_default().push(record.clone());
            prog.record_files.insert(record, file);
        } else {
            self.top_file_records.entry(file.clone()).or_default().push(record.clone());
            self.top_record_files.insert(record, file);
        }
    }

    fn unit(&mut self, kind: Kind, name: String, at: At) {
        self.last = at.end;
        self.open.push(Unit {
            kind,
            name,
            line: at.line,
            params: Vec::new(),
            result: None,
            body: Vec::new(),
            units: Vec::new(),
            record_files: HashMap::new(),
            file_records: HashMap::new(),
        });
    }

    /// Closes what is open down to a unit of `kind`, and those too.
    fn close(&mut self, kind: Kind) {
        while let Some(unit) = self.open.pop_if(|unit| unit.kind >= kind) {
            let Unit { name, line, params, result, mut body, kind, units, record_files, file_records } = unit;
            body.extend(result.map(|result| At { line: result.line, end: result.end }.leave(Some(result))));
            if kind == Kind::Program {
                let scope = ProgramScope::new(&units, &record_files, &file_records);
                for item in &mut body {
                    resolve_expr(item, &scope);
                }
            }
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
        self.record_unit(&name);
        self.unit(Kind::Section, name, at);
    }

    pub(crate) fn paragraph(&mut self, name: String, at: At) {
        self.close(Kind::Paragraph);
        self.record_unit(&name);
        self.unit(Kind::Paragraph, name, at);
    }

    /// `PROGRAM-ID. a.`
    pub(crate) fn program(&mut self, parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        self.reset_data_context();
        if let Some(name) = values(parts).iter().find_map(said) {
            self.unit(Kind::Program, name, at);
        }
    }

    /// `END PROGRAM a.`, `END DECLARATIVES.`
    pub(crate) fn end(&mut self, parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        self.reset_data_context();
        self.last = at.end;
        let name = values(parts).iter().find_map(said);
        while name.as_ref().is_some_and(|name| self.open.iter().any(|unit| unit.name == *name)) {
            self.close(Kind::Program);
        }
    }

    /// `PROCEDURE DIVISION USING a RETURNING b.`
    pub(crate) fn division(&mut self, name: &str, mut parts: Vec<Part>, at: At) {
        self.close(Kind::Section);
        self.reset_data_context();
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
        let Some(program) = self.open.last_mut().filter(|_| name == "PROCEDURE") else { return };
        let mut of = Clauses::new(parts, &["USING", "CHAINING", "RETURNING", "GIVING"]);
        program.params = declared(of.take(&["USING", "CHAINING"]));
        program.result = of.take(&["RETURNING", "GIVING"]).into_iter().next();
    }

    /// `WORKING-STORAGE SECTION.`, `FILE SECTION.`, `LINKAGE SECTION.`, etc.
    pub(crate) fn heading(&mut self, _head: &str, parts: Vec<Part>, at: At) {
        self.reset_data_context();
        self.other(parts, at);
    }

    /// `SELECT file ... FILE STATUS IS stat.`, `FD file.`, `SD file.`
    pub(crate) fn entry(&mut self, head: &str, mut parts: Vec<Part>, at: At) {
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
        match head {
            "SELECT" => {
                let mut of = Clauses::new(
                    parts,
                    &[
                        "ASSIGN",
                        "ORGANIZATION",
                        "ACCESS",
                        "RECORD",
                        "ALTERNATE",
                        "RELATIVE",
                        "STATUS",
                        "LOCK",
                        "SHARING",
                        "RESERVE",
                        "PADDING",
                        "COLLATING",
                    ],
                );
                let (file, status) = (of.take(&[""]), of.take(&["STATUS"]));
                if !file.is_empty() && !status.is_empty() {
                    self.push(at.assign(status, file, false));
                }
            }
            "FD" | "SD" => {
                self.levels.clear();
                self.last_data = None;
                self.current_file = values(parts).into_iter().next().and_then(|expr| expr.path());
            }
            _ => {}
        }
    }

    /// A Data Division hierarchy link: declares a relation, is not a move.
    fn link(&mut self, at: At, named: Vec<Expr>, value: Vec<Expr>) {
        for name in named.iter().filter_map(Expr::path) {
            self.links.entry(at.line).or_default().push(name);
        }
        self.push(at.assign(named, value, false));
    }

    /// `05 a REDEFINES b PIC X VALUE 'c'.`
    pub(crate) fn data(&mut self, level: u8, mut parts: Vec<Part>, at: At) {
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
        let mut of = Clauses::new(parts, &["REDEFINES", "RENAMES", "VALUE", "PIC", "PICTURE", "OCCURS", "USAGE", "INDEXED", "DEPENDING"]);
        let (named, other, value) = (of.take(&[""]), of.take(&["REDEFINES", "RENAMES"]), of.take(&["VALUE"]));
        let name = named.first().and_then(Expr::path);
        match level {
            1..=49 => {
                while self.levels.last().is_some_and(|(lvl, _)| *lvl >= level) {
                    self.levels.pop();
                }
                let parent = self.levels.last().map(|(_, p)| p.clone());
                let Some(name) = name else { return };
                if let Some(Expr { node: Node::Text(text), .. }) = value.first() {
                    self.fixed.insert(name.clone(), (text.clone(), at.line));
                }
                if !other.is_empty() {
                    self.link(at, named, other);
                } else if let Some(parent) = parent {
                    self.link(at, named, vec![at.expr(Node::Name(parent))]);
                } else if level == 1 {
                    if let Some(file) = self.current_file.clone() {
                        self.record_file_link(name.clone(), file.clone());
                        self.link(at, named, vec![at.expr(Node::Name(file))]);
                    }
                }
                for (_, ancestor) in &self.levels {
                    self.groups.entry(ancestor.clone()).or_default().push(name.clone());
                }
                self.levels.push((level, name.clone()));
                self.last_data = Some(name);
            }
            88 => {
                if let (Some(_), Some(parent)) = (name, self.last_data.clone()) {
                    self.link(at, named, vec![at.expr(Node::Name(parent))]);
                }
            }
            77 => {
                self.levels.clear();
                let Some(name) = name else { return };
                if let Some(Expr { node: Node::Text(text), .. }) = value.first() {
                    self.fixed.insert(name.clone(), (text.clone(), at.line));
                }
                if !other.is_empty() {
                    self.link(at, named, other);
                }
                self.last_data = Some(name);
            }
            _ => {
                let Some(name) = name else { return };
                if let Some(Expr { node: Node::Text(text), .. }) = value.first() {
                    self.fixed.insert(name, (text.clone(), at.line));
                }
                if !other.is_empty() {
                    self.link(at, named, other);
                }
            }
        }
    }

    /// Any other sentence: only what it copies is of interest.
    pub(crate) fn other(&mut self, mut parts: Vec<Part>, at: At) {
        copies(&mut parts).into_iter().for_each(|copy| self.push(copy));
        self.last = self.last.max(at.end);
    }

    pub(crate) fn finish(mut self, end: u32) -> CobolProgram {
        while !self.open.is_empty() {
            self.close(Kind::Program);
        }
        let scope = ProgramScope::new(&self.top_units, &self.top_record_files, &self.top_file_records);
        for item in &mut self.done {
            resolve_expr(item, &scope);
        }
        CobolProgram { body: Expr::body(self.done, 1, end), fixed: self.fixed, groups: self.groups, links: self.links }
    }
}
