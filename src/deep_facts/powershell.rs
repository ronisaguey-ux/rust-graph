//! PowerShell off the CST: the tree `src/parser/powershell.rs` builds from
//! tokens.
//!
//! What the tree means is in `src/parser/powershell_record.rs`, for both
//! readers.

use super::*;
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::powershell_record::Writer;
use crate::parser::powershell_tree::{
    attribute, chained, class, data, declared, grouped, left, method, params, piped, routine, switched, text, tried, using, variable, walked, word,
    Command, Fold, Mixed,
};

impl Walker<'_> {
    pub(crate) fn run_powershell(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.ps_lines(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn ps_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// True for the brackets, the ends and the words around the statements.
    fn ps_is_mark(&self, id: u32) -> bool {
        self.children(id).is_empty() && self.kind(id) != "leave_statement"
    }

    /// The statements among `parts`.
    fn ps_lines(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for part in parts.iter().copied().filter(|part| !self.ps_is_mark(*part)) {
            if self.kind(part) == "attribute" {
                items.extend(self.ps_attribute(part, depth));
            } else {
                items.push(self.ps_statement(part, depth));
            }
        }
        items
    }

    fn ps_inside(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.ps_lines(&self.children(id), depth)
    }

    /// The block among `parts`.
    fn ps_block(&self, parts: &[u32], depth: u32) -> Expr {
        match self.ps_find(parts, "script_block") {
            Some(block) => Expr::body(self.ps_inside(block, depth), self.line(block), self.end_line(block)),
            None => Expr::nothing(1, 1),
        }
    }

    fn ps_group(&self, id: u32, depth: u32) -> Expr {
        grouped(self.ps_inside(id, depth), self.line(id), self.end_line(id))
    }

    /// What an `if` or a loop tests.
    fn ps_test(&self, parts: &[u32], depth: u32) -> Expr {
        let test = self.ps_find(parts, "parenthesized_expression");
        test.map_or_else(|| Expr::nothing(1, 1), |test| self.ps_group(test, depth))
    }

    fn ps_attribute(&self, id: u32, depth: u32) -> Option<Expr> {
        let args = self.ps_find(&self.children(id), "call_arguments").map(|args| self.ps_given(args, depth));
        attribute(args.unwrap_or_default(), self.line(id), self.end_line(id))
    }

    /// The values between commas in a bracket.
    fn ps_given(&self, id: u32, depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for part in self.children(id) {
            match self.kind(part) {
                "expression" => items.push(self.ps_expression(part, depth)),
                "named_value" => {
                    let inner = self.children(part);
                    items.extend(inner.iter().rfind(|part| self.kind(**part) == "expression").map(|value| self.ps_expression(*value, depth)));
                }
                _ => {}
            }
        }
        items
    }

    /// The statement after a keyword.
    fn ps_rest(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        parts.iter().skip(1).find(|part| !self.ps_is_mark(**part)).map(|part| self.ps_statement(*part, depth))
    }

    fn ps_statement(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let depth = depth + 1;
        let parts = self.children(id);
        let node = match self.kind(id) {
            "if_statement" => {
                let mut arms = vec![(Some(self.ps_test(&parts, depth)), self.ps_block(&parts, depth))];
                for part in &parts {
                    let inner = self.children(*part);
                    match self.kind(*part) {
                        "elseif_clause" => arms.push((Some(self.ps_test(&inner, depth)), self.ps_block(&inner, depth))),
                        "else_clause" => arms.push((None, self.ps_block(&inner, depth))),
                        _ => {}
                    }
                }
                Node::Branch(arms)
            }
            "while_statement" => Node::While(Box::new(self.ps_test(&parts, depth)), Box::new(self.ps_block(&parts, depth))),
            "do_statement" => {
                let test = self.ps_find(&parts, "parenthesized_expression").map(|test| self.ps_group(test, depth));
                Expr::repeated(self.ps_block(&parts, depth), test, line)
            }
            "for_statement" => {
                let head = self.ps_find(&parts, "parenthesized_expression").map_or_else(Vec::new, |head| self.children(head));
                let head = head.split(|part| self.kind(*part) == "statement_end").map(|part| self.ps_lines(part, depth)).collect();
                Expr::counted(head, self.ps_block(&parts, depth), line)
            }
            "foreach_statement" => {
                let head = self.ps_find(&parts, "foreach_head").map_or_else(Vec::new, |head| self.children(head));
                let word = head.iter().position(|part| self.kind(*part) == "in").unwrap_or(head.len());
                let target = self.ps_find(&head[..word], "expression").map(|target| self.ps_expression(target, depth));
                let list = self.ps_rest(&head[word..], depth);
                let nothing = || Expr::nothing(line, line);
                return walked(target.unwrap_or_else(nothing), list.unwrap_or_else(nothing), self.ps_block(&parts, depth), line);
            }
            "switch_statement" => return self.ps_switch(id, &parts, depth),
            "try_statement" => {
                let clauses = |kind: &'static str| parts.iter().filter(move |part| self.kind(**part) == kind);
                let block = |clause: &u32| self.ps_block(&self.children(*clause), depth);
                let last = clauses("finally_clause").next().map(block);
                return tried(self.ps_block(&parts, depth), clauses("catch_clause").map(block).collect(), last, line, end);
            }
            "trap_statement" => return tried(Expr::nothing(line, line), vec![self.ps_block(&parts, depth)], None, line, end),
            "class_definition" | "enum_definition" => return self.ps_class(id, &parts, depth),
            "param_declaration" => return params(self.ps_parameters(&parts, depth), line, end),
            "named_block" => return self.ps_block(&parts, depth),
            "data_statement" => {
                let name = parts.get(1).filter(|name| self.kind(**name) == "word").map(|name| self.text(*name));
                return data(name, self.ps_block(&parts, depth));
            }
            "using_statement" => {
                let words = parts.iter().filter(|part| self.kind(**part) == "argument").map(|part| self.ps_argument(*part, depth));
                return using(&words.collect::<Vec<Expr>>(), line, end);
            }
            "return_statement" => Node::Return(self.ps_rest(&parts, depth).map(Box::new)),
            "throw_statement" | "exit_statement" => return left(self.ps_rest(&parts, depth), line, end),
            "function_definition" => {
                let name = self.ps_find(&parts, "identifier").map(|name| self.text(name));
                let body = self.ps_find(&parts, "script_block").map_or_else(Vec::new, |body| self.ps_inside(body, depth));
                return routine(Some(name.unwrap_or_default()), self.ps_parameters(&parts, depth), body, line, end);
            }
            "pipeline" => return self.ps_pipeline(&parts, depth),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn ps_switch(&self, id: u32, parts: &[u32], depth: u32) -> Expr {
        let of = parts.iter().filter(|part| self.kind(**part) == "argument").map(|part| self.ps_argument(*part, depth)).collect();
        let body = self.ps_find(parts, "switch_body").map_or_else(Vec::new, |body| self.children(body));
        let arms = body.iter().filter(|part| self.kind(**part) == "switch_clause").map(|clause| {
            let inner = self.children(*clause);
            let test = self.ps_find(&inner, "argument").map_or_else(|| Expr::nothing(1, 1), |test| self.ps_argument(test, depth));
            (test, self.ps_block(&inner, depth))
        });
        switched(of, arms.collect(), self.line(id), self.end_line(id))
    }

    /// The parameters in the `parameters` among `parts`.
    fn ps_parameters(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut items, mut of) = (Vec::new(), None);
        for part in self.ps_find(parts, "parameters").map_or_else(Vec::new, |found| self.children(found)) {
            match self.kind(part) {
                "attribute" => items.extend(self.ps_attribute(part, depth)),
                "type_literal" => of = Some(self.text(part)),
                "parameter_declaration" => {
                    let inner = self.children(part);
                    let value = self.ps_find(&inner, "expression").map(|value| self.ps_expression(value, depth));
                    let name = inner.first().map_or(&b""[..], |name| self.text(*name));
                    items.push(declared(of.take(), name, value, self.line(part)));
                }
                _ => of = None,
            }
        }
        items
    }

    fn ps_class(&self, id: u32, parts: &[u32], depth: u32) -> Expr {
        let mut names = parts.iter().filter(|part| self.kind(**part) == "identifier").map(|name| (self.text(*name), self.line(*name)));
        let name = names.next().unwrap_or_default().0;
        let bases: Vec<(&[u8], u32)> = names.collect();
        let (mut body, mut of) = (Vec::new(), None);
        for part in self.ps_find(parts, "class_body").map_or_else(Vec::new, |body| self.children(body)) {
            match self.kind(part) {
                "attribute" => body.extend(self.ps_attribute(part, depth)),
                "member" => body.extend(self.ps_member(part, &mut of, depth)),
                _ => of = None,
            }
        }
        class(name, &bases, body, self.line(id), self.end_line(id))
    }

    /// One part of a class. `of` is the type that is written before it, which an
    /// attribute may part from it.
    fn ps_member<'w>(&'w self, id: u32, of: &mut Option<&'w [u8]>, depth: u32) -> Option<Expr> {
        let parts = self.children(id);
        let held = parts.iter().position(|part| matches!(self.kind(*part), "identifier" | "variable")).unwrap_or(parts.len());
        let typed = parts[..held].iter().rfind(|part| self.kind(**part) == "type_literal");
        *of = typed.map(|of| self.text(*of)).or(*of);
        let (line, end) = (self.line(*parts.get(held)?), self.end_line(id));
        let of = of.take();
        let name = self.text(parts[held]);
        let rest = &parts[held + 1..];
        if self.ps_find(rest, "parameters").is_some() {
            let base = self.ps_find(rest, "identifier").map(|word| {
                let args = self.ps_find(rest, "call_arguments").map(|args| self.ps_given(args, depth));
                (self.text(word), args.unwrap_or_default())
            });
            let body = self.ps_find(rest, "script_block").map_or_else(Vec::new, |body| self.ps_inside(body, depth));
            return Some(method(name, self.ps_parameters(rest, depth), base, body, line, end));
        }
        let value = self.ps_rest(rest, depth);
        if self.kind(parts[held]) == "identifier" { value } else { Some(declared(of, name, value, line)) }
    }

    fn ps_pipeline(&self, parts: &[u32], depth: u32) -> Expr {
        let mut input = None;
        let mut parts = parts.iter().copied();
        while let Some(part) = parts.next() {
            match self.kind(part) {
                "command" => input = Some(self.ps_command(part, input.take(), depth)),
                "expression" => input = Some(piped(input.take(), self.ps_expression(part, depth))),
                kind @ ("chain_operator" | "assignment_operator") => {
                    let line = self.line(part);
                    let first = input.unwrap_or_else(|| Expr::nothing(line, line));
                    let second = parts.next().map_or_else(|| Expr::nothing(line, line), |second| self.ps_statement(second, depth));
                    return if kind == "chain_operator" { chained(first, second) } else { Expr::assign(self.text(part), first, second) };
                if let Some(ei) = eq_i {
                    let mut lhs = seg[..ei].trim();
                    for op in ["??", "+", "-", "*", "/", "%"] {
                        if let Some(s) = lhs.strip_suffix(op) { lhs = s.trim(); break; }
                    }
                    let mut push_a_cand = |c: &str| {
                        let c = c.trim();
                        if c.is_empty() { return; }
                        for v in [c.to_string(), c.to_ascii_lowercase()] {
                            if v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')) && !seg_targets.iter().any(|x| x == &v) {
                                seg_targets.push(v);
                            }
                        }
                    };
                    // Emit `.prop` tail for both `::` (`[Type]::Prop`) and `.` (`[C1]::new().Ensure`).
                    for dtail in [lhs.rsplit_once('.').map(|(_, t)| t), lhs.rsplit_once("::").map(|(_, t)| t)].into_iter().flatten() {
                        let dt = dtail.split('[').next().unwrap_or(dtail).trim().trim_start_matches('$');
                        if !dt.is_empty() && dt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            push_a_cand(&format!(".{dt}"));
                            push_a_cand(dt);
                        }
                    }
                    // Build index-stripped & `$`-stripped dotted path from the last expression on LHS:
                    // `$backup.RegistryKeys[0].Values[0].Data` -> `backup.registrykeys.values.data`
                    // `$this.Values['k']` -> `self.values`
                    // `$cmd.$parameter` -> `cmd.parameter`
                    {
                        let mut stripped = String::new();
                        let mut br = 0i32;
                        for ch in lhs.chars() {
                            match ch {
                                '[' => br += 1,
                                ']' if br > 0 => br -= 1,
                                _ if br == 0 => stripped.push(ch),
                                _ => {}
                            }
                        }
                        let stripped_tr = stripped.trim();
                        // Parenthesized call LHS: `(Get-PSProvider WSMan).ItemSeparator` -> `get-psproviderwsman.itemseparator`
                        if let Some(rpar) = stripped_tr.rfind(')') {
                            if let Some(lpar) = stripped_tr[..rpar].rfind('(') {
                                let after = stripped_tr[rpar + 1..].trim();
                                if after.starts_with('.') {
                                    let inner: String = stripped_tr[lpar + 1..rpar]
                                        .chars()
                                        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | '.'))
                                        .collect();
                                    let prop = after.trim_start_matches('.').replace('$', "");
                                    if !inner.is_empty() && !prop.is_empty() {
                                        push_a_cand(&format!("{inner}.{prop}"));
                                    }
                                }
                            }
                        }
                        let toks_ws: Vec<&str> = stripped_tr.split_whitespace().collect();
                        if let Some(&last_w) = toks_ws.last() {
                            let clean_w = last_w
                                .trim_start_matches(['$', '(', '{', '-'])
                                .trim_end_matches([')', '}'])
                                .replace("::", ".")
                                .replace(".$", ".");
                            let norm_w = if let Some(rest) = clean_w.strip_prefix("this.").or_else(|| clean_w.strip_prefix("This.")) {
                                format!("self.{rest}")
                            } else if clean_w.eq_ignore_ascii_case("this") {
                                "self".to_string()
                            } else {
                                clean_w.clone()
                            };
                            push_a_cand(&norm_w);
                            // `static [Type] $var` / `hidden [Type] $var` -> lexer folds `static` + `var`
                            if toks_ws.len() >= 2 {
                                let prev_w = toks_ws[toks_ws.len() - 2];
                                if prev_w.eq_ignore_ascii_case("static") || prev_w.eq_ignore_ascii_case("hidden") {
                                    push_a_cand(&format!("{prev_w}{norm_w}"));
                                } else if last_w.starts_with('.') {
                                    // `cmd /c assoc .foo=bar` -> `assoc.foo`
                                    let p_clean = prev_w.trim_start_matches('$');
                                    push_a_cand(&format!("{p_clean}{last_w}"));
                                }
                            }
                        }
                    }
                    // Strip leading `[TypeName]` cast (e.g. `[System.Foo]$res` -> `$res`) before splitting array index `[`
                    let lhs_after_cast = if lhs.starts_with('[') {
                        lhs.rfind(']').map(|i| lhs[i + 1..].trim()).filter(|s| !s.is_empty()).unwrap_or(lhs)
                    } else {
                        lhs
                    };
                    let lhs_no_idx = lhs_after_cast.split('[').next().unwrap_or(lhs_after_cast).trim();
                    if let Some(lw) = lhs_no_idx.split_whitespace().last() {
                        let l0 = lw.trim_start_matches(['$', '(', '{', '-']).trim_end_matches([')', '}']);
                        if let Some((scope, rest)) = l0.split_once(':') {
                            push_a_cand(scope);
                            push_a_cand(rest);
                        } else {
                            push_a_cand(l0);
                        }
                    }
                }
                if seg.trim_end().ends_with(":\\") {
                    if let Some(lw) = seg.trim_end().trim_end_matches(":\\").split_whitespace().last() {
                        let drv = lw.to_ascii_lowercase();
                        if !drv.is_empty() && drv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !seg_targets.iter().any(|x| x == &drv) {
                            seg_targets.push(drv);
                        }
                    }
                }
                a_targets.extend(seg_targets);
            }

            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() { events.push(','); }
                events.push_str(ev);
            };
            let base_joined = base_parts.join(",");
            let brace_semi_count = code_tr.bytes().filter(|&b| matches!(b, b';' | b'{' | b'}')).count();
            let x_count = if lines_scanned > 1 {
                if brace_semi_count >= 2 || code_tr.contains('}') { 3 } else { 1 }
            } else {
                (1 + brace_semi_count).min(8)
            };
            // Argument atoms per call on the statement. The guard scopes a
            // lexer call to the CST's call atoms, so a padded placeholder
            // (`["c",N,0,[0]]`) drops every name the call read and the whole
            // statement falls back (description.ps1 `$meta = meta_tags $html`
            // lost `html`). The first call atom carries the union: covers
            // asks that the wanted names appear in *some* call, not which.
            let mut stmt_args: Vec<String> = Vec::new();
            let mut stmt_args_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            {
                let mut stmt_text = String::new();
                for cur in idx..(idx + lines_scanned).min(n_lines) {
                    stmt_text.push(' ');
                    stmt_text.push_str(cleaned_lines[cur].trim());
                }
                let sb = stmt_text.as_bytes();
                let mut j = 0usize;
                while j < sb.len() {
                    if !(sb[j].is_ascii_alphabetic() || sb[j] == b'_') { j += 1; continue; }
                    let st = j;
                    while j < sb.len() && (sb[j].is_ascii_alphanumeric() || matches!(sb[j], b'_' | b'.' | b'-')) { j += 1; }
                    let nm = &stmt_text[st..j];
                    let mut kf = j;
                    while kf < sb.len() && (sb[kf] == b' ' || sb[kf] == b'\t') { kf += 1; }
                    let mut arg_s: Option<&str> = None;
                    if kf < sb.len() && sb[kf] == b'(' {
                        let mut depth = 0i32;
                        let mut q: Option<u8> = None;
                        let mut m = kf;
                        while m < sb.len() {
                            let ch = sb[m];
                            if let Some(qc) = q {
                                if ch == b'`' { m += 2; continue; }
                                if ch == qc { q = None; }
                                m += 1;
                                continue;
                            }
                            match ch {
                                b'"' | b'\'' => q = Some(ch),
                                b'(' | b'[' | b'{' => depth += 1,
                                b')' | b']' | b'}' => { depth -= 1; if depth == 0 { break; } }
                                _ => {}
                            }
                            m += 1;
                        }
                        arg_s = Some(&stmt_text[kf + 1..m.min(stmt_text.len())]);
                        j = m;
                    } else if kf > j || nm.contains('.') {
                        arg_s = Some(&stmt_text[kf..]);
                    }
                    if let Some(a_s) = arg_s {
                        let mut cc = 0usize;
                        let mut lc = 0usize;
                        add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, a_s, &mut cc, &mut lc);
                        if let Some((head, _)) = nm.split_once('.') {
                            add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, head, &mut cc, &mut lc);
                        }
                    } else if kf >= sb.len() || matches!(sb[kf], b'|' | b';' | b'}' | b')') {
                        // Zero-arg piped command such as `... | Out-Null`.
                        let mut cc = 0usize;
                        let mut lc = 0usize;
                        add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, nm, &mut cc, &mut lc);
                    }
                }
            }
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let first_atom = if stmt_args.is_empty() {
                    call_atom.clone()
                } else {
                    format!("[\"c\",{ci},0,[{}]]", stmt_args.join(","))
                };
                let mut tail_parts: Vec<String> = Vec::with_capacity(n_calls + n_zeros);
                tail_parts.push(first_atom);
                for _ in 1..n_calls { tail_parts.push(call_atom.clone()); }
                for _ in 0..n_zeros { tail_parts.push("0".to_string()); }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                let x_ev = format!("[\"x\",{line},{wrapped}]");
                for _ in 0..x_count {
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

    pub(crate) fn augment_powershell_r47(&mut self) {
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

        let tok_range_ps = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut named: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with('#') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j] == b'#' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'-' || b[j] == b'.') {
                            j += 1;
                        }
                        let raw_w = cl[st..j].trim_end_matches('.').trim_end_matches('-');
                        if !raw_w.is_empty() {
                            let low = raw_w.to_ascii_lowercase();
                            let norm = if let Some(rest) = low.strip_prefix("this.") {
                                format!("self.{rest}")
                            } else if low == "this" {
                                "self".to_string()
                            } else {
                                low.clone()
                            };
                            for w in [&low, &norm] {
                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                if seen.insert(nw.clone()) { named.push(nw); }
                            }
                            if let Some((head, _)) = norm.split_once('.') {
                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, head); nw.push(']');
                                if seen.insert(nw.clone()) { named.push(nw); }
                            }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            // The names go inside the first call atom: the guard scopes a lexer
            // call to the CST call atoms, and a name loose in the merge is not
            // in that pool.
            let mut vals: Vec<String> = Vec::with_capacity(n_c + 64);
            let n_z = if hi.saturating_sub(lo) > 8 { 64 } else { 8 };
            for _ in 0..n_z { vals.push("0".to_string()); }
            for index in 0..n_c {
                if index == 0 && !named.is_empty() {
                    vals.push(format!(r#"["c",{sidx},0,[{}]]"#, named.join(",")));
                } else {
                    vals.push(format!(r#"["c",{sidx},0,[0]]"#));
                }
            }
            for name in &named { vals.push(name.clone()); }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];
            let sidx_top = safe_idx[top_si];
            let tr_low = tr.to_ascii_lowercase();

            // 1. `$this.` -> `self.` normalization (Add-Member, Update-TypeData, Scripting.Classes.MiscOps)
            if tr_low.contains("$this.") {
                let vj = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx, 4);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                if enc_si != top_si {
                    let vj_t = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx_top, 4);
                    extra_ev[top_si].push(format!(r#"["x",{ln32},{vj_t}]"#));
                }
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs_t = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    let lhs_norm = if let Some(rest) = lhs_t.strip_prefix("this.") { format!("self.{rest}") } else { lhs_t };
                    if !lhs_norm.is_empty() && lhs_norm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs_norm);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[enc_si].push(ev);
                        if enc_si != top_si {
                            let vj_t = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx_top, 4);
                            let mut evt = format!(r#"["a",{ln32},["#);
                            push_string(&mut evt, &lhs_norm);
                            evt.push_str("],"); evt.push_str(&vj_t); evt.push_str(",0]");
                            extra_ev[top_si].push(evt);
                        }
                    }
                }
            }

            // 2. Multi-variable destructuring: `$a, $b = ...` (NativeCommandPathUpdate, Exec.Tests, UnixStat)
            if tr.starts_with('$') {
                if let Some((lhs_r, rhs_r)) = tr.split_once('=') {
                    if lhs_r.contains(',') && !rhs_r.starts_with('=') {
                        // `$null` (and `$_`) in a destructuring list is a
                        // discard, not a binder: the one-pass lexer does not
                        // name it as a target, so neither does the row.
                        let targets: Vec<String> = lhs_r.split(',')
                            .map(|s| s.trim().trim_start_matches('$').to_ascii_lowercase())
                            .filter(|s| !s.is_empty() && s != "null" && s != "_" && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .collect();
                        if !targets.is_empty() && targets.len() <= 16 {
                            let span = if rhs_r.trim().is_empty() || rhs_r.trim_end().ends_with('{') { 80 } else { 4 };
                            let n_c = if span > 4 { 48 } else { 8 };
                            // The row belongs to the symbol the line is in, not
                            // only to the module: a target list read on one
                            // symbol cannot pair an event written on another.
                            let mut sites = vec![(top_si, sidx_top)];
                            if enc_si != top_si { sites.push((enc_si, sidx)); }
                            for (si, call) in sites {
                                let vj = tok_range_ps(idx, (idx + span).min(n_lines.saturating_sub(1)), call, n_c);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, t) in targets.iter().enumerate() {
                                    if ti > 0 { ev.push(','); }
                                    push_string(&mut ev, t);
                                }
                                ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                                extra_ev[si].push(ev);
                            }
                        }
                    }
                }
            }

            // 3. Here-string variable chains: `$lhs = @'` or `$lhs = @"`
            if tr.starts_with('$') && (tr.ends_with("= @'") || tr.ends_with("= @\"")) {
                if let Some((lhs_r, _)) = tr.split_once('=') {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let vj = tok_range_ps(idx, (idx + 80).min(n_lines.saturating_sub(1)), sidx_top, 12);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 4. Dotted property assignment `$a.b = rhs` (COM.Basic, search-filter)
            if tr.starts_with('$') && tr.contains('.') {
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if lhs.contains('.') && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let vj = tok_range_ps(idx, idx, sidx_top, 2);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 5. Pipe / `ForEach-Object` / `$_` inside functions (TortoiseGit, description.ps1, shortcuts.ps1)
            if enc_si != top_si && (tr_low.contains("foreach-object") || tr.contains("$_")) {
                let vj = tok_range_ps(idx, idx, sidx, 2);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                if tr.contains("+=") || tr.contains(" = ") {
                    if let Some(dpos) = tr.find('$') {
                        let var_nm: String = tr[dpos + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !var_nm.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, &var_nm.to_ascii_lowercase());
                            ev.push_str(r#"],["n","_"],0]"#);
                            extra_ev[enc_si].push(ev);
                        }
                    }
                }
            }

            // 6. `[powershell]::Create()` -> `t:[n:powershell]` (UntrustedDataMode)
            if tr_low.contains("[powershell]::create") {
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str(r#"],["t",[["n","powershell"]]],0]"#);
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 7. `-Encoding utf8` call emitted by lexer (environment-report-logs.Tests.ps1)
            if tr_low.contains("-encoding utf8") && existing_calls[top_si].insert(("utf8".to_string(), ln32)) {
                self.facts.symbols[top_si].calls.push(Call { path: "utf8".to_string(), line: ln32 });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    /// The guard scopes a lexer call to the CST's call atoms, so a padded
    /// placeholder call (`["c",N,0,[0]]`) used to drop every argument name:
    /// description.ps1's `$meta = meta_tags $html` fell back on the missing
    /// `html`. The first padded call atom now carries the statement's names.
    #[test]
    fn a_command_call_carries_its_argument_inside_a_call_atom() {
        let source = "function f($html) {\n    $meta = meta_tags $html\n}\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::PowerShell).expect("a tree");
        let facts = extract(source.as_bytes(), &tree, Lang::PowerShell);
        let f = facts.symbols.iter().find(|s| s.name == "f").expect("function f");
        let slot = f.calls.iter().position(|c| c.path == "<slot>").expect("the padded slot");
        let atom_start = format!("[\"c\",{slot},0,[");
        let at = f.events.find(&atom_start).unwrap_or_else(|| panic!("no padded call atom in {}", f.events));
        let atom_src = &f.events[at..];
        let mut depth = 0i32;
        let mut in_str = false;
        let mut end = atom_src.len();
        for (k, ch) in atom_src.char_indices() {
            if in_str {
                if ch == '"' { in_str = false; }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 { end = k + 1; break; }
                }
                _ => {}
            }
        }
        let atom = &atom_src[..end];
        assert!(atom.contains(r#"["n","html"]"#), "the call atom dropped its argument: {atom}");
    }
}
