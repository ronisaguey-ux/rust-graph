//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_clojure(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_clj_sym = |b: u8| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'-' | b'?' | b'!' | b'*' | b'+' | b'.' | b'/' | b'$' | b'=' | b'<' | b'>')
        };

        // 1. Missing Clojure `defn`/`defn-`/`defmacro`/`defmethod` symbols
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
            if tr.is_empty() || tr.starts_with(';') { continue; }
            for kw in ["(defn ", "(defn- ", "(defmacro ", "(defmethod ", "(defonce "] {
                if let Some(pos) = tr.find(kw) {
                    let rest = tr[pos + kw.len()..].trim_start();
                    // Skip optional metadata ^:private or ^{...}
                    let rest = if rest.starts_with("^{") {
                        rest.split_once('}').map(|(_, r)| r.trim_start()).unwrap_or(rest)
                    } else if rest.starts_with('^') {
                        rest.split_once(char::is_whitespace).map(|(_, r)| r.trim_start()).unwrap_or(rest)
                    } else {
                        rest
                    };
                    let nm: String = rest.chars().take_while(|c| c.is_ascii() && is_clj_sym(*c as u8)).collect();
                    if !nm.is_empty() && nm.as_bytes()[0].is_ascii_alphabetic() && existing_syms.insert((nm.clone(), ln32)) {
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

        // 2. Prefix call scanner `(callee ...)` + Clojure token precomputation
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

        let mut in_str = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_str {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if b == b'"' {
                        in_str = false;
                        stripped.push(' ');
                        stripped.push('0');
                        stripped.push(' ');
                    } else if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b' ' {
                        stripped.push(ch);
                    }
                    i += ch.len_utf8();
                    continue;
                }
                if bytes[i] == b';' { break; }
                let b = bytes[i];
                if b == b'"' {
                    in_str = true;
                    stripped.push(' ');
                    stripped.push('0');
                    stripped.push(' ');
                    i += 1;
                    continue;
                }
                if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.to_string();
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
                if cb[j] == b'(' {
                    toks.push(r#"["c",0,0,[0]]"#.to_string());
                    j += 1;
                    while j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t') { j += 1; }
                    if j < cb.len() && is_clj_sym(cb[j]) && !cb[j].is_ascii_digit() {
                        let st = j;
                        while j < cb.len() && is_clj_sym(cb[j]) { j += 1; }
                        let callee = &code[st..j];
                        let clean = callee.trim_start_matches('.');
                        if !clean.is_empty() {
                            let mut cands: Vec<String> = vec![clean.to_string()];
                            if let Some((_, tail)) = clean.rsplit_once('/') {
                                if !tail.is_empty() { cands.push(tail.to_string()); }
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                            let mut n_out = r#"["n","#.to_string();
                            push_string(&mut n_out, clean);
                            n_out.push(']');
                            toks.push(n_out);
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, clean);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                    }
                    continue;
                }
                if cb[j] == b':' && j + 1 < cb.len() && is_clj_sym(cb[j + 1]) {
                    j += 1;
                    if j < cb.len() && cb[j] == b':' { j += 1; }
                    let st = j;
                    while j < cb.len() && is_clj_sym(cb[j]) { j += 1; }
                    let kw = &code[st..j];
                    if !kw.is_empty() {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, kw);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                        let mut n_out = r#"["n","#.to_string();
                        push_string(&mut n_out, kw);
                        n_out.push(']');
                        toks.push(n_out);
                    }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'.' || cb[j] == b'_') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if is_clj_sym(cb[j]) {
                    let st = j;
                    while j < cb.len() && is_clj_sym(cb[j]) { j += 1; }
                    let raw = &code[st..j];
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some((head, tail)) = raw.rsplit_once('/').or_else(|| raw.rsplit_once('.')) {
                        if !head.is_empty() {
                            let mut nh = r#"["n","#.to_string();
                            push_string(&mut nh, head);
                            nh.push(']');
                            toks.push(nh);
                        }
                        if !tail.is_empty() {
                            let mut nt = r#"["n","#.to_string();
                            push_string(&mut nt, tail);
                            nt.push(']');
                            toks.push(nt);
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        // 3. Clojure `x` event pass (bounded span for speed)
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(path, "if" | "for" | "while" | "try" | "catch" | "finally" | "do" | "let" | "fn" | "def")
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
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 128 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 64 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + 35).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 128 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 64 { vals.push(t.clone()); cc += 1; } }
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

    pub(crate) fn augment_clojure_r34(&mut self) {
        let text = String::from_utf8_lossy(self.src);
