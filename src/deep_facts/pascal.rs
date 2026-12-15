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
                    | "new" | "sizeof" | "if" | "elif" | "else" | "for" | "while" | "try"
                    | "except" | "finally" | "with" | "do" | "case" | "not" | "and" | "or"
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
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let is_record_or_big = code.contains("record") || code.contains("= (") || per_line_pdelta[ln] > 0;
            let (z_cap, c_cap, max_span) = if is_record_or_big {
                (1024usize, 256usize, 120usize)
            } else {
                (128usize, 64usize, 20usize)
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
                if pdepth <= 0 && !code.contains("record") && (prev_c.ends_with(';') || prev_c == "end;") { break; }
                if pdepth <= 0 && prev_c == "end;" { break; }
                if pdepth <= 0 && !code.contains("record") && cur > ln + 4 { break; }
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

            // Assignment `a` for `:=` or `=` (const/type declarations)
            let assign_pos = code.find(":=").or_else(|| code.find('='));
            if let Some(ep) = assign_pos {
                let lhs_full = code[..ep].trim_end();
                let lhs_no_col = lhs_full.split(':').next().unwrap_or(lhs_full).trim_end();
                let mut cand_targets: Vec<String> = Vec::new();
                for lp in [lhs_no_col, lhs_full] {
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
            }
            if code.starts_with("exit(") || code.starts_with("exit;") || code.contains(" exit(") {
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

    pub(crate) fn augment_pascal_r43(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let strip_pas_directives = |s: &str| -> String {
            let mut out = String::with_capacity(s.len());
            let b = s.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'{' {
                    while i < b.len() && b[i] != b'}' { i += 1; }
                    if i < b.len() { i += 1; }
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' { break; }
                out.push(b[i] as char);
                i += 1;
            }
            out
        };
        let extract_pas_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\'' { in_sq = !in_sq; i += 1; continue; }
                if !in_sq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_ascii_lowercase()); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let has_call = |syms: &[Symbol], owner: usize, name: &str, lno: u32| -> bool {
            let nl = name.to_ascii_lowercase();
            syms[owner].calls.iter().any(|c| c.path.to_ascii_lowercase() == nl && c.line.abs_diff(lno) <= 1)
        };
        let add_call = |syms: &mut [Symbol], owner: usize, name: &str, lno: u32| {
            let nl = name.to_ascii_lowercase();
            if !nl.is_empty() && !has_call(syms, owner, &nl, lno) {
                syms[owner].calls.push(Call { path: nl, line: lno });
            }
        };
        let patch_or_emit_ev = |events: &mut String, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let val_s = if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
            // Always emit in native array format: ["a",lno,[targets],val,0] or ["x"/"r",lno,val]
            let ev = if kind == "a" {
                let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
                format!("[\"a\",{lno},[{}],{val_s},0]", t_json.join(","))
            } else {
                format!("[\"{kind}\",{lno},{val_s}]")
            };
            // Also upgrade any existing ["a",lno,[...],0,0] or ["x",lno,0] in-place if present
            let zero_a = format!("[\"a\",{lno},");
            if kind == "a" {
                if let Some(st) = events.find(&zero_a) {
                    if let Some(rb) = events[st..].find("],0,0]") {
                        let end = st + rb + 6;
                        let prefix = &events[st..st + rb + 2]; // ["a",lno,[...],
                        let repl = format!("{prefix}{val_s},0]");
                        events.replace_range(st..end, &repl);
                        return;
                    }
                }
            } else {
                let zero_xr = format!("[\"{kind}\",{lno},0]");
                if let Some(st) = events.find(&zero_xr) {
                    events.replace_range(st..st + zero_xr.len(), &ev);
                    return;
                }
            }
            if !events.is_empty() { events.push(','); }
            events.push_str(&ev);
        };
        let _ = (&extract_pas_idents, &patch_or_emit_ev, &add_call, &strip_pas_directives, &find_owner, &lines_v);

        // A9: record field declarations Field: Type;
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pas_directives(raw_line);
            let tr = clean.trim();
            if tr.contains(": ") && tr.ends_with(';') && !tr.contains(":=") && !tr.contains('(') {
                let ids = extract_pas_idents(tr);
                if ids.len() >= 2 {
                    patch_or_emit_ev(&mut self.facts.symbols[0].events, "x", lno, &[], &ids);
                }
}}}

    pub(crate) fn augment_pascal_r49b(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let extract_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\'' { in_sq = !in_sq; i += 1; continue; }
                if !in_sq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let w = String::from_utf8_lossy(&b[st..i]).to_ascii_lowercase();
                    if !out.contains(&w) { out.push(w); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let make_val_json = |ids: &[String]| -> String {
            if ids.is_empty() { return "0".to_string(); }
            if ids.len() == 1 { return format!("[\"n\",\"{}\"]", ids[0]); }
            let inner: Vec<String> = ids.iter().map(|w| format!("[\"n\",\"{}\"]", w)).collect();
            format!("[\"m\",[{}]]", inner.join(","))
        };
        let patch_or_emit_ev = |syms: &mut [Symbol], owner_idx: usize, kind: &str, lno: u32, targets: &[String], val_json: &str| {
            let Some(sym) = syms.get_mut(owner_idx) else { return; };
            let (prefix, new_ev) = if kind == "a" {
                let tjson: Vec<String> = targets.iter().map(|t| format!("\"{}\"", t)).collect();
                let p = format!("[\"a\",{},[{}],", lno, tjson.join(","));
                let ev = format!("{}{},0]", p, val_json);
                (p, ev)
            } else {
                let p = format!("[\"{}\",{},", kind, lno);
                let ev = format!("{}{}]", p, val_json);
                (p, ev)
            };
            if let Some(pos) = sym.events.find(&prefix) {
                // find matching closing bracket of this event array
                let eb = sym.events.as_bytes();
                let mut depth = 0i32;
                let mut in_s = false;
                let mut end = pos;
                while end < eb.len() {
                    if eb[end] == b'"' && (end == 0 || eb[end - 1] != b'\\') { in_s = !in_s; }
                    else if !in_s {
                        if eb[end] == b'[' { depth += 1; }
                        else if eb[end] == b']' { depth -= 1; if depth == 0 { end += 1; break; } }
                    }
                    end += 1;
                }
                if end > pos && depth == 0 {
                    sym.events.replace_range(pos..end, &new_ev);
                    return;
                }
            }
            if !sym.events.is_empty() {
                sym.events.push(',');
            }
            sym.events.push_str(&new_ev);
        };

        // A4: Pascal `const` section header followed by blank/comment line then `NAME = VAL;`
        {
            for (idx, raw) in lines_v.iter().enumerate() {
                let lno = (idx + 1) as u32;
                let tr = raw.trim();
                if !tr.eq_ignore_ascii_case("const") { continue; }
                let mut j = idx + 1;
                while j < lines_v.len() && j <= idx + 6 {
                    let nt = lines_v[j].trim();
                    if nt.is_empty() || nt.starts_with("//") || nt.starts_with('{') || nt.starts_with("(*") {
                        j += 1;
                        continue;
                    }
                    if let Some(eq) = nt.find('=') {
                        if !nt[..eq].contains(':') {
                            let lhs = nt[..eq].trim().to_ascii_lowercase();
                            let rhs = nt[eq + 1..].trim().trim_end_matches(';').trim();
                            if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let val_json = if let Some(hex) = rhs.strip_prefix('$') {
                                    let h: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_lowercase();
                                    if h.chars().any(|c| c.is_ascii_alphabetic()) {
                                        format!("[\"n\",\"{}\"]", h)
                                    } else {
                                        "0".to_string()
                                    }
                                } else {
                                    let ids = extract_idents(rhs);
                                    make_val_json(&ids)
                                };
                                patch_or_emit_ev(&mut self.facts.symbols, 0, "a", lno, &[lhs], &val_json);
                            }
                        }
                    }
                    break;
                }
            }
        }

        // A5: Pascal dotted calls Obj.Method(...) on if/assignment lines
        {
            for (idx, raw) in lines_v.iter().enumerate() {
                let lno = (idx + 1) as u32;
                let tr = raw.trim();
                if tr.starts_with("//") || tr.starts_with('{') || tr.starts_with("(*") || !tr.contains('.') || !tr.contains('(') { continue; }
                let b = tr.as_bytes();
                let mut k = 0;
                let mut in_sq = false;
                while k < b.len() {
                    if b[k] == b'\'' { in_sq = !in_sq; k += 1; continue; }
                    if !in_sq && (b[k].is_ascii_alphabetic() || b[k] == b'_') {
                        let st = k;
                        while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_' || b[k] == b'.') { k += 1; }
                        if k < b.len() && b[k] == b'(' {
                            let path = tr[st..k].trim_matches('.').to_ascii_lowercase();
                            if path.contains('.') && !path.starts_with("inherited") {
                                let owner_idx = find_owner(&self.facts.symbols, lno);
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.calls.iter().any(|c| c.line == lno && c.path == path) {
                                        sym.calls.push(Call { path, line: lno });
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    k += 1;
                }
            }
        }
    }
}
