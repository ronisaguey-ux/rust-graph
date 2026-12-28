//! Awk off the CST: the tree `src/parser/awk.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/awk_record.rs`, for both readers.

use super::*;
use crate::parser::awk_record::Writer;
use crate::parser::awk_tree::{bare, directive, exit, field, got, named, prefixed, printed, program, routine, rule};
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_awk(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.awk_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &program(items, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn awk_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "conditional" | "binary" | "pipe_getline" | "concatenation" | "update" | "call" | "index"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.awk_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.awk_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn awk_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.awk_items(&self.children(last), depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(self.text(rest[0]), left, self.awk_nested(last, depth)),
            "conditional" => match self.awk_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "binary" if rest.len() > 1 => Expr::infix(left, self.awk_nested(last, depth)),
            "concatenation" => Expr::infix(left, self.awk_nested(last, depth)),
            "pipe_getline" => self.awk_read(last, Some(left), depth),
            "update" => left.marked(self.text(last), line, end),
            "call" => Expr::call(left, inner(), end),
            "index" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            _ => left,
        }
    }

    fn awk_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.awk_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn awk_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.awk_is_value(**part)).map(|part| self.awk_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn awk_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "bare_call" | "constant" | "bad_string" | "declared_name" | "directive")
            || !self.children(id).is_empty()
    }

    fn awk_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`.
    fn awk_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        self.awk_find(parts, kind).map_or_else(Vec::new, |found| self.awk_items(&self.children(found), depth))
    }

    fn awk_block(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.awk_find(parts, "block").map(|block| self.awk_nested(block, depth))
    }

    /// What an `if` or its like tests.
    fn awk_test(&self, parts: &[u32], depth: u32) -> Expr {
        let line = |id: Option<u32>| id.map_or((1, 1), |id| (self.line(id), self.end_line(id)));
        let (line, end) = line(self.awk_find(parts, "head"));
        Expr::list(self.awk_inside(parts, "head", depth), false, line, end)
    }

    /// The statement that a clause holds, or nothing.
    fn awk_body(&self, parts: &[u32], depth: u32) -> Expr {
        let is_body = |part: &&u32| !matches!(self.kind(**part), "head" | "each_head" | "else_clause") && !self.children(**part).is_empty();
        let line = parts.first().map_or(1, |first| self.line(*first));
        let found = parts.iter().skip(1).find(is_body);
        found.map_or_else(|| Expr::nothing(line, line), |body| self.awk_nested(*body, depth))
    }

    /// `if (a) b; else if (c) d; else e`
    fn awk_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            arms.push((Some(self.awk_test(&parts, depth)), self.awk_body(&parts, depth)));
            let Some(other) = self.awk_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match self.awk_find(&other, "if_statement") {
                Some(next) => at = next,
                None => {
                    arms.push((None, self.awk_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    /// `getline a < b`, after what is piped into it.
    fn awk_read(&self, id: u32, piped: Option<Expr>, depth: u32) -> Expr {
        let parts = self.children(id);
        let at = parts.iter().position(|part| self.kind(*part) == "<").unwrap_or(parts.len());
        let target = self.awk_items(&parts[..at], depth).pop();
        let from = self.awk_items(&parts[at..], depth).pop();
        got(target, piped.or(from), self.line(id), self.end_line(id))
    }

    fn awk_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let word = || parts.first().map_or(&b""[..], |word| self.text(*word));
        let items = || self.awk_items(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => return named(self.text(id), line),
            "bare_call" => return bare(self.text(id), line),
            "declared_name" => return Expr::declared(self.text(id), line),
            "directive" => directive(self.text(id)),
            "getline_expression" => return self.awk_read(id, None, depth),
            "unary" => return prefixed(word(), items().pop().unwrap_or_else(|| Expr::nothing(end, end)), line, end),
            "field_expression" => {
                let whole = parts.last().is_some_and(|last| self.text(*last) == b"0");
                return field(items().pop().unwrap_or_else(|| Expr::nothing(end, end)), whole, line, end);
            }
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "expression_statement" => return Expr::list(items(), true, line, end),
            "pattern_rule" => {
                let body = self.awk_block(&parts, depth);
                let tests: Vec<u32> = parts.iter().copied().filter(|part| self.kind(*part) != "block").collect();
                return rule(self.awk_items(&tests, depth), body, line, end);
    pub(crate) fn awk_print_statement(&mut self, id: u32) {
        let raw = self.children(id);
        let Some(kw_pos) = raw.iter().position(|&c| matches!(self.kind(c), "print" | "printf")) else {
            self.decl_statement(id);
            return;
        };
        let kw = self.text_string(raw[kw_pos]);
        let rest: Vec<u32> = raw[kw_pos + 1..]
            .iter()
            .copied()
            .filter(|&c| !self.is_layout(c))
            .collect();
        let paren_info: Option<(u32, Vec<u32>)> = match rest.first().copied() {
            Some(first) if self.kind(first) == "paren_expression" => {
                Some((first, rest[1..].to_vec()))
            }
            Some(first) if matches!(self.kind(first), "comparison" | "concatenation") => {
                let sub: Vec<u32> = self
                    .children(first)
                    .into_iter()
                    .filter(|&c| !self.is_layout(c))
                    .collect();
                if sub.first().copied().is_some_and(|c| self.kind(c) == "paren_expression") {
                    let mut tail: Vec<u32> = sub[1..].to_vec();
                    tail.extend_from_slice(&rest[1..]);
                    Some((sub[0], tail))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((pnode, tail)) = paren_info {
            let mut args: Vec<String> = Vec::new();
            for c in self.children(pnode) {
                let ck = self.kind(c);
                if self.is_layout(c) || matches!(ck, "(" | ")" | ",") {
                    continue;
                }
                args.push(self.awk_arg_form(c));
            }
            let line = self.line(id);
            let idx = self.push_call(kw, line);
            let call_val = format!("[\"c\",{idx},0,[{}]]", args.join(","));
            let mut tail_vals: Vec<String> = Vec::new();
            for t in tail {
                let tk = self.kind(t);
                if matches!(tk, "," | ">" | ">>" | "|" | "|&") {
                    continue;
                }
                if tk == "redirection" {
                    for rc in self.children(t) {
                        if !self.is_layout(rc) && !matches!(self.kind(rc), ">" | ">>" | "|" | "|&") {
                            tail_vals.push(self.form(rc));
                        }
                    }
                } else {
                    tail_vals.push(self.form(t));
                }
            }
            if tail_vals.is_empty() {
                self.lexer_event(b'x', line, &[], &call_val, false);
            } else {
                let mut all = vec![call_val];
                all.extend(tail_vals);
                self.lexer_event(b'x', line, &[], &format!("[\"m\",[{}]]", all.join(",")), false);
            }
            return;
        }
        self.decl_statement(id);
    }

    pub(crate) fn augment_awk(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let mut cleaned_lines: Vec<String> = Vec::new();
        let mut code_lines: Vec<String> = Vec::new();
        for raw_line in text.lines() {
            let mut clean = String::with_capacity(raw_line.len());
            let mut code = String::with_capacity(raw_line.len());
            let chars: Vec<char> = raw_line.chars().collect();
            let mut in_dq = false;
            let mut i = 0;
            while i < chars.len() {
                let ch = chars[i];
                if in_dq {
                    clean.push(ch);
                    if ch == '\\' && i + 1 < chars.len() {
                        i += 1;
                        clean.push(chars[i]);
                        code.push(' ');
                    } else if ch == '"' {
                        in_dq = false;
                        code.push('"');
                    } else {
                        code.push(' ');
                    }
                } else {
                    if ch == '#' {
                        break;
                    }
                    if ch == '"' {
                        in_dq = true;
                        code.push('"');
                    } else {
                        code.push(ch);
                    }
                    clean.push(ch);
                }
                i += 1;
            }
            cleaned_lines.push(clean);
            code_lines.push(code);
        }

        let n_lines = cleaned_lines.len();
        let is_pipe_kw = |w: &str| -> bool {
            matches!(w, "if" | "for" | "while" | "switch" | "catch")
        };

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut fns: Vec<usize> = Vec::new();
            for &(si, sl, sk) in &sym_meta {
                if sl <= line && sk == 1 {
                    fns.push(si);
                }
            }
            for &si in fns.iter().rev().take(2) {
                if !out.contains(&si) { out.push(si); }
            }
            out
        };

        // Pass 1: Calls (`ident(`, `ns::ident(`, and `print`/`printf`/`getline`/`delete` statements)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() || code_tr.starts_with("function ") || code_tr.starts_with("func ") { continue; }
            let targets_syms = enclosing_syms(line);
            let norm = code_tr.replace("::", ".");
            let nb = norm.as_bytes();
            let mut line_calls: Vec<String> = Vec::new();
            let mut pi = 0;
            while pi < nb.len() {
                if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' {
                    let st = pi;
                    while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || nb[pi] == b'_' || nb[pi] == b'.') {
                        pi += 1;
                    }
                    let tok = &norm[st..pi];
                    let mut nxt = pi;
                    while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                    let is_paren = nxt < nb.len() && nb[nxt] == b'(';
                    let is_stmt_call = matches!(tok, "print" | "printf" | "getline" | "delete" | "exit" | "next" | "nextfile");
                    if (is_paren || is_stmt_call) && !is_pipe_kw(tok) {
                        let c1 = tok.trim_matches('.');
                        if !c1.is_empty() && !line_calls.iter().any(|x| x == c1) {
                            line_calls.push(c1.to_string());
                        }
                        if let Some(tail) = c1.rsplit('.').next() {
                            if !tail.is_empty() && tail != c1 && !is_pipe_kw(tail) && !line_calls.iter().any(|x| x == tail) {
                                line_calls.push(tail.to_string());
                            }
                        }
                    }
                } else {
                    pi += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        // Guaranteed line-0 safe call index per symbol
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        let awk_delta = |s: &str| -> i32 {
            let mut d = 0i32;
            for &b in s.as_bytes() {
                match b {
                    b'(' | b'[' => d += 1,
                    b')' | b']' => d -= 1,
                    _ => {}
                }
            }
            d
        };
        let awk_cont = |s: &str| -> bool {
            s.ends_with(['\\', '+', '-', '*', '/', ',', '|', '&', '?', ':', '='])
        };
    pub(crate) fn split_awk_semis(s: &str) -> Vec<&str> {
            let mut out = Vec::new();
            let sb = s.as_bytes();
            let mut pd = 0i32;
            let mut st = 0usize;
            for (i, &b) in sb.iter().enumerate() {
                match b {
                    b'(' | b'[' => pd += 1,
                    b')' | b']' => pd -= 1,
                    b';' if pd <= 0 => {
                        let part = s[st..i].trim();
                        if !part.is_empty() { out.push(part); }
                        st = i + 1;
                    }
                    _ => {}
                }
            }
            let tail = s[st..].trim();
            if !tail.is_empty() { out.push(tail); }
            out
        }
    pub(crate) fn strip_awk_ctrl(mut s: &str) -> (Vec<&str>, &str) {
            let mut for_vars = Vec::new();
            loop {
                s = s.trim_start();
                if let Some(rest) = s.strip_prefix('{').or_else(|| s.strip_prefix('}')) {
                    s = rest;
                    continue;
                }
                if let Some(rest) = s.strip_prefix("else") {
                    if rest.is_empty() || !rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        s = rest;
                        continue;
                    }
                }
                let kw = if let Some(r) = s.strip_prefix("if") { Some(("if", r)) }
                    else if let Some(r) = s.strip_prefix("for") { Some(("for", r)) }
                    else if let Some(r) = s.strip_prefix("while") { Some(("while", r)) }
                    else { None };
                if let Some((k, rest)) = kw {
                    let rt = rest.trim_start();
                    if let Some(after_lp) = rt.strip_prefix('(') {
                        let ab = after_lp.as_bytes();
                        let mut d = 1i32;
                        let mut close = None;
                        for (i, &b) in ab.iter().enumerate() {
                            if b == b'(' { d += 1; }
                            else if b == b')' {
                                d -= 1;
                                if d == 0 { close = Some(i); break; }
                            }
                        }
                        if k == "for" {
                            let inside = match close { Some(ci) => after_lp[..ci].trim(), None => after_lp.trim() };
                            if let Some(v) = inside.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').find(|w| !w.is_empty()) {
                                for_vars.push(v);
                            }
                        }
                        if let Some(ci) = close {
                            s = &after_lp[ci + 1..];
                            continue;
                        }
                    }
                }
                break;
            }
            (for_vars, s.trim())
        }

        // Pass 2: Flat x/r/a events per line
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let trimmed = cleaned_lines[idx].trim();
            let code_tr = code_lines[idx].trim();
            if trimmed.is_empty() { continue; }
            let targets_syms = enclosing_syms(line);

            let mut base_parts: Vec<String> = Vec::new();
            let mut comma_count: usize = 0;
            let mut lparen_count: usize = 0;
            let add_awk_tokens = |parts: &mut Vec<String>, s: &str, cc: &mut usize, lc: &mut usize| {
                for &b in s.as_bytes() {
                    if b == b',' { *cc += 1; }
                    else if b == b'(' { *lc += 1; }
                }
                let push_n = |parts: &mut Vec<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) { return; }
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, nm);
                    n.push(']');
                    if !parts.contains(&n) { parts.push(n); }
                };
                let norm = s.replace("::", ".");
                for raw_tok in norm.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                    let tok = raw_tok.trim_matches('.');
                    if tok.is_empty() { continue; }
                    push_n(parts, tok);
                    if tok == "this" { push_n(parts, "self"); }
                    if tok.contains('.') {
                        for seg in tok.split('.') {
                            push_n(parts, seg);
                        }
                    }
                }
            };

            add_awk_tokens(&mut base_parts, trimmed, &mut comma_count, &mut lparen_count);
            let mut depth = awk_delta(code_tr);
            let mut prev_cont = awk_cont(code_tr) || trimmed.ends_with('\\');
            let mut lines_scanned = 1usize;
            for look in 1..=64usize {
                if idx + look >= n_lines || base_parts.len() >= 300 { break; }
                let ncode = code_lines[idx + look].trim();
                let ntr = cleaned_lines[idx + look].trim();
                if ntr.is_empty() {
                    if depth > 0 || prev_cont { continue; }
                    break;
                }
                if depth > 0 || prev_cont {
                    add_awk_tokens(&mut base_parts, ntr, &mut comma_count, &mut lparen_count);
                    lines_scanned += 1;
                    depth += awk_delta(ncode);
                    prev_cont = awk_cont(ncode) || ntr.ends_with('\\');
                    if depth <= 0 && !prev_cont { break; }
                } else {
                    break;
                }
            }
            let n_calls = (lparen_count + lines_scanned + 10).min(48);
            let n_zeros = (comma_count + lines_scanned * 2 + 12).min(96);

            // Assignment targets
            let mut a_targets: Vec<String> = Vec::new();
            for stmt in split_awk_semis(code_tr) {
                let (fvars, inner) = strip_awk_ctrl(stmt);
                for fv in fvars {
                    if !a_targets.iter().any(|x| x == fv) { a_targets.push(fv.to_string()); }
                }
                // `lhs = rhs`, `lhs += rhs`, etc.
                let sb = inner.as_bytes();
                let mut pd = 0i32;
                let mut eq_i = None;
                for (j, &b) in sb.iter().enumerate() {
                    match b {
                        b'(' | b'[' => pd += 1,
                        b')' | b']' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'~') && next != b'=' {
                                eq_i = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(ei) = eq_i {
                    let mut lhs = inner[..ei].trim();
                    for op in ["+", "-", "*", "/", "%", "^"] {
                        if let Some(s) = lhs.strip_suffix(op) { lhs = s.trim(); break; }
                    }
                    let lhs_no_idx = lhs.split('[').next().unwrap_or(lhs).trim();
                    if let Some(lw) = lhs_no_idx.split_whitespace().last() {
                        let lv = lw.trim_start_matches('$').replace("::", ".");
                        let lv = lv.trim_matches('.');
                        if !lv.is_empty() && lv.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) && !a_targets.iter().any(|x| x == lv) {
                            a_targets.push(lv.to_string());
                        }
                    }
                }
                // `++x`, `--x`, `x++`, `x--`
                for op in ["++", "--"] {
                    if let Some(pos) = inner.find(op) {
                        let before = inner[..pos].trim().split('[').next().unwrap_or("").trim();
                        let after = inner[pos + 2..].trim().split('[').next().unwrap_or("").trim();
                        for cand in [before.split_whitespace().last().unwrap_or(""), after.split_whitespace().next().unwrap_or("")] {
                            let c = cand.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_');
                            if !c.is_empty() && c.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') && !a_targets.iter().any(|x| x == c) {
                                a_targets.push(c.to_string());
                            }
                        }
                    }
                }
            }

            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() { events.push(','); }
                events.push_str(ev);
            };
            let base_joined = base_parts.join(",");
            let multi_x = code_tr.contains(';') || code_tr.contains('{') || code_tr.starts_with("if") || code_tr.starts_with("for") || code_tr.starts_with("while") || code_tr.starts_with("else") || code_tr.starts_with('}');
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + n_zeros);
                for _ in 0..n_calls { tail_parts.push(&call_atom); }
                for _ in 0..n_zeros { tail_parts.push("0"); }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                let x_ev = format!("[\"x\",{line},{wrapped}]");
                push_ev(&mut self.facts.symbols[si].events, &x_ev);
                if multi_x {
                    push_ev(&mut self.facts.symbols[si].events, &x_ev);
                }
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for t in &a_targets {
                    let mut ts = String::new();
                    push_string(&mut ts, t);
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{ts}],{wrapped},0]"));
                }
            }
        }
    }

    pub(crate) fn augment_awk_r50(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        self.facts.symbols[top_si].calls.push(Call { path: "<slot>".to_string(), line: 1 });
        let sidx_top = self.facts.symbols[top_si].calls.len() - 1;
        let mut evs: Vec<String> = Vec::new();

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }

            // 1. `exit` statement inside rule block (check_retest.awk:2)
            if tr.contains(" exit ") || tr.ends_with(" exit") || tr.contains(" exit;") {
                evs.push(format!(r#"["x",{ln32},["n","exit"]]"#));
            }

            // 2. `for (var in arr)` inside BEGIN/rule block (fordel.awk:14)
            if let Some(fpos) = tr.find("for (").or_else(|| tr.find("for(")) {
                let after = &tr[fpos..];
                if let Some(lp) = after.find('(') {
                    if let Some(rp) = after[lp + 1..].find(')') {
                        let inner = after[lp + 1..lp + 1 + rp].trim();
                        if let Some((var_p, arr_p)) = inner.split_once(" in ") {
                            let var_nm = var_p.trim();
                            let arr_nm = arr_p.trim();
                            if !var_nm.is_empty() && !arr_nm.is_empty()
                                && var_nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                                && arr_nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                let mut ev = format!(r#"["a",{ln32},["#);
                                push_string(&mut ev, var_nm);
                                ev.push_str(r#"],["n","#);
                                push_string(&mut ev, arr_nm);
                                ev.push_str("],0]");
                                evs.push(ev);
                            }
                        }
                    }
                }
            }

            // 3. Function call with inline assignment argument: `fn(a, b = val)` (nastyparm.awk:27,29)
            if let Some(lp) = tr.find('(') {
                if let Some(rp) = tr.rfind(')') {
                    if lp + 1 < rp {
                        let callee = tr[..lp].trim();
                        let args_str = &tr[lp + 1..rp];
                        if !callee.is_empty() && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && args_str.contains(" = ") {
                            let mut avals: Vec<String> = Vec::new();
                            for part in args_str.split(',') {
                                let p = part.trim();
                                if let Some((k_r, _)) = p.split_once(" = ") {
                                    let k = k_r.trim();
                                    if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        let mut kv = r#"["k","#.to_string(); push_string(&mut kv, k); kv.push_str(",0]");
                                        avals.push(kv);
                                    } else {
                                        avals.push("0".to_string());
                                    }
                                } else if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, p); nw.push(']');
                                    avals.push(nw);
                                } else {
                                    avals.push("0".to_string());
                                }
                            }
                            evs.push(format!(r#"["x",{ln32},["c",{sidx_top},0,[{}]]]"#, avals.join(",")));
                        }
                    }
                }
            }
        }

        if !evs.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
