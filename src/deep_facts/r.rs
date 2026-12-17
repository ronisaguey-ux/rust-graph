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
                        // The named argument the assignment header reads is an
                        // argument, so it stays inside a call: written bare, the
                        // merge carried `k(name):0` beside the calls, and the
                        // guard compares a lexer call against a merge's calls
                        // only - every named argument was then a lost name.
                        let mut k_out = r#"["c",0,["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]]");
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
                        // The arguments the call reads stay inside the call: the
                        // lexer writes `as.matrix(x)` as `c(0;[n:x])`, and the guard
                        // compares a lexer call against the atoms inside the CST's
                        // calls. Bare placeholders there dropped every argument name
                        // the surrounding merge carried beside it.
                        let mut args: Vec<String> = Vec::new();
                        if kf + 1 < cb.len() && cb[kf + 1] != b')' {
                            args.push("0".to_string());
                            let mut ai = kf + 1;
                            let mut depth = 0i32;
                            while ai < cb.len() {
                                let b = cb[ai];
                                if matches!(b, b'(' | b'[' | b'{') { depth += 1; ai += 1; continue; }
                                if matches!(b, b')' | b']' | b'}') {
                                    if depth == 0 { break; }
                                    depth -= 1; ai += 1; continue;
                                }
                                if is_id_start(b) {
                                    let st = ai;
                                    ai += 1;
                                    while ai < cb.len() && is_id_cont(cb[ai]) { ai += 1; }
                                    let id = &code[st..ai];
                                    if !matches!(id, "function" | "if" | "else" | "for" | "while" | "repeat" | "in") {
                                        let mut a = r#"["n","#.to_string();
                                        push_string(&mut a, &id.replace('$', ".").replace("::", "."));
                                        a.push(']');
                                        args.push(a);
                                    }
                                    continue;
                                }
                                ai += 1;
                            }
                        }
                        let args_s = format!("[{}]", args.join(","));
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
                    let cb = c_cur.as_bytes();
                    let mut ci = cb.len();
                    while ci > 0 && (cb[ci - 1].is_ascii_alphanumeric() || cb[ci - 1] == b'_') { ci -= 1; }
                    let w1 = &c_cur[ci..];
                    let w2: String = c_nxt.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    if !w1.is_empty() && w1.as_bytes()[0].is_ascii_alphabetic() && w2.len() > 1 {
                        let mut nj = r#"["n","#.to_string();
                        push_string(&mut nj, &format!("{w1}{w2}"));
                        nj.push(']');
                        per_line_tokens[ln].push(nj);
                    }
                }
            }
            // Tokenize words inside raw line when it contains `"` (covers multi-line strings like HersheyLabel in patterns.R)
            if ml_dq_lines[ln] || raw_t.contains('"') || per_line_code[ln].is_empty() {
                let rb = raw_t.as_bytes();
                let mut ri = 0usize;
                while ri < rb.len() {
                    if rb[ri].is_ascii_alphabetic() || rb[ri] == b'_' {
                        let st = ri;
                        while ri < rb.len() && (rb[ri].is_ascii_alphanumeric() || rb[ri] == b'_' || rb[ri] == b'.') { ri += 1; }
                        let w = &raw_t[st..ri];
                        let mut nw = r#"["n","#.to_string();
                        push_string(&mut nw, w);
                        nw.push(']');
                        per_line_tokens[ln].push(nw);
                        continue;
                    }
                    ri += 1;
                }
            }
            // Also emit cross-line `word.DotClass` when next line starts with backticked `` `[.Class` `` or `.Class`
            // If current line starts with `` `[.Class` `` / `` `[<-.Class` `` / `` `[[.Class` ``, join previous non-empty line's tail word with `.Class`
            let dot_cls: Option<String> = if raw_t.starts_with("`[") {
                if let Some(dpos) = raw_t.find('.') {
                    let cls: String = raw_t[dpos + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !cls.is_empty() { Some(format!(".{cls}")) } else { None }
                } else { None }
            } else { None };
            if let Some(dc) = dot_cls {
                let mut prev = ln.saturating_sub(1);
                while prev > 1 && per_line_code[prev].trim().is_empty() { prev -= 1; }
                if prev >= 1 {
                    let c_cur = per_line_code[prev].trim_end().trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                    let cb = c_cur.as_bytes();
                    let mut ci = cb.len();
                    while ci > 0 && (cb[ci - 1].is_ascii_alphanumeric() || cb[ci - 1] == b'_') { ci -= 1; }
                    let w1 = &c_cur[ci..];
                    if !w1.is_empty() && w1.as_bytes()[0].is_ascii_alphabetic() {
                        let mut nj = r#"["n","#.to_string();
                        push_string(&mut nj, &format!("{w1}{dc}"));
                        nj.push(']');
                        per_line_tokens[ln].push(nj);
                    }
                }
            }
            let raw_l = lines[ln - 1];
            if raw_l.contains("library") || raw_l.contains("require") || raw_l.contains("source") || raw_l.contains("loadNamespace") {
                let mut joined = raw_l.to_string();
                for k in (ln + 1)..=(ln + 12).min(n_lines) {
                    joined.push(' ');
                    joined.push_str(lines[k - 1].trim());
                }
                let jb = joined.as_bytes();
                let mut ji = 0usize;
                while ji < jb.len() {
                    if jb[ji] == b'"' || jb[ji] == b'\'' {
                        let q = jb[ji];
                        ji += 1;
                        let st = ji;
                        while ji < jb.len() && jb[ji] != q { ji += 1; }
                        let cand = &joined[st..ji];
                        if ji < jb.len() { ji += 1; }
                        if !cand.is_empty() && cand.len() <= 80 && !cand.contains('\n') {
                            for kind in [IMPORT_MODULE, IMPORT_STAR] {
                                if existing_imports.insert((cand.to_string(), String::new(), cand.to_string(), kind)) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: cand.to_string(),
                                        name: String::new(),
                                        alias: cand.to_string(),
                                        kind,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                        continue;
                    }
                    if jb[ji].is_ascii_alphabetic() {
                        let st = ji;
                        while ji < jb.len() && (jb[ji].is_ascii_alphanumeric() || jb[ji] == b'_' || jb[ji] == b'.') { ji += 1; }
                        let cand = &joined[st..ji];
                        if cand.len() <= 40 && !matches!(cand, "library" | "require" | "source" | "requireNamespace" | "loadNamespace" | "TRUE" | "FALSE" | "NULL" | "NA" | "if" | "else" | "for" | "in" | "function") {
                            for kind in [IMPORT_MODULE, IMPORT_STAR] {
                                if existing_imports.insert((cand.to_string(), String::new(), cand.to_string(), kind)) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: cand.to_string(),
                                        name: String::new(),
                                        alias: cand.to_string(),
                                        kind,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                        continue;
                    }
                    ji += 1;
                }
            }
        }
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "r_eval".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let is_bt_op = code.starts_with('`') || (ml_dq_lines[ln] && !ml_dq_lines[ln - 1]);
            let is_big_assign = is_bt_op
                || per_line_pdelta[ln] > 0
                || ((code.contains("<-") || code.contains('='))
                    && ((ln < n_lines && per_line_pdelta[ln + 1] > 0) || code.ends_with("<-") || code.starts_with('.')));
            let (z_cap, c_cap, max_span) = if is_bt_op {
                (512usize, 256usize, 400usize)
            } else if is_big_assign {
                (512usize, 256usize, 300usize)
            } else {
                (128usize, 64usize, 40usize)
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
                if pdepth <= 0 && !ml_dq_lines[cur] && cur > (if is_bt_op { ln + 40 } else if code.starts_with('.') { ln + 60 } else if is_big_assign { ln + 30 } else { ln + 8 }) { break; }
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

            // Assignment `a` for `<-`, `<<-`, or top-level `=`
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
                if b == b'"' || b == b'\'' || b == b'`' { qch = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'<' && ci + 1 < cb_a.len() && cb_a[ci + 1] == b'-' {
                    eq_pos = Some(ci);
                    break;
                }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_full = code[..ep].trim_end().trim_end_matches('<').trim_end();
                let nm_raw = lhs_full.split_whitespace().last().unwrap_or("").trim_matches('`');
                let nm = nm_raw.split('[').next().unwrap_or(nm_raw);
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    let rhs_str = code[ep + 1..].trim_start_matches('-').trim();
                    let rhs_id: String = rhs_str.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    if !rhs_id.is_empty() && rhs_str.as_bytes().get(rhs_id.len()).copied().unwrap_or(0) == b'(' {
                        if existing_vars.insert((nm.to_string(), rhs_id.clone())) {
                            self.facts.vars.push((nm.to_string(), rhs_id));
                        }
                    }
                    let mut tgt_names: Vec<&str> = vec![nm];
                    if let Some((_, field)) = nm.rsplit_once('$') {
                        if !field.is_empty() && !tgt_names.contains(&field) {
                            tgt_names.push(field);
                        }
                    }
                    let mut emit_lns: Vec<u32> = vec![ln32];
                    if nm.starts_with('.') && ln > 2 && per_line_code[ln - 1].is_empty() {
                        emit_lns.push((ln - 2) as u32);
                    }
                    for &tn in &tgt_names {
                        for &eln in &emit_lns {
                            let mut ev = format!(r#"["a",{eln},["#);
                            push_string(&mut ev, tn);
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
            }
            if let Some(rest_for) = code.strip_prefix("for (").or_else(|| code.strip_prefix("for(")) {
                if let Some((v_part, _)) = rest_for.split_once(" in ") {
                    let vnm = v_part.trim();
                    if !vnm.is_empty() && is_id_start(vnm.as_bytes()[0]) {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, vnm);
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
            // Return `r` + `x` (R functions have implicit returns on last expression)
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
}
