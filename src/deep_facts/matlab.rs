//! MATLAB and Octave off the CST: the tree `src/parser/matlab.rs` builds from
//! tokens.
//!
//! What the tree means is in `src/parser/matlab_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::matlab_record::Writer;
use crate::parser::matlab_tree::{base, call, class, closure, command, element, field, handle, marked, members, named, routine};

impl Walker<'_> {
    pub(crate) fn run_matlab(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.matlab_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn matlab_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "binary" | "assignment" | "postfix" | "member" | "call" | "element_reference") {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.matlab_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.matlab_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn matlab_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let (Some(first), Some(last)) = (rest.first().copied(), rest.last().copied()) else { return left };
        match self.kind(id) {
            "binary" if rest.len() > 1 => Expr::infix(left, self.matlab_nested(last, depth)),
            "assignment" if rest.len() > 1 => Expr::assign(self.text(first), left, self.matlab_nested(last, depth)),
            "postfix" => marked(self.text(last), left, line, end),
            "member" if rest.len() > 1 => Expr::member(left, self.text(last), self.line(last)),
            "call" => call(left, self.matlab_items(&self.children(last), depth), end),
            "element_reference" => element(left, self.matlab_items(&self.children(last), depth), end),
            _ => left,
        }
    }

    fn matlab_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.matlab_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn matlab_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.matlab_is_value(**part)).map(|part| self.matlab_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn matlab_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" | "constant" | "string" | "bad_string" | "function_handle" | "inherited_method" => true,
            "block" | "outputs" | "parameters" | "elseif_clause" | "else_clause" | "case_clause" | "otherwise_clause" | "catch_clause"
            | "cleanup_clause" => false,
            _ => !self.children(id).is_empty(),
        }
    }

    fn matlab_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    fn matlab_text(&self, parts: &[u32], kind: &str) -> Option<&[u8]> {
        self.matlab_find(parts, kind).map(|found| self.text(found))
    }

    /// The statements of the block among `parts`. It ends with the last of them
    /// and not with the empty lines after it.
    fn matlab_block(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        let items = self.matlab_find(parts, "block").map_or_else(Vec::new, |block| self.matlab_items(&self.children(block), depth));
        let end = items.last().map_or(line, |last| last.end);
        Expr::body(items, line, end)
    }

    /// The value that stands among `parts`, if there is one.
    fn matlab_valued(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        parts.iter().find(|part| self.matlab_is_value(**part)).map(|part| self.matlab_nested(*part, depth))
    }

    fn matlab_value(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        self.matlab_valued(parts, depth).unwrap_or_else(|| Expr::nothing(line, line))
    }

    /// `= value` among `parts`.
    fn matlab_given(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let equals = parts.iter().position(|part| matches!(self.kind(*part), "=" | "argument_equals"))?;
        self.matlab_valued(&parts[equals..], depth)
    }

    /// `a`, `a = b`, where `a` is declared.
    fn matlab_declared(&self, id: u32, depth: u32) -> Option<Expr> {
        let (parts, line) = (self.children(id), self.line(id));
        match self.kind(id) {
            "declared_name" => Some(field(self.text(id), None, line)),
            "parameter" | "global_name" | "field" => Some(field(self.text(*parts.first()?), self.matlab_given(&parts, depth), line)),
            _ => None,
        }
    }

    /// All that the shape `kind` among `parts` declares.
    fn matlab_names(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        let list = self.matlab_find(parts, kind).map_or_else(Vec::new, |list| self.children(list));
        list.into_iter().filter_map(|item| self.matlab_declared(item, depth)).collect()
    }

    /// The arms of an `if` or a `switch`: each has a value unless it is `other`.
    fn matlab_arms(&self, parts: &[u32], kinds: [&str; 2], depth: u32) -> Vec<(Option<Expr>, Expr)> {
        let arms = parts.iter().filter(|part| kinds.contains(&self.kind(**part))).map(|part| {
            let inner = self.children(*part);
            let test = (self.kind(*part) == kinds[0]).then(|| self.matlab_value(&inner, depth));
            (test, self.matlab_block(&inner, depth))
        });
        arms.collect()
    }

    fn matlab_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let block = || self.matlab_block(&parts, depth);
        let value = || self.matlab_value(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => return named(self.text(id), line),
            "function_handle" | "inherited_method" => return handle(self.text(id), line),
            "unary" => {
                let op = parts.first().map_or(&b""[..], |op| self.text(*op));
                return marked(op, self.matlab_value(parts.get(1..).unwrap_or_default(), depth), line, end);
            }
            "parenthesized_expression" | "matrix" | "cell" => return Expr::list(self.matlab_items(&parts, depth), false, line, end),
            "named_argument" => {
                let key = field(parts.first().map_or(&b""[..], |key| self.text(*key)), None, line);
                return Expr::pair(key, self.matlab_given(&parts, depth).unwrap_or_else(|| Expr::nothing(line, line)));
            }
            "anonymous_function" => {
                return closure(self.matlab_names(&parts, "parameters", depth), self.matlab_valued(&parts, depth), line, end);
            }
            "expression_statement" => return value(),
            "command" => return command(self.matlab_text(&parts, "command_name").unwrap_or_default(), line),
            "function_definition" | "open_function" => {
                let mut outputs = self.matlab_names(&parts, "outputs", depth);
                outputs.extend(self.matlab_find(&parts, "declared_name").and_then(|output| self.matlab_declared(output, depth)));
                let params = self.matlab_names(&parts, "parameters", depth);
                let body = block();
                // Without an `end` it ends with what is in it.
                let end = if self.kind(id) == "open_function" { body.end } else { end };
                return routine(outputs, self.matlab_text(&parts, "routine_name"), params, body, line, end);
            }
            "class_definition" => {
                let bases = parts.iter().filter(|part| self.kind(**part) == "base_name");
                let bases = bases.map(|part| base(self.text(*part), self.line(*part))).collect();
                return class(self.matlab_text(&parts, "type_name"), bases, block(), line, end);
            }
            "members_block" => {
                let items = parts.iter().filter_map(|part| match self.matlab_declared(*part, depth) {
                    Some(item) => Some(item),
                    None => self.matlab_is_value(*part).then(|| self.matlab_nested(*part, depth)),
                });
                let attributes = self.matlab_text(&parts, "attribute").unwrap_or_default();
                return members(self.matlab_text(&parts, "members").unwrap_or_default(), attributes, items.collect(), line, end);
            }
            "global_declaration" => Node::Body(parts.iter().filter_map(|part| self.matlab_declared(*part, depth)).collect()),
            "if_statement" => {
                let mut arms = vec![(Some(value()), block())];
                arms.append(&mut self.matlab_arms(&parts, ["elseif_clause", "else_clause"], depth));
                Node::Branch(arms)
            }
            "switch_statement" => {
                let arms = self.matlab_arms(&parts, ["case_clause", "otherwise_clause"], depth);
                Node::Body(vec![value(), block(), Expr::new(Node::Branch(arms), line, end)])
            }
            "while_statement" => Node::While(Box::new(value()), Box::new(block())),
            "for_statement" => {
                let turn = Node::While(Box::new(Expr::nothing(line, line)), Box::new(block()));
                Node::Body(vec![value(), Expr::new(turn, line, end)])
            }
            "do_statement" => {
                let test = self.matlab_find(&parts, "until").map(|_| value());
                Expr::repeated(block(), test, line)
            }
            "try_statement" => {
                let handlers = parts.iter().filter(|part| self.kind(**part) == "catch_clause").map(|part| {
                    let inner = self.children(*part);
                    let name = self.matlab_text(&inner, "declared_name").map(|name| String::from_utf8_lossy(name).into_owned());
                    (name, self.matlab_block(&inner, depth))
                });
                Node::Try(Box::new(Try { body: block(), handlers: handlers.collect(), last: None }))
            }
            "unwind_statement" => {
                let last = parts.iter().filter(|part| self.kind(**part) == "cleanup_clause");
                Node::Body(std::iter::once(block()).chain(last.map(|part| self.matlab_block(&self.children(*part), depth))).collect())
            }
            "spmd_statement" => return block(),
            "return_statement" => Node::Return(None),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_matlab(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;

        // Strip `%` line comments and `%{ ... %}` block comments outside double AND single-quoted strings
        // Preserve multi-byte UTF-8 characters verbatim (slice raw_line instead of `b[i] as char`).
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            let mut in_sq = false;
            let mut prev_nonws: u8 = 0;
            while i < b.len() {
                if in_block {
                    if i + 1 < b.len() && b[i] == b'%' && b[i + 1] == b'}' {
                        in_block = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if b[i] >= 0x80 {
                    let ch = raw_line[i..].chars().next().unwrap();
                    out.push(ch);
                    prev_nonws = b[i];
                    i += ch.len_utf8();
                    continue;
                }
                if in_dq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] < 0x80 {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'"' { in_dq = false; prev_nonws = b'"'; }
                    i += 1;
                    continue;
                }
                if in_sq {
                    out.push(b[i] as char);
                    if b[i] == b'\'' {
                        if i + 1 < b.len() && b[i + 1] == b'\'' {
                            out.push('\'');
                            i += 2;
                            continue;
                        }
                        in_sq = false;
                        prev_nonws = b'\'';
                    }
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'%' && b[i + 1] == b'{' {
                    in_block = true;
                    i += 2;
                    continue;
                }
                if b[i] == b'%' {
                    break;
                }
                if b[i] == b'"' {
                    in_dq = true;
                    out.push('"');
                    i += 1;
                    continue;
                }
                if b[i] == b'\'' {
                    let is_transpose = prev_nonws.is_ascii_alphanumeric()
                        || matches!(prev_nonws, b'_' | b')' | b']' | b'}' | b'.' | b'\'');
                    if !is_transpose && b[i + 1..].contains(&b'\'') {
                        in_sq = true;
                    }
                    out.push('\'');
                    prev_nonws = b'\'';
                    i += 1;
                    continue;
                }
                if b[i] != b' ' && b[i] != b'\t' {
                    prev_nonws = b[i];
                }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // Helper to extract MATLAB LHS target(s) from one comma-part before `=`
    }
}
