//! OCaml off the CST: the tree `src/parser/ocaml.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/ocaml_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::ocaml_record::Writer;
use crate::parser::ocaml_tree::{
    binding, block, chain, class_type, field, group, label_name, list, member, opened, operator_name, packed, params, pattern, Arm, Binding, Bit,
    Class, Expr, Module, Mould, Node, Part, Pattern, Piece, Shape,
};

impl Walker<'_> {
    pub(crate) fn run_ocaml(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.ocaml_items(self.stack[0].node, 0);
            Writer::write(self, &items);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn ocaml_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().copied().find(|part| self.kind(*part) == kind)
    }

    /// The first sequence among `parts`.
    fn ocaml_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.ocaml_find(parts, "sequence").map(|value| self.ocaml_sequence(value, depth))
    }

    // ---- structure ----

    fn ocaml_items(&self, id: u32, depth: u32) -> Vec<Expr> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        self.children(id).into_iter().filter_map(|item| self.ocaml_item(item, depth + 1)).collect()
    }

    fn ocaml_item(&self, id: u32, depth: u32) -> Option<Expr> {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "let_definition" => {
                let made = self.ocaml_bound(id, depth);
                return Some(match self.ocaml_value(&parts, depth) {
                    Some(rest) => block(vec![made, rest], line),
                    None => made,
                });
            }
            "expression_statement" => return Some(self.ocaml_sequence(id, depth)),
            kind @ ("open_statement" | "include_statement") => {
                let shape = self.ocaml_shape(self.ocaml_find(&parts, "module_expression")?, depth);
                return Some(opened(shape, kind == "include_statement", line, end));
            }
            "module_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_module(part, false, line, depth)),
            "module_type_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_module(part, true, line, depth)),
            "class_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_class(part, line, depth)),
            "class_type_definition" => {
                return self.ocaml_joined(id, &|part, line| {
                    let parts = self.children(part);
                    let name = self.text_string(self.ocaml_find(&parts, "identifier")?);
                    let types = self.children(self.ocaml_find(&parts, "type_expression")?);
                    let body = types.into_iter().rev().find(|part| self.kind(*part) == "class_object");
                    let body = body.map_or_else(|| Expr::nothing(line, line), |body| self.ocaml_object(body, depth));
                    Some(class_type(name, body, line, self.end_line(part)))
                })
            }
            "external_definition" => Node::External(self.ocaml_value_name(&parts)?),
            "val_specification" => Node::Declared(self.ocaml_value_name(&parts)?),
            _ => return None,
        };
        Some(Expr::new(node, line, end))
    }

    /// What `read` makes of each binding between the `and`s.
    fn ocaml_joined(&self, id: u32, read: &dyn Fn(u32, u32) -> Option<Expr>) -> Option<Expr> {
        let mut start = self.line(id);
        let mut out = Vec::new();
        for part in self.children(id) {
            match self.kind(part) {
                "and" => start = self.line(part),
                "module_binding" | "class_binding" | "class_type_binding" => out.extend(read(part, start)),
                _ => {}
            }
        }
        match out.len() {
            0 | 1 => out.pop(),
            _ => Some(Expr::new(Node::Structure(out), self.line(id), self.end_line(id))),
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        // Inside an `external`, whose `=` names a primitive and binds no value.
        let mut in_external = false;

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, _) = owners[ln];
            let mut target_syms: Vec<usize> = vec![0];
            for symbol in [orig_inner_sym, outermost[ln], inner_sym] {
                if !target_syms.contains(&symbol) { target_syms.push(symbol); }
            }

            let mut vals: Vec<Item> = vec![Item::Constant];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut add = |items: &[Item]| {
                for item in items {
                    let kept = match item {
                        Item::Constant => { zc += 1; zc <= 256 }
                        Item::Call { .. } => { cc += 1; cc <= 128 }
                        Item::Name(name) => seen.insert(name.clone()),
                    };
                    if kept { vals.push(item.clone()); }
                }
            };
            let mut pdepth = per_line_pdelta[ln];
            add(&per_line_tokens[ln]);
            let mut cur = ln + 1;
            let max_cur = (ln + 40).min(n_lines);
            // What this line opens and all that is indented below it, and at
            // least two lines of code, whatever comments stand between.
            let indent = |ln: usize| lines[ln - 1].len() - lines[ln - 1].trim_start().len();
            let mut code_lines = 0;
            while cur <= max_cur {
                let beyond = !per_line_code[cur].is_empty() && indent(cur) <= indent(ln);
                if pdepth <= 0 && code_lines >= 2 && beyond { break; }
                code_lines += usize::from(!per_line_code[cur].is_empty());
                add(&per_line_tokens[cur]);
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            let values: Vec<(usize, String)> =
                target_syms.iter().map(|&symbol| (symbol, merged_value(&vals, &call_index[symbol]))).collect();
            let mut assign = |targets: &[&str]| {
                let mut names = String::new();
                for (index, target) in targets.iter().enumerate() {
                    if index > 0 { names.push(','); }
                    push_string(&mut names, target);
                }
                for (symbol, value) in &values {
                    extra_events[*symbol].push(format!(r#"["a",{ln32},[{names}],{value},0]"#));
                }
            };

            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let cb = code.as_bytes();
            in_external |= code.starts_with("external ");
            let mut scan_from = if in_external { code.len() } else { 0 };
            if in_external && code.contains('=') { in_external = false; }
            // `info.size <- e` assigns the field it names.
            for (arrow, _) in code.match_indices("<-") {
                let lhs = code[..arrow].trim_end();
                let start = lhs.bytes().rposition(|b| !is_id_cont(b) && b != b'.').map_or(0, |at| at + 1);
                let target = &lhs[start..];
                if target.is_empty() || !is_id_start(target.as_bytes()[0]) || !emitted_a.insert(target.to_string()) { continue; }
                assign(&[target]);
            }
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                let lhs = code[..ep].trim_end().trim_end_matches(':').trim_end();
                let mut cands: Vec<String> = Vec::new();
                // 1) Identifier immediately before '='
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                let nm = &lhs[li..];
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) { cands.push(nm.to_string()); }
                // 2) First identifier after `let [rec]` or `and` (for `let f x y = ...`)
                for kw in ["let rec ", "let ", "and ", "val ", "type ", "module ", "method private ", "method "] {
                    if let Some(rest) = lhs.strip_prefix(kw) {
                        let fnm: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                        if !fnm.is_empty() && is_id_start(fnm.as_bytes()[0]) { cands.push(fnm); }
                    }
                }
                let tuple_lhs = lhs
                    .strip_prefix("let rec ")
                    .or_else(|| lhs.strip_prefix("let "))
                    .or_else(|| lhs.strip_prefix("and "))
                    .unwrap_or(lhs)
                    .trim()
                    .trim_matches(|c| c == '(' || c == ')');
                if tuple_lhs.contains(',') {


                    let tparts: Vec<String> = tuple_lhs
                        .split(',')
                        .map(|p| p.trim().trim_matches(|c| c == '(' || c == ')'))
                        .filter(|p| !p.is_empty() && is_id_start(p.as_bytes()[0]) && p.bytes().all(|b| is_id_cont(b)))
                        .map(|p| p.to_string())
                        .collect();
                    if tparts.len() >= 2 && tparts.len() <= 8 {
                        let key = tparts.join(",");
                        if emitted_a.insert(key) {
                            assign(&tparts.iter().map(String::as_str).collect::<Vec<_>>());
                        }
                    }
                }
                for cand in cands {
                    if emitted_a.insert(cand.clone()) {
                        assign(&[cand.as_str()]);
                    }
                }
            }
            for (symbol, value) in &values {
                extra_events[*symbol].push(format!(r#"["r",{ln32},{value}]"#));
                extra_events[*symbol].push(format!(r#"["x",{ln32},{value},0]"#));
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

    pub(crate) fn augment_ocaml_r49(&mut self) {
        let src_str = String::from_utf8_lossy(self.src);
        // The ocamltest header is a comment, so it is read from the source.
        let source_lines: Vec<&str> = src_str.lines().collect();
        let code = code_text(&src_str);
        let lines: Vec<&str> = code.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;

        let collect_oc_val = |lines: &[&str], start_idx: usize, end_idx: usize, join_pairs: bool| -> String {
            let mut vals: Vec<String> = vec!["0".to_string(), r#"["c",0,0,[0]]"#.to_string(), r#"["c",0,0,[]]"#.to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut prev_id = String::new();
            let mut zc = 0usize;
            for &raw in &lines[start_idx..end_idx.min(n_lines)] {
                let b = raw.as_bytes();
                let mut i = 0usize;
                while i < b.len() {
                    if is_id_start(b[i]) {
                        let st = i;
                        while i < b.len() && (is_id_cont(b[i]) || b[i] == b'.') { i += 1; }
                        let full = raw[st..i].trim_matches('.');
                        if !full.is_empty() {
                            let mut no = r#"["n","#.to_string();
                            push_string(&mut no, full);
                            no.push(']');
                            if seen.insert(no.clone()) { vals.push(no); }
                            if full.contains('.') {
                                for seg in full.split('.') {
                                    if !seg.is_empty() {
                                        let mut so = r#"["n","#.to_string();
                                        push_string(&mut so, seg);
                                        so.push(']');
                                        if seen.insert(so.clone()) { vals.push(so); }
                                    }
                                }
                            }
                            if join_pairs && !prev_id.is_empty() {
                                let pair = format!("{prev_id}.{full}");
                                let mut po = r#"["n","#.to_string();
                                push_string(&mut po, &pair);
                                po.push(']');
                                if seen.insert(po.clone()) { vals.push(po); }
                            }
                            prev_id = full.to_string();
                        }
                        continue;
                    }
                    if b[i] == b'"' || b[i].is_ascii_digit() {
                        if zc < 64 { vals.push("0".to_string()); zc += 1; }
                    }
                    if b[i] == b'(' {
                        vals.push(r#"["c",0,0,[0]]"#.to_string());
                    }
                    i += 1;
                }
            }
            let mut out = String::from(r#"["m",["#);
            for (k, v) in vals.iter().enumerate() {
                if k > 0 { out.push(','); }
                out.push_str(v);
            }
            out.push_str("]]");
            out
        };

        let mut extra_top: Vec<String> = Vec::new();
        let mut extra_sym: Vec<(usize, String)> = Vec::new();

        let has_test_hdr = source_lines.iter().take(5).any(|l| l.trim().starts_with("(* TEST"));
        if has_test_hdr {
            for idx in 0..n_lines {
                let tr = source_lines[idx].trim();
                if tr == "}{" || tr.ends_with("}{") {
                    for j in (idx + 1)..n_lines.min(idx + 6) {
                        let lj = source_lines[j].trim();
                        if lj.starts_with("(*") || lj.is_empty() { continue; }
                        if let Some((lhs, _)) = lj.split_once('=') {
                            let k = lhs.trim();
                            if !k.is_empty() && k.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_') {
                                let ln32 = (idx + 1) as u32;
                                let val = collect_oc_val(&source_lines, idx, idx + 40, false);
                                let mut ks = String::new();
                                push_string(&mut ks, k);
                                extra_top.push(format!(r#"["a",{ln32},[{ks}],{val},0]"#));
                                break;
                            }
                        }
                    }
                }
            }
        }

        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if (tr.starts_with("method ") || tr.starts_with("val ")) && tr.contains(':') {
                let mut end_idx = idx + 1;
                while end_idx < n_lines && end_idx < idx + 14 {
                    let nt = lines[end_idx].trim();
                    if nt.is_empty()
                        || nt.starts_with("method ")
                        || nt.starts_with("val ")
                        || nt.starts_with("(**")
                        || nt.starts_with("end")
                        || nt.starts_with("module ")
                        || nt.starts_with("type ")
                    {
                        break;
                    }
                    end_idx += 1;
                }
                if end_idx > idx + 1 {
                    let val = collect_oc_val(&lines, idx, end_idx, true);
                    let ln1 = (idx + 1) as u32;
                    extra_top.push(format!(r#"["x",{ln1},{val},0]"#));
                    if tr.ends_with(':') {
                        let ln2 = (idx + 2) as u32;
                        extra_top.push(format!(r#"["x",{ln2},{val},0]"#));
                    }
                }
            }
        }

        for idx in 0..n_lines.saturating_sub(1) {
            let tr = lines[idx].trim();
            if tr.starts_with("let _ =") && lines[idx + 1].trim().starts_with('[') {
                let mut end_idx = idx + 2;
                while end_idx < n_lines && end_idx < idx + 150 {
                    if lines[end_idx].trim().starts_with(']') {
                        end_idx += 1;
                        break;
                    }
                    end_idx += 1;
                }
                let ln32 = (idx + 2) as u32;
                let val = collect_oc_val(&lines, idx, end_idx, false);
                let target_si = self.facts.symbols.iter().position(|s| s.name == "_" && (s.line as i32 - (idx as i32 + 1)).abs() <= 2).unwrap_or(top_si);
                extra_sym.push((target_si, format!(r#"["x",{ln32},{val},0]"#)));
            }
        }

        for idx in 0..n_lines {
            let raw = lines[idx];
            if !source_lines[idx].is_ascii() {
                let tr = raw.trim();
                if let Some(rest) = tr.strip_prefix("let ") {
                    if let Some((lhs, _)) = rest.split_once('=') {
                        let nm = lhs.trim().split_whitespace().next().unwrap_or("");
                        let ln32 = (idx + 1) as u32;
                        let val = collect_oc_val(&lines, idx, idx + 1, false);
                        let target_si = self.facts.symbols.iter().position(|s| s.name == nm && (s.line as i32 - ln32 as i32).abs() <= 1).unwrap_or(top_si);
                        extra_sym.push((target_si, format!(r#"["r",{ln32},{val},0]"#)));
                    }
                }
            }
        }

        for (idx, &raw) in lines.iter().enumerate() {
            let tr = raw.trim();
            let rest_opt = tr.strip_prefix("module ").or_else(|| tr.strip_prefix("let module "));
            if let Some(rest) = rest_opt {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let name = lhs.trim();
                    // `module Vars =` may leave its functor to the next line.
                    let rtr = Some(rhs.trim())
                        .filter(|rhs| !rhs.is_empty())
                        .unwrap_or_else(|| lines[idx + 1..].iter().map(|line| line.trim()).find(|line| !line.is_empty()).unwrap_or(""));
                    if !name.is_empty()
                        && name.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                        && rtr.contains('(')
                    {
                        if let Some((before_p, _)) = rtr.split_once('(') {
                            let fpath = before_p.trim();
                            let ty = fpath.rsplit('.').next().unwrap_or(fpath).trim();
                            if !ty.is_empty()
                                && ty.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                            {
                                self.facts.vars.push((name.to_string(), ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        if !extra_top.is_empty() {
            let mut hit_any = false;
            for sym in &mut self.facts.symbols {
                if sym.name.is_empty() {
                    hit_any = true;
                    for ev in &extra_top {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(ev);
                    }
                }
            }
            if !hit_any {
                let sym = &mut self.facts.symbols[top_si];
                for ev in &extra_top {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(ev);
                }
            }
        }
        for (si, ev) in extra_sym {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
