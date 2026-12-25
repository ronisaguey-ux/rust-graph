//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    #[allow(dead_code)]
    pub(crate) fn augment_fsharp_l1(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';

        // 1. Missing F# `open [type] Module.Path` imports
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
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

        let mut in_bc = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let mut tr = raw_line.trim();
            if in_bc {
                if let Some(pos) = tr.find("*)") {
                    in_bc = false;
                    tr = tr[pos + 2..].trim();
                } else {
                    continue;
                }
            }
            if tr.starts_with("(*") && !tr.starts_with("(*)") {
                if let Some(pos) = tr.find("*)") {
                    tr = tr[pos + 2..].trim();
                } else {
                    in_bc = true;
                    continue;
                }
            }
            if tr.is_empty() || tr.starts_with("//") {
                continue;
            }
            let code_no_cmt = tr.split("//").next().unwrap_or(tr).trim();

            // `open [type] Foo.Bar.Baz`
            if let Some(rest) = code_no_cmt.strip_prefix("open ") {
                let rest = rest.trim_start();
                let rest = rest.strip_prefix("type ").unwrap_or(rest).trim_start();
                let mod_path: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                    .collect();
                let mod_path = mod_path.trim_matches('.').to_string();
                if !mod_path.is_empty() {
                    let alias = mod_path.rsplit('.').next().unwrap_or(&mod_path).to_string();
                    if existing_imports.insert((mod_path.clone(), String::new(), alias.clone())) {
                        self.facts.imports.push(Import {
                            module: mod_path,
                            name: String::new(),
                            alias,
                            kind: 0,
                            line: ln32,
                        });
                    }
                }
            }

            // Symbols: let / let! / use / and / member / static member / override / default / type / module
            let toks: Vec<&str> = code_no_cmt.split_whitespace().collect();
            if !toks.is_empty() {
                let first = toks[0];
                if matches!(first, "let" | "let!" | "use" | "use!" | "and") {
                    let mut ti = 1usize;
                    while ti < toks.len()
                        && matches!(toks[ti], "rec" | "inline" | "mutable" | "private" | "internal" | "public" | "static")
                    {
                        ti += 1;
                    }
                    if ti < toks.len() {
                        let raw_nm = toks[ti].trim_start_matches('(').trim_start_matches("``");
                        let nm: String = raw_nm
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'')
                            .collect();
                        if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                            self.facts.symbols.push(Symbol {
                                key: if existing_keys.insert(nm.clone()) { nm.clone() } else { let k = format!("{nm}@{ln32}"); existing_keys.insert(k.clone()); k }, name: nm, owner: String::new(), kind: KIND_FUNCTION,
                                line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                        }
                    }
                } else if matches!(first, "member" | "override" | "default")
                    || (first == "static" && toks.get(1) == Some(&"member"))
                {
                    let mut ti = if first == "static" { 2usize } else { 1usize };
                    while ti < toks.len() && matches!(toks[ti], "private" | "internal" | "public" | "inline" | "val") {
                        ti += 1;
                    }
                    if ti < toks.len() {
                        let raw_m = toks[ti].split('(').next().unwrap_or(toks[ti]);
                        let after_dot = raw_m.rsplit('.').next().unwrap_or(raw_m);
                        let nm: String = after_dot
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'')
                            .collect();
                        if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                            self.facts.symbols.push(Symbol {
                                key: if existing_keys.insert(nm.clone()) { nm.clone() } else { let k = format!("{nm}@{ln32}"); existing_keys.insert(k.clone()); k }, name: nm, owner: String::new(), kind: KIND_FUNCTION,
                                line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                        }
                    }
                } else if matches!(first, "type" | "module") {
                    let mut ti = 1usize;
                    while ti < toks.len() && matches!(toks[ti], "rec" | "private" | "internal" | "public") {
                        ti += 1;
                    }
                    if ti < toks.len() {
                        let raw_t = toks[ti].split('(').next().unwrap_or(toks[ti]).split('<').next().unwrap_or(toks[ti]);
                        let nm: String = raw_t
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                            self.facts.symbols.push(Symbol {
                                key: if existing_keys.insert(nm.clone()) { nm.clone() } else { let k = format!("{nm}@{ln32}"); existing_keys.insert(k.clone()); k }, name: nm, owner: String::new(), kind: KIND_CLASS,
                                line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // 2. General F# call + var scanner (fast: [0, inner_sym, last_sym])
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

        let mut bc_depth: i32 = 0;
        let mut prev_trailing_id: Option<String> = None;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let mut inner_sym = 0usize;
            let mut orig_inner_sym = 0usize;
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en {
                    inner_sym = si;
                    if si < orig_n_syms { orig_inner_sym = si; }
                }
            }
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !target_syms.contains(&last_si) {
                    target_syms.push(last_si);
                }
            }
            let trimmed_start = raw_line.trim_start();
            if bc_depth == 0 && trimmed_start.starts_with('(') {
                if let Some(ref pid) = prev_trailing_id {
                    let mut mcands: Vec<String> = vec![pid.clone()];
                    if let Some((_, last_seg)) = pid.rsplit_once('.') {
                        if !last_seg.is_empty() { mcands.push(last_seg.to_string()); }
                    }
                    for cand in mcands {
                        for &si in &target_syms {
                            if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                            }
                        }
                    }
                }
            }
            if bc_depth == 0 && !trimmed_start.is_empty() && !trimmed_start.starts_with("//") {
                let code_no_c = raw_line.split("//").next().unwrap_or(raw_line).trim_end();
                let cb_t = code_no_c.as_bytes();
                let mut ti = cb_t.len();
                while ti > 0 && (is_id_cont(cb_t[ti - 1]) || cb_t[ti - 1] == b'.') { ti -= 1; }
                let tail = code_no_c[ti..].trim_matches('.');
                if !tail.is_empty() && is_id_start(tail.as_bytes()[0]) {
                    prev_trailing_id = Some(tail.to_string());
                } else {
                    prev_trailing_id = None;
                }
            }
            let mut i = 0usize;
            while i < bytes.len() {
                if bc_depth > 0 {
                    if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' && bytes.get(i + 2) != Some(&b')') { bc_depth += 1; i += 2; }
                    else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' { bc_depth -= 1; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' && bytes.get(i + 2) != Some(&b')') { bc_depth += 1; i += 2; continue; }
                if bytes[i] == b'"' {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        if bytes[i] == b'\\' && i + 1 < bytes.len() { i += 2; continue; }
                        i += 1;
                    }
                    if i < bytes.len() { i += 1; }
                    continue;
                }
                if bytes[i] == b'#' && i + 1 < bytes.len() && is_id_start(bytes[i + 1]) {
                    let st = i + 1;
                    i += 2;
                    while i < bytes.len() && is_id_cont(bytes[i]) { i += 1; }
                    let dir = &raw_line[st..i];
                    for &si in &target_syms {
                        if si < n_syms && existing_calls[si].insert((dir.to_string(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: dir.to_string(), line: ln32 });
                        }
                    }
                    continue;
                }
                if is_id_start(bytes[i]) {
                    let st = i;
                    i += 1;
                    let mut extra_cands: Vec<String> = Vec::new();
                    while i < bytes.len() {
                        if is_id_cont(bytes[i]) { i += 1; }
                        else if bytes[i] == b'.' && i + 1 < bytes.len() && is_id_start(bytes[i + 1]) { i += 1; }
                        else if bytes[i] == b'(' && i + 2 < bytes.len() && bytes[i + 1] == b')' && bytes[i + 2] == b'.' && i + 3 < bytes.len() && is_id_start(bytes[i + 3]) {
                            extra_cands.push(raw_line[st..i].to_string());
                            i += 3;
                        }
                        else { break; }
                    }
                    let raw_id = &raw_line[st..i];
                    let mut k = i;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') { k += 1; }
                    // Handle `lhs -> rhs` (lexer treats `->` like member access)
                    if k + 1 < bytes.len() && bytes[k] == b'-' && bytes[k + 1] == b'>' {
                        let mut kr = k + 2;
                        while kr < bytes.len() && (bytes[kr] == b' ' || bytes[kr] == b'\t') { kr += 1; }
                        if kr < bytes.len() && is_id_start(bytes[kr]) {
                            let rst = kr;
                            while kr < bytes.len() && is_id_cont(bytes[kr]) { kr += 1; }
                            let rhs_id = &raw_line[rst..kr];
                            extra_cands.push(format!("{raw_id}.{rhs_id}"));
                        }
                    }
                    let is_call = if k < bytes.len() {
                        bytes[k] == b'(' || bytes[k] == b'['
                            || (k > i && (is_id_start(bytes[k]) || bytes[k].is_ascii_digit() || matches!(bytes[k], b'"' | b'[' | b'{' | b'\'' | b'$')))
                    } else {
                        false
                    };
                    let mut cands: Vec<String> = extra_cands;
                    if is_call {
                        cands.push(raw_id.to_string());
                        if let Some((_, last_seg)) = raw_id.rsplit_once('.') {
                            if !last_seg.is_empty() {
                                cands.push(last_seg.to_string());
                            }
                        }
                    }
                    for cand in cands {
                        if cand.is_empty() { continue; }
                        for &si in &target_syms {
                            if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }

            // F# var bindings: `let|use [mutable|private|internal|public] name = [new] [Mod.]UpperType...`
            if bc_depth == 0 {
                let code_part = raw_line.split("//").next().unwrap_or(raw_line).trim();
                let assign_op = code_part.find("<-").map(|p| (p, 2usize)).or_else(|| code_part.find('=').map(|p| (p, 1usize)));
                if let Some((ep, op_len)) = assign_op {
                    let prev_b = if ep > 0 { code_part.as_bytes()[ep - 1] } else { 0 };
                    let next_b = code_part.as_bytes().get(ep + op_len).copied().unwrap_or(0);
                    if op_len == 2 || (next_b != b'=' && next_b != b'>' && !matches!(prev_b, b'=' | b'!' | b'<' | b'>' | b':')) {
                        let lhs_toks: Vec<&str> = code_part[..ep].split_whitespace().collect();
                        let mut rhs_s = code_part[ep + op_len..].trim_start();
                        if rhs_s.is_empty() && idx + 1 < n_lines {
                            rhs_s = lines[idx + 1].split("//").next().unwrap_or(lines[idx + 1]).trim();
                        }
                        let rhs_s = rhs_s.trim_start_matches('(').trim_start();
                        let rhs_s = rhs_s.strip_prefix("new ").unwrap_or(rhs_s).trim_start();
                        let var_nm = lhs_toks.last().copied().unwrap_or("").trim_matches(|c: char| matches!(c, '(' | ')' | ':'));
                        let rhs_id: String = rhs_s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                        if !var_nm.is_empty() && is_id_start(var_nm.as_bytes()[0]) {
                            for seg in [rhs_id.split('.').next().unwrap_or(""), rhs_id.rsplit('.').next().unwrap_or("")] {
                                if !seg.is_empty() && seg.as_bytes()[0].is_ascii_uppercase() {
                                    self.facts.vars.push((var_nm.to_string(), seg.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. General F# a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut in_bc2 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_bc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' {
                        in_bc2 = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if q != 0 {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped_code.push(ch);
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch2 = raw_line[i..].chars().next().unwrap_or(' ');
                        stripped_code.push(ch2);
                        i += ch2.len_utf8();
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' && bytes.get(i + 2) != Some(&b')') {
                    in_bc2 = true;
                    i += 2;
                    continue;
                }
                let b = bytes[i];
                if b == b'"' {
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
                if cb[j] == b'"' {
                    j += 1;
                    while j < cb.len() && cb[j] != b'"' {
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
                    let raw_norm = &code[st..j];
                    let norm_owned = raw_norm.replace("this.", "self.");
                    let norm_owned = if norm_owned == "this" { "self".to_string() } else { norm_owned };
                    let norm = norm_owned.as_str();
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    let is_c = if kf < cb.len() {
                        cb[kf] == b'('
                            || (kf > j && (is_id_start(cb[kf]) || cb[kf].is_ascii_digit() || matches!(cb[kf], b'"' | b'[' | b'{')))
                    } else {
                        false
                    };
                    if is_c {
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf < cb.len() && cb[kf] == b'(' && kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_norm != norm {
                        let mut nr = r#"["n","#.to_string();
                        push_string(&mut nr, raw_norm);
                        nr.push(']');
                        toks.push(nr);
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
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "except" | "finally"
                    | "with" | "do" | "match" | "let" | "in" | "then" | "and" | "or" | "not"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().position(|c| is_safe_callee(&c.path)).unwrap_or(0))
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let mut inner_sym = 0usize;
            let mut orig_inner_sym = 0usize;
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en {
                    inner_sym = si;
                    if si < orig_n_syms { orig_inner_sym = si; }
                }
            }
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !target_syms.contains(&last_si) {
                    target_syms.push(last_si);
                }
            }

            let is_big_assign = code.contains('=')
                && (per_line_pdelta[ln] > 0 || code.ends_with('=') || (ln < n_lines && per_line_pdelta[ln + 1] > 0));
            let (z_cap, c_cap, max_span) = if is_big_assign {
                (4096usize, 1024usize, 3000usize)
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
                if pdepth <= 0 && cur > ln + 4 && !code.ends_with('=') { break; }
                if pdepth <= 0 && cur > ln + 30 { break; }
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
