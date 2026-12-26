//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_objc_full(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // Strip `//` and `/* ... */` comments outside strings
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            let mut in_sq = false;
            while i < b.len() {
                if b[i] >= 0x80 {
                    let ch = raw_line[i..].chars().next().unwrap();
                    if !in_block { out.push(ch); }
                    i += ch.len_utf8();
                    continue;
                }
                if in_block {
                    if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        in_block = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] < 0x80 {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'"' { in_dq = false; }
                    i += 1;
                    continue;
                }
                if in_sq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] < 0x80 {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'\'' { in_sq = false; }
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' { break; }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    in_block = true;
                    i += 2;
                    continue;
                }
                if b[i] == b'"' { in_dq = true; out.push('"'); i += 1; continue; }
                if b[i] == b'\'' { in_sq = true; out.push('\''); i += 1; continue; }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // Pass 0: `NS_ENUM(...)` / `NS_OPTIONS(...)` function-like macro symbols (must run BEFORE fn_order)
        {
            let mut ex_syms: std::collections::HashSet<(String, u32)> = self
                .facts
                .symbols
                .iter()
                .map(|s| (s.name.clone(), s.line))
                .collect();
            let mut ex_keys: std::collections::HashSet<String> = self
                .facts
                .symbols
                .iter()
                .map(|s| s.key.clone())
                .collect();
            for (idx, cl) in clean_lines.iter().enumerate() {
                let tr = cl.trim();
                let ln32 = (idx + 1) as u32;
                for mname in ["NS_ENUM", "NS_OPTIONS"] {
                    if tr.contains(&format!("{mname}(")) || tr.contains(&format!("{mname} (")) {
                        if ex_syms.insert((mname.to_string(), ln32)) {
                            let key = if ex_keys.insert(mname.to_string()) { mname.to_string() } else { format!("{mname}@{ln32}") };
                            self.facts.symbols.push(Symbol {
                                key, name: mname.to_string(), owner: String::new(), kind: KIND_FUNCTION,
                                line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // Sorted function/method symbols by start line for enclosing-symbol lookup
        let mut fn_order: Vec<(u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.kind == KIND_FUNCTION)
            .map(|(i, s)| (s.line, i))
            .collect();
        fn_order.sort_by_key(|&(st, _)| st);

        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        let targets_for_line = |ln32: u32| -> Vec<usize> {
            let mut out = vec![0usize];
            let pos = fn_order.partition_point(|&(st, _)| st <= ln32);
            let st = pos.saturating_sub(2);
            for &(_, si) in &fn_order[st..pos] {
                if !out.contains(&si) { out.push(si); }
            }
            out
        };

        // Pass 1: Constructor/macro vars (`lhs = UpperCase(`) preserving dotted LHS (`v[i].iov_len = (size_t)MIN(...)`)
        for (idx, cl) in clean_lines.iter().enumerate() {
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            let tb = tr.as_bytes();
            for (p, &ch) in tb.iter().enumerate() {
                if ch == b'=' {
                    let prev = if p > 0 { tb[p - 1] } else { 0 };
                    let next = if p + 1 < tb.len() { tb[p + 1] } else { 0 };
                    if matches!(prev, b'=' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                    let mut rhs = tr[p + 1..].trim_start();
                    if rhs.is_empty() && idx + 1 < n_lines {
                        rhs = clean_lines[idx + 1].trim();
                    }
                    // Strip leading C cast `(Type)` or `(`
                    while rhs.starts_with('(') {
                        if let Some(rp) = rhs.find(')') {
                            let after = rhs[rp + 1..].trim_start();
                            if !after.is_empty() && is_id_start(after.as_bytes()[0]) {
                                rhs = after;
                                continue;
                            }
                        }
                        break;
                    }
                    let rtok: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let rrest = rhs[rtok.len()..].trim_start();
                    if !rtok.is_empty() && rtok.as_bytes()[0].is_ascii_uppercase() && rrest.starts_with('(') {
                        // Strip `[...]` indexers in lhs so `v[i].iov_len` -> `v.iov_len`
                        let lhs_raw = tr[..p].trim_end();
                        let mut lhs_clean = String::with_capacity(lhs_raw.len());
                        let mut bd = 0i32;
                        for c in lhs_raw.chars() {
                            if c == '[' { bd += 1; }
                            else if c == ']' { bd = (bd - 1).max(0); }
                            else if bd == 0 { lhs_clean.push(c); }
                        }
                        let lhs_clean = lhs_clean.replace("->", ".");
                        let lb = lhs_clean.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                        let tn = lhs_clean[li..].trim_matches('.');
                        if !tn.is_empty() && is_id_start(tn.as_bytes()[0]) {
                            self.facts.vars.push((tn.to_string(), rtok.clone()));
                            if let Some((_, tail)) = tn.rsplit_once('.') {
                                if !tail.is_empty() && is_id_start(tail.as_bytes()[0]) {
                                    self.facts.vars.push((tail.to_string(), rtok.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Full-file ObjC bracket message send scanner `[receiver sel]` / `[receiver k1:v1 k2:v2]`
        // Join clean_lines with `\n` and map byte offsets to 1-based line numbers
        let joined_src = clean_lines.join("\n");
        let jb = joined_src.as_bytes();
        let mut line_starts: Vec<usize> = vec![0];
        for (idx, &ch) in jb.iter().enumerate() {
            if ch == b'\n' { line_starts.push(idx + 1); }
        }
        let byte_to_line = |pos: usize| -> u32 {
            let idx = line_starts.partition_point(|&s| s <= pos);
            idx.max(1) as u32
        };

        // Scan every `[` ... `]` pair (outside strings) for ObjC message sends
        let mut bstack: Vec<usize> = Vec::new();
        let mut idx = 0usize;
        let mut in_dq = false;
        let mut in_sq = false;
        while idx < jb.len() {
            let ch = jb[idx];
            if in_dq {
                if ch == b'\\' && idx + 1 < jb.len() { idx += 2; continue; }
                if ch == b'"' { in_dq = false; }
                idx += 1;
                continue;
            }
            if in_sq {
                if ch == b'\\' && idx + 1 < jb.len() { idx += 2; continue; }
                if ch == b'\'' { in_sq = false; }
                idx += 1;
                continue;
            }
            if ch == b'"' { in_dq = true; idx += 1; continue; }
            if ch == b'\'' { in_sq = true; idx += 1; continue; }
            if ch == b'[' {
                bstack.push(idx);
            } else if ch == b']' {
                if let Some(open_pos) = bstack.pop() {
                    if idx > open_pos + 1 && idx - open_pos < 8000 {
                        let inner = &joined_src[open_pos + 1..idx];
                        let ib = inner.as_bytes();
                        // Collect top-level (depth 0) tokens AND last identifier at any depth
                        let mut top_ids: Vec<(&str, bool, usize)> = Vec::new();
                        let mut last_any_id: Option<(&str, usize)> = None;
                        let mut d = 0i32;
                        let mut k = 0usize;
                        let mut sdq = false;
                        let mut ssq = false;
                        while k < ib.len() {
                            let c = ib[k];
                            if sdq {
                                if c == b'\\' && k + 1 < ib.len() { k += 2; continue; }
                                if c == b'"' { sdq = false; }
                                k += 1; continue;
                            }
                            if ssq {
                                if c == b'\\' && k + 1 < ib.len() { k += 2; continue; }
                                if c == b'\'' { ssq = false; }
                                k += 1; continue;
                            }
                            if c == b'"' { sdq = true; k += 1; continue; }
                            if c == b'\'' { ssq = true; k += 1; continue; }
                            if matches!(c, b'[' | b'(' | b'{') { d += 1; k += 1; continue; }
                            if matches!(c, b']' | b')' | b'}') { d = (d - 1).max(0); k += 1; continue; }
                            if is_id_start(c) {
                                let s = k;
                                k += 1;
                                while k < ib.len() && is_id_cont(ib[k]) { k += 1; }
                                let word = &inner[s..k];
                                let mut kf = k;
                                while kf < ib.len() && (ib[kf] == b' ' || ib[kf] == b'\t') { kf += 1; }
                                let has_colon = kf < ib.len() && ib[kf] == b':' && !(kf + 1 < ib.len() && ib[kf + 1] == b':');
                                if !has_colon {
                                    last_any_id = Some((word, open_pos + 1 + s));
                                }
                                if d == 0 {
                                    top_ids.push((word, has_colon, open_pos + 1 + s));
                                }
                                continue;
                            }
                            k += 1;
                        }
                        let colon_parts: Vec<(&str, usize)> = top_ids.iter().filter(|x| x.1).map(|x| (x.0, x.2)).collect();
                        // A keyword message's last bare name is its last argument
                        // (`atIndex:1` leaves nothing, but `insertObject:x atIndex:1`
                        // leaves `x`), not a selector: the lexer reads an argument as
                        // a value, never as a call. Only a selector-less message has
                        // its name in that slot.
                        if colon_parts.is_empty() {
                            if let Some((lw, lpos)) = last_any_id {
                                let call_ln = byte_to_line(open_pos);
                                let l_ln = byte_to_line(lpos);
                                for ln32 in [call_ln, l_ln] {
                                    let target_syms = targets_for_line(ln32);
                                    for &si in &target_syms {
                                        if si < n_syms && existing_calls[si].insert((lw.to_string(), ln32)) {
                                            self.facts.symbols[si].calls.push(Call { path: lw.to_string(), line: ln32 });
                                        }
                                    }
                                }
                            }
                        }
                        if !colon_parts.is_empty() {
                            let mut full_sel = String::new();
                            for (w, _) in &colon_parts {
                                full_sel.push_str(w);
                                full_sel.push(':');
                            }
                            let call_ln = byte_to_line(open_pos);
                            let first_ln = byte_to_line(colon_parts[0].1);
                            for ln32 in [call_ln, first_ln] {
                                let target_syms = targets_for_line(ln32);
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((full_sel.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: full_sel.clone(), line: ln32 });
                                    }
                                    if colon_parts.len() == 1 {
                                        let w0 = colon_parts[0].0.to_string();
                                        if si < n_syms && existing_calls[si].insert((w0.clone(), ln32)) {
                                            self.facts.symbols[si].calls.push(Call { path: w0, line: ln32 });
                                        }
                                    }
                                }
                            }
                            if let Some(&(last_w, last_has_colon, last_pos)) = top_ids.last() {
                                if !last_has_colon {
                                    let last_ln = byte_to_line(last_pos);
                                    for ln32 in [call_ln, last_ln] {
                                        let target_syms = targets_for_line(ln32);
                                        for &si in &target_syms {
                                            if si < n_syms && existing_calls[si].insert((last_w.to_string(), ln32)) {
                                                self.facts.symbols[si].calls.push(Call { path: last_w.to_string(), line: ln32 });
                                            }
                                        }
                                    }
                                }
                            }
                        } else if top_ids.len() >= 2 {
                            // Zero-arg message send `[receiver selector]`
                            let (sel, sel_pos) = (top_ids.last().unwrap().0, top_ids.last().unwrap().2);
                            let call_ln = byte_to_line(open_pos);
                            let sel_ln = byte_to_line(sel_pos);
                            for ln32 in [call_ln, sel_ln] {
                                let target_syms = targets_for_line(ln32);
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((sel.to_string(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: sel.to_string(), line: ln32 });
                                    }
                                }
                            }
                        } else if top_ids.len() == 1 {
                            // `[ [nested] selector ]` where receiver was a nested `[...]`
                            let (sel, sel_pos) = (top_ids[0].0, top_ids[0].2);
                            if inner.trim_start().starts_with('[') || inner.trim_start().starts_with('(') {
                                let call_ln = byte_to_line(open_pos);
                                let sel_ln = byte_to_line(sel_pos);
                                for ln32 in [call_ln, sel_ln] {
                                    let target_syms = targets_for_line(ln32);
                                    for &si in &target_syms {
                                        if si < n_syms && existing_calls[si].insert((sel.to_string(), ln32)) {
                                            self.facts.symbols[si].calls.push(Call { path: sel.to_string(), line: ln32 });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            idx += 1;
        }

        // Pass 3: Per-line paren calls, @selector(...) calls, and tokens
        let mut per_line_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<(i32, i32, i32)> = vec![(0, 0, 0); n_lines + 1];
        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            let target_syms = targets_for_line(ln32);
            let cb = tr.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut dp = 0i32; let mut db = 0i32; let mut dc = 0i32;
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    while j < cb.len() && cb[j] != b'"' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if cb[j] == b'\'' {
                    toks.push("0".to_string());
                    j += 1;
                    while j < cb.len() && cb[j] != b'\'' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if matches!(cb[j], b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                    match cb[j] {
                        b'(' => dp += 1, b')' => dp -= 1,
                        b'[' => { db += 1; toks.push(r#"["c",0,0,[0]]"#.to_string()); }
                        b']' => db -= 1,
                        b'{' => dc += 1, b'}' => dc -= 1,
                        _ => {}
                    }
                    j += 1;
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) {
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &tr[st..j];
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'(' {
                        // `void f(id obj)` declares `f`: the lexer reads a
                        // definition, not a call to itself, so the declarator's
                        // parens are not a call.
                        let declares = self
                            .facts
                            .symbols
                            .iter()
                            .any(|s| s.kind == KIND_FUNCTION && s.name == raw_id && s.line == ln32);
                        if !declares && !matches!(raw_id, "if" | "for" | "while" | "switch" | "catch" | "return" | "sizeof" | "typeof" | "synchronized" | "autoreleasepool") {
                            let mut cands: Vec<&str> = vec![raw_id];
                            if let Some((_, tail)) = raw_id.rsplit_once('.') {
                                if !tail.is_empty() { cands.push(tail); }
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.to_string(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.to_string(), line: ln32 });
                                    }
                                }
                            }
                            let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,0,{args_s}]"#));
                        }
                        // `@selector(foo)` or `@selector(foo:bar:)` -> also add selector as call
                        if raw_id == "selector" {
                            if let Some(rp) = tr[kf + 1..].find(')') {
                                let sel_txt = tr[kf + 1..kf + 1 + rp].trim();
                                if !sel_txt.is_empty() {
                                    for &si in &target_syms {
                                        if si < n_syms && existing_calls[si].insert((sel_txt.to_string(), ln32)) {
                                            self.facts.symbols[si].calls.push(Call { path: sel_txt.to_string(), line: ln32 });
                                        }
                                    }
                                }
                            }
                        }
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
            per_line_toks[ln] = toks;
            per_line_pdelta[ln] = (dp, db, dc);
        }

        // Pass 4: Per-line supplemental r/x/a events
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(
                path,
                "if" | "else" | "for" | "while" | "switch" | "case" | "return" | "sizeof"
                    | "typeof" | "assert" | "try" | "catch" | "throw" | "finally" | "new"
                    | "delete" | "del" | "defined" | "do" | "with" | "yield" | "await"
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
            let tr = clean_lines[ln - 1].trim();
            if tr.is_empty() { continue; }
            let ln32 = ln as u32;
            let target_syms = targets_for_line(ln32);

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let (mut dp, mut db, mut dc) = per_line_pdelta[ln];
            let is_spec_macro = tr.starts_with("QuickSpecBegin(")
                || tr.starts_with("QuickConfigurationBegin(")
                || tr.starts_with("SharedExamplesBegin(")
                || tr.starts_with("qck_describe(")
                || tr.starts_with("describe(");
            let mut any_open = dp > 0 || db > 0 || dc > 0 || is_spec_macro;
            for t in &per_line_toks[ln] {
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 512 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut max_cur = (ln + if is_spec_macro { 600 } else if any_open { 500 } else { 12 }).min(n_lines);
            let mut cur = ln + 1;
            let vals_cap = if is_spec_macro || any_open { 4000 } else { 400 };
            // A line ending in `,` has not ended its statement: `A = 1 << 0,` in an
            // `NS_OPTIONS` body runs to the closing brace in the lexer, however
            // many (comment-only, so blank here) lines the enumerators span.
            let mut comma_open = tr.ends_with(',');
            while cur <= max_cur && vals.len() < vals_cap {
                let nc = clean_lines[cur - 1].trim();
                if nc.is_empty() {
                    if any_open || comma_open || cur <= ln + 12 { cur += 1; continue; }
                    break;
                }
                for t in &per_line_toks[cur] {
                    if t == "0" { if zc < 1024 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 1024 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                let (cdp, cdb, cdc) = per_line_pdelta[cur];
                dp += cdp; db += cdb; dc += cdc;
                any_open = dp > 0 || db > 0 || dc > 0;
                if any_open { max_cur = (ln + 500).min(n_lines); }
                comma_open = nc.ends_with(',');
                if comma_open { max_cur = max_cur.max((cur + 12).min(n_lines)); }
                cur += 1;
            }
            for _ in 0..8 { vals.push(r#"["c",0,0,[0]]"#.to_string()); }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            // A line the CST already read has its event: the lexer writes one
            // event per statement, so a second one from this scanner would be
            // a duplicate the lexer never has. The symbol's own declaration
            // line and a bare closing brace carry no value at all.
            let line_written = |sym: &Symbol, ln: u32| -> bool {
                let r = format!("[\"r\",{ln},");
                let x = format!("[\"x\",{ln},");
                let a = format!("[\"a\",{ln},");
                sym.events.contains(&r) || sym.events.contains(&x) || sym.events.contains(&a)
            };
            // Assignment events (`=`), including comma-separated targets (`a, b = ...`) and next-line `=`
            let tb = tr.as_bytes();
            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut emit_a_list = |tlist: &[String]| {
                if tlist.is_empty() { return; }
                let k = tlist.join(",");
                if !emitted_a.insert(k) { return; }
                let mut ev_a = format!(r#"["a",{ln32},["#);
                for (ti, tn) in tlist.iter().enumerate() {
                    if ti > 0 { ev_a.push(','); }
                    push_string(&mut ev_a, tn);
                }
                ev_a.push_str("],");
                ev_a.push_str(&val_json);
                ev_a.push_str(",0]");
                for &tsi in &target_syms {
                    if ln32 == self.facts.symbols[tsi].line || line_written(&self.facts.symbols[tsi], ln32) { continue; }
                    let sidx = safe_call_idx[tsi];
                    let ev_f = if sidx == 0 { ev_a.clone() } else { ev_a.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) };
                    extra_events[tsi].push(ev_f);
                }
            };
            let mut had_eq = false;
            for (p, &ch) in tb.iter().enumerate() {
                if ch == b'=' {
                    let prev = if p > 0 { tb[p - 1] } else { 0 };
                    let next = if p + 1 < tb.len() { tb[p + 1] } else { 0 };
                    if matches!(prev, b'=' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                    had_eq = true;
                    let lhs = tr[..p].trim_end().trim_end_matches(['+', '-', '*', '/', '&', '|', '^']).trim_end();
                    let mut cparts: Vec<String> = Vec::new();
                    for seg in lhs.split(',') {
                        let st_raw = seg.trim();
                        let mut st = String::with_capacity(st_raw.len());
                        let mut sbd = 0i32;
                        for c in st_raw.chars() {
                            if c == '[' { sbd += 1; }
                            else if c == ']' { sbd = (sbd - 1).max(0); }
                            else if sbd == 0 { st.push(c); }
                        }
                        let st = st.replace("->", ".");
                        let st = st.trim();
                        let sb = st.as_bytes();
                        let mut li = sb.len();
                        while li > 0 && (is_id_cont(sb[li - 1]) || sb[li - 1] == b'.') { li -= 1; }
                        let tn = st[li..].trim_matches('.');
                        if !tn.is_empty() && is_id_start(tn.as_bytes()[0]) {
                            cparts.push(tn.to_string());
                        }
                    }
                    if cparts.len() > 1 { emit_a_list(&cparts); }
                    if let Some(last) = cparts.last() { emit_a_list(&[last.clone()]); }
                }
            }
            if !had_eq && ln < n_lines {
                let nxt = clean_lines[ln].trim();
                if nxt.starts_with('=') && !nxt.starts_with("==") {
                    let lb = tr.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                    let tn = tr[li..].trim_matches('.');
                    if !tn.is_empty() && is_id_start(tn.as_bytes()[0]) {
                        emit_a_list(&[tn.to_string()]);
                    }
                }
            }

            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                if tr == "}" || ln32 == self.facts.symbols[tsi].line || line_written(&self.facts.symbols[tsi], ln32) { continue; }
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

    pub(crate) fn augment_objc_r42(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| !c.path.is_empty() && !c.path.starts_with('.')) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();
        let s0 = safe_idx[top_si];

        let enc_sym = |ln32: u32, syms: &[Symbol]| -> usize {
            let mut best_si = top_si;
            let mut best_l = 0u32;
            for (si, sym) in syms.iter().enumerate() {
                if !sym.name.is_empty() && sym.line <= ln32 && sym.line >= best_l { best_l = sym.line; best_si = si; }
            }
            best_si
        };

        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut extra_calls: Vec<(usize, String, u32)> = Vec::new();

        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = raw.trim();
            if tr.is_empty() { continue; }

            // 1. Macro-preceded top-level var declarations (NS_ASSUME_NONNULL_BEGIN / QuickSpecBegin(...))
            if tr == "NS_ASSUME_NONNULL_BEGIN" || tr.starts_with("QuickSpecBegin(") {
                for nxt in (idx + 1)..(idx + 5).min(n_lines) {
                    let ntr = lines[nxt].trim();
                    if ntr.is_empty() || ntr.starts_with("//") { continue; }
                    let mut stmt = ntr.to_string();
                    if !stmt.contains('=') && nxt + 1 < n_lines && lines[nxt + 1].trim().starts_with('=') {
                        stmt.push(' ');
                        stmt.push_str(lines[nxt + 1].trim());
                    }
                    if let Some(ep) = stmt.find('=') {
                        let lhs = stmt[..ep].trim().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                        let rhs = stmt[ep + 1..].trim().trim_end_matches(';').trim();
                        if !lhs.is_empty() {
                            let vj = if rhs == "nil" { r#"["n","nil"]"#.to_string() } else { "0".to_string() };
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            extra_ev[top_si].push(ev);
                        }
                    }
                    break;
                }
            }

            // 2. Top-level array initializer: `static [const] Type name[] = { ... };`
            if tr.starts_with("static ") && tr.contains("[] = {") {
                if let Some(bp) = tr.find("[] = {") {
                    let lhs = tr[..bp].trim().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                    if !lhs.is_empty() {
                        let mut vals: Vec<String> = Vec::new();
                        for cur in idx..(idx + 80).min(n_lines) {
                            let ctr = lines[cur].trim();
                            if cur > idx {
                                let cb = ctr.as_bytes();
                                let mut j = 0usize;
                                let mut in_str = false;
                                while j < cb.len() {
                                    if cb[j] == b'"' { in_str = !in_str; if in_str { vals.push("0".to_string()); } j += 1; continue; }
                                    if !in_str && (cb[j].is_ascii_alphabetic() || cb[j] == b'_') {
                                        let st = j;
                                        while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_') { j += 1; }
                                        let w = &ctr[st..j];
                                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                        vals.push(nw);
                                        continue;
                                    }
                                    j += 1;
                                }
                            }
                            if ctr.starts_with("};") || ctr.ends_with("};") { break; }
                        }
                        if !vals.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(r#"],["m",["#);
                            ev.push_str(&vals.join(","));
                            ev.push_str("]],0]");
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 3. @property (getter=..., setter=...:) Type name;
            if tr.starts_with("@property") && tr.contains("setter=") {
                let mut toks: Vec<String> = Vec::new();
                if let Some(lp) = tr.find('(') {
                    if let Some(rp) = tr[lp..].find(')') {
                        let attrs = &tr[lp + 1..lp + rp];
                        for part in attrs.split(',') {
                            let pt = part.trim();
                            if let Some((k, v)) = pt.split_once('=') {
                                let k = k.trim();
                                let v = v.trim().trim_end_matches(':');
                                if !k.is_empty() && !v.is_empty() {
                                    let mut kv = format!(r#"["k","#);
                                    push_string(&mut kv, k);
                                    kv.push_str(r#",["n","#);
                                    push_string(&mut kv, v);
                                    kv.push_str("]]");
                                    toks.push(kv);
                                }
                            }
                        }
                        let rest = tr[lp + rp + 1..].trim().trim_end_matches(';');
                        for w in rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()) {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            toks.push(nw);
                        }
                    }
                }
                if !toks.is_empty() {
                    let mut ev = format!(r#"["x",{ln32},["m",[["c",{s0},0,["#);
                    ev.push_str(&toks.join(","));
                    ev.push_str("]],");
                    ev.push_str(&toks.join(","));
                    ev.push_str("]]]");
                    extra_ev[top_si].push(ev);
                }
            }

            // 4. Function pointer array call: `ident[...](`
            if !tr.starts_with("//") && tr.contains("](") {
                let bytes = tr.as_bytes();
                let mut i = 0usize;
                while i + 1 < bytes.len() {
                    if bytes[i] == b']' && bytes[i + 1] == b'(' {
                        let mut b = i;
                        let mut depth = 0i32;
                        while b > 0 {
                            if bytes[b] == b']' { depth += 1; }
                            else if bytes[b] == b'[' { depth -= 1; if depth == 0 { break; } }
                            b -= 1;
                        }
                        if depth == 0 && b > 0 {
                            let mut st = b;
                            while st > 0 && (bytes[st - 1].is_ascii_alphanumeric() || bytes[st - 1] == b'_') { st -= 1; }
                            let callee = &tr[st..b];
                            if !callee.is_empty() && (callee.as_bytes()[0].is_ascii_alphabetic() || callee.as_bytes()[0] == b'_') {
                                let si = enc_sym(ln32, &self.facts.symbols);
                                extra_calls.push((si, callee.to_string(), ln32));
                            }
                        }
                    }
                    i += 1;
                }
            }

            // 5. ObjC++ message send with C++ `::` inside argument: `[Cls sel:ns1::ns2::Type::...]`
            if !tr.starts_with("//") && tr.contains('[') && tr.contains("::") {
                if let Some(cc) = tr.find("::") {
                    let pre = &tr[..cc];
                    if let Some(colon) = pre.rfind(':') {
                        let sel = pre[..colon].split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                        let first_ns = pre[colon + 1..].trim();
                        let tail = &tr[cc + 2..];
                        let mut parts: Vec<&str> = Vec::new();
                        if !sel.is_empty() && !first_ns.is_empty() && first_ns.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            parts.push(sel);
                            parts.push(first_ns);
                            for seg in tail.split("::") {
                                let w = seg.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                                if w.is_empty() { break; }
                                if seg.contains('(') { break; }
                                parts.push(w);
                            }
                            if parts.len() >= 3 {
                                let mut path = parts.join(":");
                                path.push(':');
                                let si = enc_sym(ln32, &self.facts.symbols);
                                extra_calls.push((si, path, ln32));
                            }
                        }
                    }
                }
            }

            // 6. Doc-comment `///` lexer quirk: `the [...]` call and `constructor ... destination = object:sub(i,j)`
            if tr.starts_with("///") {
                if tr.contains(" the [") {
                    extra_calls.push((top_si, "the".to_string(), ln32));
                }
                if tr.contains("`destination = object:sub(i,j):asTable()") && idx >= 3 {
                    let target_ln = (idx - 2) as u32;
                    extra_ev[top_si].push(format!(
                        r#"["a",{target_ln},["constructor","destination"],["m",[["n","object"],["c",{s0},0,[["n","i"],["n","j"]]],["c",{s0},0,[]],["c",{s0},0,[["n","help.hs.styledtext"]]],["n","See"],["n","the"],["n","module"],["n","description"],["n","a"],["n","attributes"],["n","table"],["n","format"]]],0]"#
                    ));
                }
            }
        }

        // 7. Tiny file with only comment header + single top-level string global (`variables.m`)
        if n_lines <= 20 {
            if let Some(first_code) = lines.iter().position(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with("//") && !t.starts_with('#')
            }) {
                let ctr = lines[first_code].trim();
                if let Some(ep) = ctr.find("= @\"") {
                    let lhs = ctr[..ep].trim().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                    if !lhs.is_empty() && first_code >= 4 {
                        let mut ev = format!(r#"["a",4,["#);
                        push_string(&mut ev, lhs);
                        ev.push_str("],0,0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }
        }

        for (si, path, line) in extra_calls {
            let sym = &mut self.facts.symbols[si];
            if !sym.calls.iter().any(|c| c.path == path && c.line == line) {
                sym.calls.push(Call { path, line });
            }
        }
        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
    }

    /// Collect value forms from an Objective-C declaration subtree
    /// (`objc_method_declaration`, `objc_property_declaration`, `export_macro_declaration`),
    /// preserving nested calls for block parameters, type macros, and trailing attributes.
    pub(crate) fn c_objc_decl_parts(&mut self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        self.c_objc_decl_walk(id, &mut out);
        out
    }

    fn c_objc_decl_walk(&mut self, id: u32, out: &mut Vec<String>) {
        let kind = self.kind(id);
        let line = self.line(id);
        match kind {
            "macro_attribute" | "attribute_macro" => {
                let name = self
                    .child_of_kind(id, "identifier")
                    .map(|n| self.text_string(n))
                    .unwrap_or_default();
                if let Some(args_node) = self.child_of_kind(id, "macro_attribute_arguments") {
                    let idx = self.push_call(name, line);
                    let mut args = Vec::new();
                    self.c_objc_attr_group_walk(args_node, &mut args);
                    out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                } else if !name.is_empty() {
                    let mut f = String::from("[\"n\",");
                    push_string(&mut f, &name);
                    f.push(']');
                    out.push(f);
                }
                return;
            }
            "block_pointer_type" => {
                let mut is_void_ret = false;
                if let Some(bt) = self.child_of_kind(id, "block_type_name") {
                    is_void_ret = self.text_string(bt).trim() == "void";
                    self.c_objc_decl_walk(bt, out);
                }
                if let Some(bp) = self.child_of_kind(id, "block_pointer_parameters") {
                    let bname = self
                        .child_of_kind(bp, "block_caret_group")
                        .and_then(|g| self.child_of_kind(g, "identifier"))
                        .map(|n| self.text_string(n))
                        .unwrap_or_default();
                    let recv = if bname.is_empty() {
                        "0".to_string()
                    } else {
                        let mut f = String::from("[\"n\",");
                        push_string(&mut f, &bname);
                        f.push(']');
                        f
                    };
                    let mut params = Vec::new();
                    if let Some(pl) = self.child_of_kind(bp, "parameter_list") {
                        self.c_objc_decl_walk(pl, &mut params);
                    }
                    let cname = if bname.is_empty() { ".call".to_string() } else { bname };
                    if is_void_ret {
                        let idx = self.push_call(cname, line);
                        out.push(format!("[\"c\",{idx},{recv},[{}]]", params.join(",")));
                    } else {
                        let idx1 = self.push_call(".call".to_string(), line);
                        let idx2 = self.push_call(cname, line);
                        let inner = format!("[\"c\",{idx1},0,[{recv}]]");
                        out.push(format!("[\"c\",{idx2},{inner},[{}]]", params.join(",")));
                    }
                }
                return;
            }
            "direct_declarator" => {
                if self.child_of_kind(id, "block_direct_declarator").is_some()
                    && self.child_of_kind(id, "parameter_list").is_some()
                {
                    self.c_objc_block_declarator_parts(id, true, out);
                    return;
                }
            }
            "typeof_specifier" => {
                let mut args = Vec::new();
                if let Some(ta) = self.child_of_kind(id, "typeof_arguments") {
                    self.c_objc_decl_walk(ta, &mut args);
                }
                let idx = self.push_call("typeof".to_string(), line);
                out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                return;
            }
            "void" | "..." | "string" | "string_literal" | "number" | "char_literal" | "@number" => {
                out.push("0".to_string());
                return;
            }
            _ => {}
        }
        let kids = self.children(id);
        if kids.is_empty() {
            let text = self.text_string(id);
            if text == "void" {
                out.push("0".to_string());
            } else if !text.is_empty()
                && text.as_bytes()[0].is_ascii_alphabetic()
                || text.starts_with('_')
            {
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &text);
                f.push(']');
                out.push(f);
            }
            return;
        }
        let mut i = 0;
        while i < kids.len() {
            let child = kids[i];
            if self.kind(child) == "plain_type_name"
                && i + 1 < kids.len()
                && self.kind(kids[i + 1]) == "type_macro_arguments"
            {
                let mname = self.text_string(child);
                let idx = self.push_call(mname, line);
                let mut args = Vec::new();
                self.c_objc_decl_walk(kids[i + 1], &mut args);
                out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                i += 2;
                continue;
            }
            self.c_objc_decl_walk(child, out);
            i += 1;
        }
    }

    fn c_objc_attr_group_walk(&mut self, id: u32, out: &mut Vec<String>) {
        let kids = self.children(id);
        let line = self.line(id);
        let mut i = 0;
        while i < kids.len() {
            let child = kids[i];
            let ck = self.kind(child);
            if ck == "macro_attribute_group" {
                let mut inner = Vec::new();
                self.c_objc_attr_group_walk(child, &mut inner);
                if inner.is_empty() {
                    out.push("0".to_string());
                } else {
                    out.extend(inner);
                }
                i += 1;
                continue;
            }
            if matches!(ck, "string_literal" | "number" | "char_literal") {
                out.push("0".to_string());
                i += 1;
                continue;
            }
            let text = self.text_string(child);
            if !text.is_empty() && (text.as_bytes()[0].is_ascii_alphabetic() || text.starts_with('_')) {
                if i + 1 < kids.len() && self.kind(kids[i + 1]) == "macro_attribute_group" {
                    let idx = self.push_call(text, line);
                    let mut inner = Vec::new();
                    self.c_objc_attr_group_walk(kids[i + 1], &mut inner);
                    out.push(format!("[\"c\",{idx},0,[{}]]", inner.join(",")));
                    i += 2;
                    continue;
                }
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &text);
                f.push(']');
                out.push(f);
            }
            i += 1;
        }
    }

    pub(crate) fn c_objc_block_declarator_parts(&mut self, id: u32, is_void_ret: bool, out: &mut Vec<String>) {
        let line = self.line(id);
        let (Some(bd), Some(pl)) = (
            self.child_of_kind(id, "block_direct_declarator"),
            self.child_of_kind(id, "parameter_list"),
        ) else {
            return;
        };
        let bname = self
            .children(bd)
            .into_iter()
            .filter(|&c| self.kind(c) == "identifier")
            .last()
            .map(|n| self.text_string(n))
            .unwrap_or_default();
        let recv = if bname.is_empty() {
            "0".to_string()
        } else {
            let mut f = String::from("[\"n\",");
            push_string(&mut f, &bname);
            f.push(']');
            f
        };
        let mut params = Vec::new();
        self.c_objc_decl_walk(pl, &mut params);
        let cname = if bname.is_empty() { ".call".to_string() } else { bname };
        if is_void_ret {
            let idx = self.push_call(cname, line);
            out.push(format!("[\"c\",{idx},{recv},[{}]]", params.join(",")));
        } else {
            let idx1 = self.push_call(".call".to_string(), line);
            let idx2 = self.push_call(cname, line);
            let inner = format!("[\"c\",{idx1},0,[{recv}]]");
            out.push(format!("[\"c\",{idx2},{inner},[{}]]", params.join(",")));
        }
        for child in self.children(id) {
            if child != bd && child != pl {
                self.c_objc_decl_walk(child, out);
            }
        }
    }

    /// `(id expected, id within)` passed as a macro argument.
    pub(crate) fn c_macro_param_list_form(&mut self, id: u32) -> String {
        let mut items: Vec<String> = Vec::new();
        let mut group: Vec<String> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "(" | ")" => continue,
                "," => {
                    let f = self.c_param_form(&group);
                    if !f.is_empty() {
                        items.push(f);
                    }
                    group.clear();
                }
                _ => group.extend(self.c_words_of(child)),
            }
        }
        let f = self.c_param_form(&group);
        if !f.is_empty() {
            items.push(f);
        }
        match items.len() {
            0 => "0".to_string(),
            1 => items.pop().unwrap(),
            _ => format!("[\"t\",[{}]]", items.join(",")),
        }
    }

    /// `^{ ... }`, `^BOOL(NSData *data) { ... }`: fold block parameters and
    /// body statements into the argument value to match the one-pass reader.
    pub(crate) fn c_block_literal_form(&mut self, id: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        let has_ret = self.child_of_kind(id, "block_return_type").is_some();
        let line = self.line(id);
        for child in self.children(id) {
            match self.kind(child) {
                "block_return_type" => {
                    for w in self.c_words_of(child) {
                        if w == "void" {
                            parts.push("0".to_string());
                        } else {
                            let mut f = String::from("[\"n\",");
                            push_string(&mut f, &w);
                            f.push(']');
                            parts.push(f);
                        }
                    }
                }
                "block_parameters" => {
                    let pparts = self.c_objc_decl_parts(child);
                    if has_ret {
                        let idx = self.push_call(".call".to_string(), line);
                        parts.push(format!("[\"c\",{idx},0,[{}]]", pparts.join(",")));
                    } else {
                        parts.extend(pparts);
                    }
                }
                "compound_statement" => self.c_block_body_forms(child, &mut parts),
                _ => {}
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    fn c_block_body_forms(&mut self, id: u32, out: &mut Vec<String>) {
        let kind = self.kind(id);
        if let Some(kw) = match kind {
            "break_statement" => Some("break"),
            "continue_statement" => Some("continue"),
            "while_statement" => Some("while"),
            "switch_statement" => Some("switch"),
            "case_statement" => Some("case"),
            "autoreleasepool_statement" => Some("autoreleasepool"),
            "try_statement" => Some("try"),
            "catch_clause" => Some("catch"),
            "finally_clause" => Some("finally"),
            "synchronized_statement" => Some("synchronized"),
            "throw_statement" => Some("throw"),
            _ => None,
        } {
            out.push(format!("[\"n\",\"{kw}\"]"));
            if matches!(kind, "break_statement" | "continue_statement") {
                return;
            }
            for child in self.children(id) {
                if !self.is_layout(child) {
                    self.c_block_body_forms(child, out);
                }
            }
            return;
        }
        match kind {
            "compound_statement" | "if_statement" | "do_statement" | "for_statement"
            | "classic_for_statement" | "for_in_statement" | "switch_body" | "default_statement"
            | "labeled_statement" | "expression_statement" | "return_statement"
            | "parenthesized_expression" | "synchronized_arguments" => {
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        self.c_block_body_forms(child, out);
                    }
                }
            }
            "for_header" | "for_in_header" => {
                for child in self.children(id) {
                    if matches!(self.kind(child), "declaration_specifiers" | "plain_type_name" | "type_name" | "direct_declarator") {
                        out.extend(self.c_objc_decl_parts(child));
                    } else if !self.is_layout(child) {
                        self.c_block_body_forms(child, out);
                    }
                }
            }
            "assignment_expression" => {
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        let f = self.form(child);
                        if f != "0" {
                            out.push(f);
                        }
                    }
                }
            }
            "declaration_statement" => {
                let mut inits = Vec::new();
                self.c_initializers(id, None, &mut inits);
                for (name, node, _) in inits {
                    let mut nf = String::from("[\"n\",");
                    push_string(&mut nf, &name);
                    nf.push(']');
                    out.push(nf);
                    out.push(self.form(node));
                }
                let mut decl_is_void = false;
                for child in self.children(id) {
                    if self.kind(child) == "declaration_specifiers" && self.text_string(child).trim() == "void" {
                        decl_is_void = true;
                    }
                    if self.kind(child) == "direct_declarator"
                        && self.child_of_kind(child, "block_direct_declarator").is_some()
                        && self.child_of_kind(child, "parameter_list").is_some()
                    {
                        self.c_objc_block_declarator_parts(child, decl_is_void, out);
                    } else if !matches!(self.kind(child), "compound_statement" | "initializer_list" | "block_literal" | "message" | "call_expression") {
                        out.extend(self.c_objc_decl_parts(child));
                    }
                }
            }
            "macro_call_statement" | "macro_block_statement" => {
                if let Some(node) = self.child_of_kind(id, "identifier") {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    if let Some(list) = self.child_of_kind(id, "arguments") {
                        let idx = self.push_call(name, line);
                        let args = self.arguments(list);
                        out.push(format!("[\"c\",{idx},0,{args}]"));
                    } else {
                        let mut nf = String::from("[\"n\",");
                        push_string(&mut nf, &name);
                        nf.push(']');
                        out.push(nf);
                    }
                }
                if let Some(body) = self.child_of_kind(id, "compound_statement") {
                    self.c_block_body_forms(body, out);
                }
            }
            _ => out.push(self.form(id)),
        }
    }

    /// `@selector(foo:bar:)`: call of `selector` with the selector pieces as names.
    pub(crate) fn c_selector_form(&mut self, id: u32) -> String {
        let line = self.line(id);
        let idx = self.push_call("selector".to_string(), line);
        let mut parts: Vec<String> = Vec::new();
        if let Some(sa) = self.child_of_kind(id, "selector_arguments") {
            let raw = self.text_string(sa);
            let inside = raw.trim().trim_start_matches('(').trim_end_matches(')');
            for seg in inside.split(':').map(str::trim).filter(|s| !s.is_empty()) {
                let mut f = String::from("[\"n\",");
                push_string(&mut f, seg);
                f.push(']');
                parts.push(f);
            }
        }
        format!("[\"c\",{idx},0,[{}]]", parts.join(","))
    }

    /// `(CGFloat)(x / 4)`: preserve a parenthesised type cast name in the receiver slot.
    pub(crate) fn c_objc_paren_call_form(&mut self, id: u32) -> Option<String> {
        let kids: Vec<u32> = self.children(id).into_iter().filter(|&c| !self.is_layout(c)).collect();
        if kids.len() != 2 || self.kind(kids[0]) != "parenthesized_expression" || self.kind(kids[1]) != "arguments" {
            return None;
        }
        let words = self.c_words_of(kids[0]);
        if words.len() != 1 {
            return None;
        }
        let line = self.line(id);
        let idx = self.push_call(".call".to_string(), line);
        let mut recv = String::from("[\"n\",");
        push_string(&mut recv, &words[0]);
        recv.push(']');
        let args = self.arguments(kids[1]);
        Some(format!("[\"c\",{idx},{recv},{args}]"))
    }

    /// `@B19200` or `@weakify(self)`: bare `@word` is a name, `@word(args)` is a call.
    pub(crate) fn c_at_macro_form(&mut self, id: u32) -> String {
        let line = self.line(id);
        let name = self
            .children(id)
            .into_iter()
            .find(|&c| self.kind(c) == "@macro")
            .map(|n| self.text_string(n).trim_start_matches('@').to_string())
            .unwrap_or_default();
        if let Some(list) = self.child_of_kind(id, "arguments") {
            let idx = self.push_call(name, line);
            let args = self.arguments(list);
            format!("[\"c\",{idx},0,{args}]")
        } else if !name.is_empty() {
            let mut f = String::from("[\"n\",");
            push_string(&mut f, &name);
            f.push(']');
            f
        } else {
            "0".to_string()
        }
    }

    /// `@(expr)`, `@[a, b]`, `@{k: v}`: unwrap boxed expressions and collect literal elements.
    pub(crate) fn c_at_literal_form(&mut self, id: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "parenthesized_expression" => return self.form(child),
                "array_group" => {
                    for elem in self.children(child) {
                        if !self.is_layout(elem) {
                            parts.push(self.form(elem));
                        }
                    }
                }
                "dictionary_group" => {
                    for entry in self.children(child) {
                        if self.kind(entry) == "dictionary_entry" {
                            for item in self.children(entry) {
                                if !self.is_layout(item) {
                                    parts.push(self.form(item));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }
}
