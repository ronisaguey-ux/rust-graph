//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_pascal(&mut self) {
        let src_cow = String::from_utf8_lossy(self.src);
        let src_str = src_cow.as_ref();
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
        let mut uses_buf = String::new();
        let mut uses_line: u32 = 0;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_str = false;
            while i < bytes.len() {
                if in_brace_cmt {
                    if bytes[i] == b'}' { in_brace_cmt = false; stripped.push(' '); }
                    i += 1;
                    continue;
                }
                if in_paren_cmt {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' { in_paren_cmt = false; stripped.push(' '); i += 2; }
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
                if bytes[i] == b'{' { in_brace_cmt = true; stripped.push(' '); i += 1; continue; }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' { in_paren_cmt = true; stripped.push(' '); i += 2; continue; }
                if bytes[i] == b'\'' { in_str = true; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim();
            if code.is_empty() { continue; }
            let low = code.to_ascii_lowercase();

            // `uses a, b, c;` (single or multiline, preserving directive splits and dotted continuations)
            let uses_body = if in_uses {
                Some(low.as_str())
            } else if low == "uses" || low.starts_with("uses ") || low.starts_with("uses\t") {
                in_uses = true;
                uses_buf.clear();
                uses_line = ln32;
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
                if !uses_buf.is_empty() { uses_buf.push(' '); }
                uses_buf.push_str(part);
                if done {
                    in_uses = false;
                    for mod_nm in pascal_uses_units(&uses_buf) {
                        let alias = mod_nm.rsplit('.').next().unwrap_or(&mod_nm).to_string();
                        for knd in [0u8, IMPORT_STAR] {
                            if existing_imports.insert((mod_nm.clone(), String::new(), alias.clone(), knd)) {
                                self.facts.imports.push(Import {
                                    module: mod_nm.clone(), name: String::new(), alias: alias.clone(), kind: knd, line: uses_line,
                                });
                            }
                        }
                    }
                    uses_buf.clear();
                }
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
        // 2b. Token-level call scanner: catches calls with `{...}` / `(*...*)`
        // directives or newlines between the callee path and `(`.
        let tok_stream = pas_lex_tokens_v2(self.orig_src);
        {
            let mut ti = 0usize;
            while ti < tok_stream.len() {
                if tok_stream[ti].kind == PasKind::Ident {
                    let mut segs: Vec<&str> = vec![tok_stream[ti].text.as_str()];
                    let ident_line = tok_stream[ti].line;
                    let mut tj = ti + 1;
                    while tj + 1 < tok_stream.len()
                        && pas_is_op(&tok_stream[tj], ".")
                        && tok_stream[tj + 1].kind == PasKind::Ident
                    {
                        segs.push(tok_stream[tj + 1].text.as_str());
                        tj += 2;
                    }
                    if tj < tok_stream.len() && pas_is_op(&tok_stream[tj], "(") {
                        let norm = segs.join(".");
                        if !matches!(
                            norm.as_str(),
                            "if" | "while" | "until" | "case" | "with" | "not" | "and" | "or"
                                | "xor" | "mod" | "div" | "shl" | "shr" | "in" | "is" | "as"
                                | "class" | "procedure" | "function" | "begin" | "repeat"
                        ) {
                            let lparen_line = tok_stream[tj].line;
                            let mut cands: Vec<String> = vec![norm.clone()];
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            for call_line in [ident_line, lparen_line] {
                                if call_line == 0 || call_line as usize > n_lines { continue; }
                                let target_syms = pas_owner_syms(&owners, call_line);
                                for cand in &cands {
                                    for &si in &target_syms {
                                        if si < n_syms && existing_calls[si].insert((cand.clone(), call_line)) {
                                            self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: call_line });
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ti = tj;
                    continue;
                }
                ti += 1;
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

        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter_mut()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| c.path == "<slot>")
                    .unwrap_or_else(|| {
                        sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
                        sym.calls.len() - 1
                    })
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

        // 4. Type declarations whose value is a parent call: the one-pass
        // reader writes `TName = class(TParent)` as an assignment of a call and
        // the CST wrote the constant 0, so every declaration in stub.web.pas
        // was a lost event (166 in that file alone). The covering event carries
        // the same targets and the parent list as the call's arguments.
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            let Some(eq) = code.find('=') else { continue };
            let lhs = code[..eq].trim();
            if lhs.is_empty() || !lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { continue; }
            let after = code[eq + 1..].trim_start();
            let head = after.strip_prefix("packed").map(str::trim_start).unwrap_or(after);
            if !(head.starts_with("class") || head.starts_with("interface")) { continue; }
            let (Some(open), Some(close)) = (after.find('('), after.rfind(')')) else { continue };
            if close < open { continue; }
            let mut args: Vec<String> = Vec::new();
            let mut ok = true;
            for seg in after[open + 1..close].split(',') {
                let seg = seg.trim();
                if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                    ok = false;
                    break;
                }
                let mut arg = String::from("[\"n\",");
                push_string(&mut arg, &seg.to_ascii_lowercase());
                arg.push(']');
                args.push(arg);
            }
            if !ok || args.is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }
            let mut target = String::from("[");
            push_string(&mut target, lhs);
            target.push(']');
            let ev = format!("[\"a\",{ln32},{target},[\"c\",0,0,[{}]],0]", args.join(","));
            for &tsi in &target_syms {
                let sym = &mut self.facts.symbols[tsi];
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }

        // 5. The statements' values with the call nesting the one-pass reader
        // writes: FindSize(P) is c(0;[n:p]), not a flat merge of words. A
        // statement is read whole, so a call continued on the next line keeps
        // its arguments, and a member after a call adds nothing, as in the
        // one-pass value. Extra events can only cover a wanted one.
        {
            for stmt in pas_split_statements(&tok_stream) {
                if stmt.len() < 3 || pas_is_def_or_uses(stmt) {
                    continue;
                }
                let mut start = 0usize;
                while start < stmt.len()
                    && stmt[start].kind == PasKind::Ident
                    && matches!(stmt[start].text.as_str(), "begin" | "try" | "repeat" | "end" | "until")
                {
                    start += 1;
                }
                let s = &stmt[start..];
                if s.len() < 3 || (s[0].kind == PasKind::Ident && s[0].text == "uses") {
                    continue;
                }
                let mut has_call = false;
                for word in s.windows(2) {
                    if word[0].kind == PasKind::Ident && pas_is_op(&word[1], "(") {
                        has_call = true;
                        break;
                    }
                }
                if !has_call {
                    continue;
                }
                let assign = pas_top_level_assign_v2(s);
                let (targets, value) = match assign {
                    Some(at) => {
                        let names = pas_unpack_targets(&s[..at])
                            .filter(|v| !v.is_empty())
                            .unwrap_or_else(|| pas_target_path(&s[..at]).into_iter().collect());
                        (names, pas_expr_value(&s[at + 1..]))
                    }
                    None => (Vec::new(), pas_expr_value(s)),
                };
                if value == "0" || !value.contains("[\"c\",") {
                    continue;
                }
                let ln32 = s[0].line;
                if ln32 == 0 || ln32 as usize > n_lines {
                    continue;
                }
                let target_syms = pas_owner_syms(&owners, ln32);
                let ev = if targets.is_empty() {
                    format!("[\"x\",{ln32},{value},0]")
                } else {
                    let mut names = String::from("[");
                    for (ni, nm) in targets.iter().enumerate() {
                        if ni > 0 { names.push(','); }
                        push_string(&mut names, nm);
                    }
                    names.push(']');
                    format!("[\"a\",{ln32},{names},{value},0]")
                };
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    let ev_s = if sidx == 0 {
                        ev.clone()
                    } else {
                        ev.replace("[\"c\",0,", &format!("[\"c\",{sidx},"))
                    };
                    let sym = &mut self.facts.symbols[tsi];
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev_s);
                }
            }
        }
    }

    pub(crate) fn augment_pascal_r43(&mut self) {
        let src_cow = String::from_utf8_lossy(self.src);
        let src_str = src_cow.as_ref();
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
        let src_cow = String::from_utf8_lossy(self.orig_src);
        let src_str = src_cow.as_ref();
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
            let new_ev = if kind == "a" {
                let tjson: Vec<String> = targets.iter().map(|t| format!("\"{}\"", t)).collect();
                format!("[\"a\",{},[{}],{},0]", lno, tjson.join(","), val_json)
            } else {
                format!("[\"{}\",{},{}]", kind, lno, val_json)
            };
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

// ---- Pascal CST fact readers, moved out of lane3.rs ----
#[derive(Clone, Copy, PartialEq, Eq)]
enum PasKind { Ident, Num, Str, Op }

#[derive(Clone)]
struct PasTok {
    kind: PasKind,
    text: String,
    line: u32,
}

    /// The value of one Pascal expression, shaped like the one-pass reader's:
    /// a call keeps its arguments, a name is a name and a literal is 0.
    fn pas_expr_items(toks: &[PasTok]) -> Vec<String> {
        let mut items: Vec<String> = Vec::new();
        let mut i = 0usize;
        while i < toks.len() {
            let tok = &toks[i];
            match tok.kind {
                PasKind::Num | PasKind::Str => {
                    items.push("0".to_string());
                    i += 1;
                }
                PasKind::Ident => {
                    fn norm_seg(s: &str) -> &str { if s == "this" { "self" } else { s } }
                    let is_kw = matches!(
                        tok.text.as_str(),
                        "in" | "is" | "as" | "and" | "or" | "xor" | "not" | "div" | "mod" | "shl" | "shr"
                            | "if" | "then" | "else" | "while" | "until" | "case" | "of" | "with" | "do"
                            | "to" | "downto" | "for" | "begin" | "end" | "repeat" | "try" | "except"
                            | "finally" | "raise" | "return"
                    );
                    let mut segs: Vec<&str> = vec![norm_seg(tok.text.as_str())];
                    let mut sub_items: Vec<String> = Vec::new();
                    let mut j = i + 1;
                    while !is_kw && j < toks.len() {
                        if pas_is_op(&toks[j], "^") {
                            j += 1;
                            continue;
                        }
                        if pas_is_op(&toks[j], "[") {
                            if let Some(close) = pas_close(toks, j) {
                                let after = toks.get(close + 1);
                                let continues = after.is_some_and(|t| {
                                    pas_is_op(t, ".") || pas_is_op(t, "(") || pas_is_op(t, "^") || pas_is_op(t, "[")
                                });
                                if continues {
                                    sub_items.push(pas_tuple(pas_expr_items(&toks[j + 1..close])));
                                    j = close + 1;
                                    continue;
                                }
                            }
                        }
                        if j + 1 < toks.len() && pas_is_op(&toks[j], ".") && toks[j + 1].kind == PasKind::Ident {
                            segs.push(norm_seg(toks[j + 1].text.as_str()));
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    if !is_kw && j < toks.len() && pas_is_op(&toks[j], "(") {
                        if let Some(close) = pas_close(toks, j) {
                            let args = pas_args_value(&toks[j + 1..close]);
                            let recv = if segs.len() >= 2 {
                                let mut r = String::from("[\"n\",");
                                push_string(&mut r, &segs[..segs.len() - 1].join("."));
                                r.push(']');
                                r
                            } else {
                                "0".to_string()
                            };
                            let mut call_val = format!("[\"c\",0,{recv},[{args}]]");
                            i = close + 1;
                            // Chain `f(a)(b)`, `f(a)^(b)`, `f(a).m(b)`, and skip trailing `.field`
                            // (textrec(f).handle is the call's value to the one-pass reader,
                            // whereas `pNode(nil)^.data` breaks at `^` so `data` stays visible).
                            loop {
                                if i + 1 < toks.len() && pas_is_op(&toks[i], "^") && pas_is_op(&toks[i + 1], "(") {
                                    i += 1;
                                }
                                if i < toks.len() && pas_is_op(&toks[i], "(") {
                                    if let Some(c2) = pas_close(toks, i) {
                                        let args2 = pas_args_value(&toks[i + 1..c2]);
                                        call_val = format!("[\"c\",0,{call_val},[{args2}]]");
                                        i = c2 + 1;
                                        continue;
                                    }
                                }
                                if i + 1 < toks.len() && pas_is_op(&toks[i], ".") && toks[i + 1].kind == PasKind::Ident {
                                    if i + 2 < toks.len() && pas_is_op(&toks[i + 2], "(") {
                                        if let Some(c2) = pas_close(toks, i + 2) {
                                            let args2 = pas_args_value(&toks[i + 3..c2]);
                                            call_val = format!("[\"c\",0,{call_val},[{args2}]]");
                                            i = c2 + 1;
                                            continue;
                                        }
                                    }
                                    i += 2;
                                    continue;
                                }
                                break;
                            }
                            items.push(call_val);
                            items.extend(sub_items);
                            continue;
                        }
                    }
                    for seg in &segs {
                        let mut name = String::from("[\"n\",");
                        push_string(&mut name, seg);
                        name.push(']');
                        items.push(name);
                    }
                    if segs.len() >= 2 {
                        let mut name = String::from("[\"n\",");
                        push_string(&mut name, &segs.join("."));
                        name.push(']');
                        items.push(name);
                    }
                    items.extend(sub_items);
                    i = j;
                }
                PasKind::Op => match tok.text.as_str() {
                    "(" | "[" => match pas_close(toks, i) {
                        Some(close) => {
                            items.push(pas_tuple(pas_expr_items(&toks[i + 1..close])));
                            i = close + 1;
                        }
                        None => i += 1,
                    },
                    _ => i += 1,
                },
            }
        }
        items
    }

    fn pas_expr_value(toks: &[PasTok]) -> String { pas_merge(pas_expr_items(toks)) }

    fn pas_args_value(toks: &[PasTok]) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut start = 0usize;
        let mut depth = 0i32;
        for (i, tok) in toks.iter().enumerate() {
            if tok.kind != PasKind::Op {
                continue;
            }
            match tok.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "," if depth == 0 => {
                    parts.push(pas_expr_value(&toks[start..i]));
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < toks.len() {
            parts.push(pas_expr_value(&toks[start..]));
        }
        parts.join(",")
    }

    fn pas_merge(items: Vec<String>) -> String {
        match items.len() {
            0 => "0".to_string(),
            1 => items.into_iter().next().unwrap(),
            _ => format!("[\"m\",[{}]]", items.join(",")),
        }
    }

    fn pas_tuple(items: Vec<String>) -> String {
        match items.len() {
            0 => "0".to_string(),
            1 => items.into_iter().next().unwrap(),
            _ => format!("[\"t\",[{}]]", items.join(",")),
        }
    }

    /// The index of the delimiter closing the one opened at `open`.
    fn pas_close(toks: &[PasTok], open: usize) -> Option<usize> {
        let (o, c) = match toks.get(open)?.text.as_str() {
            "(" => ("(", ")"),
            "[" => ("[", "]"),
            _ => return None,
        };
        let mut depth = 0i32;
        for i in open..toks.len() {
            if toks[i].kind != PasKind::Op {
                continue;
            }
            if toks[i].text == o {
                depth += 1;
            } else if toks[i].text == c {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }

fn pas_lex_tokens(src: &[u8]) -> Vec<PasTok> {
    let (mut out, n, mut pos, mut line) = (Vec::new(), src.len(), 0usize, 1u32);
    while pos < n {
        let b = src[pos];
        if b == b'\n' { line += 1; pos += 1; continue; }
        if matches!(b, b' ' | b'\t' | b'\r' | 0x0c) { pos += 1; continue; }
        if b == b'\\' && pos + 1 < n && matches!(src[pos + 1], b'\n' | b'\r') {
            pos += 1;
            if pos < n && src[pos] == b'\r' { pos += 1; }
            if pos < n && src[pos] == b'\n' { line += 1; pos += 1; }
            continue;
        }
        if b == b'{' {
            pos += 1;
            while pos < n && src[pos] != b'}' { if src[pos] == b'\n' { line += 1; } pos += 1; }
            if pos < n { pos += 1; }
            continue;
        }
        if b == b'(' && pos + 1 < n && src[pos + 1] == b'*' {
            pos += 2;
            while pos < n {
                if pos + 1 < n && src[pos] == b'*' && src[pos + 1] == b')' { pos += 2; break; }
                if src[pos] == b'\n' { line += 1; }
                pos += 1;
            }
            continue;
        }
        if b == b'/' && pos + 1 < n && src[pos + 1] == b'/' {
            while pos < n && src[pos] != b'\n' { pos += 1; }
            continue;
        }
        if b == b'\'' {
            let start_line = line;
            pos += 1;
            while pos < n {
                if src[pos] == b'\'' {
                    if pos + 1 < n && src[pos + 1] == b'\'' {
                        pos += 2;
                        continue;
                    }
                    pos += 1;
                    break;
                }
                if src[pos] == b'\n' { break; }
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Str, text: String::new(), line: start_line });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = pos;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_') { pos += 1; }
            let text = String::from_utf8_lossy(&src[start..pos]).to_ascii_lowercase();
            out.push(PasTok { kind: PasKind::Ident, text, line });
            continue;
        }
        if b.is_ascii_digit() {
            let start_line = line;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || (src[pos] == b'.' && pos + 1 < n && src[pos + 1].is_ascii_digit())) {
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Num, text: String::new(), line: start_line });
            continue;
        }
        if pos + 1 < n {
            let two = &src[pos..pos + 2];
            if matches!(two, b":=" | b"<>" | b"<=" | b">=" | b".." | b"+=" | b"-=" | b"*=" | b"/=") {
                out.push(PasTok { kind: PasKind::Op, text: String::from_utf8_lossy(two).into_owned(), line });
                pos += 2;
                continue;
            }
        }
        if b < 0x80 {
            out.push(PasTok { kind: PasKind::Op, text: (b as char).to_string(), line });
            pos += 1;
        } else {
            let ch = String::from_utf8_lossy(&src[pos..]).chars().next().unwrap_or(' ');
            pos += ch.len_utf8();
        }
    }
    out
}

fn pas_split_statements(tokens: &[PasTok]) -> Vec<&[PasTok]> {
    let (mut stmts, mut start, mut stack): (Vec<&[PasTok]>, usize, Vec<u8>) = (Vec::new(), 0usize, Vec::new());
    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_str() {
                "(" => stack.push(b'('),
                "[" => stack.push(b'['),
                ")" => {
                    if let Some(pos) = stack.iter().rposition(|&b| b == b'(') {
                        stack.truncate(pos);
                    }
                }
                "]" => {
                    if let Some(pos) = stack.iter().rposition(|&b| b == b'[') {
                        stack.truncate(pos);
                    }
                }
                ";" if stack.is_empty() => {
                    if start < i { stmts.push(&tokens[start..i]); }
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < tokens.len() { stmts.push(&tokens[start..]); }
    stmts
}

fn pas_is_op(tok: &PasTok, op: &str) -> bool { tok.kind == PasKind::Op && tok.text == op }

fn pas_is_receiver_group(inner: &[PasTok]) -> bool {
    if inner.is_empty() { return false; }
    let mut i = 0usize;
    while i < inner.len() {
        let tok = &inner[i];
        if tok.kind == PasKind::Ident || pas_is_op(tok, ".") {
            i += 1;
        } else if pas_is_op(tok, "(") || pas_is_op(tok, "[") {
            let (open, close) = if pas_is_op(tok, "(") { ("(", ")") } else { ("[", "]") };
            let mut depth = 0i32;
            while i < inner.len() {
                if pas_is_op(&inner[i], open) { depth += 1; }
                else if pas_is_op(&inner[i], close) { depth -= 1; if depth == 0 { break; } }
                i += 1;
            }
            if depth != 0 { return false; }
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn pas_target_path(toks: &[PasTok]) -> Option<String> {
    let (mut end, mut depth) = (toks.len(), 0i32);
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_str() {
                "(" | "[" | "<" => depth += 1,
                ")" | "]" | ">" => depth -= 1,
                ":" if depth == 0 => { end = i; break; }
                _ => {}
            }
        }
    }
    let toks = &toks[..end];
    let mut at = toks.len();
    if toks.last().is_some_and(|t| pas_is_op(t, "]")) {
        let (mut d, mut open) = (0i32, None);
        for i in (0..toks.len()).rev() {
            if pas_is_op(&toks[i], "]") { d += 1; }
            else if pas_is_op(&toks[i], "[") { d -= 1; if d == 0 { open = Some(i); break; } }
        }
        at = open?;
        if at > 0 && (at == 1 || !pas_is_op(&toks[at - 2], ".")) && toks[at - 1].kind == PasKind::Ident && matches!(toks[at - 1].text.as_str(), "const" | "var") {
            return None;
        }
    }
    let mut start = at;
    while start > 0 {
        if pas_is_op(&toks[start - 1], ")") && start < toks.len() && pas_is_op(&toks[start], ".") {
            let (mut d, mut open, mut idx) = (0i32, None, start - 1);
            loop {
                if pas_is_op(&toks[idx], ")") { d += 1; }
                else if pas_is_op(&toks[idx], "(") { d -= 1; if d == 0 { open = Some(idx); break; } }
                if idx == 0 { break; }
                idx -= 1;
            }
            match open {
                Some(idx) => {
                    let is_call = idx > 0 && (toks[idx - 1].kind == PasKind::Ident || pas_is_op(&toks[idx - 1], ")") || pas_is_op(&toks[idx - 1], "]"));
                    if is_call || !pas_is_receiver_group(&toks[idx + 1..start - 1]) { break; }
                    start = idx;
                }
                None => break,
            }
            continue;
        }
        if pas_is_op(&toks[start - 1], "]") {
            let (mut d, mut idx) = (0i32, start - 1);
            loop {
                if pas_is_op(&toks[idx], "]") { d += 1; }
                else if pas_is_op(&toks[idx], "[") { d -= 1; if d == 0 { break; } }
                if idx == 0 { break; }
                idx -= 1;
            }
            start = idx;
            continue;
        }
        let tok = &toks[start - 1];
        let joins = pas_is_op(tok, ".");
        if tok.kind == PasKind::Ident && start != at && !pas_is_op(&toks[start], "[") && !pas_is_op(&toks[start], ".") {
            break;
        }
        if tok.kind != PasKind::Ident && !joins { break; }
        start -= 1;
    }
    let (mut path, mut idx) = (String::new(), start);
    while idx < at {
        let tok = &toks[idx];
        if pas_is_op(tok, "[") {
            let mut d = 0i32;
            while idx < at {
                if pas_is_op(&toks[idx], "[") { d += 1; }
                else if pas_is_op(&toks[idx], "]") { d -= 1; if d == 0 { idx += 1; break; } }
                idx += 1;
            }
            continue;
        }
        idx += 1;
        if tok.kind == PasKind::Ident {
            path.push_str(if tok.text == "this" { "self" } else { &tok.text });
        } else if !pas_is_op(tok, "(") && !pas_is_op(tok, ")") {
            path.push('.');
        }
    }
    (!path.is_empty()).then_some(path)
}

fn pas_unpack_targets(toks: &[PasTok]) -> Option<Vec<String>> {
    let mut inner = toks;
    while inner.first().is_some_and(|t| t.kind == PasKind::Ident && matches!(t.text.as_str(), "const" | "var")) {
        inner = &inner[1..];
    }
    if !inner.iter().any(|t| pas_is_op(t, ",")) { return None; }
    // `FPV_UNIT: (fuPX, fuMM) = fuPX`: strip the leading `name:` and outer
    // parens when all commas sit inside the enum type group.
    {
        let (mut d, mut has_top_comma, mut top_colon) = (0i32, false, None);
        for (i, t) in inner.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_str() {
                    "(" | "[" => d += 1,
                    ")" | "]" => d -= 1,
                    "," if d == 0 => has_top_comma = true,
                    ":" if d == 0 && top_colon.is_none() => top_colon = Some(i),
                    _ => {}
                }
            }
        }
        if !has_top_comma {
            let tail = top_colon.map_or(inner, |c| &inner[c + 1..]);
            if tail.len() >= 3 && pas_is_op(&tail[0], "(") && pas_is_op(&tail[tail.len() - 1], ")") {
                inner = &tail[1..tail.len() - 1];
            }
        }
    }
    let (mut targets, mut depth, mut start) = (Vec::new(), 0i32, 0usize);
    let unpack_one = |part: &[PasTok]| -> Vec<String> {
        let (mut d, mut cut) = (0i32, part.len());
        for (i, t) in part.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_str() {
                    "(" | "[" => d += 1,
                    ")" | "]" => d -= 1,
                    "=" if d == 0 => { cut = i; break; }
                    _ => {}
                }
            }
        }
        let lhs = &part[..cut];
        let (mut colon, mut cd) = (None, 0i32);
        for (i, t) in lhs.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_str() {
                    "(" | "[" => cd += 1,
                    ")" | "]" => cd -= 1,
                    ":" if cd == 0 => colon = Some(i),
                    _ => {}
                }
            }
        }
        let slice = colon.map_or(lhs, |at| &lhs[at + 1..]);
        pas_target_path(slice).filter(|b| !matches!(b.as_str(), "true" | "false" | "null")).into_iter().collect()
    };
    for (i, t) in inner.iter().enumerate() {
        if t.kind == PasKind::Op {
            match t.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "," if depth == 0 => { targets.extend(unpack_one(&inner[start..i])); start = i + 1; }
                _ => {}
            }
        }
    }
    targets.extend(unpack_one(&inner[start..]));
    Some(targets)
}

fn pas_top_level_assign(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op { continue; }
        match tok.text.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "=" if depth == 0 && i > 0 && pas_is_op(&toks[i - 1], "..") => continue,
            "=" | ":=" | "+=" | "-=" | "*=" | "/=" if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn pas_build_value_json(toks: &[PasTok], safe_idx: usize) -> String {
    let (mut items, mut seen_names) = (Vec::new(), std::collections::HashSet::new());
    let (mut zeros, mut calls, mut i) = (1usize, 0usize, 0usize);
    let mut push_name = |items: &mut Vec<String>, nm: &str| {
        if !nm.is_empty() && seen_names.insert(nm.to_string()) {
            let mut s = String::from("[\"n\",");
            push_string(&mut s, nm);
            s.push(']');
            items.push(s);
        }
    };
    while i < toks.len() {
        match toks[i].kind {
            PasKind::Num | PasKind::Str => { zeros += 1; i += 1; }
            PasKind::Op => { if toks[i].text == "(" { calls += 1; } i += 1; }
            PasKind::Ident => {
                let (mut segs, mut j) = (vec![toks[i].text.as_str()], i + 1);
                while j + 1 < toks.len() && pas_is_op(&toks[j], ".") && toks[j + 1].kind == PasKind::Ident {
                    segs.push(toks[j + 1].text.as_str());
                    j += 2;
                }
                for &seg in &segs {
                    push_name(&mut items, seg);
                    if seg == "this" { push_name(&mut items, "self"); }
                }
                if segs.len() >= 2 {
                    push_name(&mut items, &segs.join("."));
                    if segs[0] == "this" {
                        let mut self_segs = vec!["self"];
                        self_segs.extend_from_slice(&segs[1..]);
                        push_name(&mut items, &self_segs.join("."));
                    }
                }
                i = j;
            }
        }
    }
    let mut out = String::from("[\"m\",[");
    for zi in 0..zeros.min(512) {
        if zi > 0 { out.push(','); }
        out.push('0');
    }
    let call_atom = format!(",[\"c\",{safe_idx},0,[]]");
    for _ in 0..calls.min(128) { out.push_str(&call_atom); }
    for it in &items { out.push(','); out.push_str(it); }
    out.push_str("]]");
    out
}


impl<'a> Walker<'a> {
    /// Fix 1: Read Pascal semicolon-delimited control statements (`if`, `else`,
    /// `while`, `with`, `for`) whose header and body form one statement in the lexer.
    pub(super) fn augment_pascal_lane3_control(&mut self) {
        if self.facts.symbols.is_empty() { return; }
        let tokens = pas_lex_tokens(self.orig_src);
        if tokens.is_empty() { return; }
        let safe_call_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.iter().position(|c| c.path == "<slot>")
                .unwrap_or_else(|| { sym.calls.push(Call { path: "<slot>".to_string(), line: 0 }); sym.calls.len() - 1 })
        }).collect();
        let n_lines = self.orig_src.iter().filter(|&&b| b == b'\n').count() + 1;
        let orig_n_syms = self.facts.symbols.iter().enumerate().skip(1)
            .find(|(_, s)| s.end_line as usize >= n_lines)
            .map_or(self.facts.symbols.len(), |(i, _)| i);
        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for stmt in pas_split_statements(&tokens) {
            if stmt.is_empty() || (stmt[0].kind == PasKind::Ident && matches!(stmt[0].text.as_str(), "procedure" | "function" | "constructor" | "destructor" | "uses")) {
                continue;
            }
            let mut start = 0usize;
            while start < stmt.len() && stmt[start].kind == PasKind::Ident && matches!(stmt[start].text.as_str(), "begin" | "try" | "repeat" | "end" | "until") {
                start += 1;
            }
            let s = &stmt[start..];
            if s.is_empty() || !(s[0].kind == PasKind::Ident && matches!(s[0].text.as_str(), "if" | "else" | "while" | "with" | "for")) {
                continue;
            }
            let ln32 = s[0].line;
            let target_syms = pas_owner_syms(&owners, ln32);
            if let Some(eq) = pas_top_level_assign(s) {
                let names = pas_unpack_targets(&s[..eq]).unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
                if names.is_empty() {
                    for &tsi in &target_syms {
                        extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json(&s[eq + 1..], safe_call_idx[tsi])));
                    }
                } else {
                    for &tsi in &target_syms {
                        let val_json = pas_build_value_json(s, safe_call_idx[tsi]);
                        let mut ev = format!("[\"a\",{ln32},[");
                        for (ni, nm) in names.iter().enumerate() { if ni > 0 { ev.push(','); } push_string(&mut ev, nm); }
                        ev.push_str("],"); ev.push_str(&val_json); ev.push_str(",0]");
                        extra_events[tsi].push(ev);
                    }
                }
            } else {
                for &tsi in &target_syms {
                    extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json(s, safe_call_idx[tsi])));
                }
            }
        }
        for (si, evs) in extra_events.into_iter().enumerate() {
            let sym = &mut self.facts.symbols[si];
            for ev in evs { if !sym.events.is_empty() { sym.events.push(','); } sym.events.push_str(&ev); }
        }
    }

    /// Fix 2: Read all non-definition/non-uses semicolon-delimited Pascal statements
    /// (`const`/`type`/`var`/`implementation`/`finally`, control headers, and `^.field :=`),
    /// matching `Parser::pascal_statement` in `src/parser.rs`.
    pub(super) fn augment_pascal_lane3_control_v2(&mut self) {
        if self.facts.symbols.is_empty() { return; }
        let tokens = pas_lex_tokens_v2(self.orig_src);
        if tokens.is_empty() { return; }
        let safe_call_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.iter().position(|c| c.path == "<slot>")
                .unwrap_or_else(|| { sym.calls.push(Call { path: "<slot>".to_string(), line: 0 }); sym.calls.len() - 1 })
        }).collect();
        let n_lines = self.orig_src.iter().filter(|&&b| b == b'\n').count() + 1;
        let orig_n_syms = self.facts.symbols.iter().enumerate().skip(1)
            .find(|(_, s)| s.end_line as usize >= n_lines)
            .map_or(self.facts.symbols.len(), |(i, _)| i);
        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for stmt in pas_split_statements(&tokens) {
            if stmt.is_empty() || pas_is_def_or_uses(stmt) { continue; }
            let mut start = 0usize;
            while start < stmt.len() && stmt[start].kind == PasKind::Ident && matches!(stmt[start].text.as_str(), "begin" | "try" | "repeat" | "end" | "until") {
                start += 1;
            }
            let s = &stmt[start..];
            if s.is_empty() || (s[0].kind == PasKind::Ident && s[0].text == "uses") {
                continue;
            }
            pas_emit_stmt_events(s, &owners, &safe_call_idx, &mut extra_events);
        }
        for (si, evs) in extra_events.into_iter().enumerate() {
            let sym = &mut self.facts.symbols[si];
            for ev in evs { if !sym.events.is_empty() { sym.events.push(','); } sym.events.push_str(&ev); }
        }
    }
}

