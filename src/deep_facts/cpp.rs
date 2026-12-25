//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_cpp(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Missing C++ alignas(...) declaration symbols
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
            let tr = raw_line.trim();
            if tr.starts_with("alignas(") || tr.contains(" alignas(") {
                if existing_syms.insert(("alignas".to_string(), ln32)) {
                    let key = if existing_keys.insert("alignas".to_string()) {
                        "alignas".to_string()
                    } else {
                        let k = format!("alignas@{ln32}");
                        existing_keys.insert(k.clone());
                        k
                    };
                    self.facts.symbols.push(Symbol {
                        key, name: "alignas".to_string(), owner: String::new(), kind: KIND_FUNCTION,
                        line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                        events: String::new(), ..Symbol::default()
                    });
                }
            }
        }

        // 2. C++ call scanner + var bindings + per-line token precompute (preserving case, ::/-> => .)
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
        let mut scanned_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        let mut in_block_comment = false;

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_s = false;
            let mut in_c = false;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_block_comment {
                    if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                let b = bytes[i];
                if in_s {
                    stripped.push(b as char);
                    if b == b'\\' && i + 1 < bytes.len() {
                        stripped.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b == b'"' { in_s = false; }
                    i += 1;
                    continue;
                }
                if in_c {
                    stripped.push(b as char);
                    if b == b'\\' && i + 1 < bytes.len() {
                        stripped.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b == b'\'' { in_c = false; }
                    i += 1;
                    continue;
                }
                if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' { break; }
                if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                if b == b'"' { in_s = true; }
                else if b == b'\'' { in_c = true; }
                else if b == b'(' || b == b'{' || b == b'<' { pdelta += 1; }
                else if b == b')' || b == b'}' || b == b'>' { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim().to_string();
            if code.is_empty() || code.starts_with('#') { continue; }
            per_line_code[ln] = code.clone();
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
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.' || cb[j] == b'\'') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let q = cb[j];
                    j += 1;
                    while j < cb.len() {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        if cb[j] == q { j += 1; break; }
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let mut norm = String::new();
                    norm.push(cb[j] as char);
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) {
                            norm.push(cb[j] as char);
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            norm.push('.');
                            j += 1;
                        } else if cb[j] == b':' && j + 2 < cb.len() && cb[j + 1] == b':' && is_id_start(cb[j + 2]) {
                            norm.push('.');
                            j += 2;
                        } else if cb[j] == b'-' && j + 2 < cb.len() && cb[j + 1] == b'>' && is_id_start(cb[j + 2]) {
                            norm.push('.');
                            j += 2;
                        } else {
                            break;
                        }
                    }
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    // Allow template args `<...>` before `(`
                    if kf < cb.len() && cb[kf] == b'<' {
                        let mut k2 = kf + 1;
                        let mut ad = 1i32;
                        while k2 < cb.len() && ad > 0 {
                            if cb[k2] == b'<' { ad += 1; }
                            else if cb[k2] == b'>' { ad -= 1; }
                            k2 += 1;
                        }
                        if ad == 0 {
                            let mut k3 = k2;
                            while k3 < cb.len() && (cb[k3] == b' ' || cb[k3] == b'\t') { k3 += 1; }
                            if k3 < cb.len() && cb[k3] == b'(' { kf = k3; }
                        }
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(norm.as_str(), "if"|"while"|"for"|"switch"|"catch"|"return"|"sizeof"|"decltype"|"static_assert") {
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
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if norm.contains('.') {
                        let mut prefix = String::new();
                        for (pi, seg) in norm.split('.').enumerate() {
                            if seg.is_empty() { continue; }
                            if pi > 0 { prefix.push('.'); }
                            prefix.push_str(seg);
                            if prefix != norm {
                                let mut np = r#"["n","#.to_string();
                                push_string(&mut np, &prefix);
                                np.push(']');
                                toks.push(np);
                            }
                            let mut ns = r#"["n","#.to_string();
                            push_string(&mut ns, seg);
                            ns.push(']');
                            toks.push(ns);
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;

            // `a.b = [new] callee(...)` and bare `var = [new] CapitalizedCallee(...)` var bindings
            if let Some(ep) = code.find('=') {
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') && next != b'=' {
                    let lhs = code[..ep].trim();
                    let rhs = code[ep + 1..].trim();
                    let dotted_lhs = lhs.contains('.') && !lhs.contains(' ') && !lhs.contains('(');
                    let bare_lhs = !lhs.is_empty()
                        && is_id_start(lhs.as_bytes()[0])
                        && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                    if dotted_lhs || bare_lhs {
                        let rhs_body = rhs.strip_prefix("new ").map(str::trim_start).unwrap_or(rhs);
                        if let Some(lp) = rhs_body.find('(') {
                            let raw_callee = rhs_body[..lp].trim();
                            let callee = raw_callee.replace("::", ".").replace("->", ".");
                            let valid_callee = !callee.is_empty()
                                && is_id_start(callee.as_bytes()[0])
                                && callee.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'));
                            if valid_callee && (dotted_lhs || callee.as_bytes()[0].is_ascii_uppercase()) {
                                *scanned_var_counts.entry((lhs.to_string(), callee)).or_insert(0) += 1;
                            }
                        }
                    }
                }
            }
        }
        if !scanned_var_counts.is_empty() {
            let mut existing_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
            for pair in &self.facts.vars {
                *existing_var_counts.entry(pair.clone()).or_insert(0) += 1;
            }
            for (pair, need) in scanned_var_counts {
                let have = existing_var_counts.get(&pair).copied().unwrap_or(0);
                for _ in have..need {
                    self.facts.vars.push(pair.clone());
                }
            }
        }

        // 3. C++ a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "throw" | "if" | "else" | "for" | "while" | "switch"
                    | "try" | "catch" | "sizeof" | "decltype" | "static_assert"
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

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            for t in &per_line_tokens[ln] {


                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
