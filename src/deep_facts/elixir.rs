//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_elixir(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!';

        let strip_ex_comment = |raw: &str| -> String {
            let b = raw.as_bytes();
            let mut in_s = false;
            let mut i = 0usize;
            while i < b.len() {
                if in_s {
                    if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
                    if b[i] == b'"' { in_s = false; }
                    i += 1;
                    continue;
                }
                if b[i] == b'"' { in_s = true; i += 1; continue; }
                if b[i] == b'#' && (i + 1 >= b.len() || b[i + 1] != b'{') {
                    return raw[..i].trim().to_string();
                }
                i += 1;
            }
            raw.trim().to_string()
        };

        // 1. Missing Elixir imports (`import`, `use`, `alias`, `require`)
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = strip_ex_comment(raw_line);
            for kw in ["import ", "use ", "alias ", "require "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    if let Some(brace) = rest.find(".{") {
                        let base = rest[..brace].trim();
                        if let Some(end_b) = rest[brace + 2..].find('}') {
                            for sub in rest[brace + 2..brace + 2 + end_b].split(',') {
                                let sub = sub.trim();
                                if sub.is_empty() { continue; }
                                let full_mod = format!("{base}.{sub}");
                                let alias_nm = sub.rsplit('.').next().unwrap_or(sub).to_string();
                                if existing_imports.insert((full_mod.clone(), String::new(), alias_nm.clone(), 0)) {
                                    self.facts.imports.push(Import {
                                        module: full_mod, name: String::new(), alias: alias_nm, kind: 0, line: ln32,
                                    });
                                }
                            }
                            continue;
                        }
                    }
                    let mod_path: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    let mod_path = mod_path.trim_end_matches('.');
                    if mod_path.is_empty() || !is_id_start(mod_path.as_bytes()[0]) { continue; }
                    let mut alias_nm = mod_path.rsplit('.').next().unwrap_or(mod_path).to_string();
                    if let Some(as_pos) = rest.find("as:") {
                        let after_as = rest[as_pos + 3..].trim_start();
                        let custom: String = after_as
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                            .collect();
                        if !custom.is_empty() { alias_nm = custom; }
                    }
                    if existing_imports.insert((mod_path.to_string(), String::new(), alias_nm.clone(), 0)) {
                        self.facts.imports.push(Import {
                            module: mod_path.to_string(), name: String::new(), alias: alias_nm, kind: 0, line: ln32,
                        });
                    }
                }
            }
        }

        // 2. Missing Elixir def/defp/defmacro/defmacrop/defguard/defdelegate/defmodule/defprotocol symbols
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        let mut existing_keys: std::collections::HashSet<String> = self
            .facts
            .symbols
            .iter()
            .map(|s| s.key.clone())
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = strip_ex_comment(raw_line);
            for (kw, kind) in [
                ("def ", KIND_FUNCTION),
                ("defp ", KIND_FUNCTION),
                ("defmacro ", KIND_FUNCTION),
                ("defmacrop ", KIND_FUNCTION),
                ("defguard ", KIND_FUNCTION),
                ("defguardp ", KIND_FUNCTION),
                ("defdelegate ", KIND_FUNCTION),
                ("defmodule ", KIND_CLASS),
                ("defprotocol ", KIND_CLASS),
            ] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '?' || *c == '!').collect();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                        let key = if existing_keys.insert(nm.clone()) {
                            nm.clone()
                        } else {
                            let k = format!("{nm}@{ln32}");
                            existing_keys.insert(k.clone());
                            k
                        };
                        self.facts.symbols.push(Symbol {
                            key, name: nm, owner: String::new(), kind,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
            }
        }

        // 3. Elixir call scanner + keyword-arg `k` tokens + per-line token precompute
        let n_syms = self.facts.symbols.len();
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
            let code = strip_ex_comment(raw_line);
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();

            let mut pdelta = 0i32;
            for &b in code.as_bytes() {
                if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
            }
            per_line_pdelta[ln] = pdelta;

            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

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
                    toks.push("0".to_string());
                    j += 1;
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
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'[' {
                        let mut k2 = kf + 1;
                        while k2 < cb.len() && cb[k2] != b']' { k2 += 1; }
                        if k2 < cb.len() && cb[k2] == b']' {
                            kf = k2 + 1;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                        }
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(raw_id, "if" | "case" | "cond" | "with" | "for" | "fn" | "receive" | "try") {
                            let mut cands: Vec<String> = vec![raw_id.to_string()];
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
                        }
                        let recv = if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    } else if j < cb.len() && cb[j] == b':' && (j + 1 >= cb.len() || cb[j + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, raw_id);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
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
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        // 4. Elixir a/x event pass (map/tuple/list destructuring + `=` line continuation)
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "case" | "cond" | "with" | "for" | "fn" | "try")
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
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            let starts_rhs = code.ends_with('=');
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if pdepth > 0 || starts_rhs { 200 } else { 10 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 && !(starts_rhs && cur <= ln + 3) { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