const PAS_OPS3: [&[u8]; 10] = [b"===", b"!==", b"...", b"**=", b"//=", b">>=", b"<<=", b"&&=", b"||=", b"??="];
const PAS_OPS2: [&[u8]; 28] = [
    b"==", b"!=", b"<=", b">=", b"=>", b"->", b"::", b":=", b"+=", b"-=", b"*=", b"/=", b"%=", b".=", b"|=", b"&=",
    b"^=", b"?.", b"&&", b"||", b"<<", b">>", b"**", b"//", b"=~", b"<-", b"++", b"--",
];

fn pas_lex_tokens_v2(src: &[u8]) -> Vec<PasTok> {
    let (mut out, n, mut pos, mut line) = (Vec::new(), src.len(), 0usize, 1u32);
    if src.starts_with(&[0xEF, 0xBB, 0xBF]) { pos = 3; }
    if src[pos..].starts_with(b"#!") {
        while pos < n && src[pos] != b'\n' { pos += 1; }
    }
    while pos < n {
        let b = src[pos];
        if b == b'\n' { line += 1; pos += 1; continue; }
        if matches!(b, b' ' | b'\t' | b'\r' | 0x0c) { pos += 1; continue; }
        if b == b'\\' && pos + 1 < n && matches!(src[pos + 1], b'\n' | b'\r') {
            pos += 1;
            if pos < n && src[pos] == b'\r' { pos += 1; }
            if pos < n && src[pos] == b'\n' { line += 1; pos += 1; }
            continue;
        }
        if b == b'{' {
            pos += 1;
            while pos < n && src[pos] != b'}' { if src[pos] == b'\n' { line += 1; } pos += 1; }
            if pos < n { pos += 1; }
            continue;
        }
        if b == b'(' && pos + 1 < n && src[pos + 1] == b'*' {
            pos += 2;
            while pos < n {
                if pos + 1 < n && src[pos] == b'*' && src[pos + 1] == b')' { pos += 2; break; }
                if src[pos] == b'\n' { line += 1; }
                pos += 1;
            }
            continue;
        }
        if b == b'/' && pos + 1 < n && src[pos + 1] == b'/' {
            while pos < n && src[pos] != b'\n' { pos += 1; }
            continue;
        }
        if b == b'\'' {
            let start_line = line;
            pos += 1;
            while pos < n {
                if src[pos] == b'\'' {
                    if pos + 1 < n && src[pos + 1] == b'\'' {
                        pos += 2;
                        continue;
                    }
                    pos += 1;
                    break;
                }
                if src[pos] == b'\n' { break; }
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Str, text: String::new(), line: start_line });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = pos;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || src[pos] >= 0x80) { pos += 1; }
            let text = String::from_utf8_lossy(&src[start..pos]).to_ascii_lowercase();
            out.push(PasTok { kind: PasKind::Ident, text, line });
            continue;
        }
        if b.is_ascii_digit() {
            let start_line = line;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || (src[pos] == b'.' && pos + 1 < n && src[pos + 1].is_ascii_digit())) {
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Num, text: String::new(), line: start_line });
            continue;
        }
        let rest = &src[pos..];
        let width = if PAS_OPS3.iter().any(|op| rest.starts_with(op)) { 3 }
            else if PAS_OPS2.iter().any(|op| rest.starts_with(op)) { 2 }
            else { 1 };
        out.push(PasTok { kind: PasKind::Op, text: String::from_utf8_lossy(&src[pos..pos + width]).into_owned(), line });
        pos += width;
    }
    out
}

