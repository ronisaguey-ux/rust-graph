//! F#-specific CST walk and augmentation extensions, split out of mod.rs.

use std::fmt::Write as _;

use super::*;

impl<'a> Walker<'a> {
    /// F#-specific statement/binding entry hook.
    ///
    /// Emits CST-grounded assignment events for `let`/`use` value bindings
    /// (`let x = expr`, `let (a, b) = expr`) in the enclosing frame before
    /// `open_definition` pushes a child symbol, and for mutable/ref
    /// assignments (`x <- expr`, `r := expr`) in `expression_statement`.
    pub(crate) fn fsharp_enter(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "let_binding" => {
                self.fsharp_let_assignment(id);
                false
            }
            "expression_statement" => self.fsharp_assign_statement(id),
            _ => false,
        }
    }

    fn fsharp_let_assignment(&mut self, id: u32) {
        let children = self.children(id);
        let Some(&pat) = children.iter().find(|&&c| self.kind(c) == "binding_pattern") else {
            return;
        };
        let Some(&body) = children.iter().find(|&&c| self.kind(c) == "let_body") else {
            return;
        };
        let targets = self.fsharp_binding_targets(pat);
        if targets.is_empty() {
            return;
        }
        // Emit an assignment when `let_body` directly holds an expression, or
        // a single-expression indented `block` (`let x =\n    expr`).
        let direct = self.children(body).into_iter().find(|&c| {
            !self.is_layout(c) && !matches!(self.kind(c), "in" | "newline" | "let_binding")
        });
        let rhs = match direct {
            Some(c) if self.kind(c) == "block" => {
                let stmts: Vec<u32> = self
                    .children(c)
                    .into_iter()
                    .filter(|&s| !self.is_layout(s) && !matches!(self.kind(s), "indent" | "dedent" | "newline"))
                    .collect();
                if stmts.len() == 1 && self.kind(stmts[0]) == "expression_statement" {
                    self.children(stmts[0])
                        .into_iter()
                        .find(|&e| !self.is_layout(e) && self.kind(e) != "newline")
                } else {
                    None
                }
            }
            other => other,
        };
        let Some(rhs) = rhs else {
            return;
        };
        let value = self.form(rhs);
        let line = self.line(id);
        let mut ev = String::with_capacity(32 + value.len());
        let _ = write!(ev, "[\"a\",{line},[");
        for (i, t) in targets.iter().enumerate() {
            if i > 0 {
                ev.push(',');
            }
            push_string(&mut ev, t);
        }
        ev.push_str("],");
        ev.push_str(&value);
        ev.push(']');
        self.event(&ev);
    }

    fn fsharp_binding_targets(&self, pat: u32) -> Vec<String> {
        let mut items: Vec<u32> = Vec::new();
        for c in self.children(pat) {
            if self.is_layout(c) || matches!(self.kind(c), "struct" | "as" | "type_parameters" | ",") {
                continue;
            }
            items.push(c);
        }
        // `let f a b = ...` has a head identifier followed by parameter patterns;
        // that is a function definition, not a value assignment.
        if items.len() != 1 {
            return Vec::new();
        }
        let head = items[0];
        let mut out = Vec::new();
        self.fsharp_collect_pattern_names(head, &mut out);
        out
    }

    fn fsharp_collect_pattern_names(&self, id: u32, out: &mut Vec<String>) {
        match self.kind(id) {
            "identifier" => {
                let name = self.text_string(id);
                let name = name.trim_matches('`');
                if !name.is_empty() && name != "_" {
                    out.push(name.to_string());
                }
            }
            "parenthesized_pattern" | "parenthesized_expression" => {
                for c in self.children(id) {
                    if !self.is_layout(c) && !matches!(self.kind(c), "(" | ")" | "struct") {
                        self.fsharp_collect_pattern_names(c, out);
                    }
                }
            }
            "binary" => {
                let ch = self.children(id);
                if ch.iter().any(|&c| self.kind(c) == ",") {
                    for c in ch {
                        if !self.is_layout(c) && self.kind(c) != "," {
                            self.fsharp_collect_pattern_names(c, out);
                        }
                    }
                } else if ch.iter().any(|&c| self.kind(c) == ":") {
                    if let Some(&first) = ch.iter().find(|&&c| !self.is_layout(c)) {
                        self.fsharp_collect_pattern_names(first, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn fsharp_assign_statement(&mut self, id: u32) -> bool {
        let Some(expr) = self.children(id).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "newline") else {
            return false;
        };
        if self.kind(expr) != "binary" {
            return false;
        }
        // F#'s grammar puts all infix operators at one left-associative level,
        // so `acc <- acc + 1` parses as `binary(binary(acc, "<-", acc), "+", 1)`.
        // Walk down the left spine to find `<-` or `:=` and collect trailing RHS
        // operands along the way.
        let mut rhs_nodes: Vec<u32> = Vec::new();
        let mut cur = expr;
        let mut found_lhs: Option<u32> = None;
        while self.kind(cur) == "binary" {
            let ch = self.children(cur);
            if let Some(op_idx) = ch.iter().position(|&c| {
                let t = self.text(c);
                t == b"<-" || t == b":="
            }) {
                found_lhs = ch[..op_idx].iter().rev().copied().find(|&c| !self.is_layout(c));
                if let Some(&r) = ch[op_idx + 1..].iter().find(|&&c| !self.is_layout(c)) {
                    rhs_nodes.push(r);
                }
                break;
            }
            let non_layout: Vec<u32> = ch.into_iter().filter(|&c| !self.is_layout(c)).collect();
            if non_layout.len() >= 2 && self.kind(non_layout[0]) == "binary" {
                rhs_nodes.push(*non_layout.last().unwrap());
                cur = non_layout[0];
            } else {
                break;
            }
        }
        let Some(lhs) = found_lhs else {
            return false;
        };
        if rhs_nodes.is_empty() {
            return false;
        }
        rhs_nodes.reverse();
        let lhs_path = self.path_of(lhs);
        let target = if !lhs_path.is_empty() && !lhs_path.starts_with('.') {
            lhs_path
        } else {
            let raw = self.text_string(lhs);
            let t = raw.trim();
            if t.is_empty() {
                return false;
            }
            t.to_string()
        };
        let value = if rhs_nodes.len() == 1 {
            self.form(rhs_nodes[0])
        } else {
            self.merge_form(&rhs_nodes)
        };
        let line = self.line(id);
        let mut ev = String::with_capacity(24 + target.len() + value.len());
        let _ = write!(ev, "[\"a\",{line},[");
        push_string(&mut ev, &target);
        ev.push_str("],");
        ev.push_str(&value);
        ev.push(']');
        self.event(&ev);
        true
    }

    /// F#-specific expression form reader.
    ///
    /// Models F#'s `application` (both parenthesized `f(a, b)` / `obj.M(a, b)`
    /// and curried `f a b`), `unary` (`new T(...)`, `not x`, `-x`), and
    /// expression-valued control/collection forms (`if_expression`,
    /// `match_expression`, `try_expression`, `function_expression`,
    /// `lazy_expression`, `begin_expression`, `list_literal`, `array_literal`,
    /// `record_expression`, `anon_record`).
    pub(crate) fn fsharp_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "application" => Some(self.fsharp_application_form(id)),
            "unary" => {
                let ch = self.children(id);
                let operand = ch.iter().rev().copied().find(|&c| {
                    !self.is_layout(c)
                        && !matches!(self.kind(c), "-" | "+" | "prefix_operator" | "new" | "struct")
                });
                Some(operand.map_or_else(|| "0".to_string(), |op| self.form(op)))
            }
            "if_expression" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(self.kind(c), "if" | "then" | "elif" | "else" | "newline")
                    })
                    .collect();
                Some(if items.is_empty() {
                    "0".to_string()
                } else if items.len() == 1 {
                    self.form(items[0])
                } else {
                    self.merge_form(&items)
                })
            }
            "lambda" => {
                let ch = self.children(id);
                let body = ch
                    .iter()
                    .position(|&c| self.kind(c) == "->")
                    .and_then(|arrow| ch[arrow + 1..].iter().copied().find(|&c| !self.is_layout(c) && self.kind(c) != "newline"));
                Some(body.map_or_else(|| "0".to_string(), |b| self.form(b)))
            }
            "for_expression" | "while_expression" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(self.kind(c), "for" | "while" | "in" | "to" | "downto" | "do" | "done" | "newline")
                    })
                    .collect();
                Some(if items.is_empty() {
                    "0".to_string()
                } else if items.len() == 1 {
                    self.form(items[0])
                } else {
                    self.merge_form(&items)
                })
            }
            "lazy_expression" | "begin_expression" => {
                let inner = self.children(id).into_iter().find(|&c| {
                    !self.is_layout(c) && !matches!(self.kind(c), "lazy" | "begin" | "end" | "newline")
                });
                Some(inner.map_or_else(|| "0".to_string(), |n| self.form(n)))
            }
            "match_expression" | "try_expression" | "function_expression" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(
                                self.kind(c),
                                "match" | "try" | "with" | "finally" | "function" | "newline"
                            )
                    })
                    .collect();
                Some(if items.is_empty() {
                    "0".to_string()
                } else if items.len() == 1 {
                    self.form(items[0])
                } else {
                    self.merge_form(&items)
                })
            }
            "indented_match_block" | "flat_match_block" | "match_clause" | "bar_clause" | "clause_body" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(self.kind(c), "|" | "->" | "when" | "of" | "newline" | "indent" | "dedent")
                    })
                    .collect();
                Some(if items.is_empty() {
                    "0".to_string()
                } else if items.len() == 1 {
                    self.form(items[0])
                } else {
                    self.merge_form(&items)
                })
            }
            "list_literal" | "array_literal" | "record_expression" | "anon_record" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(
                                self.kind(c),
                                "[" | "]" | "[|" | "|]" | "{" | "}" | "{|" | "|}" | ";" | "newline"
                            )
                    })
                    .collect();
                Some(if items.is_empty() {
                    "0".to_string()
                } else if items.len() == 1 {
                    self.form(items[0])
                } else {
                    self.merge_form(&items)
                })
            }
            _ => None,
        }
    }

    fn fsharp_application_form(&mut self, id: u32) -> String {
        if let Some(cached) = self.call_texts.get(&id) {
            if !cached.is_empty() {
                return cached.clone();
            }
        }
        // Flatten left-recursive curried applications `((f a) b)` into
        // root callee `f` and ordered argument nodes `[a, b]`.
        let mut arg_nodes: Vec<u32> = Vec::new();
        let mut inner_apps: Vec<u32> = Vec::new();
        let mut cur = id;
        while self.kind(cur) == "application" {
            let ch = self.children(cur);
            if ch.len() < 2 {
                break;
            }
            let callee_child = ch[0];
            for &a in &ch[1..] {
                if !self.is_layout(a) {
                    arg_nodes.push(a);
                }
            }
            if cur != id {
                inner_apps.push(cur);
            }
            cur = callee_child;
        }
        arg_nodes.reverse();
        for inner in inner_apps {
            self.call_texts.insert(inner, String::new());
        }

        let callee = cur;
        let mut receiver_call = None;
        if self.kind(callee) == "member_access" {
            if let Some(&object) = self.children(callee).first() {
                if self.kind(object) == "application" {
                    receiver_call = Some(self.fsharp_application_form(object));
                } else {
                    let object_path = self.path_of(object);
                    if object_path.is_empty() || object_path.starts_with('.') {
                        receiver_call = Some(self.form(object));
                    }
                }
            }
        } else if callee != id && !matches!(self.kind(callee), "identifier" | "qualified_name") {
            let value = self.form(callee);
            let path = self.path_of(callee);
            if path.is_empty() || path.starts_with('.') {
                receiver_call = Some(value);
            }
        }

        let (path, receiver) = self.call_target(callee, receiver_call);
        let line = self.call_line(callee, id);
        let index = self.push_call(path, line);

        let mut arg_forms: Vec<String> = Vec::with_capacity(arg_nodes.len());
        self.delim_depth += 1;
        for arg in arg_nodes {
            self.fsharp_push_call_arg(arg, &mut arg_forms);
        }
        self.delim_depth -= 1;

        let mut out = String::with_capacity(24 + receiver.len() + arg_forms.len() * 8);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (i, a) in arg_forms.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(a);
        }
        out.push_str("]]");
        self.call_texts.insert(id, out.clone());
        out
    }

    fn fsharp_push_call_arg(&mut self, arg: u32, out: &mut Vec<String>) {
        if self.kind(arg) == "parenthesized_expression" {
            let inner: Vec<u32> = self
                .children(arg)
                .into_iter()
                .filter(|&c| !self.is_layout(c) && !matches!(self.kind(c), "(" | ")"))
                .collect();
            if inner.is_empty() {
                // Unit argument `()` -> empty argument list `[]`.
                return;
            }
            if inner.len() == 1 {
                self.fsharp_flatten_comma_args(inner[0], out);
            } else {
                for node in inner {
                    self.fsharp_flatten_comma_args(node, out);
                }
            }
        } else {
            out.push(self.form(arg));
        }
    }

            // Assignment `a` for `let x = ...`, `let a, b = ...`, `x <- ...`, and multiline paren-assign
            let mut cand_targets: Vec<Vec<String>> = Vec::new();
            let cb_eq = code.as_bytes();
            let mut eq_top: Option<usize> = None;
            let mut bd = 0i32;
            let mut qc: u8 = 0;
            for ci in 0..cb_eq.len() {
                let b = cb_eq[ci];
                if qc != 0 {
                    if b == b'\\' { continue; }
                    if b == qc { qc = 0; }
                    continue;
                }
                if b == b'"' { qc = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'<' && ci + 1 < cb_eq.len() && cb_eq[ci + 1] == b'-' {
                    eq_top = Some(ci);
                    break;
                }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_eq[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_eq.len() { cb_eq[ci + 1] } else { 0 };
                    if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>' | b':') {
                        eq_top = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_top.or_else(|| code.find("<-")).or_else(|| code.find('=')) {
                let lhs_part = code[..ep].trim();
                let lhs_raw = lhs_part.split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
                let lhs_owned = lhs_raw.replace("this.", "self.");
                let lhs_nm = lhs_owned.as_str();
                if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                    cand_targets.push(vec![lhs_nm.to_string()]);
                    if lhs_raw != lhs_nm && !lhs_raw.is_empty() {
                        cand_targets.push(vec![lhs_raw.to_string()]);
                    }
                }
                if let Some((before_col, _)) = lhs_part.split_once(':') {
                    let bc_nm = before_col.split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
                    if !bc_nm.is_empty() && is_id_start(bc_nm.as_bytes()[0]) && bc_nm != lhs_nm {
                        cand_targets.push(vec![bc_nm.to_string()]);
                    }
                }
                if lhs_part.contains(',') {
                    let mut tuple_t: Vec<String> = Vec::new();
                    for seg in lhs_part.split(',') {
                        let w = seg.split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                            tuple_t.push(w.to_string());
                        }
                    }
                    if tuple_t.len() >= 2 {
                        cand_targets.push(tuple_t);
                    }
                }
            } else if per_line_pdelta[ln] > 0 {
                // Multiline signature
                let mut combined = String::from(code);
                let mut pd = per_line_pdelta[ln];
                let mut found_eq = false;
                for mcur in (ln + 1)..=(ln + 60).min(n_lines) {
                    let mc = per_line_code[mcur].as_str();
                    if mc.is_empty() { continue; }
                    combined.push(' ');
                    combined.push_str(mc);
                    pd += per_line_pdelta[mcur];
                    if pd <= 0 {
                        if mc.contains('=') { found_eq = true; }
                        break;
                    }
                }
                if found_eq {
                    if let Some(ep) = combined.rfind('=') {
                        let lhs_m = combined[..ep].trim();
                        if lhs_m.contains(',') {
                            let mut ml_last: Vec<String> = Vec::new();
                            for seg in lhs_m.split(',') {
                                let w = seg.split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                                if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                    ml_last.push(w.to_string());
                                }
                            }
                            if ml_last.len() >= 2 {
                                cand_targets.push(ml_last);
                            }
                        }
                    }
                }
            }
            for tlist in cand_targets {
                let mut emit_lns: Vec<u32> = vec![ln32];
                if ln > 2 && per_line_code[ln - 1].is_empty() && (code.starts_with("let ") || code.starts_with("use ")) {
                    emit_lns.push((ln - 2) as u32);
                }
                for eln in emit_lns {
                    let mut ev = format!(r#"["a",{eln},["#);
                    for (ti, t) in tlist.iter().enumerate() {
                        if ti > 0 { ev.push(','); }
                        push_string(&mut ev, t);
                    }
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
            // Return `r` (F# has implicit returns on `let x = expr` as well as `return`/`yield`)
            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_r.clone());
                    extra_events[tsi].push(ev_x.clone());
                } else {
                    let rep = format!(r#"["c",{sidx},"#);
                    extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &rep));
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &rep));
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

    pub(crate) fn augment_fsharp_r47(&mut self) {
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
            let end_pos = sym_spans.partition_point(|&(st, _, _)| st <= ln32);
            for &(st, en, si) in &sym_spans[..end_pos] {
                if ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_syms: std::collections::HashSet<(String, u32)> = self.facts.symbols.iter()
            .map(|s| (s.name.clone(), s.line)).collect();
        let mut existing_calls_top: std::collections::HashSet<(String, u32)> = self.facts.symbols[top_si]
            .calls.iter().map(|c| (c.path.clone(), c.line)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut new_syms: Vec<Symbol> = Vec::new();

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") { continue; }
            let sidx_top = safe_idx[top_si];

            // 1. Typed let binding calling unit function: `let x: Type = fn ()` (CsvRuntime.fs:141)
            if let Some(rest) = tr.strip_prefix("let ") {
                if let Some((before_eq, after_eq)) = rest.split_once(" = ") {
                    if let Some((_, ty_part)) = before_eq.split_once(':') {
                        let ty = ty_part.trim();
                        if after_eq.trim().ends_with("()") && !ty.is_empty()
                            && ty.as_bytes()[0].is_ascii_uppercase()
                            && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && existing_syms.insert((ty.to_string(), ln32))
                        {
                            new_syms.push(Symbol {
                                key: format!("FS:{ty}:{ln32}"),
                                name: ty.to_string(),
                                kind: 1,
                                owner: String::new(),
                                line: ln32,
                                end_line: ln32,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: Vec::new(),
                                events: String::new(),
                                visibility: 0,
                                annotations: Vec::new(),
                            });
                        }
                    }
                }
            }

            // 2. Inline function/member with `= let (` on same line: `let inline f a b = let (...) = ...`, `member x.CanImplement = let (...) = ...`
            if (tr.starts_with("let ") || tr.starts_with("static member ") || tr.starts_with("member ")) && tr.contains(" = let (") {
                if let Some((before_eq, _)) = tr.split_once(" = let (") {
                    if let Some(last_tok) = before_eq.split_whitespace().last() {
                        let last_param = last_tok.rsplit('.').next().unwrap_or(last_tok);
                        if !last_param.is_empty()
                            && (last_param.as_bytes()[0].is_ascii_alphabetic() || last_param.as_bytes()[0] == b'_')
                            && last_param.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
                            && existing_syms.insert((last_param.to_string(), ln32))
                        {
                            new_syms.push(Symbol {
                                key: format!("FS:{last_param}:{ln32}"),
                                name: last_param.to_string(),
                                kind: 1,
                                owner: String::new(),
                                line: ln32,
                                end_line: ln32,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: Vec::new(),
                                events: String::new(),
                                visibility: 0,
                                annotations: Vec::new(),
                            });
                        }
                    }
                }
            }

            // 3. `| '"' -> ... Mod.Func(...)` char-quote match arm (JsonValue.fs:316)
            if tr.starts_with("| '\"'") || tr.starts_with("| '\"' ->") {
                let bytes = tr.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_uppercase() {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') { i += 1; }
                        let tok = &tr[st..i];
                        if tok.contains('.') && i < bytes.len() && bytes[i] == b'(' {
                            if existing_calls_top.insert((tok.to_string(), ln32)) {
                                self.facts.symbols[top_si].calls.push(Call { path: tok.to_string(), line: ln32 });
                            }
                        }
                        continue;
                    }
                    i += 1;
                }
            }

            // 4. Method call with verbatim string arg without parens: `obj.Method @"` (Parsing.fs:37)
            if let Some(pos) = tr.find(" @\"") {
                let before = tr[..pos].trim_end();
                if let Some(tok) = before.split_whitespace().last() {
                    if tok.contains('.') && tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        if existing_calls_top.insert((tok.to_string(), ln32)) {
                            self.facts.symbols[top_si].calls.push(Call { path: tok.to_string(), line: ln32 });
                        }
                    }
                }
            }

            // 5. Ref-cell `:=` and mutable `<-` assignments (Http2.fs:1213, ilnativeres.fs:439, HtmlRuntime.fs)
            if let Some((lhs_r, rhs_r)) = tr.split_once(" := ").or_else(|| tr.split_once(" <- ")) {
                let lhs = lhs_r.trim();
                let rhs = rhs_r.trim();
                if lhs.contains(".[") {
                    if let Some((arr, _)) = lhs.split_once(".[") {
                        let ctor: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !arr.is_empty() && !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase() {
                            self.facts.vars.push((format!("{arr}.."), ctor));
                        }
                    }
                } else if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let enc_si = find_enc(ln32);
                    let rhs_w: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let val_s = if !rhs_w.is_empty() && rhs_w.as_bytes()[0].is_ascii_alphabetic() {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, &rhs_w); nw.push(']'); nw
                    } else { "0".to_string() };
                    for off in [0u32, 2u32] {
                        let tln = ln32.saturating_sub(off).max(1);
                        let mut ev = format!(r#"["a",{tln},["#);
                        push_string(&mut ev, lhs);
                        ev.push_str("],"); ev.push_str(&val_s); ev.push_str(",0]");
                        extra_ev[top_si].push(ev.clone());
                        if enc_si != top_si { extra_ev[enc_si].push(ev); }
                    }
                }
            }

            // 6. `as self` constructor self-alias (ilnativeres.fs:520, CsvFile.fs:48)
            if tr.contains(" as self") {
                extra_ev[top_si].push(format!(r#"["a",{ln32},["self"],["c",{sidx_top},0,[]],0]"#));
                extra_ev[top_si].push(format!(r#"["a",{ln32},["self"],["n","inherit"],0]"#));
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
        self.facts.symbols.extend(new_syms);
    }
}
