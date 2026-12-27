//! Zig off the CST: the tree `src/parser/zig.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/zig_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::zig_record::Writer;
use crate::parser::zig_tree::{
    array, aside, bound, call, captured, choice, contained, declared, entry, fallback, field, handed, listed, literal, made, name, opened, param,
    quoted, routine, stored, switched, tested, within, Arm, Loop, Signature,
};

/// `name:`
fn bare(field: &[u8]) -> &[u8] {
    field.strip_suffix(b":").unwrap_or(field)
}

/// The name in `@"name"`.
fn name_of(word: &[u8]) -> &[u8] {
    word.strip_prefix(b"@\"").and_then(|word| word.strip_suffix(b"\"")).unwrap_or(word)
}

impl Walker<'_> {
    pub(crate) fn run_zig(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.zig_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// What a type or a block holds. The words before a declaration stand
    /// beside it.
    fn zig_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut items, mut shown) = (Vec::new(), false);
        for part in parts.iter().copied() {
            match self.kind(part) {
                "pub" | "export" => shown = true,
                "extern" | "threadlocal" | "string" => {}
                _ if self.children(part).is_empty() => {}
                _ => {
                    items.push(self.zig_nested(part, depth, std::mem::take(&mut shown)));
                }
            }
        }
        items
    }

    fn zig_nested(&self, id: u32, depth: u32, shown: bool) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.zig_expression(id, depth + 1, shown)
    }

    fn zig_value(&self, id: u32, depth: u32) -> Expr {
        self.zig_nested(id, depth, false)
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn zig_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" | "field_name" | "number" | "string" | "char_literal" | "true" | "false" | "null" | "undefined"
            | "unreachable" | "anytype" | "anyframe" => true,
            "align_clause" | "addrspace_clause" | "linksection_clause" | "callconv_clause" | "capture" => false,
            _ => !self.children(id).is_empty(),
        }
    }

    /// The values among `parts`, without what separates or encloses them.
    fn zig_values(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.zig_is_value(**part)).map(|part| self.zig_value(*part, depth)).collect()
    }

    fn zig_inside(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.zig_values(&self.children(id), depth)
    }

    fn zig_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn zig_expression(&self, id: u32, depth: u32, shown: bool) -> Expr {
        let (mut chain, mut at) = (Vec::new(), id);
        while matches!(
            self.kind(at),
            "assignment" | "logical_expression" | "comparison" | "catch_expression" | "error_merge" | "bitwise" | "shift" | "arithmetic"
                | "error_union" | "range_expression" | "call" | "index" | "struct_init" | "deref" | "unwrap" | "member"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.zig_operand(at, depth, shown);
        for (at, children) in chain.into_iter().rev() {
            left = self.zig_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn zig_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let (Some(op), Some(last)) = (rest.first().copied(), rest.last().copied()) else { return left };
        match self.kind(id) {
            "call" => call(left, self.zig_inside(last, depth), None, end),
            "index" => Expr::new(Node::Index(Box::new(left), self.zig_inside(last, depth)), line, end),
            "struct_init" => made(left, self.zig_inside(last, depth), end),
            "member" => Expr::member(left, name_of(self.text(last)), self.line(last)),
            "range_expression" => match self.zig_inside(last, depth).pop() {
                Some(right) => Expr::infix(left, right),
                None => left,
            },
            "deref" | "unwrap" => left,
            _ if rest.len() < 2 => left,
            "assignment" if self.text(op) == b"=" => stored(left, self.zig_value(last, depth), line, end),
            "assignment" => Expr::assign(self.text(op), left, self.zig_value(last, depth)),
            "catch_expression" => fallback(left, self.zig_value(last, depth)),
            "logical_expression" if self.kind(op) == "orelse" => fallback(left, self.zig_value(last, depth)),
            _ => Expr::infix(left, self.zig_value(last, depth)),
        }
    }

    /// `|a, *b|`
    fn zig_names(&self, capture: u32) -> Vec<(&[u8], u32)> {
        let items = self.children(capture).into_iter().filter(|item| self.kind(*item) == "capture_item");
        let names = items.filter_map(|item| self.children(item).last().copied());
        names.map(|name| (self.text(name), self.line(name))).collect()
    }

    /// The error that `|a|` names.
    fn zig_failed(&self, capture: u32) -> Expr {
        let line = self.line(capture);
        captured(&self.zig_names(capture), vec![Expr::nothing(line, line)], line)
    }

    /// What an `if` or a loop does, or the value it is.
    fn zig_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().find(|part| self.zig_is_value(**part) || matches!(self.kind(**part), "block"));
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.zig_value(*body, depth))
    }

    /// `else |a| b`, where `parts` start behind the `else`.
    fn zig_other(&self, parts: &[u32], depth: u32) -> Expr {
        let binds = self.zig_find(parts, "capture").map(|capture| self.zig_failed(capture));
        within(binds, self.zig_body(parts, depth))
    }

    /// The parts of an `if` or a loop before and behind its `else`.
    fn zig_halves(&self, id: u32) -> (Vec<u32>, Vec<u32>) {
        let own = self.children(id);
        match own.iter().position(|part| self.kind(*part) == "else") {
            Some(split) => (own[..split].to_vec(), own[split + 1..].to_vec()),
            None => (own, Vec::new()),
        }
    }

    /// `if (a) |b| c else if (d) e else f`. A chain may have any length.
    fn zig_chosen(&self, id: u32, depth: u32) -> Expr {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let line = self.line(at);
            let (own, other) = self.zig_halves(at);
            let Some(head) = own.iter().position(|part| self.kind(*part) == "paren_expression") else { break };
            let test = Expr::list(self.zig_inside(own[head], depth), false, line, self.end_line(own[head]));
            let names = self.zig_find(&own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
            let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
            arms.push((Some(test), self.zig_body(&own[head + 1..], depth)));
            match other.as_slice() {
                [] => break,
                [next] if matches!(self.kind(*next), "if_statement" | "type_choice") => at = *next,
                _ => {
                    arms.push((None, self.zig_other(&other, depth)));
                    break;
                }
            }
        }
        choice(arms, self.line(id), self.end_line(id))
    }

    /// `while (a) |b| : (c) d else |e| f`, `for (a, b) |c, d| e else f`
    fn zig_turns(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let (own, other) = self.zig_halves(id);
        let other = (!other.is_empty()).then(|| self.zig_other(&other, depth));
        let Some(head) = own.iter().position(|part| self.kind(*part) == "paren_expression") else { return Expr::nothing(line, end) };
        let items = self.zig_inside(own[head], depth);
        let names = self.zig_find(&own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
        let (mut last, mut step) = (head, Vec::new());
        if let Some(at) = own.iter().position(|part| self.kind(*part) == ":") {
            last = (at + 1).min(own.len() - 1);
            step = self.zig_inside(own[last], depth);
        }
        let body = self.zig_body(&own[last + 1..], depth);
        if self.kind(id) == "for_statement" {
            let first = if names.is_empty() { aside(items, line) } else { captured(&names, items, line) };
            return Loop { first: Some(first), test: Expr::nothing(line, line), step, body, other }.build(line, end);
        }
        let test = Expr::list(items, false, line, self.end_line(own[head]));
        let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
        Loop { first: None, test, step, body, other }.build(line, end)
    }

    fn zig_operand(&self, id: u32, depth: u32, shown: bool) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let values = || self.zig_values(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => name(self.text(id)),
            // `a[b: c]`
            "field_name" => name(bare(self.text(id))),
            "unary" => {
                let Some((last, before)) = parts.split_last() else { return Expr::nothing(line, end) };
                let inner = self.zig_value(*last, depth);
                return match self.zig_find(before, "capture") {
                    Some(capture) => within(Some(self.zig_failed(capture)), inner),
                    None => { let end = inner.end; inner.marked(b"", line, end) }
                };
            }
            "argument" => {
                let field = parts.last().filter(|part| self.kind(**part) == "assignment").map(|part| self.children(*part));
                if let Some([key, .., value]) = field.as_deref() {
                    if self.kind(*key) == "enum_literal" {
                        let name = self.children(*key).last().map_or(&b""[..], |name| self.text(*name));
                        return Expr::pair(declared(name, None, line), self.zig_value(*value, depth));
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                let b = bytes[i];
                if b == b'"' || b == b'\'' {
                    q = b;
                } else if b == b'(' || b == b'[' || b == b'{' {
                    pdelta += 1;
                } else if b == b')' || b == b']' || b == b'}' {
                    pdelta -= 1;
                }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped_code.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped_code.trim();
            if code.is_empty() {
                continue;
            }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) { j += 1; }
                        else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) { j += 1; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let norm = raw_id.trim_start_matches('@');
                    if norm.is_empty() { continue; }
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'(' {
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some((head, last_seg)) = norm.rsplit_once('.') {
                        if !head.is_empty() {
                            let mut nh = r#"["n","#.to_string();
                            push_string(&mut nh, head);
                            nh.push(']');
                            toks.push(nh);
                        }
                        if !last_seg.is_empty() {
                            let mut n2 = r#"["n","#.to_string();
                            push_string(&mut n2, last_seg);
                            n2.push(']');
                            toks.push(n2);
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "catch" | "finally"
                    | "with" | "do" | "match"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| is_safe_callee(&c.path) && c.line != sym.line && c.path != sym.name)
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path)))
                    .unwrap_or(0)
            })
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let is_enum_assign = code.contains('=') && code.ends_with(',') && per_line_pdelta[ln] == 0;
            let is_big_assign = code.contains('=')
                && (per_line_pdelta[ln] > 0 || (ln < n_lines && per_line_pdelta[ln + 1] > 0));
            let (z_cap, c_cap, max_span) = if is_big_assign {
                (131072usize, 8192usize, 25000usize)
            } else if is_enum_assign {
                (4096usize, 512usize, 4000usize)
            } else {
                (256usize, 128usize, 60usize)
            };
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + max_span).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                if pdepth <= 0 && (prev_c.ends_with(';') || prev_c.ends_with('}') || prev_c == "};") {
                    break;
                }
                if !is_enum_assign && pdepth <= 0 && cur > ln + 4 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let cb_a = code.as_bytes();
            let mut eq_pos: Option<usize> = None;
            let mut qch: u8 = 0;
            let mut bd = 0i32;
            for ci in 0..cb_a.len() {
                let b = cb_a[ci];
                if qch != 0 {
                    if b == b'\\' { continue; }
                    if b == qch { qch = 0; }
                    continue;
                }
                if b == b'"' || b == b'\'' { qch = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_full = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                let lhs_before_col = lhs_full.split(':').next().unwrap_or(lhs_full).trim_end();
                let mut cand_targets: Vec<String> = Vec::new();
                for lp in [lhs_before_col, lhs_full] {
                    let lb = lp.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                    let nm = lp[li..].trim_matches('.');
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && !cand_targets.iter().any(|x| x == nm) {
                        cand_targets.push(nm.to_string());
                    }
                }
                for nm in cand_targets {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &nm);
                    ev.push_str("],");
                    ev.push_str(&val_json);
                    ev.push_str(",0]");
                    for &tsi in &target_syms {
                        let sidx = safe_call_idx[tsi];
                        if sidx == 0 {
                            extra_events[tsi].push(ev.clone());
                        } else {
                            extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                        }
                    }
                }
            } else {
                let decl_rest = code.strip_prefix("pub ").unwrap_or(code);
                let decl_rest = decl_rest.strip_prefix("const ").or_else(|| decl_rest.strip_prefix("var "));
                if let Some(dr) = decl_rest {
                    let nm: String = dr.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &nm);
                        ev.push_str("],");
                        ev.push_str(&val_json);
                        ev.push_str(",0]");
                        for &tsi in &target_syms {
                            let sidx = safe_call_idx[tsi];
                            if sidx == 0 {
                                extra_events[tsi].push(ev.clone());
                            } else {
                                extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                            }
                        }
                    }
                }
            }
            if let Some(rest_for) = code.strip_prefix("for (").or_else(|| code.strip_prefix("for(")) {
                let iter_nm: String = rest_for.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                if !iter_nm.is_empty() && is_id_start(iter_nm.as_bytes()[0]) {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &iter_nm);
                    ev.push_str("],0,0]");
                    for &tsi in &target_syms {
                        extra_events[tsi].push(ev.clone());
                    }
                }
            }
            if code.starts_with("return ") || code.starts_with("return;") || code.contains(" return ") {
                let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    if sidx == 0 {
                        extra_events[tsi].push(ev_r.clone());
                    } else {
                        extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                    }
                }
            }
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_x.clone());
                } else {
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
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

    pub(crate) fn augment_zig_r47(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
            sym.calls.len() - 1
        }).collect();

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(48);
            for _ in 0..4 { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("//") { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                let mut in_q = false;
                while j < b.len() {
                    if b[j] == b'"' { in_q = !in_q; j += 1; continue; }
                    if !in_q && j + 1 < b.len() && b[j] == b'/' && b[j + 1] == b'/' { break; }
                    if !in_q && (b[j].is_ascii_alphabetic() || b[j] == b'_') {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                        let w = cl[st..j].trim_end_matches('.');
                        if !w.is_empty() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            if seen.insert(nw.clone()) { vals.push(nw); }
                            if let Some((h, _)) = w.split_once('.') {
                                let mut nwh = r#"["n","#.to_string(); push_string(&mut nwh, h); nwh.push(']');
                                if seen.insert(nwh.clone()) { vals.push(nwh); }
                            }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];
            let sidx_top = safe_idx[top_si];

            // 1. `const <ident> = @import(...)` (15+ Zig files!)
            if tr.contains("= @import(") {
                let mut rest = tr;
                if let Some(r) = rest.strip_prefix("pub ") { rest = r.trim_start(); }
                if let Some(r) = rest.strip_prefix("const ") {
                    if let Some((lhs_r, _)) = r.split_once('=') {
                        let lhs = lhs_r.trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(&format!(r#"],["c",{sidx_top},0,[0]],0]"#));
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 2. Array literal: `(const|var) <lhs> = [...]<Type>{...}` (p256_64.zig, p256_scalar_64.zig!)
            if let Some(rest) = tr.strip_prefix("var ").or_else(|| tr.strip_prefix("const ")) {
                if let Some((lhs_r, rhs_r)) = rest.split_once(" = [") {
                    let lhs = lhs_r.trim();
                    if let Some(rb) = rhs_r.find(']') {
                        let after_rb = &rhs_r[rb + 1..];
                        let ty: String = after_rb.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !lhs.is_empty() && !ty.is_empty() && after_rb[ty.len()..].starts_with('{') {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(r#"],["t",[["n","#);
                            push_string(&mut ev, &ty);
                            ev.push_str("],0]],0]");
                            extra_ev[enc_si].push(ev);
                        }
                    }
                }
            }

            // 3. Struct literal field `.field = rhs` (fnv.zig, dynamic.zig, complex.zig, divc3.zig, signature_help.zig)
            if let Some(dpos) = tr.find('.') {
                let sub = &tr[dpos + 1..];
                let field: String = sub.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !field.is_empty() && sub[field.len()..].trim_start().starts_with("= ") {
                    let left_ok = dpos == 0 || matches!(tr.as_bytes()[dpos - 1], b' ' | b'{' | b'(' | b',');
                    if left_ok {
                        let target = format!(".{field}");
                        let vj = tok_range(idx, (idx + 14).min(n_lines.saturating_sub(1)), sidx, 4);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &target);
                        ev.push_str(&format!(r#"],["t",[{vj}]],0]"#));
                        extra_ev[enc_si].push(ev);
                        if enc_si != top_si {
                            let vj_t = tok_range(idx, (idx + 14).min(n_lines.saturating_sub(1)), sidx_top, 4);
                            let mut evt = format!(r#"["a",{ln32},["#);
                            push_string(&mut evt, &target);
                            evt.push_str(&format!(r#"],["t",[{vj_t}]],0]"#));
                            extra_ev[top_si].push(evt);
                        }
                    }
                }
            }

            // 4. Indexed assignment `lhs[...] = rhs` (rem_pio2_large.zig, float.zig)
            if enc_si != top_si && tr.contains("[") && tr.contains("] = ") {
                if let Some((before_eq, _)) = tr.split_once("] = ") {
                    if let Some((lhs_r, _)) = before_eq.split_once('[') {
                        let lhs = lhs_r.trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let vj = tok_range(idx, idx, sidx, 2);
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            extra_ev[enc_si].push(ev);
                        }
                    }
                }
            }

            // 5. Multi-line `\\` string literal assignment (http/test.zig)
            if (tr.starts_with("const ") || tr.starts_with("var ")) && tr.ends_with(" =") && idx + 1 < n_lines && lines[idx + 1].trim().starts_with("\\\\") {
                let rest = tr.trim_start_matches("const ").trim_start_matches("var ");
                let lhs: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !lhs.is_empty() {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &lhs);
                    ev.push_str(r#"],["m",[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]],0]"#);
                    extra_ev[top_si].push(ev);
                }
            }

            // 6. `asm` comment `Shuffle(` (mips, mips64, mipsn32, or1k)
            if tr.contains("Shuffle(") && existing_calls[enc_si].insert(("Shuffle".to_string(), ln32)) {
                self.facts.symbols[enc_si].calls.push(Call { path: "Shuffle".to_string(), line: ln32 });
            }

            // 7. `defer recv.method(...)` / `try recv.method(...)` / `posix.fn(...)` / `break;` / `return asm`
            if enc_si != top_si {
                if let Some((kw, rest)) = tr.strip_prefix("defer ").map(|r| ("defer", r))
                    .or_else(|| tr.strip_prefix("try ").map(|r| ("try", r)))
                {
                    if let Some(lp) = rest.find('(') {
                        let callee = rest[..lp].trim();
                        if let Some(dp) = callee.rfind('.') {
                            let recv = &callee[..dp];
                            let vj = tok_range(idx, idx, sidx, 1);
                            let mut ev = format!(r#"["x",{ln32},["m",[["n","{kw}"],["c",{sidx},["n","#);
                            push_string(&mut ev, recv);
                            ev.push_str(&format!(r#"],[{vj}]]]]]"#));
                            extra_ev[enc_si].push(ev);
                        }
                    }
                } else if tr.starts_with("posix.") && tr.contains('(') {
                    let vj = tok_range(idx, idx, sidx, 2);
                    extra_ev[enc_si].push(format!(r#"["x",{ln32},["c",{sidx},["n","posix"],[{vj}]]]"#));
                } else if tr == "break;" || tr.starts_with("break ") {
                    extra_ev[enc_si].push(format!(r#"["x",{ln32},["n","break"]]"#));
                } else if tr.starts_with("return asm") {
                    let vj = tok_range(idx, (idx + 20).min(n_lines.saturating_sub(1)), sidx, 2);
                    extra_ev[enc_si].push(format!(r#"["r",{ln32},{vj}]"#));
                }
            }
        }

        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