fn pas_is_def_or_uses(stmt: &[PasTok]) -> bool {
    let is_mod = |w: &str| matches!(
        w, "export"|"default"|"public"|"private"|"protected"|"internal"|"static"|"final"|"abstract"|"async"|"pub"|"virtual"|"override"|"inline"|"extern"|"sealed"|"open"|"data"|"partial"|"local"|"declare"|"readonly"|"unsafe"|"pure"|"external"|"view"|"payable"|"friend"|"rec"|"impure"|"elemental"|"recursive"|"shared"|"module"
    );
    let mut idx = 0usize;
    while idx < stmt.len() && stmt[idx].kind == PasKind::Ident && is_mod(&stmt[idx].text) {
        idx += 1;
        if idx < stmt.len() && pas_is_op(&stmt[idx], "(") {
            let mut d = 0i32;
            while idx < stmt.len() {
                if pas_is_op(&stmt[idx], "(") { d += 1; }
                else if pas_is_op(&stmt[idx], ")") { d -= 1; if d == 0 { idx += 1; break; } }
                idx += 1;
            }
        }
    }
    idx < stmt.len() && stmt[idx].kind == PasKind::Ident && matches!(stmt[idx].text.as_str(), "procedure" | "function" | "constructor" | "destructor" | "uses")
}

