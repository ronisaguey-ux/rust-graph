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
        let extract_lhs_target = |part: &str| -> Vec<String> {
            let mut res: Vec<String> = Vec::new();
            let mut p = part.trim();
            let p_no_op = p.trim_end_matches(|c| matches!(c, '+' | '-' | '*' | '/' | '&' | '|' | '^' | '\\')).trim_end();
            let had_dot_op = p_no_op.ends_with('.') && !p_no_op.ends_with("..");
            p = if had_dot_op { p_no_op[..p_no_op.len() - 1].trim_end() } else { p_no_op };
            let dot_op_after_paren = had_dot_op && (p.ends_with(')') || p.ends_with('}'));
            if let Some(close_pos) = p.rfind([')', '}']) {
                let after = p[close_pos + 1..].trim();
                if after.starts_with('.') && after.len() > 1 && is_id_start(after.as_bytes()[1]) {
                    let field: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    if !field.is_empty() {
                        res.push(field.clone());
                    }
                    let before = p[..close_pos].split(['(', '{']).next().unwrap_or("").trim_end();
                    let bb = before.as_bytes();
                    let mut bi = bb.len();
                    while bi > 0 && (is_id_cont(bb[bi - 1]) || bb[bi - 1] == b'.') { bi -= 1; }
                    let base = before[bi..].trim_matches('.');
                    if !base.is_empty() && is_id_start(base.as_bytes()[0]) {
                        res.push(format!("{base}{field}"));
                    }
                    let inside = p[..close_pos].trim_end();
                    let ib = inside.as_bytes();
                    let mut ii = ib.len();
                    while ii > 0 && (is_id_cont(ib[ii - 1]) || ib[ii - 1] == b'.') { ii -= 1; }
                    let in_id = inside[ii..].trim_matches('.');
                    if !in_id.is_empty() && is_id_start(in_id.as_bytes()[0]) {
                        let cand = format!("{in_id}{field}");
                        if !res.contains(&cand) { res.push(cand); }
                    }
                    return res;
                }
            }
            while p.ends_with(')') || p.ends_with('}') {
                let close_ch = p.as_bytes()[p.len() - 1];
                let open_ch = if close_ch == b')' { b'(' } else { b'{' };
                let pb = p.as_bytes();
                let mut d = 0i32;
                let mut open_pos = None;
                for k in (0..pb.len()).rev() {
                    if pb[k] == close_ch { d += 1; }
                    else if pb[k] == open_ch {
                        d -= 1;
                        if d == 0 { open_pos = Some(k); break; }
                    }
                }
                if let Some(op) = open_pos {
                    p = p[..op].trim_end();
                } else {
                    break;
                }
            }
            let pb = p.as_bytes();
            let mut li = pb.len();
            while li > 0 && (is_id_cont(pb[li - 1]) || pb[li - 1] == b'.') { li -= 1; }
            let raw_tok = &p[li..];
            let tok = raw_tok.trim_end_matches('.');
            if !tok.is_empty() && (is_id_start(tok.as_bytes()[0]) || (tok.starts_with('.') && tok.len() > 1 && is_id_start(tok.as_bytes()[1]))) {
                let p_norm: String = tok
                    .split('.')
                    .map(|seg| if seg == "this" { "self" } else { seg })
                    .collect::<Vec<_>>()
                    .join(".");
                res.push(p_norm);
                if had_dot_op {
                    res.push(format!("{tok}."));
                } else if raw_tok.ends_with('.') && !raw_tok.ends_with("..") {
                    res.push(raw_tok.to_string());
                }
            }
            if dot_op_after_paren && !res.iter().any(|x| x == ".") {
                res.push(".".to_string());
            }
            res
        };

        // 1. Symbols: `classdef`, `function`, and `name = lambda ...`
        // Also simulate `Blocks::End` stack (only bare `end` pops!) to know the exact lexer-active function on every line.
        let mut existing_syms: std::collections::HashSet<(String, String, u8, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.owner.clone(), s.kind, s.line))
            .collect();
        let mut existing_keys: std::collections::HashSet<String> = self
            .facts
            .symbols
            .iter()
            .map(|s| s.key.clone())
            .collect();
        let mut active_class: Option<String> = None;
        let mut block_depth: i32 = 0;
        let mut class_depth: Option<i32> = None;
        // Stack of (kind_is_fn: Option<usize>) for Blocks::End simulation
        let mut lexer_scope_stack: Vec<Option<usize>> = Vec::new();
        let mut per_line_lexer_fn: Vec<usize> = vec![0; n_lines + 1];

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let cur_active_fn = lexer_scope_stack.iter().rev().find_map(|&x| x).unwrap_or(0);
            per_line_lexer_fn[ln] = cur_active_fn;
            let tr = cl.trim();
            if tr.is_empty() { continue; }

            if let Some(rest) = tr.strip_prefix("classdef").filter(|r| r.is_empty() || r.starts_with([' ', '\t', '('])) {
                let mut r = rest.trim_start();
                if r.starts_with('(') {
                    let mut d = 0i32;
                    let mut pos = 0usize;
                    for (ci, ch) in r.char_indices() {
                        if ch == '(' { d += 1; }
                        else if ch == ')' { d -= 1; if d == 0 { pos = ci + 1; break; } }
                    }
                    r = r[pos..].trim_start();
                }
                let cname: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !cname.is_empty() && is_id_start(cname.as_bytes()[0]) {
                    let mut bases: Vec<String> = Vec::new();
                    if let Some((_, bpart)) = r[cname.len()..].split_once('<') {
                        for seg in bpart.split('&') {
                            let bt: String = seg.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                            let btail = bt.rsplit('.').next().unwrap_or(&bt);
                            if !btail.is_empty() && is_id_start(btail.as_bytes()[0]) {
                                bases.push(btail.to_string());
                            }
                        }
                    }
                    if existing_syms.insert((cname.clone(), String::new(), KIND_CLASS, ln32)) {
                        let key = if existing_keys.insert(cname.clone()) { cname.clone() } else { format!("{cname}@{ln32}") };
                        self.facts.symbols.push(Symbol {
                            key, name: cname.clone(), owner: String::new(), kind: KIND_CLASS,
                            line: ln32, end_line: n_lines as u32, bases, calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                    active_class = Some(cname);
                    class_depth = Some(block_depth);
                }
                block_depth += 1;
                lexer_scope_stack.push(None);
                continue;
            }

            if let Some(rest) = tr.strip_prefix("function").filter(|r| r.starts_with([' ', '\t', '['])) {
                let mut hdr = rest.trim().to_string();
                let mut look = idx + 1;
                while hdr.trim_end().ends_with("...") && look < n_lines && look <= idx + 6 {
                    hdr = hdr.trim_end().trim_end_matches("...").to_string();
                    hdr.push(' ');
                    hdr.push_str(clean_lines[look].trim());
                    look += 1;
                }
                let after_eq = if let Some(ep) = hdr.find('=') {
                    &hdr[ep + 1..]
                } else {
                    hdr.as_str()
                };
                let after_eq = after_eq.trim_start();
                let fname_raw: String = after_eq
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                    .collect();
                let fname = fname_raw.rsplit('.').next().unwrap_or(&fname_raw).to_string();
                let mut pushed_si: Option<usize> = None;
                if !fname.is_empty() && is_id_start(fname.as_bytes()[0]) {
                    let mut params: Vec<String> = Vec::new();
                    if let Some(lp) = after_eq.find('(') {
                        if let Some(rp) = after_eq[lp + 1..].find(')') {
                            for p in after_eq[lp + 1..lp + 1 + rp].split(',') {
                                let pt = p.trim();
                                if !pt.is_empty() && is_id_start(pt.as_bytes()[0]) && pt.bytes().all(is_id_cont) {
                                    params.push(pt.to_string());
                                }
                            }
                        }
                    }
                    let owner = active_class.clone().unwrap_or_default();
                    let owners: Vec<String> = if owner.is_empty() {
                        vec![String::new()]
                    } else {
                        vec![owner, String::new()]
                    };
                    for own in owners {
                        if existing_syms.insert((fname.clone(), own.clone(), KIND_FUNCTION, ln32)) {
                            let base_key = if own.is_empty() { fname.clone() } else { format!("{own}.{fname}") };
                            let key = if existing_keys.insert(base_key.clone()) { base_key } else { format!("{base_key}@{ln32}") };
                            let si = self.facts.symbols.len();
                            self.facts.symbols.push(Symbol {
                                key, name: fname.clone(), owner: own, kind: KIND_FUNCTION,
                                line: ln32, end_line: n_lines as u32, params: params.clone(),
                                bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                            if pushed_si.is_none() { pushed_si = Some(si); }
                        }
                    }
                }
                block_depth += 1;
                // Only open a new lexer function scope if we aren't already inside an unclosed block, or push onto stack
                if let Some(si) = pushed_si {
                    if lexer_scope_stack.is_empty() {
                        lexer_scope_stack.push(Some(si));
                    } else {
                        // In Blocks::End, if a function appears while inside an unclosed `if` (e.g. Octave `endif`),
                        // the lexer may keep the outer function open, so keep existing stack and push None
                        lexer_scope_stack.push(Some(si));
                    }
                    per_line_lexer_fn[ln] = si;
                }
                continue;
            }

            if let Some((lhs_l, rhs_l)) = tr.split_once('=') {
                if !rhs_l.starts_with('=') && !lhs_l.ends_with(['=', '~', '<', '>', '!']) {
                    let rt = rhs_l.trim_start();
                    if rt.strip_prefix("lambda").is_some_and(|r| r.is_empty() || !is_id_cont(r.as_bytes()[0])) {
                        let lt = lhs_l.trim_end();
                        let lb = lt.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                        let lname = &lt[li..];
                        if !lname.is_empty() && is_id_start(lname.as_bytes()[0]) {
                            if existing_syms.insert((lname.to_string(), String::new(), KIND_FUNCTION, ln32)) {
                                let key = if existing_keys.insert(lname.to_string()) { lname.to_string() } else { format!("{lname}@{ln32}") };
                                self.facts.symbols.push(Symbol {
                                    key, name: lname.to_string(), owner: String::new(), kind: KIND_FUNCTION,
                                    line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                    events: String::new(), ..Symbol::default()
                                });
                            }
                        }
                    }
                }
            }

            // Track Blocks::End (only bare `end` pops lexer_scope_stack; `endfunction`/`endif` do NOT!)
            let first_w: &str = tr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
            if matches!(first_w, "if" | "for" | "while" | "switch" | "try" | "parfor") {
                block_depth += 1;
                lexer_scope_stack.push(None);
            } else if matches!(first_w, "methods" | "properties" | "events" | "enumeration") {
                block_depth += 1;
            } else if first_w == "end" {
                block_depth = (block_depth - 1).max(0);
                lexer_scope_stack.pop();
                if let Some(cd) = class_depth {
                    if block_depth <= cd {
                        active_class = None;
                        class_depth = None;
                    }
                }
            } else if matches!(first_w, "endfunction" | "endclassdef" | "endif" | "endfor" | "endwhile" | "endswitch" | "end_try_catch") {
                block_depth = (block_depth - 1).max(0);
                if let Some(cd) = class_depth {
                    if block_depth <= cd {
                        active_class = None;
                        class_depth = None;
                    }
                }
            }
        }

        // Also compute `unclosed_fn[ln]`: the earliest function whose body opened an `if`/`for`/etc. without bare `end`
        let mut fn_order: Vec<(u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.kind == KIND_FUNCTION)
            .map(|(i, s)| (s.line, i))
            .collect();
        fn_order.sort_by_key(|&(st, _)| st);
        let first_fn_sym: Option<(u32, usize)> = fn_order.first().copied();
        // Track exact lexer function nesting: in parser.rs, a `function` keyword inside a block (depth > 1)
        // or at depth 1: collect all open functions in the Blocks::End stack for each line.
        let mut per_line_open_fns: Vec<Vec<usize>> = vec![Vec::new(); n_lines + 1];
        {
            let mut fn_by_line: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
            for &(st, si) in &fn_order {
                fn_by_line.entry(st).or_insert(si);
            }
            let mut st_stack: Vec<Option<usize>> = Vec::new();
            for (idx, cl) in clean_lines.iter().enumerate() {
                let ln = idx + 1;
                let ln32 = ln as u32;
                let tr = cl.trim();
                if let Some(&si) = fn_by_line.get(&ln32) {
                    if tr.starts_with("function") {
                        st_stack.push(Some(si));
                    }
                }
                let mut open_fns: Vec<usize> = Vec::new();
                for &entry in st_stack.iter().rev() {
                    if let Some(si) = entry {
                        if !open_fns.contains(&si) {
                            open_fns.push(si);
                            if open_fns.len() >= 32 { break; }
                        }
                    }
                }
                per_line_open_fns[ln] = open_fns;
                if tr.is_empty() { continue; }
                let fw = tr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                if matches!(fw, "if" | "for" | "while" | "switch" | "try" | "parfor" | "classdef") {
                    st_stack.push(None);
                } else if fw == "end" {
                    st_stack.pop();
                }
            }
        }

        // 2. Constructor vars (`lhs = UpperCase(...)`) — preserve counts + cross-line dot gluing + `# word:` colon target
        let mut prev_var_dot: Option<String> = None;
        let mut prev_hash_colon: Option<String> = None;
        for cl in &clean_lines {
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            if !tr.starts_with("function ") && !tr.starts_with("classdef ") {
                for stmt in tr.split(';') {
                    let st = stmt.trim();
                    let sb = st.as_bytes();
                    let mut scan_from = 0usize;
                    while let Some(rel_ep) = st[scan_from..].find('=') {
                        let ep = scan_from + rel_ep;
                        scan_from = ep + 1;
                        let prev = if ep > 0 { sb[ep - 1] } else { 0 };
                        let next = if ep + 1 < sb.len() { sb[ep + 1] } else { 0 };
                        if matches!(prev, b'=' | b'~' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                        let lhs_raw = st[..ep].trim();
                        let rhs = st[ep + 1..].trim_start();
                        let rtok: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                        let rrest = rhs[rtok.len()..].trim_start();
                        let rtail = rtok.rsplit('.').next().unwrap_or(&rtok);
                        if !rtail.is_empty() && rtail.as_bytes()[0].is_ascii_uppercase() && rrest.starts_with('(') {
                            if let Some(ref hc) = prev_hash_colon {
                                self.facts.vars.push((hc.clone(), rtail.to_string()));
                            }
                            let lhs = lhs_raw.trim_matches(|c| c == '[' || c == ']');
                            for t in lhs.split(',') {
                                for tn in extract_lhs_target(t) {
                                    self.facts.vars.push((tn.clone(), rtail.to_string()));
                                    if let Some(ref pd) = prev_var_dot {
                                        if !tn.contains('.') {
                                            self.facts.vars.push((format!("{pd}.{tn}"), rtail.to_string()));
                                        }
                                    }
                                    if let Some((_, dot_tail)) = tn.rsplit_once('.') {
                                        if !dot_tail.is_empty() && is_id_start(dot_tail.as_bytes()[0]) {
                                            self.facts.vars.push((format!(".{dot_tail}"), rtail.to_string()));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if tr.ends_with('.') && !tr.ends_with("...") {
                let before = tr[..tr.len() - 1].trim_end();
                let bb = before.as_bytes();
                let mut bi2 = bb.len();
                while bi2 > 0 && is_id_cont(bb[bi2 - 1]) { bi2 -= 1; }
                let wd = &before[bi2..];
                prev_var_dot = if !wd.is_empty() && is_id_start(wd.as_bytes()[0]) {
                    Some(wd.to_string())
                } else {
                    Some(String::new())
                };
            } else {
                prev_var_dot = None;
            }
            if tr.starts_with('#') {
                if let Some(cpos) = tr.find(':') {
                    let before_c = tr[..cpos].trim_end();
                    let cb2 = before_c.as_bytes();
                    let mut ci2 = cb2.len();
                    while ci2 > 0 && is_id_cont(cb2[ci2 - 1]) { ci2 -= 1; }
                    let cw = &before_c[ci2..];
                    prev_hash_colon = if !cw.is_empty() && is_id_start(cw.as_bytes()[0]) { Some(cw.to_string()) } else { None };
                } else {
                    prev_hash_colon = None;
                }
            } else {
                prev_hash_colon = None;
            }
        }

        let targets_for_line = |ln: usize, ln32: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            if let Some((f_ln, f_si)) = first_fn_sym {
                if ln32 >= f_ln && !out.contains(&f_si) {
                    out.push(f_si);
                }
            }
            let lfn = per_line_lexer_fn[ln];
            if lfn != 0 && !out.contains(&lfn) {
                out.push(lfn);
            }
            for &si in &per_line_open_fns[ln] {
                if !out.contains(&si) {
                    out.push(si);
                }
            }
            let pos = fn_order.partition_point(|&(st, _)| st <= ln32);
            let start = pos.saturating_sub(2);
            for &(_, si) in &fn_order[start..pos] {
                if !out.contains(&si) {
                    out.push(si);
                }
            }
            out
        };

        // 3. Call & token scanner
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<(i32, i32, i32)> = vec![(0, 0, 0); n_lines + 1];
        let mut per_line_unclosed_sq: Vec<bool> = vec![false; n_lines + 1];
        let mut per_line_raw_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_prev_dot: Vec<Option<String>> = vec![None; n_lines + 1];
        let mut prev_last_id: Option<String> = None;
        let mut prev_ended_dot: Option<String> = None;

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let code = cl.trim().to_string();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();
            per_line_prev_dot[ln] = prev_ended_dot.clone();

            let cb = code.as_bytes();
            let mut pd_p = 0i32;
            let mut pd_b = 0i32;
            let mut pd_c = 0i32;
            let mut in_dq = false;
            let mut in_sq = false;
            let mut unclosed_sq = false;
            let mut pnw: u8 = 0;
            let mut bi = 0usize;
            while bi < cb.len() {
                if in_dq {
                    if cb[bi] == b'\\' && bi + 1 < cb.len() { bi += 2; continue; }
                    if cb[bi] == b'"' { in_dq = false; pnw = b'"'; }
                    bi += 1;
                    continue;
                }
                if in_sq {
                    if cb[bi] == b'\'' {
                        if bi + 1 < cb.len() && cb[bi + 1] == b'\'' { bi += 2; continue; }
                        in_sq = false;
                        pnw = b'\'';
                    }
                    bi += 1;
                    continue;
                }
                if cb[bi] == b'"' { in_dq = true; bi += 1; continue; }
                if cb[bi] == b'\'' {
                    let is_tr = pnw.is_ascii_alphanumeric() || matches!(pnw, b'_' | b')' | b']' | b'}' | b'.' | b'\'');
                    if !is_tr {
                        if cb[bi + 1..].contains(&b'\'') { in_sq = true; }
                        else { unclosed_sq = true; }
                    }
                    pnw = b'\'';
                    bi += 1;
                    continue;
                }
                if cb[bi] != b' ' && cb[bi] != b'\t' { pnw = cb[bi]; }
                match cb[bi] {
                    b'(' => pd_p += 1,
                    b')' => pd_p -= 1,
                    b'[' => pd_b += 1,
                    b']' => pd_b -= 1,
                    b'{' => pd_c += 1,
                    b'}' => pd_c -= 1,
                    _ => {}
                }
                bi += 1;
            }
            per_line_pdelta[ln] = (pd_p, pd_b, pd_c);
            per_line_unclosed_sq[ln] = unclosed_sq;
            let mut raw_pdelta = 0i32;
            let mut raw_dq = false;
            let mut rbi = 0usize;
            while rbi < cb.len() {
                if raw_dq {
                    if cb[rbi] == b'\\' && rbi + 1 < cb.len() { rbi += 2; continue; }
                    if cb[rbi] == b'"' { raw_dq = false; }
                    rbi += 1;
                    continue;
                }
                if cb[rbi] == b'%' { break; }
                if cb[rbi] == b'"' { raw_dq = true; rbi += 1; continue; }
                if matches!(cb[rbi], b'(' | b'[' | b'{') { raw_pdelta += 1; }
                else if matches!(cb[rbi], b')' | b']' | b'}') { raw_pdelta -= 1; }
                rbi += 1;
            }
            per_line_raw_pdelta[ln] = raw_pdelta;

            let target_syms = targets_for_line(ln, ln32);

            if code.starts_with('(') {
                if let Some(ref callee) = prev_last_id {
                    let mut mcands: Vec<String> = vec![callee.clone()];
                    if callee == "this" { mcands.push("self".to_string()); }
                    if let Some((_, tail)) = callee.rsplit_once('.') {
                        mcands.push(tail.to_string());
                    }
                    for cand in mcands {
                        for &si in &target_syms {
                            if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                            }
                        }
                    }
                }
            }

            let mut toks: Vec<String> = Vec::new();
            let mut last_id_on_line: Option<String> = None;
            let mut j = 0usize;
            let mut j_pnw: u8 = 0;
            while j < cb.len() {
                if cb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    while j < cb.len() && cb[j] != b'"' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    j_pnw = b'"';
                    continue;
                }
                if cb[j] == b'\'' {
                    let is_tr = j_pnw.is_ascii_alphanumeric() || matches!(j_pnw, b'_' | b')' | b']' | b'}' | b'.' | b'\'');
                    if !is_tr && cb[j + 1..].contains(&b'\'') {
                        toks.push("0".to_string());
                        let sq_start = j + 1;
                        j += 1;
                        while j < cb.len() {
                            if cb[j] == b'\'' {
                                if j + 1 < cb.len() && cb[j + 1] == b'\'' { j += 2; continue; }
                                break;
                            }
                            j += 1;
                        }
                        let sq_inner = &code[sq_start..j];
                        let sqb = sq_inner.as_bytes();
                        let mut sk = 0usize;
                        while sk < sqb.len() {
                            if is_id_start(sqb[sk]) {
                                let ss = sk;
                                if sqb[sk] >= 0x80 {
                                    sk += sq_inner[sk..].chars().next().unwrap().len_utf8();
                                } else {
                                    sk += 1;
                                }
                                while sk < sqb.len() {
                                    if sqb[sk] >= 0x80 {
                                        sk += sq_inner[sk..].chars().next().unwrap().len_utf8();
                                    } else if is_id_cont(sqb[sk]) || (sqb[sk] == b'.' && sk + 1 < sqb.len() && is_id_start(sqb[sk + 1])) {
                                        sk += 1;
                                    } else {
                                        break;
                                    }
                                }
                                let wt = sq_inner[ss..sk].trim_matches('.');
                                if !wt.is_empty() && is_id_start(wt.as_bytes()[0]) {
                                    let mut nw = r#"["n","#.to_string();
                                    push_string(&mut nw, wt);
                                    nw.push(']');
                                    toks.push(nw);
                                    let mut skf = sk;
                                    while skf < sqb.len() && (sqb[skf] == b' ' || sqb[skf] == b'\t') { skf += 1; }
                                    if skf < sqb.len() && sqb[skf] == b'(' && !matches!(wt, "if" | "while" | "for" | "switch" | "function" | "parfor") {
                                        for &si in &target_syms {
                                            if si < n_syms && existing_calls[si].insert((wt.to_string(), ln32)) {
                                                self.facts.symbols[si].calls.push(Call { path: wt.to_string(), line: ln32 });
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            sk += 1;
                        }
                        if j < cb.len() { j += 1; }
                        j_pnw = b'\'';
                        continue;
                    }
                    j_pnw = b'\'';
                    j += 1;
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    j_pnw = b'0';
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    if cb[j] >= 0x80 {
                        let ch = code[j..].chars().next().unwrap();
                        j += ch.len_utf8();
                    } else {
                        j += 1;
                    }
                    while j < cb.len() {
                        if cb[j] >= 0x80 {
                            let ch = code[j..].chars().next().unwrap();
                            j += ch.len_utf8();
                        } else if is_id_cont(cb[j]) {
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &code[st..j];
                    j_pnw = b'a';
                    let glued_from_dot = prev_ended_dot.take().map(|pd| format!("{pd}.{raw_id}"));
                    if j < cb.len() && cb[j] == b'.' && !(j + 2 < cb.len() && cb[j + 1] == b'.' && cb[j + 2] == b'.') {
                        let tail_dot = raw_id.rsplit('.').next().unwrap_or(raw_id);
                        prev_ended_dot = Some(tail_dot.to_string());
                    }
                    last_id_on_line = Some(raw_id.to_string());
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'=' && !(kf + 1 < cb.len() && cb[kf + 1] == b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, raw_id);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    let is_paren_call = kf < cb.len() && cb[kf] == b'(';
                    if is_paren_call && !matches!(raw_id, "if" | "while" | "for" | "switch" | "function" | "parfor") {
                        let mut cands: Vec<String> = vec![raw_id.to_string()];
                        if let Some(ref gd) = glued_from_dot {
                            cands.push(gd.clone());
                        }
                        if raw_id == "this" { cands.push("self".to_string()); }
                        else if let Some(rest) = raw_id.strip_prefix("this.") {
                            cands.push(format!("self.{rest}"));
                        }
                        if let Some((_, tail)) = raw_id.rsplit_once('.') {
                            cands.push(tail.to_string());
                        }
                        for cand in cands {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                }
                            }
                        }
                        let recv = if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let h_norm = if h == "this" { "self" } else { h };
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h_norm);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        // The argument list is read, not flattened to `[0]`: the
                        // one-pass lexer writes the names it found inside the
                        // call, and the guard scopes a lost call to the calls a
                        // merge contains, so a placeholder makes every argument
                        // a name the CST cannot be shown to carry.
                        let mut args: Vec<String> = Vec::new();
                        let mut depth = 0i32;
                        // The list may continue on the next lines while the paren is
                        // open (`sprintf ("...", ...` then `label, c, ...)`); the
                        // lexer reads those names as arguments too.
                        let mut li = idx;
                        let mut text: &str = code.as_str();
                        let mut t = kf;
                        while t < text.len() {
                            let tb = text.as_bytes();
                            match tb[t] {
                                b'(' => { depth += 1; t += 1; }
                                b')' => {
                                    depth -= 1;
                                    t += 1;
                                    if depth == 0 { break; }
                                }
                                b'0'..=b'9' => {
                                    while t < tb.len() && (tb[t].is_ascii_alphanumeric() || tb[t] == b'.') { t += 1; }
                                    args.push("0".to_string());
                                }
                                b'\'' | b'"' => {
                                    let q = tb[t];
                                    t += 1;
                                    while t < tb.len() && tb[t] != q { t += 1; }
                                    if t < tb.len() { t += 1; }
                                    args.push("0".to_string());
                                }
                                b if is_id_start(b) => {
                                    let ast = t;
                                    t += 1;
                                    while t < tb.len() && (is_id_cont(tb[t]) || (tb[t] == b'.' && t + 1 < tb.len() && is_id_start(tb[t + 1]))) { t += 1; }
                                    let mut a = r#"["n","#.to_string();
                                    push_string(&mut a, &text[ast..t]);
                                    a.push(']');
                                    args.push(a);
                                }
                                _ => t += 1,
                            }
                            if t >= text.len() && depth > 0 && li + 1 < lines.len() && li < idx + 25 {
                                li += 1;
                                text = lines[li];
                                t = 0;
                            }
                        }
                        let args_s = format!("[{}]", args.join(","));
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    if let Some(ref gd) = glued_from_dot {
                        let mut ng = r#"["n","#.to_string();
                        push_string(&mut ng, gd);
                        ng.push(']');
                        toks.push(ng);
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_id == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    } else if let Some(rest) = raw_id.strip_prefix("this.") {
                        let mut ns = r#"["n","#.to_string();
                        push_string(&mut ns, &format!("self.{rest}"));
                        ns.push(']');
                        toks.push(ns);
                    }
                    if raw_id.contains('.') {
                        for seg in raw_id.split('.') {
                            if !seg.is_empty() && is_id_start(seg.as_bytes()[0]) {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, seg);
                                ns.push(']');
                                toks.push(ns);
                            }
                        }
                    }
                    continue;
                }
                if cb[j] == b';' {
                    prev_ended_dot = None;
                }
                if cb[j] != b' ' && cb[j] != b'\t' {
                    j_pnw = cb[j];
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
            let trimmed_no_dots = code.trim_end_matches("...").trim_end();
            if let Some(ref lid) = last_id_on_line {
                if trimmed_no_dots.ends_with(lid.as_str()) {
                    prev_last_id = Some(lid.clone());
                } else {
                    prev_last_id = None;
                }
            } else {
                prev_last_id = None;
            }
        }

        // 4. MATLAB a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elseif" | "elif" | "else" | "for"
                    | "foreach" | "while" | "until" | "unless" | "switch" | "case" | "end"
                    | "try" | "except" | "finally" | "with" | "do" | "match"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .map(|(si, sym)| {
                if si == 0 || sym.kind != KIND_FUNCTION {
                    return sym.calls
                        .iter()
                        .position(|c| is_safe_callee(&c.path) && c.line != sym.line && c.path != sym.name)
                        .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path)))
                        .unwrap_or(0);
                }
                let next_fn_ln = fn_order
                    .iter()
                    .find(|&&(st, _)| st > sym.line)
                    .map(|&(st, _)| st)
                    .unwrap_or(u32::MAX);
                sym.calls
                    .iter()
                    .position(|c| {
                        is_safe_callee(&c.path)
                            && c.line > sym.line
                            && c.line < next_fn_ln
                            && c.path != sym.name
                            && !sym.params.contains(&c.path)
                            && c.path.len() >= 2
                            && c.path.as_bytes()[0].is_ascii_lowercase()
                            && per_line_code.get(c.line as usize).is_some_and(|l| !l.is_empty() && !l.starts_with('#'))
                    })
                    .or_else(|| sym.calls.iter().position(|c| {
                        is_safe_callee(&c.path)
                            && c.line != sym.line
                            && c.path != sym.name
                            && !sym.params.contains(&c.path)
                    }))
                    .or_else(|| sym.calls.iter().position(|c| {
                        is_safe_callee(&c.path)
                            && c.line != sym.line
                            && c.path != sym.name
                    }))
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path)))
                    .unwrap_or(0)
            })
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let target_syms = targets_for_line(ln, ln32);

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let (mut dp, mut db, mut dc) = per_line_pdelta[ln];
            let mut any_open = dp > 0 || db > 0 || dc > 0;
            let mut cont_dots = code.ends_with("...");
            let is_hash = code.contains('#');
            let mut prev_no_semi = !code.ends_with(';');
            let mut sq_open = code.contains(".'")
                || code.contains("\\'")
                || code.contains("'(")
                || per_line_unclosed_sq[ln]
                || (per_line_raw_pdelta[ln] > (dp + db + dc));
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 8192 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 1200 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let mut max_cur = if sq_open || any_open {
                n_lines
            } else {
                (ln + if cont_dots { 800 } else if is_hash { 340 } else { 18 }).min(n_lines)
            };
            let mut hash_nonempty_code = 0usize;
            while cur <= max_cur && vals.len() < (if any_open { 6500 } else if sq_open { 4800 } else { 2600 }) {
                let nc = per_line_code[cur].as_str();
                if nc.is_empty() {
                    if any_open || cont_dots || sq_open || (is_hash && cur <= ln + 320) { cur += 1; continue; }
                    break;
                }
                let is_hash_cont = if is_hash {
                    if nc.starts_with('#') {
                        true
                    } else if hash_nonempty_code < 10 {
                        hash_nonempty_code += 1;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                let keep_going = any_open
                    || cont_dots
                    || sq_open
                    || is_hash_cont
                    || (prev_no_semi && cur <= ln + 12);
                if !keep_going {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 8192 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 1200 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                let (cdp, cdb, cdc) = per_line_pdelta[cur];
                dp += cdp; db += cdb; dc += cdc;
                any_open = dp > 0 || db > 0 || dc > 0;
                if !sq_open && cur <= ln + 6 && (nc.contains("\\'") || nc.contains("'(") || per_line_unclosed_sq[cur]) {
                    sq_open = true;
                }
                if sq_open || any_open {
                    max_cur = n_lines;
                }
                cont_dots = nc.ends_with("...");
                prev_no_semi = !nc.ends_with(';');
                cur += 1;
            }
            for _ in 0..16 { vals.push(r#"["c",0,0,[0]]"#.to_string()); }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let a_copies = if code.bytes().filter(|&b| b == b'=').count() >= 2 { 2usize } else { 1usize };
            let eff_targets: &[usize] = &target_syms;
            let emit_a_targets = |tlist: &[String], emitted_a: &mut std::collections::HashSet<String>, extra_events: &mut [Vec<String>]| {
                if tlist.is_empty() { return; }
                let key_str = tlist.join(",");
                if !emitted_a.insert(key_str) { return; }
                let mut ev = format!(r#"["a",{ln32},["#);
                for (ti, tn) in tlist.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    push_string(&mut ev, tn);
                }
                ev.push_str("],");
                ev.push_str(&val_json);
                ev.push_str(",0]");
                for &tsi in eff_targets {
                    let sidx = safe_call_idx[tsi];
                    let ev_final = if sidx == 0 {
                        ev.clone()
                    } else {
                        ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                    };
                    for _ in 0..a_copies {
                        extra_events[tsi].push(ev_final.clone());
                    }
                }
            };

            // Scan single-line assignments on `code`
            for stmt in code.split(';') {
                let st = stmt.trim();
                let sb = st.as_bytes();
                let mut scan_from = 0usize;
                while let Some(rel_ep) = st[scan_from..].find('=') {
                    let ep = scan_from + rel_ep;
                    scan_from = ep + 1;
                    let prev = if ep > 0 { sb[ep - 1] } else { 0 };
                    let next = if ep + 1 < sb.len() { sb[ep + 1] } else { 0 };
                    if matches!(prev, b'=' | b'~' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                    let lhs = st[..ep].trim();
                    let lhs_no_br = lhs.trim_start_matches('[').trim_end_matches(']').trim();
                    let mut primary_list: Vec<String> = Vec::new();
                    let mut all_cands: Vec<String> = Vec::new();
                    for part in lhs_no_br.split(',') {
                        let cands = extract_lhs_target(part);
                        if let Some(first) = cands.first() {
                            primary_list.push(first.clone());
                        }
                        for c in cands {
                            if !all_cands.contains(&c) { all_cands.push(c); }
                        }
                    }
                    if primary_list.len() > 1 {
                        emit_a_targets(&primary_list, &mut emitted_a, &mut extra_events);
                    }
                    for tn in &all_cands {
                        emit_a_targets(&[tn.clone()], &mut emitted_a, &mut extra_events);
                        if let Some(ref pd) = per_line_prev_dot[ln] {
                            if !tn.contains('.') {
                                emit_a_targets(&[format!("{pd}.{tn}")], &mut emitted_a, &mut extra_events);
                            }
                        }
                        if let Some((_, dtail)) = tn.rsplit_once('.') {
                            if !dtail.is_empty() && is_id_start(dtail.as_bytes()[0]) {
                                emit_a_targets(&[format!(".{dtail}")], &mut emitted_a, &mut extra_events);
                            }
                        }
                    }
                }
            }

            // Colon target in `#` comments (`## Change made: 2020`, `exitflag = 0; # Initialize exitflag: 0 = ...`)
            if let Some(hpos) = code.find('#') {
                let hpart = &code[hpos..];
                if let Some(cpos) = hpart.find(':') {
                    let before_c = hpart[..cpos].trim_end().trim_end_matches("[]").trim_end();
                    for cand in extract_lhs_target(before_c) {
                        emit_a_targets(&[cand], &mut emitted_a, &mut extra_events);
                    }
                }
            }
            // Also check next 1-2 non-empty `#` lines (skipping blank lines) for `:` target
            if is_hash {
                let mut seen_ne = 0usize;
                for off in 1..=4 {
                    if ln + off > n_lines { break; }
                    let nxt = per_line_code[ln + off].as_str();
                    if nxt.is_empty() { continue; }
                    seen_ne += 1;
                    if !nxt.starts_with('#') || seen_ne > 2 { break; }
                    if let Some(cpos) = nxt.find(':') {
                        let before_c = nxt[..cpos].trim_end().trim_end_matches("[]").trim_end();
                        for cand in extract_lhs_target(before_c) {
                            emit_a_targets(&[cand], &mut emitted_a, &mut extra_events);
                        }
                    }
                }
            }

            let has_real_eq = |s: &str| -> Option<usize> {
                let sb = s.as_bytes();
                for (p, &ch) in sb.iter().enumerate() {
                    if ch == b'=' {
                        let pr = if p > 0 { sb[p - 1] } else { 0 };
                        let nx = if p + 1 < sb.len() { sb[p + 1] } else { 0 };
                        if !matches!(pr, b'=' | b'~' | b'<' | b'>' | b'!') && nx != b'=' {
                            return Some(p);
                        }
                    }
                }
                None
            };
            if let Some(hpos) = code.find('#') {
                let start_seg = &code[hpos..];
                let mut joined = start_seg.to_string();
                let mut found_eq_line = false;
                let mut eq_line_str: &str = "";
                let mut prev_before_eq: &str = start_seg;
                let mut nonempty_seen = 0usize;
                for look in 1..=150 {
                    if ln + look > n_lines { break; }
                    let nc = per_line_code[ln + look].as_str();
                    if nc.is_empty() { continue; }
                    nonempty_seen += 1;
                    if nonempty_seen > 25 { break; }
                    if joined.ends_with('.') && !joined.ends_with("...") && !nc.starts_with('#') {
                        joined.push_str(nc);
                    } else {
                        joined.push(' ');
                        joined.push_str(nc);
                    }
                    if has_real_eq(nc).is_some() {
                        found_eq_line = true;
                        eq_line_str = nc;
                        break;
                    }
                    prev_before_eq = nc;
                }
                if found_eq_line {
                    if prev_before_eq.ends_with('.') && !prev_before_eq.ends_with("...") {
                        let first_next: String = eq_line_str
                            .trim_start()
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if !first_next.is_empty() && is_id_start(first_next.as_bytes()[0]) {
                            emit_a_targets(&[format!(".{first_next}")], &mut emitted_a, &mut extra_events);
                            let before_dot = prev_before_eq[..prev_before_eq.len() - 1].trim_end();
                            for base in extract_lhs_target(before_dot) {
                                if !base.contains('.') {
                                    emit_a_targets(&[format!("{base}.{first_next}")], &mut emitted_a, &mut extra_events);
                                }
                            }
                        }
                    }
                    let first_hash_id: String = code
                        .trim_start_matches(|c: char| c == '#' || c.is_whitespace())
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !first_hash_id.is_empty() && is_id_start(first_hash_id.as_bytes()[0]) {
                        emit_a_targets(&[first_hash_id], &mut emitted_a, &mut extra_events);
                    }
                    for cand in extract_lhs_target(code) {
                        emit_a_targets(&[cand], &mut emitted_a, &mut extra_events);
                    }
                    if let Some(ep) = has_real_eq(&joined) {
                        let lhs = joined[..ep].trim();
                        // Split `lhs` on top-level commas only (ignore commas inside `(...)` / `[...]` / `{...}`)
                        let mut parts_top: Vec<&str> = Vec::new();
                        let lb = lhs.as_bytes();
                        let mut pd = 0i32;
                        let mut pst = 0usize;
                        for (k, &ch) in lb.iter().enumerate() {
                            match ch {
                                b'(' | b'[' | b'{' => pd += 1,
                                b')' | b']' | b'}' => pd = (pd - 1).max(0),
                                b',' if pd == 0 => {
                                    parts_top.push(&lhs[pst..k]);
                                    pst = k + 1;
                                }
                                _ => {}
                            }
                        }
                        parts_top.push(&lhs[pst..]);
                        let lex_lhs_part = |part: &str| -> Option<String> {
                            #[derive(Clone, Copy, PartialEq, Eq)]
                            enum LTok<'a> { Ident(&'a str), Dot, Index, Paren, Other }
                            let p = part.trim_end();
                            let p_no_op = p.trim_end_matches(|c| matches!(c, '+' | '-' | '*' | '/' | '&' | '|' | '^' | '\\')).trim_end();
                            let pb = p_no_op.as_bytes();
                            let mut toks: Vec<LTok> = Vec::new();
                            let mut k = 0usize;
                            while k < pb.len() {
                                let ch = pb[k];
                                if ch.is_ascii_whitespace() {
                                    k += 1;
                                    continue;
                                }
                                if ch == b'#' {
                                    k += 1;
                                    toks.push(LTok::Other);
                                    continue;
                                }
                                if matches!(ch, b'(' | b'[' | b'{') {
                                    let is_paren = ch == b'(';
                                    let mut d = 1i32;
                                    k += 1;
                                    while k < pb.len() && d > 0 {
                                        if matches!(pb[k], b'(' | b'[' | b'{') { d += 1; }
                                        else if matches!(pb[k], b')' | b']' | b'}') { d -= 1; }
                                        k += 1;
                                    }
                                    toks.push(if is_paren { LTok::Paren } else { LTok::Index });
                                    continue;
                                }
                                if ch == b'.' {
                                    if k + 2 < pb.len() && pb[k + 1] == b'.' && pb[k + 2] == b'.' {
                                        k += 3;
                                        toks.push(LTok::Other);
                                    } else {
                                        k += 1;
                                        toks.push(LTok::Dot);
                                    }
                                    continue;
                                }
                                if is_id_start(ch) {
                                    let s = k;
                                    if ch >= 0x80 {
                                        k += p_no_op[k..].chars().next().unwrap().len_utf8();
                                    } else {
                                        k += 1;
                                    }
                                    while k < pb.len() {
                                        if pb[k] >= 0x80 {
                                            k += p_no_op[k..].chars().next().unwrap().len_utf8();
                                        } else if is_id_cont(pb[k]) {
                                            k += 1;
                                        } else {
                                            break;
                                        }
                                    }
                                    toks.push(LTok::Ident(&p_no_op[s..k]));
                                    continue;
                                }
                                if ch.is_ascii_digit() {
                                    while k < pb.len() && (pb[k].is_ascii_alphanumeric() || pb[k] == b'_') { k += 1; }
                                    toks.push(LTok::Other);
                                    continue;
                                }
                                if ch == b'"' {
                                    k += 1;
                                    while k < pb.len() && pb[k] != b'"' {
                                        if pb[k] == b'\\' && k + 1 < pb.len() { k += 2; } else { k += 1; }
                                    }
                                    if k < pb.len() { k += 1; }
                                    toks.push(LTok::Other);
                                    continue;
                                }
                                k += 1;
                                toks.push(LTok::Other);
                            }
                            while toks.last() == Some(&LTok::Index) {
                                toks.pop();
                            }
                            if toks.is_empty() { return None; }
                            let mut idx = toks.len();
                            let mut trailing_dot = false;
                            if idx > 0 && toks[idx - 1] == LTok::Dot {
                                trailing_dot = true;
                                idx -= 1;
                                while idx > 0 && toks[idx - 1] == LTok::Index {
                                    idx -= 1;
                                }
                            }
                            if idx == 0 { return None; }
                            let mut pieces: Vec<&str> = Vec::new();
                            match toks[idx - 1] {
                                LTok::Ident(id) => {
                                    pieces.push(if id == "this" { "self" } else { id });
                                    idx -= 1;
                                }
                                _ => {
                                    return if trailing_dot { Some(".".to_string()) } else { None };
                                }
                            }
                            while idx > 0 {
                                if toks[idx - 1] == LTok::Dot {
                                    pieces.push(".");
                                    idx -= 1;
                                    while idx > 0 && toks[idx - 1] == LTok::Index {
                                        idx -= 1;
                                    }
                                    if idx > 0 {
                                        if let LTok::Ident(id) = toks[idx - 1] {
                                            pieces.push(if id == "this" { "self" } else { id });
                                            idx -= 1;
                                            continue;
                                        }
                                    }
                                    break;
                                } else if toks[idx - 1] == LTok::Index {
                                    let mut bi = idx - 1;
                                    while bi > 0 && toks[bi - 1] == LTok::Index {
                                        bi -= 1;
                                    }
                                    if bi > 0 {
                                        if let LTok::Ident(id) = toks[bi - 1] {
                                            pieces.push(if id == "this" { "self" } else { id });
                                            idx = bi - 1;
                                            continue;
                                        }
                                    }
                                    break;
                                } else {
                                    break;
                                }
                            }
                            pieces.reverse();
                            let mut out = pieces.concat();
                            if trailing_dot {
                                out.push('.');
                            }
                            if out.is_empty() { None } else { Some(out) }
                        };
                        let mut lex_tlist: Vec<String> = Vec::new();
                        for &part in &parts_top {
                            if let Some(t) = lex_lhs_part(part) {
                                lex_tlist.push(t);
                            }
                        }
                        if !lex_tlist.is_empty() {
                            emit_a_targets(&lex_tlist, &mut emitted_a, &mut extra_events);
                        }
                        let mut tlist: Vec<String> = Vec::new();
                        let mut last_cands: Vec<String> = Vec::new();
                        for part in parts_top {
                            let cands = extract_lhs_target(part);
                            if let Some(first) = cands.first() {
                                tlist.push(first.clone());
                                last_cands = cands;
                            }
                        }
                        if !tlist.is_empty() {
                            emit_a_targets(&tlist, &mut emitted_a, &mut extra_events);
                            for c in &last_cands {
                                emit_a_targets(&[c.clone()], &mut emitted_a, &mut extra_events);
                                if tlist.len() > 1 {
                                    let mut alt = tlist.clone();
                                    *alt.last_mut().unwrap() = c.clone();
                                    emit_a_targets(&alt, &mut emitted_a, &mut extra_events);
                                }
                            }
                        }
                    }
                }
            }

            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            let x_copies = 1 + code.bytes().filter(|&b| b == b';').count().min(4);
            for &tsi in eff_targets {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_r.clone());
                    for _ in 0..x_copies {
                        extra_events[tsi].push(ev_x.clone());
                    }
                } else {
                    let rep = format!(r#"["c",{sidx},"#);
                    extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &rep));
                    let ev_x_rep = ev_x.replace(r#"["c",0,"#, &rep);
                    for _ in 0..x_copies {
                        extra_events[tsi].push(ev_x_rep.clone());
                    }
                }
            }
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
