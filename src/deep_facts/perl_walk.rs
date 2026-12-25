//! Perl off the CST: the tree `src/parser/perl.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/perl_record.rs`, for both readers.

use super::*;
use crate::lexer::perl_scan::Level;
use crate::lexer::perl_tokens::cut;
use crate::parser::d_tree::{Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::perl::{combined, Texts};
use crate::parser::perl_record::Writer;
use crate::parser::perl_tree::{
    apply, assign, attempt, block, call, class, declared, dynamic, element, followed, glob, handler, indirect, inside, listed, logical, looped,
    marked, modified, package, packaged, repeated, required, routine, sent, used, variable, word, Items,
};

impl Walker<'_> {
    pub(crate) fn run_perl(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let texts = Texts::new(self.src, &cut(self.src));
            let items = Reader { walker: self, texts: &texts }.statements(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }
}

struct Reader<'w, 'a> {
    walker: &'w Walker<'a>,
    texts: &'w Texts<'a>,
}

/// True for the shapes that start with the value they add to.
fn extends(kind: &str) -> bool {
    matches!(kind, "assignment" | "conditional" | "binary" | "binding" | "suffixed" | "member" | "dereferenced" | "call" | "element")
}

impl Reader<'_, '_> {
    fn kind(&self, id: u32) -> &str {
        self.walker.kind(id)
    }

    fn text(&self, id: u32) -> &[u8] {
        self.walker.text(id)
    }

    fn line(&self, id: u32) -> u32 {
        self.walker.line(id)
    }

    fn end(&self, id: u32) -> u32 {
        self.walker.end_line(id)
    }

    fn children(&self, id: u32) -> Vec<u32> {
        self.walker.children(id)
    }

    fn find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn expression(&self, id: u32, depth: u32) -> Expr {
        let (mut chain, mut at) = (Vec::new(), id);
        while extends(self.kind(at)) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut chain = chain.into_iter().rev().peekable();
        // `f(a)` is one thing with its brackets.
        let mut left = match chain.next_if(|(id, _)| self.kind(at) == "function_name" && self.kind(*id) == "call") {
            Some((id, children)) => apply(self.text(at), self.bracket(&children, "call_arguments", depth), self.line(at), self.end(id)),
            None => self.operand(at, depth),
        };
        for (at, children) in chain {
            left = self.step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end(id));
        let Some(last) = rest.last().copied() else { return left };
        match self.kind(id) {
            "assignment" if rest.len() > 1 => assign(self.text(rest[0]), left, self.nested(last, depth)),
            "binary" | "binding" if rest.len() > 1 => {
                let level = match self.kind(rest[0]) {
                    "either_operator" | "both_operator" => Level::Either,
                    "binding_operator" => Level::Bind,
                    _ => Level::Plus,
                };
                combined(level, left, self.nested(last, depth))
            }
            "conditional" => match rest {
                [_, chosen, _, other] => Expr::choice(left, self.nested(*chosen, depth), self.nested(*other, depth)),
                _ => left,
            },
            "suffixed" => left.marked(self.text(last), line, end),
            "call" => call(left, self.items(last, depth), end),
            "element" => element(left, self.text(last), self.items(last, depth), end),
            "member" => match self.kind(last) {
                "method_name" => sent(left, self.text(last), false, self.line(last)),
                "called_method_name" => sent(left, self.text(last), true, self.line(last)),
                "->" => left,
                _ => dynamic(left, self.nested(last, depth)),
            },
            _ => left,
        }
    }

    fn nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end(id));
        }
        self.expression(id, depth + 1)
    }

    /// The items of a `list`; what `or` joins is one value.
    fn values(&self, id: u32, depth: u32) -> Vec<Expr> {
        if self.kind(id) != "list" {
            return vec![self.joined(id, depth)];
        }
        let mut items = Items::default();
        for part in self.children(id) {
            match self.kind(part) {
                "," => items.separate(self.text(part)),
                "ERROR" => {}
                _ => items.push(self.nested(part, depth)),
            }
        }
        items.done()
    }

    fn value(&self, id: u32, depth: u32) -> Expr {
        listed(self.values(id, depth), self.line(id), self.end(id))
    }

    /// `a or b and c`
    fn joined(&self, id: u32, depth: u32) -> Expr {
        let (mut rest, mut at) = (Vec::new(), id);
        while self.kind(at) == "logical" {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            rest.push(children.get(2).copied());
            at = first;
        }
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end(id));
        }
        let left = self.value(at, depth + 1);
        rest.into_iter().rev().flatten().fold(left, |left, right| logical(left, self.value(right, depth + 1)))
    }

    /// True for what `values` reads.
    fn is_values(&self, id: u32) -> bool {
        matches!(self.kind(id), "list" | "logical")
    }

    /// What stands in the bracket `id`, cut at each `;`.
    fn pieces(&self, id: u32, depth: u32) -> Vec<Vec<Expr>> {
        let mut pieces = vec![Vec::new()];
        for part in self.children(id) {
            if self.kind(part) == ";" {
                pieces.push(Vec::new());
            } else if self.is_values(part) {
                if let Some(piece) = pieces.last_mut() {
                    piece.append(&mut self.values(part, depth));
                }
            }
        }
        pieces
    }

    fn items(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.pieces(id, depth).into_iter().flatten().collect()
    }

    /// The items of the bracket `kind` among `parts`.
    fn bracket(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        self.find(parts, kind).map(|found| self.items(found, depth)).unwrap_or_default()
    }

    fn statements(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let is_one = |part: &&u32| self.kind(**part).ends_with("_statement") || matches!(self.kind(**part), "sub_definition" | "my_declaration" | "phase_block");
        packaged(parts.iter().filter(is_one).map(|part| self.nested(*part, depth)).collect())
    }

    /// The statements of the block among `parts`, if there is one.
    fn lines(&self, parts: &[u32], depth: u32) -> Option<Vec<Expr>> {
        self.find(parts, "block").map(|found| self.statements(&self.children(found), depth))
    }

    /// The block of a clause.
    fn body(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        let Some(found) = self.find(parts, "block") else { return Expr::nothing(line, line) };
        Expr::body(self.statements(&self.children(found), depth), self.line(found), self.end(found))
    }

    /// `(test)`
    fn head(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        let Some(found) = self.find(parts, "group") else { return Expr::nothing(line, line) };
        listed(self.items(found, depth), self.line(found), self.end(found))
    }

    /// The body of a loop, with what its `continue` does after it.
    fn turn(&self, parts: &[u32], depth: u32) -> Expr {
        let body = self.body(parts, depth);
        let Some(last) = self.find(parts, "continue_clause") else { return body };
        let line = body.line;
        Expr::body(vec![body, self.body(&self.children(last), depth)], line, self.end(last))
    }

    /// `values if test`
    fn simple(&self, parts: &[u32], line: u32, depth: u32) -> Expr {
        let mut found = Expr::nothing(line, line);
        let mut word = None;
        for part in parts.iter().copied() {
            if self.kind(part) == "statement_modifier" {
                word = Some(part);
            } else if self.is_values(part) {
                let value = self.value(part, depth);
                found = match word.take() {
                    Some(word) => modified(found, self.text(word), value, line, self.end(part)),
                    None => value,
                };
            }
        }
        found
    }

    /// What follows the name of a `sub`.
    fn routine(&self, name: Option<&[u8]>, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let params = parts.iter().filter(|part| self.kind(**part) == "parameters").flat_map(|params| self.items(*params, depth));
        routine(name, params.collect(), self.lines(parts, depth), line, end)
    }

    fn operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end(id));
        let parts = self.children(id);
        let text = self.text(id);
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let of = |kind: &str| self.find(&parts, kind).map(|found| self.text(found));
        // The values of a list, or of what stands alone in `parts`.
        let given = || parts.iter().filter(|part| self.is_values(**part)).flat_map(|part| self.values(*part, depth)).collect::<Vec<Expr>>();
        let at = parts.get(1).map_or(line, |second| self.line(*second));
        let inner = || parts.get(1).map_or_else(|| Expr::nothing(end, end), |inner| self.nested(*inner, depth));
        let node = match self.kind(id) {
            "variable" => return variable(text, line),
            "declared_variable" => return declared(text, line),
            "glob" => return glob(text, line),
            "class_name" => return class(text, line),
            "bareword" | "function_name" => return word(text, line),
            "key" => Node::Text(String::from_utf8_lossy(text).into_owned()),
            "string" => {
                let from = self.walker.nodes[id as usize].start as usize;
                return self.texts.read((from, from + text.len()), line, depth);
            }
            "require" => return required(text, line, end),
            "unary_call" => return apply(first, vec![inner()], line, end),
            "list_call" => return apply(first, given(), line, end),
            "unary" => return marked(first, inner(), line, end),
            "declaration" => return inner().marked(b"", line, end),
            "return_expression" => {
                let items = given();
                Node::Return((!items.is_empty()).then(|| Box::new(listed(items, at, end))))
            }
            "negation" => return listed(given(), at, end),
            "dereference" => {
                let inner = match parts.get(1).copied() {
                    Some(found) if self.kind(found) == "dereferenced_block" => {
                        inside(self.statements(&self.children(found), depth), self.line(found), self.end(found))
                    }
                    _ => inner(),
                };
                return followed(first, inner, line, end);
            }
            "indirect_call" => {
                let made = parts.get(1).map(|made| match self.kind(*made) {
                    "called_class" => {
                        let parts = self.children(*made);
                        let of = parts.first().copied().unwrap_or(*made);
                        let of = if self.kind(of) == "function_name" { class(self.text(of), self.line(of)) } else { self.nested(of, depth) };
                        match self.find(&parts, "call_arguments") {
                            Some(args) => Expr::call(of, self.items(args, depth), end),
                            None => of,
                        }
                    }
                    _ => self.nested(*made, depth),
                });
                return indirect(first, made, line, end);
            }
            "group" => return listed(self.items(id, depth), line, end),
            "array" | "hash" => Node::Merge(self.items(id, depth)),
            "block" => return block(self.statements(&parts, depth), line, end),
            "anonymous_sub" => return self.routine(None, &parts, line, end, depth),
            "do_block" => return self.body(&parts, depth),
            "eval_block" => attempt(self.body(&parts, depth)),

            "expression_statement" | "my_declaration" => return self.simple(&parts, line, depth),
            "package_statement" => return package(of("package_name").unwrap_or_default(), self.lines(&parts, depth), line, end),
            "use_statement" => return used(first, of("module_name"), given(), line, end),
            "sub_definition" => return self.routine(of("subroutine_name"), &parts, line, end, depth),
            "if_statement" => {
                let mut arms = vec![(Some(self.head(&parts, depth)), self.body(&parts, depth))];
                for part in parts.iter().copied() {
                    let inner = || self.children(part);
                    match self.kind(part) {
                        "elsif_clause" => arms.push((Some(self.head(&inner(), depth)), self.body(&inner(), depth))),
                        "else_clause" => arms.push((None, self.body(&inner(), depth))),
                        _ => {}
                    }
                }
                Node::Branch(arms)
            }
            "while_statement" => repeated(self.head(&parts, depth), self.turn(&parts, depth)),
            "for_statement" => {
                let name = parts.iter().copied().find(|part| matches!(self.kind(*part), "variable" | "declared_variable"));
                let heads = parts.iter().filter(|part| self.kind(**part) == "group").map(|head| self.pieces(*head, depth));
                looped(name.map(|name| self.nested(name, depth)), heads.collect(), self.turn(&parts, depth), line)
            }
            "phase_block" => Node::Body(vec![self.body(&parts, depth)]),
            "try_statement" => {
                let mut found = Try { body: self.body(&parts, depth), handlers: Vec::new(), last: None };
                for part in parts.iter().copied() {
                    let inner = self.children(part);
                    match self.kind(part) {
                        "catch_clause" => found.handlers.push(handler(self.bracket(&inner, "group", depth), self.body(&inner, depth))),
                        "finally_clause" => found.last = Some(self.body(&inner, depth)),
                        _ => {}
                    }
                }
                Node::Try(Box::new(found))
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}