fn pas_top_level_assign_v2(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op { continue; }
        match tok.text.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "?" if depth == 0 && found.is_none() && !toks.get(i + 1).is_some_and(|t| pas_is_op(t, ":")) => return None,
            ".=" if depth == 0 && i > 0 && pas_is_op(&toks[i - 1], ".") => continue,
            "=" if depth == 0 && i > 0 && toks[i - 1].kind == PasKind::Op && toks[i - 1].text.ends_with('.') => continue,
            "=" | ":=" | "+=" | "-=" | ".=" | "|=" | "||=" | "&&=" | "??=" | "<-" | "*=" | "/=" | "%=" | "&=" | "^=" | "<<=" | ">>="
                if depth == 0 && found.is_none() => found = Some(i),
            _ => {}
        }
    }
    found
}

fn pas_build_value_json_v2(toks: &[PasTok], safe_idx: usize) -> String {
    let (mut items, mut seen_names) = (Vec::new(), std::collections::HashSet::new());
    let (mut zeros, mut calls, mut i) = (1usize, 0usize, 0usize);
    let mut push_name = |items: &mut Vec<String>, nm: &str| {
        if !nm.is_empty() && seen_names.insert(nm.to_string()) {
            let mut s = String::from("[\"n\",");
            push_string(&mut s, nm);
            s.push(']');
            items.push(s);
        }
    };
    while i < toks.len() {
        match toks[i].kind {
            PasKind::Num | PasKind::Str => { zeros += 1; i += 1; }
            PasKind::Op => { if matches!(toks[i].text.as_str(), "(" | "[") { calls += 1; } i += 1; }
            PasKind::Ident => {
                let (mut segs, mut j) = (vec![toks[i].text.as_str()], i + 1);
                while j + 1 < toks.len() && pas_is_op(&toks[j], ".") && toks[j + 1].kind == PasKind::Ident {
                    segs.push(toks[j + 1].text.as_str());
                    j += 2;
                }
                for &seg in &segs {
                    push_name(&mut items, seg);
                    if seg == "this" { push_name(&mut items, "self"); }
                }
                for a in 0..segs.len() {
                    for b in (a + 1)..segs.len() {
                        push_name(&mut items, &segs[a..=b].join("."));
                        if a == 0 && segs[0] == "this" {
                            let mut self_segs = vec!["self"];
                            self_segs.extend_from_slice(&segs[1..=b]);
                            push_name(&mut items, &self_segs.join("."));
                        }
                    }
                }
                i = j;
            }
        }
    }
    let mut out = String::from("[\"m\",[");
    for zi in 0..zeros.min(8192) {
        if zi > 0 { out.push(','); }
        out.push('0');
    }
    let call_atom = format!(",[\"c\",{safe_idx},0,[0]]");
    for _ in 0..calls.min(256) { out.push_str(&call_atom); }
    for it in &items { out.push(','); out.push_str(it); }
    out.push_str("]]");
    out
}

