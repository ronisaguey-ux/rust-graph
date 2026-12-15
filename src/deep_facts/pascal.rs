//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_pascal(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Missing Pascal `uses ...;` imports (lowercase) + procedure/function symbols
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind))
            .collect();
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

        let mut in_brace_cmt = false;
        let mut in_paren_cmt = false;
        let mut in_uses = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_str = false;
            while i < bytes.len() {
                if in_brace_cmt {
                    if bytes[i] == b'}' { in_brace_cmt = false; }
                    i += 1;
                    continue;
                }
                if in_paren_cmt {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' { in_paren_cmt = false; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if in_str {
                    stripped.push(bytes[i] as char);
                    if bytes[i] == b'\'' { in_str = false; }
                    i += 1;
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if bytes[i] == b'{' { in_brace_cmt = true; i += 1; continue; }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' { in_paren_cmt = true; i += 2; continue; }
                if bytes[i] == b'\'' { in_str = true; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim();
            if code.is_empty() { continue; }
            let low = code.to_ascii_lowercase();

            // `uses a, b, c;` (single or multiline)
            let uses_body = if in_uses {
                Some(low.as_str())
            } else if low == "uses" || low.starts_with("uses ") || low.starts_with("uses\t") {
                in_uses = true;
                Some(low.strip_prefix("uses").unwrap_or("").trim_start())
            } else {
                None
            };
            if let Some(ub) = uses_body {
                let (part, done) = if let Some((before, _)) = ub.split_once(';') {
                    (before, true)
                } else {
                    (ub, false)
                };
                for seg in part.split(',') {
                    let s0 = seg.trim().split_whitespace().next().unwrap_or("");
                    let mod_nm: String = s0.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    let mod_nm = mod_nm.trim_matches('.').to_string();
                    if !mod_nm.is_empty() && is_id_start(mod_nm.as_bytes()[0]) {
                        let alias = mod_nm.rsplit('.').next().unwrap_or(&mod_nm).to_string();
                        for knd in [0u8, IMPORT_STAR] {
                            if existing_imports.insert((mod_nm.clone(), String::new(), alias.clone(), knd)) {
                                self.facts.imports.push(Import {
                                    module: mod_nm.clone(), name: String::new(), alias: alias.clone(), kind: knd, line: ln32,
                                });
                            }
                        }
                    }
                }
                if done { in_uses = false; }
            }

            // Missing `procedure` / `function` / `constructor` / `destructor` symbols
            for kw in ["procedure ", "function ", "constructor ", "destructor "] {
                if let Some(rest) = low.strip_prefix(kw).or_else(|| low.strip_prefix(&format!("class {kw}"))) {
                    let head = rest.trim_start().split(|c: char| matches!(c, '(' | ':' | ';')).next().unwrap_or("").trim();
                    let raw_nm = head.rsplit('.').next().unwrap_or(head);
                    let nm: String = raw_nm.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                        let key = if existing_keys.insert(nm.clone()) {
                            nm.clone()
                        } else {
                            let k = format!("{nm}@{ln32}");
                            existing_keys.insert(k.clone());
                            k
                        };
                        self.facts.symbols.push(Symbol {
                            key, name: nm, owner: String::new(), kind: KIND_FUNCTION,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
            }
        }

        // 2. General lowercase Pascal call scanner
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

        let mut in_bc2 = false;
        let mut in_pc2 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let mut i = 0usize;
            let mut in_s = false;
            while i < bytes.len() {
                if in_bc2 {
                    if bytes[i] == b'}' { in_bc2 = false; }
                    i += 1; continue;
                }
                if in_pc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' { in_pc2 = false; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if in_s {
                    if bytes[i] == b'\'' { in_s = false; }
                    i += 1; continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if bytes[i] == b'{' { in_bc2 = true; i += 1; continue; }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' { in_pc2 = true; i += 2; continue; }
                if bytes[i] == b'\'' { in_s = true; i += 1; continue; }
                if is_id_start(bytes[i]) {
                    let st = i;
                    i += 1;
                    while i < bytes.len() {
                        if is_id_cont(bytes[i]) { i += 1; }
                        else if bytes[i] == b'.' && i + 1 < bytes.len() && is_id_start(bytes[i + 1]) { i += 1; }
                        else { break; }
                    }
                    let mut k = i;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') { k += 1; }
                    if k < bytes.len() && bytes[k] == b'(' {
                        let norm = raw_line[st..i].to_ascii_lowercase();
                        if !matches!(norm.as_str(), "if"|"while"|"until"|"case"|"with"|"not"|"and"|"or"|"xor"|"mod"|"in"|"is"|"as") {
                            let mut cands: Vec<String> = vec![norm.clone()];
                            let segs: Vec<&str> = norm.split('.').collect();
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }
        }

        // 3. General lowercase Pascal a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut in_bc3 = false;
        let mut in_pc3 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_s = false;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_bc3 {
                    if bytes[i] == b'}' { in_bc3 = false; }
                    i += 1; continue;
                }
                if in_pc3 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' { in_pc3 = false; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if in_s {
                    stripped.push(bytes[i] as char);
                    if bytes[i] == b'\'' { in_s = false; }
                    i += 1; continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if bytes[i] == b'{' { in_bc3 = true; i += 1; continue; }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' { in_pc3 = true; i += 2; continue; }
                let b = bytes[i];
                if b == b'\'' { in_s = true; }
                else if b == b'(' || b == b'[' { pdelta += 1; }
                else if b == b')' || b == b']' { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim().to_ascii_lowercase();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();
            per_line_pdelta[ln] = pdelta;

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() || (cb[j] == b'$' && j + 1 < cb.len() && cb[j + 1].is_ascii_hexdigit()) {
                    j += 1;
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' {
                    j += 1;
                    while j < cb.len() && cb[j] != b'\'' { j += 1; }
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
                    let norm = &code[st..j];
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
