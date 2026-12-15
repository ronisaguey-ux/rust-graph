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