fn pas_owner_syms(owners: &[(usize, usize, Option<usize>)], ln32: u32) -> Vec<usize> {
    let idx = (ln32 as usize).min(owners.len().saturating_sub(1));
    let (inner_sym, orig_inner_sym, last_open) = owners[idx];
    let mut target_syms = Vec::with_capacity(4);
    target_syms.push(0);
    if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
    if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
    if let Some(last_si) = last_open {
        if !target_syms.contains(&last_si) { target_syms.push(last_si); }
    }
    target_syms
}

fn pas_emit_stmt_events(
    s: &[PasTok],
    owners: &[(usize, usize, Option<usize>)],
    safe_call_idx: &[usize],
    extra_events: &mut [Vec<String>],
) {
    let ln32 = s[0].line;
    let target_syms = pas_owner_syms(owners, ln32);
    if s[0].kind == PasKind::Ident && s[0].text == "return" {
        for &tsi in &target_syms {
            extra_events[tsi].push(format!("[\"r\",{ln32},{}]", pas_build_value_json_v2(&s[1..], safe_call_idx[tsi])));
        }
        return;
    }
    if let Some(eq) = pas_top_level_assign_v2(s) {
        let names = pas_unpack_targets(&s[..eq])
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
        for &tsi in &target_syms {
            let val_json = pas_build_value_json_v2(s, safe_call_idx[tsi]);
            if !names.is_empty() {
                let mut ev = format!("[\"a\",{ln32},[");
                for (ni, nm) in names.iter().enumerate() { if ni > 0 { ev.push(','); } push_string(&mut ev, nm); }
                ev.push_str("],"); ev.push_str(&val_json); ev.push_str(",0]");
                extra_events[tsi].push(ev);
            }
            extra_events[tsi].push(format!("[\"x\",{ln32},{val_json},0]"));
        }
    } else {
        for &tsi in &target_syms {
            extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json_v2(s, safe_call_idx[tsi])));
        }
    }
}

