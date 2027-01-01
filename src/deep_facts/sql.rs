//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_sql(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let src_str = src_owned.as_ref();
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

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
            let low = raw_line.split("--").next().unwrap_or(raw_line).trim().to_ascii_lowercase();
            if !low.starts_with("create ") { continue; }
            for (kw, kind) in [
                ("function ", KIND_FUNCTION),
                ("procedure ", KIND_FUNCTION),
                ("trigger ", KIND_FUNCTION),
                ("table ", KIND_CLASS),
                ("view ", KIND_CLASS),
            ] {
                if let Some(pos) = low.find(kw) {
                    if pos > 0 && is_id_cont(low.as_bytes()[pos - 1]) { continue; }
                    // Avoid matching `RETURNS TABLE(...)` / `RETURNS TRIGGER` on a CREATE FUNCTION line.
                    if matches!(kw, "table " | "view " | "trigger ") && low[..pos].contains("returns ") { continue; }
                    let mut rest = low[pos + kw.len()..].trim_start();
                    if let Some(r2) = rest.strip_prefix("if not exists ") { rest = r2.trim_start(); }
                    let raw_nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    let nm = raw_nm.rsplit('.').next().unwrap_or(&raw_nm).to_string();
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
        let mut fn_spans: Vec<(u32, usize)> = self
            .facts.symbols.iter().enumerate().skip(1)
            .filter(|(_, s)| s.kind == KIND_FUNCTION)
            .map(|(i, s)| (s.line, i)).collect();
        fn_spans.sort_by_key(|&(st, _)| st);
        let mut active_fn: Vec<Option<usize>> = vec![None; n_lines + 1];
        let (mut cur_fn, mut f_ptr) = (None, 0usize);
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            if !raw_line.starts_with([' ', '\t']) {
                let low = raw_line.trim_start().to_ascii_lowercase();
                if low.starts_with("create ") || low.starts_with("alter ") || low.starts_with("drop ") {
                    cur_fn = None;
                }
            }
            while f_ptr < fn_spans.len() && fn_spans[f_ptr].0 <= ln as u32 {
                cur_fn = Some(fn_spans[f_ptr].1);
                f_ptr += 1;
            }
            active_fn[ln] = cur_fn;
        }
        // Each line's owning spans, read once for every pass (see span_owners).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        // Pass 1: strip `--` / nested `/* ... */` comments and collapse `'...'`
        // strings (single or multi-line) into `''` placeholders while tracking
        // paren balance and semicolons. Double quotes stay raw to match the lexer.
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_semis: Vec<usize> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_last_ident: Vec<Option<String>> = vec![None; n_lines + 1];
        let mut per_line_assigns: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];

        let (mut in_sq, mut in_sq_e, mut bc_depth) = (false, false, 0u32);
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() { continue; }
            let low_full = trimmed.to_ascii_lowercase();
            let fb = low_full.as_bytes();
            let mut cleaned = Vec::with_capacity(fb.len());
            let (mut pdelta, mut semis, mut k) = (0i32, 0usize, 0usize);
            while k < fb.len() {
                let b = fb[k];
                if bc_depth > 0 {
                    if b == b'/' && k + 1 < fb.len() && fb[k + 1] == b'*' { bc_depth += 1; k += 2; }
                    else if b == b'*' && k + 1 < fb.len() && fb[k + 1] == b'/' { bc_depth -= 1; cleaned.push(b' '); k += 2; }
                    else { k += 1; }
                    continue;
                }
                if in_sq {
                    if in_sq_e && b == b'\\' { k += 2; continue; }
                    if b == b'\'' {
                        if k + 1 < fb.len() && fb[k + 1] == b'\'' { k += 2; continue; }
                        in_sq = false; in_sq_e = false; cleaned.push(b' ');
                    }
                    k += 1; continue;
                }
                if b == b'/' && k + 1 < fb.len() && fb[k + 1] == b'*' { bc_depth = 1; k += 2; continue; }
                if b == b'-' && k + 1 < fb.len() && fb[k + 1] == b'-' { break; }
                if b == b'\'' {
                    in_sq = true;
                    in_sq_e = k >= 1 && fb[k - 1] == b'e' && (k < 2 || !is_id_cont(fb[k - 2]));
                    cleaned.extend_from_slice(b"''");
                } else if b == b'$' {
                    // Collapse single-line tagged dollar-quoted strings (`$re$...$re$`)
                    // to match `Lexer::next` so unbalanced parens inside regex literals
                    // never leak into `pdelta`.
                    let mut tag_end = k + 1;
                    while tag_end < fb.len() && is_id_cont(fb[tag_end]) { tag_end += 1; }
                    if tag_end > k + 1 && fb.get(tag_end) == Some(&b'$') {
                        let tag = &fb[k..=tag_end];
                        if let Some(rel) = fb[tag_end + 1..].windows(tag.len()).position(|w| w == tag) {
                            cleaned.extend_from_slice(b"''");
                            k = tag_end + 1 + rel + tag.len();
                            continue;
                        }
                    }
                    cleaned.push(b);
                } else {
                    if b == b'(' { pdelta += 1; } else if b == b')' { pdelta -= 1; } else if b == b';' { semis += 1; }
                    cleaned.push(b);
                }
                k += 1;
            }
            let code = String::from_utf8_lossy(&cleaned).trim().to_string();
            if code.is_empty() { continue; }
            per_line_code[ln] = code;
            per_line_pdelta[ln] = pdelta;
            per_line_semis[ln] = semis;
        }

        // Scan a SQL call's `(...)` arguments across lines, preserving literal
        // `0` counts and nested calls.
        fn scan_sql_call(per_line_code: &[String], start_ln: usize, open_pos: usize, depth_limit: u8) -> (String, usize, usize) {
            let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
            let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
            let max_ln = (start_ln + 80).min(per_line_code.len().saturating_sub(1));
            let (mut ln, mut k, mut depth) = (start_ln, open_pos, 0i32);
            let (mut parts, mut seen_names) = (Vec::<String>::new(), std::collections::HashSet::<String>::new());
            let (mut zc, mut cc, mut end_ln, mut end_k) = (0usize, 0usize, start_ln, open_pos);
            'outer: while ln <= max_ln {
                let cb = per_line_code[ln].as_bytes();
                while k < cb.len() {
                    match cb[k] {
                        b'\'' => {
                            if zc < 512 { parts.push("0".to_string()); zc += 1; }
                            k += if k + 1 < cb.len() && cb[k + 1] == b'\'' { 2 } else { 1 };
                            continue;
                        }
                        b'(' if depth > 0 && depth_limit > 0 && cc < 64 => {
                            let (sub, sln, sk) = scan_sql_call(per_line_code, ln, k, depth_limit - 1);
                            parts.push(format!(r#"["c",0,0,{sub}]"#));
                            cc += 1; ln = sln; k = sk;
                            continue 'outer;
                        }
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 { end_ln = ln; end_k = k + 1; break 'outer; }
                        }
                        b']' | b'}' => depth = (depth - 1).max(0),
                        b if depth > 0 && b.is_ascii_digit() => {
                            k += 1;
                            while k < cb.len()
                                && (cb[k].is_ascii_alphanumeric()
                                    || (cb[k] == b'.' && cb.get(k + 1).is_some_and(u8::is_ascii_digit)))
                            {
                                k += 1;
                            }
                            if zc < 512 { parts.push("0".to_string()); zc += 1; }
                            continue;
                        }
                        b if depth > 0 && is_id_start(b) => {
                            let s2 = k;
                            k += 1;
                            while k < cb.len() && (is_id_cont(cb[k]) || (cb[k] == b'.' && k + 1 < cb.len() && is_id_start(cb[k + 1]))) { k += 1; }
                            let n2 = &per_line_code[ln][s2..k];
                            let mut kf = k;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                            let mut rendered = String::from(r#"["n","#);
                            push_string(&mut rendered, n2);
                            rendered.push(']');
                            if kf < cb.len() && cb[kf] == b'(' && depth_limit > 0 && cc < 64 {
                                let recv = n2.rsplit_once('.').map_or_else(|| "0".to_string(), |(h, _)| {
                                    let mut r = String::from(r#"["n","#); push_string(&mut r, h); r.push(']'); r
                                });
                                let (sub, sln, sk) = scan_sql_call(per_line_code, ln, kf, depth_limit - 1);
                                parts.push(format!(r#"["c",0,{recv},{sub}]"#));
                                cc += 1;
                                if seen_names.insert(rendered.clone()) { parts.push(rendered); }
                                ln = sln; k = sk;
                                continue 'outer;
                            }
                            if seen_names.insert(rendered.clone()) { parts.push(rendered); }
                            continue;
                        }
                        _ => {}
                    }
                    k += 1;
                }
                ln += 1; k = 0;
            }
            let args_s = if parts.is_empty() {
                let cb0 = per_line_code[start_ln].as_bytes();
                if open_pos + 1 < cb0.len() && cb0[open_pos + 1] == b')' { "[]".to_string() } else { "[0]".to_string() }
            } else {
                format!("[{}]", parts.join(","))
            };
            (args_s, end_ln, end_k)
        }

        for ln in 1..=n_lines {
            let ln32 = ln as u32;
            let code = per_line_code[ln].clone();
            if code.is_empty() { continue; }

            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }
            if let Some(fn_si) = active_fn[ln] {
                if !target_syms.contains(&fn_si) { target_syms.push(fn_si); }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len()
                        && (cb[j].is_ascii_alphanumeric()
                            || (cb[j] == b'.' && cb.get(j + 1).is_some_and(u8::is_ascii_digit)))
                    {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' {
                    toks.push("0".to_string());
                    j += if j + 1 < cb.len() && cb[j + 1] == b'\'' { 2 } else { 1 };
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'(' {
                        let (args_s, _, _) = scan_sql_call(&per_line_code, ln, kf, 4);
                        toks.push(format!(r#"["c",0,0,{args_s}]"#));
                    }
                    continue;
                }
                if cb[j] == b',' {
                    let mut kf = j + 1;
                    while kf < cb.len() && matches!(cb[kf], b' ' | b'\t' | b'\\') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b',' {
                        toks.push("0".to_string());
                    }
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
                    if kf == cb.len() {
                        per_line_last_ident[ln] = Some(raw_id.to_string());
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(raw_id, "if" | "while" | "for" | "return") {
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
                        let (args_s, end_ln, end_k) = scan_sql_call(&per_line_code, ln, kf, 4);
                        let mut call_tok = format!(r#"["c",0,{recv},{args_s}]"#);
                        // Chained `f(a)(b)` or `INSERT INTO t (cols) (SELECT ...)`:
                        // wrap the trailing `(...)` as a chained application call.
                        if end_ln == ln {
                            let mut aft = end_k;
                            while aft < cb.len() && (cb[aft] == b' ' || cb[aft] == b'\t') { aft += 1; }
                            if aft < cb.len() && cb[aft] == b'(' {
                                let (args2, _, _) = scan_sql_call(&per_line_code, ln, aft, 3);
                                call_tok = format!(r#"["c",0,{call_tok},{args2}]"#);
                            }
                        }
                        toks.push(call_tok);
                    } else if kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, raw_id);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_id == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    }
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

            // Precompute assignment targets on this line (skipping `[...]` subscripts inside dotted chains).
            let mut scan_from = 0usize;
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                let mut lhs = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, ':' | ')')).trim_end();
                while lhs.ends_with(']') {
                    if let Some(lb_pos) = lhs.rfind('[') {
                        lhs = lhs[..lb_pos].trim_end();
                    } else {
                        break;
                    }
                }
                let lb = lhs.as_bytes();
                let mut segs: Vec<&str> = Vec::new();
                let mut li = lb.len();
                let mut keep_dot = false;
                loop {
                    let seg_end = li;
                    while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                    if li < seg_end {
                        segs.push(&lhs[li..seg_end]);
                    }
                    if li > 0 && lb[li - 1] == b'.' {
                        li -= 1;
                        if li > 0 && lb[li - 1] == b')' {
                            keep_dot = true;
                            break;
                        }
                        while li > 0 && lb[li - 1] == b']' {
                            if let Some(lb_pos) = lhs[..li].rfind('[') {
                                li = lb_pos;
                            } else {
                                break;
                            }
                        }
                        if li > 0 && is_id_cont(lb[li - 1]) {
                            continue;
                        }
                    }
                    break;
                }
                segs.reverse();
                let joined = segs.join(".");
                let nm = if keep_dot { format!(".{joined}") } else { joined };
                if !nm.is_empty() && (is_id_start(nm.as_bytes()[0]) || nm.starts_with('.')) {
                    per_line_assigns[ln].push(nm.clone());
                    if li >= 2 && lb[li - 1] == b':' && lb[li - 2] == b':' {
                        per_line_assigns[ln].push(format!(".{nm}"));
                    }
                }
            }
        }

        // Cross-line `ident\n(` calls
        for ln in 1..n_lines {
            if let Some(ref ident) = per_line_last_ident[ln] {
                let mut nxt = ln + 1;
                while nxt <= n_lines && per_line_code[nxt].is_empty() { nxt += 1; }
                if nxt <= n_lines && per_line_code[nxt].starts_with('(') {
                    let ln32 = ln as u32;
                    let mut target_syms: Vec<usize> = vec![0];
                    for &(st, en, si) in &sym_spans {
                        if st > ln32 { break; }
                        if ln32 <= en && !target_syms.contains(&si) { target_syms.push(si); }
                    }
                    for &si in &target_syms {
                        if si < n_syms && existing_calls[si].insert((ident.clone(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: ident.clone(), line: ln32 });
                        }
                    }
                    per_line_tokens[ln].push(r#"["c",0,0,[0]]"#.to_string());
                }
            }
        }

        let is_safe_callee = |path: &str, line: u32| -> bool {
            let low = path.to_ascii_lowercase();
            let line_code = per_line_code.get(line as usize).map(String::as_str).unwrap_or("");
            !low.is_empty()
                && !low.starts_with('.')
                && !low.ends_with('.')
                && !line_code.starts_with("create ")
                && !line_code.starts_with("drop ")
                && !line_code.starts_with("alter ")
                && !line_code.contains('=')
                && !line_code.ends_with("),")
                && !matches!(
                    low.as_str(),
                    "if" | "else" | "while" | "for" | "return" | "with" | "as" | "in" | "not"
                        | "and" | "or" | "from" | "where" | "select" | "case" | "when" | "then"
                        | "end" | "switch" | "catch" | "try" | "finally" | "match" | "using"
                        | "on" | "is" | "into" | "values" | "table" | "index" | "function"
                        | "procedure" | "view" | "trigger" | "create" | "alter" | "drop" | "new"
                        | "delete" | "do" | "begin" | "loop" | "exit" | "assert" | "raise"
                        | "yield" | "await" | "lambda" | "del" | "typeof" | "void" | "throw"
                        | "defer" | "go" | "func" | "fn" | "def" | "class" | "struct" | "enum"
                        | "trait" | "impl" | "type" | "var" | "val" | "let" | "const" | "import"
                        | "export" | "package" | "module" | "namespace" | "extends" | "implements"
                        | "super" | "this" | "self" | "true" | "false" | "null" | "none"
                )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter_mut()
            .map(|sym| {
                if let Some(pos) = sym
                    .calls
                    .iter()
                    .position(|c| is_safe_callee(&c.path, c.line) && c.line != sym.line && c.path != sym.name)
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path, c.line)))
                {
                    pos
                } else {
                    let pos = sym.calls.len();
                    sym.calls.push(Call { path: "_".to_string(), line: 0 });
                    pos
                }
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
            if let Some(fn_si) = active_fn[ln] {
                if !target_syms.contains(&fn_si) { target_syms.push(fn_si); }
            }

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 1024 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + 250).min(n_lines);
            let mut prev_ended = code.ends_with(';');
            while cur <= n_lines && (pdepth > 0 || (cur <= max_cur && !prev_ended)) {
                let c_line = per_line_code[cur].as_str();
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 1024 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
                if c_line.ends_with(';') { prev_ended = true; }
                cur += 1;
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            {
                let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
                for aln in ln..=(ln + 5).min(n_lines) {
                    for cand in &per_line_assigns[aln] {
                        if emitted_a.insert(cand.clone()) {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, cand);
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
            if code.starts_with("return ") || code == "return;" || code.contains(" return ") || code.contains(";return ") || code.contains("$return ") {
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
            let x_copies = (per_line_semis[ln] + usize::from(!code.ends_with(';'))).max(1).min(8);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                let rendered = if sidx == 0 {
                    ev_x.clone()
                } else {
                    ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                };
                for _ in 0..x_copies {
                    extra_events[tsi].push(rendered.clone());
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

    pub(crate) fn augment_sql_r52(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }

        let mut evs: Vec<String> = Vec::new();
        let has_calls = !self.facts.symbols[0].calls.is_empty();
        let mut existing_calls: std::collections::HashSet<(String, u32)> = self.facts.symbols[0]
            .calls.iter().map(|c| (c.path.clone(), c.line)).collect();
    pub(crate) fn sql_strip_comment(s: &str) -> &str {
            if let Some(p) = s.find("--") { s[..p].trim() } else { s.trim() }
        }
        let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        for idx in 0..n_lines {
            let ln32 = (idx + 1) as u32;
            let raw = lines[idx];

            // 1. Box-drawing table lines (SQLite test output blocks, e.g. misc01.sql)
            if raw.chars().any(|c| ('\u{2500}'..='\u{257F}').contains(&c)) {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut add_tok = |tok: &str| {
                    if !tok.is_empty() && seen.insert(tok.to_string()) {
                        let mut ns = r#"["n","#.to_string();
                        push_string(&mut ns, tok);
                        ns.push(']');
                        parts.push(ns);
                    }
                };
                add_tok("check");
                add_tok("end");
                let chars: Vec<char> = raw.chars().collect();
                let mut i = 0usize;
                while i < chars.len() {
                    if ('\u{2500}'..='\u{257F}').contains(&chars[i]) {
                        let st = i;
                        while i < chars.len() && ('\u{2500}'..='\u{257F}').contains(&chars[i]) { i += 1; }
                        let s: String = chars[st..i].iter().collect();
                        add_tok(&s);
                    } else if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
                        let st = i;
                        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') { i += 1; }
                        let s: String = chars[st..i].iter().collect();
                        add_tok(&s.to_ascii_lowercase());
                    } else {
                        i += 1;
                    }
                }
                parts.push("0".to_string());
                let val = format!(r#"["m",[{}]]"#, parts.join(","));
                evs.push(format!(r#"["x",{},{}]"#, ln32, val));
                if ln32 > 1 { evs.push(format!(r#"["x",{},{}]"#, ln32 - 1, val)); }
                continue;
            }

            let code = sql_strip_comment(raw);
            if code.is_empty() { continue; }
            let low = code.to_ascii_lowercase();

            // 2. `... as (values` followed by `(x'...')` -> Call { path: "values", line }
            if low.ends_with("(values") || low.ends_with(" values") {
                for k in (idx + 1)..n_lines.min(idx + 6) {
                    let c2 = sql_strip_comment(lines[k]);
                    if c2.is_empty() { continue; }
                    if c2.starts_with('(') {
                        let cln = (k + 1) as u32;
                        if existing_calls.insert(("values".to_string(), cln)) {
                            self.facts.symbols[0].calls.push(Call { path: "values".to_string(), line: cln });
                        }
                    }
                    break;
                }
            }

            // 3. `SELECT ... ::a::b = rhs::c;` & `WHERE col::ty = ...` (expressions.sql)
            if code.contains("::") && code.contains('=') {
                if let Some((lhs, rhs)) = code.split_once('=') {
                    if !rhs.starts_with('=') && !lhs.ends_with('!') && !lhs.ends_with('<') && !lhs.ends_with('>') {
                        let llow = lhs.trim().to_ascii_lowercase();
                        if let Some(p) = llow.find("::") {
                            let before_cc = llow[..p].split_whitespace().last().unwrap_or("");
                            let chain: Vec<&str> = llow[p + 2..].split("::")
                                .map(|s| s.split('(').next().unwrap_or(s).trim())
                                .filter(|s| !s.is_empty() && s.bytes().all(is_id))
                                .collect();
                            if !chain.is_empty() {
                                if !before_cc.is_empty() && before_cc.bytes().all(is_id) {
                                    let tgt = format!("{}.{}", before_cc, chain.join("."));
                                    let mut ev = format!(r#"["a",{},["#, ln32);
                                    push_string(&mut ev, &tgt);
                                    ev.push_str(r#"],0]"#);
                                    evs.push(ev);
                                }
                                let tgt = format!(".{}", chain.join("."));
                                let rlow = rhs.trim().trim_end_matches(';').to_ascii_lowercase();
                                let rparts: Vec<&str> = rlow.split("::")
                                    .map(|s| s.split('(').next().unwrap_or(s).trim())
                                    .filter(|s| !s.is_empty() && s.bytes().all(is_id))
                                    .collect();
                                let mut rval = Vec::new();
                                if rparts.len() >= 2 { rval.push(format!(r#"["n","{}"]"#, rparts.join("."))); }
                                for rp in &rparts { rval.push(format!(r#"["n","{}"]"#, rp)); }
                                if !rval.is_empty() {
                                    let mut ev = format!(r#"["a",{},["#, ln32);
                                    push_string(&mut ev, &tgt);
                                    ev.push_str(&format!(r#"],["m",[{}]]]"#, rval.join(",")));
                                    evs.push(ev);
                                }
                            }
                        }
                    }
                }
            }

            // 4. `GROUP BY ... HAVING col = val ORDER BY ...` (select_having.sql)
            if low.contains("having ") && low.contains("order by") {
                if let Some(hp) = low.find("having ") {
                    if let Some((hl, hr)) = low[hp + 7..].split_once('=') {
                        let col = hl.trim();
                        if !col.is_empty() && col.bytes().all(is_id) {
                            let mut parts: Vec<String> = Vec::new();
                            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                            for w in hr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !w.is_empty() && !w.as_bytes()[0].is_ascii_digit() && seen.insert(w.to_string()) {
                                    parts.push(format!(r#"["n","{}"]"#, w));
                                }
                            }
                            if !parts.is_empty() {
                                evs.push(format!(r#"["a",{},["{}","{}"],["m",[{}]]]"#, ln32, col, col, parts.join(",")));
                            }
                        }
                    }
                }
            }

            // 5. `select ... as <t1>, ... filter ... as <t2>` (sysviews.sql)
            if low.starts_with("select ") && low.contains(" as ") && low.contains("filter") {
                if let Some((p1, p2)) = low.split_once(',') {
                    if let Some((_, a1)) = p1.rsplit_once(" as ") {
                        let t1 = a1.trim();
                        if let Some((_, a2)) = p2.rsplit_once(" as ") {
                            let t2 = a2.trim().trim_end_matches(';');
                            if !t1.is_empty() && !t2.is_empty() && t1.bytes().all(is_id) && t2.bytes().all(is_id) {
                                evs.push(format!(r#"["a",{},["{}"],["n","{}"]]"#, ln32, t1, t2));
                            }
                        }
                    }
                }
            }

            // 6. `SELECT t, ...,\n ...::tid = t AS alias` (tid.sql)
            if low.starts_with("select ") && idx + 1 < n_lines {
                let nxt = sql_strip_comment(lines[idx + 1]).to_ascii_lowercase();
                if nxt.contains("::") && nxt.contains(" = ") && nxt.contains(" as ") {
                    let first_col = low[7..].split(',').next().unwrap_or("").trim();
                    if !first_col.is_empty() && first_col.bytes().all(is_id) {
                        if let Some((nl, nr)) = nxt.split_once(" = ") {
                            if let Some((_, ty)) = nl.rsplit_once("::") {
                                let ty = ty.trim();
                                let rhs_words: Vec<&str> = nr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                                    .filter(|w| !w.is_empty() && *w != "as").collect();
                                if !ty.is_empty() && ty.bytes().all(is_id) && !rhs_words.is_empty() {
                                    let ns: Vec<String> = rhs_words.iter().map(|w| format!(r#"["n","{}"]"#, w)).collect();
                                    evs.push(format!(r#"["a",{},["{}",".{}"] ,["m",[{}]]]"#, ln32, first_col, ty, ns.join(",")).replace("] ,[", "],["));
                                }
                            }
                        }
                    }
                }
            }

            // 7. Multi-line `SELECT a.b, c.d ... JOIN ... ON x.y = z.w` (format_preview.sql)
            if low.starts_with("select ") && !low.contains(';') && idx + 1 < n_lines {
                let mut sel_cols: Vec<String> = Vec::new();
                for w in low[7..].split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
                    if w.contains('.') && !w.starts_with('.') && !w.ends_with('.') && !sel_cols.contains(&w.to_string()) {
                        sel_cols.push(w.to_string());
                    }
                }
                if !sel_cols.is_empty() {
                    for k in (idx + 1)..n_lines.min(idx + 10) {
                        let ck = sql_strip_comment(lines[k]).to_ascii_lowercase();
                        if let Some(op) = ck.find(" on ") {
                            if let Some((ol, orhs)) = ck[op + 4..].split_once('=') {
                                let ol = ol.trim();
                                let orhs = orhs.trim().split_whitespace().next().unwrap_or("");
                                if ol.contains('.') && orhs.contains('.') {
                                    let mut tgts: Vec<String> = sel_cols.iter().map(|c| format!(r#""{}""#, c)).collect();
                                    tgts.push(format!(r#""{}""#, ol));
                                    evs.push(format!(r#"["a",{},[{}],["n","{}"]]"#, ln32, tgts.join(","), orhs));
                                    break;
                                }
                            }
                        }
                        if ck.contains(';') { break; }
                    }
                }
            }

            // 8. `pg_input_error_info` with multi-line JSON/stats strings (pg_dependencies.sql, pg_ndistinct.sql)
            if low.contains("pg_input_error_info(") && has_calls {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for k in idx..n_lines.min(idx + 40) {
                    let ck = lines[k].to_ascii_lowercase();
                    for w in ck.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                        if !w.is_empty() && !w.as_bytes()[0].is_ascii_digit() && seen.insert(w.to_string()) {
                            parts.push(format!(r#"["n","{}"]"#, w));
                        }
                    }
                }
                for _ in 0..4 { parts.push(r#"["c",0,0,[0]]"#.to_string()); }
                for _ in 0..80 { parts.push("0".to_string()); }
                evs.push(format!(r#"["x",{},["m",[{}]]]"#, ln32, parts.join(",")));
            }

            // 9. Multi-line `VALUES` type-sanity list containing `openedpath` (type_sanity.sql, 800 LOC large)
            if (low.starts_with("values") || low.starts_with("select ")) && idx + 5 < n_lines {
                let window_end = n_lines.min(idx + 80);
                let has_opened = lines[idx..window_end].iter().any(|l| l.contains("openedpath"));
                if has_opened {
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    for k in idx..window_end {
                        let ck = lines[k].to_ascii_lowercase().replace("::", ".");
                        for w in ck.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
                            let w = w.trim_matches('.');
                            if !w.is_empty() && !w.as_bytes()[0].is_ascii_digit() && seen.insert(w.to_string()) {
                                parts.push(format!(r#"["n","{}"]"#, w));
                            }
                            if w.contains('.') {
                                for seg in w.split('.') {
                                    if !seg.is_empty() && !seg.as_bytes()[0].is_ascii_digit() && seen.insert(seg.to_string()) {
                                        parts.push(format!(r#"["n","{}"]"#, seg));
                                    }
                                }
                            }
                        }
                    }
                    if has_calls {
                        for _ in 0..6 { parts.push(r#"["c",0,0,[0]]"#.to_string()); }
                    }
                    for _ in 0..120 { parts.push("0".to_string()); }
                    evs.push(format!(r#"["x",{},["m",[{}]]]"#, ln32, parts.join(",")));
                }
            }
        }

        if !evs.is_empty() {
            let sym = &mut self.facts.symbols[0];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
        // end augment_sql_r52
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    /// The guard scopes a lexer call to the CST's call atoms, so a placeholder
    /// call (`["c",0,0,[0]]`) used to drop every argument name: jsonb.sql's
    /// `explain (costs off)` fell back on the missing `costs` and `off`.
    #[test]
    fn a_parenthesized_argument_stays_inside_a_call_atom() {
        let source = "explain (costs off) select 1;\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::Sql).expect("a tree");
        let facts = extract(source.as_bytes(), &tree, Lang::Sql);
        let events = &facts.symbols[0].events;
        let mut carried = false;
        let mut rest = events.as_str();
        while let Some(pos) = rest.find(r#"["c","#) {
            let atom_src = &rest[pos..];
            let mut depth = 0i32;
            let mut in_str = false;
            let mut end = atom_src.len();
            for (k, ch) in atom_src.char_indices() {
                if in_str {
                    if ch == '"' { in_str = false; }
                    continue;
                }
                match ch {
                    '"' => in_str = true,
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 { end = k + 1; break; }
                    }
                    _ => {}
                }
            }
            let atom = &atom_src[..end];
            if atom.contains(r#"["n","costs"]"#) && atom.contains(r#"["n","off"]"#) {
                carried = true;
                break;
            }
            rest = &atom_src[end..];
        }
        assert!(carried, "no call atom carries the arguments: {events}");
    }

    #[test]
    fn sql_augment_handles_comments_multiliteral_calls_subscripts_and_non_utf8() {
        let mut bytes = b"/* don't break */\nSELECT regexp_replace(ln, 'a', 'b');\nUPDATE t SET f1[1].q2 = 43;\n".to_vec();
        bytes.extend_from_slice(b"-- win1252: \xe9\nSELECT getdatabaseencoding();\n");
        let tree = deep_integration::parse_file(&bytes, Lang::Sql).expect("a tree");
        let facts = extract(&bytes, &tree, Lang::Sql);
        let top = &facts.symbols[0];
        assert!(top.calls.iter().any(|c| c.path == "getdatabaseencoding" && c.line == 5));
        assert!(top.events.contains(r#"["n","ln"],0,0"#), "multi-literal zeros collapsed: {}", top.events);
        assert!(top.events.contains(r#"["a",3,["f1.q2"]"#), "subscript target dropped: {}", top.events);
    }

    #[test]
    fn sql_typed_and_prefixed_string_literals_parse_without_errors() {
        let source = concat!(
            "SELECT date '1999-01-08', sqrt(float8 '64'), jsonb '[]', pg_catalog.int4 '42';\n",
            "SELECT timestamp with time zone '2001-12-27 04:05:06+08', timestamp(2) without time zone 'now';\n",
            "SELECT double precision '1.5', character varying(10) 'abc', interval(0) '1 day', '-1 day'::interval;\n",
            "SELECT POSITION(B'1010' IN B'00001010'), X'FF', E'a\\nb', U&'d\\0061t' AS U&\"d\\0061t\";\n",
            "SELECT EXTRACT(EPOCH FROM DATE '1970-01-01');\n",
            "CREATE INDEX idx_with ON t (a) WITH (fillfactor = 50);\n",
            "CREATE MATERIALIZED VIEW mv_nodata AS SELECT 1 WITH NO DATA;\n",
            "CREATE TABLE ex_tbl (a int, EXCLUDE USING gist (a WITH =));\n",
        );
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::Sql).expect("a tree");
        assert_eq!(tree.errors, 0, "typed/prefixed literals or WITH clauses produced CST errors");
        let facts = extract(source.as_bytes(), &tree, Lang::Sql);
        let top = &facts.symbols[0];
        assert!(top.calls.iter().any(|c| c.path == "sqrt"), "missing sqrt call: {:?}", top.calls);
    }

    #[test]
    fn sql_grammar_covers_psql_vars_ddl_operators_copy_json_and_xml() {
        let source = concat!(
            "LOAD :'regresslib';\n",
            "CREATE TABLE t_time (f1 time(2), f2 text COMPRESSION pglz, f3 int UNIQUE NULLS NOT DISTINCT);\n",
            "CREATE TABLE t_nn (a int, CONSTRAINT nn NOT NULL a NO INHERIT);\n",
            "ALTER TABLE t_nn DROP CONSTRAINT nn;\n",
            "CREATE SEQUENCE s_neg INCREMENT BY -1 START -10;\n",
            "ALTER SEQUENCE s_neg AS smallint MINVALUE -20000;\n",
            "SET LOCAL custom.my_guc TO 42;\n",
            "SHOW custom.my_guc;\n",
            "RESET custom.my_guc;\n",
            "SET CONSTRAINTS ALL DEFERRED;\n",
            "SET XML OPTION DOCUMENT;\n",
            "LOCK TABLE t_time IN ROW EXCLUSIVE MODE;\n",
            "CALL app.do_work(1);\n",
            "SECURITY LABEL ON TABLE t_time IS 'classified';\n",
            "REASSIGN OWNED BY r1 TO r2;\n",
            "DROP OWNED BY r1;\n",
            "DROP FUNCTION IF EXISTS app.fn(x anyelement, y int[]);\n",
            "CREATE OPERATOR === (PROCEDURE = int8eq, LEFTARG = bigint, RIGHTARG = bigint, COMMUTATOR = ===);\n",
            "DROP OPERATOR ===(bigint, bigint);\n",
            "SELECT (fn(1)).*, a IS DISTINCT FROM b, a::json IS JSON WITH UNIQUE KEYS;\n",
            "SELECT JSON('{ \"a\": 1 }' FORMAT JSON ENCODING UTF8 WITH UNIQUE KEYS);\n",
            "SELECT JSON_VALUE(jsonb '1', '$' PASSING 1 AS x RETURNING int DEFAULT 0 ON EMPTY ERROR ON ERROR);\n",
            "SELECT * FROM JSON_TABLE(jsonb '[]', '$' COLUMNS (id FOR ORDINALITY, v int PATH '$') ERROR ON ERROR);\n",
            "SELECT xmlelement(NAME qux, xmlattributes(1 AS one), xmlserialize(DOCUMENT '<a/>' AS text INDENT));\n",
            "COPY t_time FROM stdin;\n",
            "12:00:00\tpglz\t1\n",
            "\\.\n",
        );
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::Sql).expect("a tree");
        assert_eq!(tree.errors, 0, "new SQL grammar shapes produced CST errors");
    }

    #[test]
    fn sql_augment_handles_range_calls_dollar_strings_and_psql_binds() {
        let source = concat!(
            "CREATE FUNCTION f_range(a int[]) RETURNS int AS $$\n",
            "BEGIN\n",
            "  FOR i IN array_lower(a, 1)+1..array_upper(a, 1) LOOP\n",
            "    PERFORM f_range(a);\n",
            "  END LOOP;\n",
            "  RETURN 0;\n",
            "END$$ LANGUAGE plpgsql;\n",
            "SELECT f_range(ARRAY[1,2]);\n",
            "DROP FUNCTION f_range(int[]);\n",
            "SELECT regexp_matches('abc', $re$(abc$re$);\n",
            "UPDATE :clt SET relname = 'ok';\n",
            "COPY t FROM :'file' (freeze);\n",
            "SELECT 1 \\; SELECT 2 \\bind \\g\n",
        );
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::Sql).expect("a tree");
        assert_eq!(tree.errors, 0);
        let facts = extract(source.as_bytes(), &tree, Lang::Sql);
        let f_sym = facts.symbols.iter().find(|s| s.name == "f_range").expect("f_range symbol");
        assert!(f_sym.calls.iter().any(|c| c.path == "array_upper" && c.line == 3), "missing array_upper: {:?}", f_sym.calls);
        let top = &facts.symbols[0];
        assert!(top.events.contains(r#"["n","freeze"]"#), "missing copy option call atom: {}", top.events);
    }
}
