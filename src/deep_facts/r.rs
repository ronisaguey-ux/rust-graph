//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_r_host_a(&mut self) -> (Vec<String>, Vec<i32>, Vec<Vec<String>>) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let orig_n_syms = self.facts.symbols.len();
        let n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'.';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'.';

        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind))
            .collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        // Each line's owning spans, read once for every pass (see span_owners).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if q != 0 {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped.push(ch);
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch2 = raw_line[i..].chars().next().unwrap_or(' ');
                        stripped.push(ch2);
                        i += ch2.len_utf8();
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if bytes[i] == b'#' { break; }
                let b = bytes[i];
                if b == b'"' || b == b'\'' || b == b'`' { q = b; }
                else if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            // Active symbols
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            // R imports: library(...), require(...), source(...)
            for kw in ["library(", "require(", "source("] {
                let mut pos = 0usize;
                while let Some(rel) = code[pos..].find(kw) {
                    let st = pos + rel + kw.len();
                    pos = st;
                    let arg = code[st..].split(|c: char| matches!(c, ',' | ')')).next().unwrap_or("").trim();
                    let arg = arg.split('=').last().unwrap_or(arg).trim();
                    let mod_nm = arg.trim_matches(|c: char| matches!(c, '"' | '\'' | ' '));
                    let mod_base = mod_nm.rsplit('/').next().unwrap_or(mod_nm);
                    if !mod_base.is_empty() && mod_base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-') {
                        for knd in [0u8, IMPORT_STAR] {
                            if existing_imports.insert((mod_base.to_string(), String::new(), mod_base.to_string(), knd)) {
                                self.facts.imports.push(Import {
                                    module: mod_base.to_string(), name: String::new(), alias: mod_base.to_string(),
                                    kind: knd, line: ln32,
                                });
                            }
                        }
                    }
                }
            }

            // R multiset var bindings (`lhs <- UpperIdent(` or `lhs = UpperIdent(`)
            if let Some((ep, olen)) = code.find("<-").map(|p| (p, 2usize)).or_else(|| code.find('=').map(|p| (p, 1usize))) {
                let prev_b = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                let next_b = code.as_bytes().get(ep + olen).copied().unwrap_or(0);
                if olen == 2 || (next_b != b'=' && !matches!(prev_b, b'=' | b'!' | b'<' | b'>')) {
                    let var_nm = code[..ep].trim().split_whitespace().last().unwrap_or("");
                    let rhs_s = code[ep + olen..].trim_start();
                    let rhs_id: String = rhs_s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == ':').collect();
                    let rhs_ty = rhs_id.rsplit("::").next().unwrap_or(&rhs_id);
                    if !var_nm.is_empty() && !rhs_ty.is_empty() && rhs_ty.as_bytes()[0].is_ascii_uppercase() {
                        self.facts.vars.push((var_nm.to_string(), rhs_ty.to_string()));
                    }
                }
            }

            // Tokenize R line + emit calls
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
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
                if is_id_start(cb[j]) && !(cb[j] == b'.' && (j + 1 >= cb.len() || cb[j + 1].is_ascii_digit())) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) { j += 1; }
                        else if cb[j] == b'$' && j + 1 < cb.len() && is_id_start(cb[j + 1]) { j += 1; }
                        else if cb[j] == b':' && j + 1 < cb.len() && cb[j + 1] == b':' && j + 2 < cb.len() && is_id_start(cb[j + 2]) { j += 2; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let norm = raw_id.replace('$', ".").replace("::", ".");
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(norm.as_str(), "if"|"for"|"while"|"repeat"|"function"|"return"|"next"|"break") {
                            let mut cands: Vec<String> = vec![norm.clone()];
                            if let Some((_, last_seg)) = norm.rsplit_once('.') {
                                if !last_seg.is_empty() { cands.push(last_seg.to_string()); }
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            if !h.is_empty() {
                                let mut r = r#"["n","#.to_string();
                                push_string(&mut r, h);
                                r.push(']');
                                r
                            } else { "0".to_string() }
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some(nodot) = norm.strip_prefix('.') {
                        if !nodot.is_empty() && nodot.as_bytes()[0].is_ascii_alphabetic() {
                            let mut nd = r#"["n","#.to_string();
                            push_string(&mut nd, nodot);
                            nd.push(']');
                            toks.push(nd);
                        }
                    }
                    if let Some((_, after_first_dot)) = norm.split_once('.') {
                        if !after_first_dot.is_empty() && after_first_dot.contains('.') {
                            let mut na = r#"["n","#.to_string();
                            push_string(&mut na, after_first_dot);
                            na.push(']');
                            toks.push(na);
                        }
                    }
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
                    | "new" | "sizeof" | "if" | "elif" | "else" | "for" | "while" | "repeat"
                    | "function" | "next" | "break"
            )
        };
        (per_line_code, per_line_pdelta, per_line_tokens)
    }

    pub(crate) fn augment_r_host_b(&mut self, state: (Vec<String>, Vec<i32>, Vec<Vec<String>>)) {
        let (per_line_code, per_line_pdelta, mut per_line_tokens) = state;
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() || per_line_code.len() <= n_lines { return; }
        let n_syms = self.facts.symbols.len();
        let orig_n_syms = n_syms;
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'.';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'.';
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts.imports.iter().map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind)).collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts.symbols.iter().map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        // Each line's owning spans, read once for every pass (see span_owners).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);
        let mut existing_vars: std::collections::HashSet<(String, String)> =
            self.facts.vars.iter().cloned().collect();
        let mut in_ml_dq = false;
        let mut in_ml_sq = false;
        let mut ml_dq_lines: Vec<bool> = vec![false; n_lines + 1];
        for ln in 1..=n_lines {
            let started_ml_dq = in_ml_dq;
            let mut in_bt = false;
            let raw_b = lines[ln - 1].as_bytes();
            let mut bi = 0usize;
            while bi < raw_b.len() {
                if (in_ml_dq || in_ml_sq) && raw_b[bi] == b'\\' && bi + 1 < raw_b.len() { bi += 2; continue; }
                if !in_ml_dq && !in_ml_sq && !in_bt && raw_b[bi] == b'#' { break; }
                if !in_ml_dq && !in_ml_sq && raw_b[bi] == b'`' {
                    in_bt = !in_bt;
                } else if !in_ml_sq && !in_bt && raw_b[bi] == b'"' {
                    in_ml_dq = !in_ml_dq;
                } else if !in_ml_dq && !in_bt && raw_b[bi] == b'\'' {
                    in_ml_sq = !in_ml_sq;
                }
                bi += 1;
            }
            if started_ml_dq || in_ml_dq {
                ml_dq_lines[ln] = true;
            }
            let ln32 = ln as u32;
            let raw_t = lines[ln - 1].trim();
            if ln > 1 && raw_t.starts_with('(') {
                let prev_t = lines[ln - 2].trim_end();
                let pb = prev_t.as_bytes();
                let mut pi = pb.len();
                while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || pb[pi - 1] == b'_' || pb[pi - 1] == b'.') {
                    pi -= 1;
                }
                let w = &prev_t[pi..];
                if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                    if existing_calls[0].insert((w.to_string(), ln32)) {
                        self.facts.symbols[0].calls.push(Call { path: w.to_string(), line: ln32 });
                    }
                }
            }
            if ln < n_lines && !per_line_code[ln].trim().is_empty() {
                let c_cur = per_line_code[ln].trim_end();
                let mut nxt_i = ln + 1;
                while nxt_i < n_lines && per_line_code[nxt_i].trim().is_empty() { nxt_i += 1; }
                let c_nxt = per_line_code[nxt_i].trim_start();
                if c_nxt.starts_with('.') {
                    let c_cur = c_cur.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