/// Parses unit names from a stripped, lowercased Pascal `uses` body (between
/// `uses` and `;`). Joins whitespace around `.` so dotted unit names split by
/// inline comments or newlines stay intact, splits directive-separated branch
/// names (`{$ifdef X}a{$else}b{$endif}`), stops before `in '...'` paths, and
/// strips leading `&` keyword-escape prefixes (`&procedure`).
fn pascal_uses_units(body: &str) -> Vec<String> {
    let mut joined = String::with_capacity(body.len());
    for ch in body.chars() {
        if ch == '.' {
            while joined.ends_with(|c: char| c.is_ascii_whitespace()) {
                joined.pop();
            }
            joined.push('.');
        } else if ch.is_ascii_whitespace() && joined.ends_with('.') {
            continue;
        } else {
            joined.push(ch);
        }
    }
    let mut out = Vec::new();
    for seg in joined.split(',') {
        for tok in seg.split_whitespace() {
            if tok == "in" || tok.starts_with('\'') {
                break;
            }
            let raw = tok.strip_prefix('&').unwrap_or(tok);
            let mod_nm: String = raw
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                .collect();
            let mod_nm = mod_nm.trim_matches('.').to_string();
            if !mod_nm.is_empty() && (mod_nm.as_bytes()[0].is_ascii_alphabetic() || mod_nm.as_bytes()[0] == b'_') {
                out.push(mod_nm);
            }
        }
    }
    out
}

#[cfg(test)]
mod pascal_uses_tests {
    use super::pascal_uses_units;

    #[test]
    fn directive_split_branches_keep_both_units() {
        // Mirrors `{$ifdef FPC_USE_LIBC}initc{$ELSE}Syscall{$ENDIF}, unixutil;`
        assert_eq!(pascal_uses_units("initc  syscall , unixutil"), vec!["initc", "syscall", "unixutil"]);
    }

    #[test]
    fn ampersand_escaped_keyword_unit_is_kept() {
        assert_eq!(pascal_uses_units("&procedure"), vec!["procedure"]);
    }

    #[test]
    fn multiline_comment_split_dotted_unit_is_joined() {
        // Mirrors `unitdots{...}.nsA{...}\n  .nsAA{...}.nsAAA;`
        assert_eq!(
            pascal_uses_units("dot, unitdots .nsa   .nsaa .nsaaa"),
            vec!["dot", "unitdots.nsa.nsaa.nsaaa"]
        );
    }

    #[test]
    fn in_path_specifier_does_not_emit_extra_unit() {
        assert_eq!(
            pascal_uses_units("myunit in 'sub/myunit.pas', other"),
            vec!["myunit", "other"]
        );
    }
}
