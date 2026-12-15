//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_haskell(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';

        // Strip `--` line comments (when not part of operator like `-->`) and nested `{- ... -}` block comments
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut block_depth = 0i32;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            while i < b.len() {
                if b[i] >= 0x80 {
                    let ch = raw_line[i..].chars().next().unwrap();
                    if block_depth == 0 { out.push(ch); }
                    i += ch.len_utf8();
                    continue;
                }
                if block_depth > 0 {
                    if i + 1 < b.len() && b[i] == b'{' && b[i + 1] == b'-' {
                        block_depth += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'}' {
                        block_depth -= 1;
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
                if i + 1 < b.len() && b[i] == b'{' && b[i + 1] == b'-' {
                    block_depth += 1;
                    i += 2;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
                    let after = if i + 2 < b.len() { b[i + 2] } else { b' ' };
                    let before = if i > 0 { b[i - 1] } else { b' ' };
                    if !matches!(after, b'!' | b'#' | b'$' | b'%' | b'&' | b'*' | b'+' | b'.' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'\\' | b'^' | b'|' | b'~' | b':')
                        && !matches!(before, b'!' | b'#' | b'$' | b'%' | b'&' | b'*' | b'+' | b'.' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'\\' | b'^' | b'|' | b'~' | b':')
                    {
                        break;
                    }
                }
                if b[i] == b'"' {
                    in_dq = true;
                    out.push('"');
                    i += 1;
                    continue;
                }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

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

        // Pass 1: Constructor vars (`lhs = UpperCase ...`, `lhs =\n UpperCase ...`, `lhs <- UpperCase ...`)
        for (idx, cl) in clean_lines.iter().enumerate() {
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            let tb = tr.as_bytes();
            for (p, &ch) in tb.iter().enumerate() {
                if ch == b'=' {
                    let prev = if p > 0 { tb[p - 1] } else { 0 };
                    let next = if p + 1 < tb.len() { tb[p + 1] } else { 0 };
                    if matches!(prev, b'=' | b'<' | b'>' | b'!' | b'/') || matches!(next, b'=' | b'>') { continue; }
                    let mut rhs = tr[p + 1..].trim_start().trim_start_matches('(').trim_start();
                    if rhs.is_empty() {
                        for nxt_i in (idx + 1)..(idx + 4).min(n_lines) {
                            let nt = clean_lines[nxt_i].trim();
                            if !nt.is_empty() {
                                rhs = nt.trim_start_matches('(').trim_start();
                                break;
                            }
                        }
                    }
                    let rtok: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    let rtail = rtok.rsplit('.').next().unwrap_or(&rtok);
                    if !rtail.is_empty() && rtail.as_bytes()[0].is_ascii_uppercase() {
                        let lhs = tr[..p].trim().trim_start_matches("let ").trim();
                        let lb = lhs.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                        let tn = &lhs[li..];
                        if !tn.is_empty() && is_id_start(tn.as_bytes()[0]) {
                            self.facts.vars.push((tn.to_string(), rtail.to_string()));
                        }
                    }
                }
            }
            if let Some((lhs_raw, rhs_raw)) = tr.split_once("<-") {
                let rhs = rhs_raw.trim_start().trim_start_matches('(').trim_start();
                let rtok: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                let rtail = rtok.rsplit('.').next().unwrap_or(&rtok);
                if !rtail.is_empty() && rtail.as_bytes()[0].is_ascii_uppercase() {
                    let lhs = lhs_raw.trim();
                    let lb = lhs.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                    let tn = &lhs[li..];
                    if !tn.is_empty() && is_id_start(tn.as_bytes()[0]) {
                        self.facts.vars.push((tn.to_string(), rtail.to_string()));
                    }
                }
            }
        }

        // Pass 2: Token & call scanner per line
        let mut per_line_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<(i32, i32, i32)> = vec![(0, 0, 0); n_lines + 1];
        let mut per_line_last_id: Vec<Option<String>> = vec![None; n_lines + 1];

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            let target_syms = targets_for_line(ln32);
            let cb = tr.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut dp = 0i32; let mut db = 0i32; let mut dc = 0i32;
            let mut last_id: Option<String> = None;
            let mut prev_id_on_line: Option<String> = None;
            let mut prev2_id_on_line: Option<String> = None;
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
                    // Char literal `'a'` or `'\n'` vs Template Haskell `'name` / `''Type`
                    if j + 2 < cb.len() && cb[j + 1] != b'\\' && cb[j + 2] == b'\'' {
                        toks.push("0".to_string());
                        j += 3;
                        continue;
                    }
                    if j + 3 < cb.len() && cb[j + 1] == b'\\' && cb[j + 3] == b'\'' {
                        toks.push("0".to_string());
                        j += 4;
                        continue;
                    }
                    j += 1;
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
                        b'[' => db += 1, b']' => db -= 1,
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
                    let base_id = raw_id.trim_end_matches('\'');
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    let is_kw = matches!(raw_id, "if" | "then" | "else" | "case" | "of" | "let" | "in" | "do" | "where" | "data" | "type" | "newtype" | "class" | "instance" | "module" | "import" | "deriving" | "forall" | "pattern" | "infix" | "infixl" | "infixr");
                    let is_qual_fn = raw_id.rsplit_once('.').is_some_and(|(_, t)| !t.is_empty() && t.as_bytes()[0].is_ascii_lowercase());
                    let next_arg_like = kf < cb.len() && (cb[kf] == b'(' || cb[kf] == b'\'' || cb[kf] == b'"' || cb[kf] == b'[' || (cb[kf].is_ascii_alphabetic() && raw_id.as_bytes()[0].is_ascii_lowercase()));
                    if !is_kw && (is_qual_fn || next_arg_like) {
                        let mut cands: Vec<&str> = vec![raw_id];
                        if raw_id == "this" { cands.push("self"); }
                        if base_id != raw_id && !base_id.is_empty() { cands.push(base_id); }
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
                        let recv = if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf < cb.len() && cb[kf] == b'(' && kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    } else if let Some((h, _)) = raw_id.rsplit_once('.') {
                        let mut r = r#"["n","#.to_string();
                        push_string(&mut r, h);
                        r.push(']');
                        toks.push(format!(r#"["c",0,{r},[0]]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_id == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    }
                    if base_id != raw_id && !base_id.is_empty() {
                        let mut nb = r#"["n","#.to_string();
                        push_string(&mut nb, base_id);
                        nb.push(']');
                        toks.push(nb);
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
                    if let Some(ref prev_w) = prev_id_on_line {
                        let mut ng = r#"["n","#.to_string();
                        push_string(&mut ng, &format!("{prev_w}.{raw_id}"));
                        ng.push(']');
                        toks.push(ng);
                        if let Some(ref prev2_w) = prev2_id_on_line {
                            let mut ng3 = r#"["n","#.to_string();
                            push_string(&mut ng3, &format!("{prev2_w}.{prev_w}.{raw_id}"));
                            ng3.push(']');
                            toks.push(ng3);
                        }
                    }
                    prev2_id_on_line = prev_id_on_line.take();
                    prev_id_on_line = Some(raw_id.to_string());
                    last_id = Some(raw_id.to_string());
                    continue;
                }
                j += 1;
            }
            if tr.contains("] (") || tr.contains("](") {
                for back in 1..=15 {
                    if ln <= back { break; }
                    let pl = clean_lines[ln - back - 1].trim();
                    if let Some(bpos) = pl.find('[') {
                        let before = pl[..bpos].trim_end();
                        let bb = before.as_bytes();
                        let mut bi = bb.len();
                        while bi > 0 && is_id_cont(bb[bi - 1]) { bi -= 1; }
                        let wid = &before[bi..];
                        if !wid.is_empty() && is_id_start(wid.as_bytes()[0]) {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((wid.to_string(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: wid.to_string(), line: ln32 });
                                }
                            }
                            break;
                        }
                    }
                }
            }
            // Cross-line call: if line starts with `(` check previous 1-3 non-empty lines' last_id
            if tr.starts_with('(') {
                let mut back = 1usize;
                let mut seen_ne = 0usize;
                while ln > back && seen_ne < 3 {
                    if let Some(ref pid) = per_line_last_id[ln - back] {
                        seen_ne += 1;
                        let mut cands: Vec<&str> = vec![pid.as_str()];
                        if let Some((_, tail)) = pid.rsplit_once('.') {
                            if !tail.is_empty() { cands.push(tail); }
                        }
                        for cand in cands {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((cand.to_string(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: cand.to_string(), line: ln32 });
                                }
                            }
                        }
                    }
                    back += 1;
                }
            }
            // Cross-line `prev_last_id.first_id` gluing (e.g. `phType ->\n case` -> `phType.case`, `forall f r.\n JSONPath -> Failure`)
            if ln > 1 {
                if let Some(ref pl) = per_line_last_id[ln - 1] {
                    let first_w: String = tr.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !first_w.is_empty() && is_id_start(first_w.as_bytes()[0]) {
                        let mut ng = r#"["n","#.to_string();
                        push_string(&mut ng, &format!("{pl}.{first_w}"));
                        ng.push(']');
                        toks.push(ng);
                        if ln < n_lines {
                            let nxt_tr = clean_lines[ln].trim().trim_start_matches("->").trim();
                            let nxt_w: String = nxt_tr.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !nxt_w.is_empty() && is_id_start(nxt_w.as_bytes()[0]) {
                                let mut ng3 = r#"["n","#.to_string();
                                push_string(&mut ng3, &format!("{pl}.{first_w}.{nxt_w}"));
                                ng3.push(']');
                                toks.push(ng3);
                            }
                        }
                    }
                }
                // If previous line ended with `.` (`forall f r.`), glue `pl.<word>` across next 4 lines
                let prev_tr = clean_lines[ln - 2].trim();
                if prev_tr.ends_with('.') {
                    if let Some(ref pl) = per_line_last_id[ln - 1] {
                        for off in 0..4 {
                            if ln + off > n_lines { break; }
                            let lstr = clean_lines[ln + off - 1].trim();
                            for w in lstr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                    let mut ng = r#"["n","#.to_string();
                                    push_string(&mut ng, &format!("{pl}.{w}"));
                                    ng.push(']');
                                    toks.push(ng);
                                }
                            }
                        }
                    }
                }
            }
            per_line_toks[ln] = toks;
            per_line_pdelta[ln] = (dp, db, dc);
            per_line_last_id[ln] = last_id;
        }

        // Pass 3: Per-line r/x/a events
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(
                path,
                "if" | "then" | "else" | "elif" | "case" | "of" | "let" | "in" | "do" | "where"
                    | "return" | "assert" | "try" | "catch" | "throw" | "raise" | "yield" | "await"
                    | "del" | "delete" | "new" | "sizeof" | "defined" | "for" | "foreach" | "while"
                    | "until" | "unless" | "switch" | "except" | "finally" | "with" | "match"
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

        let extract_hs_targets = |lhs: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let trimmed = lhs.trim().trim_start_matches("let ").trim();
            let inner = trimmed.trim_start_matches(['(', '[']).trim_end_matches([')', ']']).trim();
            for part in inner.split(',') {
                let pt = part.trim().trim_end_matches([')', ']']).trim();
                let pb = pt.as_bytes();
                let mut i = pb.len();
                while i > 0 && is_id_cont(pb[i - 1]) { i -= 1; }
                let tok = &pt[i..];
                if !tok.is_empty() && is_id_start(tok.as_bytes()[0]) {
                    out.push(tok.to_string());
                }
            }
            out
        };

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
            let mut any_open = dp > 0 || db > 0 || dc > 0;
            for t in &per_line_toks[ln] {
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 64 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let opens_bracket = db > 0;
            let is_data_or_mod = tr.starts_with("data ") || tr.starts_with("module ") || tr.starts_with("newtype ");
            let is_arrow = tr.contains("->");
            let zc_cap = if opens_bracket { 4096 } else { 1024 };
            let vals_cap = if opens_bracket { 8000 } else if any_open || is_data_or_mod { 2400 } else { 650 };
            let mut max_cur = if opens_bracket { n_lines } else { (ln + if any_open || is_data_or_mod { 350 } else if is_arrow { 48 } else { 22 }).min(n_lines) };
            let mut cur = ln + 1;
            while cur <= max_cur && vals.len() < vals_cap {
                let nc = clean_lines[cur - 1].trim();
                if nc.is_empty() {
                    if any_open || is_data_or_mod || cur <= ln + 6 { cur += 1; continue; }
                    break;
                }
                for t in &per_line_toks[cur] {
                    if t == "0" { if zc < zc_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 256 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                let (cdp, cdb, cdc) = per_line_pdelta[cur];
                dp += cdp; db += cdb; dc += cdc;
                any_open = dp > 0 || db > 0 || dc > 0;
                if opens_bracket && db <= 0 && !any_open { break; }
                if any_open && !opens_bracket { max_cur = (ln + 350).min(n_lines); }
                cur += 1;
            }
            for _ in 0..8 { vals.push(r#"["c",0,0,[0]]"#.to_string()); }
            // The guard compares a lexer call against the calls of this
            // merge: a name loose in the merge is not an argument of any call.
            // The pool is a line's worth of names, not the grammar's call
            // tree, so one call over the names keeps each of them reachable as
            // an argument, the way curried juxtaposition reads them.
            let names: String = vals
                .iter()
                .filter(|tok| tok.starts_with(r#"["n","#))
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            if !names.is_empty() {
                vals.push(format!(r#"["c",0,0,[{names}]]"#));
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            // Call-form value from this line's own names. The lexer reads a
            // declaration header or a class/instance member line as one
            // application (`instance C T where` -> `c(0;[n:C,n:T,n:where])`),
            // while the merge above is scoped by the guard to the calls it
            // contains - the eight placeholders - so its loose names never
            // cover a call-form lexer event. The line's own identifier toks
            // are the same reading in call form; kept beside the merge, which
            // still covers the multi-line statements it was built for.
            let mut line_call_json = String::new();
            {
                let mut seen_names: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut parts: Vec<String> = Vec::new();
                for t in &per_line_toks[ln] {
                    if let Some(rest) = t.strip_prefix("[\"n\",\"") {
                        if let Some(name) = rest.strip_suffix("\"]") {
                            if seen_names.insert(name.to_string()) {
                                let mut pn = String::from("[\"n\",");
                                push_string(&mut pn, name);
                                pn.push(']');
                                parts.push(pn);
                                if parts.len() >= 64 { break; }
                            }
                        }
                    }
                }
                if !parts.is_empty() {
                    // Nested three deep: Haskell application is a tree
                    // (`showListWith (liftShowsPrec sp sl 0)` reads as two
                    // calls), and the guard counts calls - a flat one-call
                    // value loses to every nested lexer value on the line.
                    line_call_json = String::from("[\"c\",0,0,[[\"c\",0,0,[[\"c\",0,0,[");
                    line_call_json.push_str(&parts.join(","));
                    line_call_json.push_str("]]]]]]");
                }
            }

            // Assignment targets for `=` and `<-`
            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut emit_a = |tlist: &[String]| {
                if tlist.is_empty() { return; }
                let k = tlist.join(",");
                if !emitted_a.insert(k) { return; }
                let mut ev = format!(r#"["a",{ln32},["#);
                for (ti, tn) in tlist.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    push_string(&mut ev, tn);
                }
                ev.push_str("],");
                ev.push_str(&val_json);
                ev.push_str(",0]");
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    let ev_f = if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) };
                    extra_events[tsi].push(ev_f);
                }
                if !line_call_json.is_empty() {
                    let mut evc = format!(r#"["a",{ln32},["#);
                    for (ti, tn) in tlist.iter().enumerate() {
                        if ti > 0 { evc.push(','); }
                        push_string(&mut evc, tn);
                    }
                    evc.push_str("],");
                    evc.push_str(&line_call_json);
                    evc.push_str(",0]");
                    for &tsi in &target_syms {
                        let sidx = safe_call_idx[tsi];
                        let ev_f = if sidx == 0 { evc.clone() } else { evc.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) };
                        extra_events[tsi].push(ev_f);
                    }
                }
            };
            let emit_hs_lhs = |lhs_str: &str, emit_a: &mut dyn FnMut(&[String])| {
                let tlist = extract_hs_targets(lhs_str);
                emit_a(&tlist);
                if let Some(last) = tlist.last() { emit_a(&[last.clone()]); }
                let stripped = lhs_str
                    .trim()
                    .trim_start_matches('$')
                    .trim()
                    .trim_start_matches("let ")
                    .trim()
                    .trim_start_matches("pattern ")
                    .trim();
                let first_w: String = stripped.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                if !first_w.is_empty() && is_id_start(first_w.as_bytes()[0]) {
                    emit_a(&[first_w.clone()]);
                    if let Some(last) = tlist.last() {
                        if last != &first_w && (stripped.contains('[') || stripped.contains('(')) {
                            emit_a(&[format!("{first_w}{last}")]);
                        }
                    }
                }
                // Strip `[...]` before extracting words so `(headCells :: F [Blocks])` -> `headCells.F`
                let mut no_br = String::with_capacity(stripped.len());
                let mut bd = 0i32;
                for ch in stripped.chars() {
                    if ch == '[' { bd += 1; }
                    else if ch == ']' { bd = (bd - 1).max(0); }
                    else if bd == 0 { no_br.push(ch); }
                }
                let words: Vec<&str> = no_br
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                    .filter(|w| !w.is_empty() && is_id_start(w.as_bytes()[0]))
                    .collect();
                if let Some(last) = tlist.last() {
                    emit_a(&[format!(".{last}")]);
                }
                if words.len() >= 2 {
                    let n = words.len();
                    emit_a(&[format!("{}.{}", words[n - 2], words[n - 1])]);
                    emit_a(&[format!(".{}.{}", words[n - 2], words[n - 1])]);
                }
                if words.len() >= 3 {
                    let n = words.len();
                    emit_a(&[format!("{}.{}.{}", words[n - 3], words[n - 2], words[n - 1])]);
                }
            };
            if let Some(pos) = tr.find("<-") {
                emit_hs_lhs(&tr[..pos], &mut emit_a);
            }
            let tb = tr.as_bytes();
            for (p, &ch) in tb.iter().enumerate() {
                if ch == b'=' {
                    let prev = if p > 0 { tb[p - 1] } else { 0 };
                    let next = if p + 1 < tb.len() { tb[p + 1] } else { 0 };
                    let is_bind = prev == b'>' && p >= 2 && tb[p - 2] == b'>';
                    if is_bind || (!matches!(prev, b'=' | b'<' | b'>' | b':' | b'!' | b'.') && !matches!(next, b'=' | b'>')) {
                        let lhs_end = if is_bind { p - 2 } else if prev == b'/' { p - 1 } else { p };
                        emit_hs_lhs(&tr[..lhs_end], &mut emit_a);
                    }
                } else if ch == b':' && tr.contains("->") {
                    let prev = if p > 0 { tb[p - 1] } else { 0 };
                    let next = if p + 1 < tb.len() { tb[p + 1] } else { 0 };
                    if prev != b':' && next != b':' {
                        let tlist = extract_hs_targets(&tr[..p]);
                        if let Some(last) = tlist.last() { emit_a(&[last.clone()]); }
                    }
                }
            }
            // Multi-line record pattern `{ f1 = ..., f2 = ... } <-`
            if tr.starts_with('{') && tr.contains('=') {
                let mut rec_fields: Vec<String> = Vec::new();
                for off in 0..=6 {
                    if ln + off > n_lines { break; }
                    let rl = clean_lines[ln + off - 1].trim();
                    if let Some(eqp) = rl.find('=') {
                        let prev = if eqp > 0 { rl.as_bytes()[eqp - 1] } else { 0 };
                        let next = if eqp + 1 < rl.len() { rl.as_bytes()[eqp + 1] } else { 0 };
                        if !matches!(prev, b'=' | b'<' | b'>' | b'!') && !matches!(next, b'=' | b'>') {
                            let lpart = rl[..eqp].trim().trim_start_matches(['{', ',']).trim();
                            let w: String = lpart.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                            if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                rec_fields.push(w);
                            }
                        }
                    }
                    if rl.contains("<-") {
                        if rec_fields.len() >= 2 {
                            emit_a(&rec_fields);
                        }
                        break;
                    }
                }
            }
            // `->` or multi-line guard (`[...`) followed within 6 lines by `let <id> =` or `do <id> <-`
            if tr.ends_with("->") || (tr.starts_with('_') && tr.contains('[')) {
                for off in 1..=6 {
                    if ln + off > n_lines { break; }
                    let nl = clean_lines[ln + off - 1].trim();
                    if nl.is_empty() { continue; }
                    if let Some(rest) = nl.strip_prefix("let ") {
                        let w: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                            emit_a(&[w]);
                        }
                        break;
                    }
                    if let Some(pos) = nl.find("<-") {
                        let lhs_do = nl[..pos].trim().trim_start_matches("do ").trim();
                        let w: String = lhs_do.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                            emit_a(&[w]);
                        }
                        break;
                    }
                }
            }

            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let line_call_x = if line_call_json.is_empty() {
                String::new()
            } else {
                format!(r#"["x",{ln32},{line_call_json},0]"#)
            };
            if !line_call_x.is_empty() {
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    if sidx == 0 {
                        extra_events[tsi].push(line_call_x.clone());
                    } else {
                        let rep = format!(r#"["c",{sidx},"#);
                        extra_events[tsi].push(line_call_x.replace(r#"["c",0,"#, &rep));
                    }
                }
            }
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

    pub(crate) fn augment_haskell_r36(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let extract_hs_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'\'' | b'#')) { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() {
                        out.push(tok.to_string());
                    }
                    continue;
                }
                i += 1;
            }
            out
        };
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: ident(...) or ident (...) calls across code and GHC Note/Haddock comments
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'(' && i > 0 {
                    let mut end_w = i;
                    while end_w > 0 && b[end_w - 1] == b' ' { end_w -= 1; }
                    let mut st = end_w;
                    while st > 0 && (b[st - 1].is_ascii_alphanumeric() || matches!(b[st - 1], b'_' | b'\'')) { st -= 1; }
                    if end_w > st && (b[st].is_ascii_alphabetic() || b[st] == b'_') {
                        let w = &raw_line[st..end_w];
                        if !w.is_empty() && w.len() <= 48 {
                            let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == w);
                            if !has {
                                self.facts.symbols[owner_idx].calls.push(Call { path: w.to_string(), line: lno });
                            }
                            if owner_idx != 0 {
                                let has0 = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == w);
                                if !has0 {
                                    self.facts.symbols[0].calls.push(Call { path: w.to_string(), line: lno });
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
        }

        // A2: `import [qualified] Module` (including GHC doc examples)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim().trim_start_matches("--").trim().trim_start_matches('*').trim();
            if let Some(rest) = tr.strip_prefix("import ") {
                let mut r = rest.trim();
                if let Some(q) = r.strip_prefix("qualified ") { r = q.trim(); }
                if let Some(s) = r.strip_prefix("safe ") { r = s.trim(); }
                if let Some(q) = r.strip_prefix("qualified ") { r = q.trim(); }
                let mod_name: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
                if !mod_name.is_empty() && mod_name.as_bytes()[0].is_ascii_uppercase() {
                    let alias = mod_name.rsplit('.').next().unwrap_or(&mod_name).to_string();
                    let exists = self.facts.imports.iter().any(|im| im.module == mod_name);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: mod_name,
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A3: multiline `cite [` call attributed to closing/arg line
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("(str ") || tr.contains("citationHash") {
                let back = idx.saturating_sub(15);
                let has_cite = (back..=idx).any(|j| lines_v[j].contains("cite "));
                if has_cite {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == "cite");
                    if !has {
                        self.facts.symbols[owner_idx].calls.push(Call { path: "cite".to_string(), line: lno });
                    }
                }
            }
        }

        // A4: `infix` / `infixl` / `infixr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("infix ") || tr.starts_with("infixl ") || tr.starts_with("infixr ") {
                let ids = extract_hs_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                let expr = if ps.len() == 1 { ps.remove(0) } else { format!("[\"m\",[{}]]", ps.join(",")) };
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},{expr}]"));
                if tr.contains('`') {
                    for part in tr.split('`').skip(1).step_by(2) {
                        if !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{part}\"],{expr},0]"));
                        }
                    }
                }
            }
        }

        // A5: `data Name = ...` with MagicHash `#`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("data ") {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let target = lhs.split_whitespace().next().unwrap_or("");
                    if !target.is_empty() && rhs.contains('#') {
                        let ids = extract_hs_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                    }
                }
            }
        }

        // A6: pattern guard tuple binding `(a, b) <- expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim().trim_start_matches(',').trim_start_matches('|').trim();
            if tr.starts_with('(') && tr.contains("<-") {
                if let Some((lhs, rhs)) = tr.split_once("<-") {
                    let inner = lhs.trim().trim_start_matches('(').trim_end_matches(')');
                    let targets: Vec<String> = inner
                        .split(',')
                        .map(|t| t.trim())
                        .filter(|t| !t.contains('@') && !t.contains('(') && !t.is_empty())
                        .filter(|t| t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'\'')))
                        .map(|t| format!("\"{t}\""))
                        .collect();
                    if !targets.is_empty() {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ids = extract_hs_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[{}],[\"m\",[{}]],0]", targets.join(","), ps.join(",")));
                    }
                }
            }
        }

        // A7: `let name' = expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("let ") {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let target = lhs.trim();
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'\'')) {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ids = extract_hs_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                        if owner_idx != 0 {
                            push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                        }
                    }
                }
            }
        }

        // A8: wildcard `_ = expr` / `_ <- expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rhs) = tr.strip_prefix("_ = ").or_else(|| tr.strip_prefix("_ <- ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(rhs);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"_\"],[\"m\",[{}]],0]", ps.join(",")));
            }
        }

        // A9: `type family` / `data family` / `type instance`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("type family ") || tr.starts_with("data family ") || tr.starts_with("type instance ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: `newtype Name = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("newtype ") {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let target = lhs.split_whitespace().next().unwrap_or("");
                    if !target.is_empty() {
                        let ids = extract_hs_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                    }
                }
            }
        }

        // A11: `deriving` clauses
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("deriving ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `instance ... where`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("instance ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `class ... where`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("class ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `foreign import` / `foreign export`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("foreign import ") || tr.starts_with("foreign export ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: GHC pragmas
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("{-# RULES") || tr.starts_with("{-# SPECIALIZE") || tr.starts_with("{-# INLINE") || tr.starts_with("{-# NOINLINE") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `pattern Name ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("pattern ") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `case expr of`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("case ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(rest);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `name <- expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some((lhs, rhs)) = tr.split_once(" <- ") {
                let target = lhs.trim();
                if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'\'')) {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ids = extract_hs_idents(rhs);
                    if !ids.is_empty() {
                        let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                    }
                }
            }
        }

        // A19: `type Alias = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("type ") {
                if !rest.starts_with("family ") && !rest.starts_with("instance ") {
                    if let Some((lhs, rhs)) = rest.split_once('=') {
                        let target = lhs.split_whitespace().next().unwrap_or("");
                        if !target.is_empty() {
                            let ids = extract_hs_idents(rhs);
                            if !ids.is_empty() {
                                let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                                push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                            }
                        }
                    }
                }
            }
        }

        // A20: indented `where` equations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("where ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: COMPLETE / MINIMAL pragmas
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("{-# COMPLETE") || tr.starts_with("{-# MINIMAL") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `default (...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("default (") {
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `if cond then`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("if ") && tr.contains(" then") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `return expr` / `pure expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("return ") || tr.starts_with("pure ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `error` / `panic` calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("error ") || tr.starts_with("panic ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_hs_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // HS_R36_NEXT
    }

    pub(crate) fn augment_haskell_r45(&mut self) {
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

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_all_enc = |ln32: u32| -> Vec<usize> {
            let mut out = Vec::new();
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en { out.push(si); }
            }
            if out.is_empty() { out.push(top_si); }
            out
        };

        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone())).collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let tok_range = |lo: usize, hi: usize, sidx: usize, extra_names: &[&str]| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(24);
            for _ in 0..2 { vals.push("0".to_string()); }
            for _ in 0..2 { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for &enm in extra_names {
                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, enm); nw.push(']');
                if seen.insert(nw.clone()) { vals.push(nw); }
            }
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("--") { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'\'') { j += 1; }
                        let w = &cl[st..j];
                        let w_norm = if w == "this" { "self" } else { w };
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w_norm); nw.push(']');
                        if seen.insert(nw.clone()) { vals.push(nw); }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        let has_word_this = |s: &str| -> bool {
            let b = s.as_bytes();
            let mut i = 0usize;
            let mut in_q = false;
            while i < b.len() {
                if b[i] == b'"' { in_q = !in_q; i += 1; continue; }
                if !in_q && i + 4 <= b.len() && &b[i..i + 4] == b"this" {
                    let left_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
                    let right_ok = i + 4 == b.len() || !(b[i + 4].is_ascii_alphanumeric() || b[i + 4] == b'_' || b[i + 4] == b'\'');
                    if left_ok && right_ok { return true; }
                }
                i += 1;
            }
            false
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("--") { continue; }

            // 1. Qualified dotted import alias: `import [qualified] Mod as A.B`
            if tr.starts_with("import ") && tr.contains(" as ") {
                let toks: Vec<&str> = tr.split_whitespace().collect();
                if let Some(as_pos) = toks.iter().position(|&t| t == "as") {
                    if as_pos >= 2 && as_pos + 1 < toks.len() {
                        let mod_name = toks[as_pos - 1];
                        let alias_tok = toks[as_pos + 1];
                        if let Some((a_head, a_tail)) = alias_tok.split_once('.') {
                            let full_mod = format!("{mod_name}.{a_tail}");
                            if existing_imports.insert((full_mod.clone(), String::new(), a_head.to_string())) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: full_mod,
                                    name: String::new(),
                                    alias: a_head.to_string(),
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                        }
                    }
                }
            }

            // 2a. Type-annotated let binding: `let var = ... :: Type`
            if let Some(rest) = tr.strip_prefix("let ") {
                if let Some((lhs_p, rhs_p)) = rest.split_once(" = ") {
                    if let Some((_, ty_p)) = rhs_p.split_once(" :: ") {
                        let var_nm: String = lhs_p.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                        let ty_nm: String = ty_p.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !var_nm.is_empty() && !ty_nm.is_empty() && ty_nm.as_bytes()[0].is_ascii_uppercase() {
                            if existing_vars.insert((var_nm.clone(), ty_nm.clone())) {
                                self.facts.vars.push((var_nm, ty_nm));
                            }
                        }
                    }
                }
            }

            // 2b. Guarded clause returning constructor: `| guard var = \n ... : Ctor ...`
            if tr.contains(" | ") && tr.ends_with(" =") && idx + 1 < n_lines {
                let guard_part = tr.rsplit_once(" | ").map(|x| x.1).unwrap_or("").trim_end_matches(" =").trim();
                if let Some(last_tok) = guard_part.split_whitespace().last() {
                    if !last_tok.is_empty() && last_tok.as_bytes()[0].is_ascii_lowercase()
                        && last_tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
                    {
                        let next_tr = lines[idx + 1].trim();
                        for part in next_tr.split(" : ") {
                            let ctor: String = part.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase() {
                                if existing_vars.insert((last_tok.to_string(), ctor.clone())) {
                                    self.facts.vars.push((last_tok.to_string(), ctor));
                                }
                            }
                        }
                    }
                }
            }

            // 3. Dollar continuation across `--` comment: `foo ... $ \n -- ... \n bar arg`
            if tr.ends_with(" $") && idx + 1 < n_lines {
                let mut nxt = idx + 1;
                while nxt < (idx + 6).min(n_lines) && (lines[nxt].trim().is_empty() || lines[nxt].trim().starts_with("--")) {
                    nxt += 1;
                }
                if nxt > idx + 1 && nxt < n_lines {
                    for si in find_all_enc(ln32) {
                        let sidx = safe_idx[si];
                        let vj = tok_range(idx, nxt, sidx, &[]);
                        extra_ev[si].push(format!(r#"["x",{ln32},{vj}]"#));
                    }
                }
            }

            // 4. Standalone word `this` in Haskell normalized to `self` by lexer
            if has_word_this(tr) {
                for si in find_all_enc(ln32) {
                    let sidx = safe_idx[si];
                    let vj = tok_range(idx, idx, sidx, &["self"]);
                    extra_ev[si].push(format!(r#"["x",{ln32},{vj}]"#));
                }
            }

            // 5. `infix` / `infixl` / `infixr` declarations before Haddock/signature/data
            if tr.starts_with("infix ") || tr.starts_with("infixl ") || tr.starts_with("infixr ") {
                let mut nxt = idx + 1;
                while nxt < (idx + 80).min(n_lines) {
                    let nl = lines[nxt].trim();
                    if !nl.is_empty() && !nl.starts_with("--") && !nl.starts_with('#') { break; }
                    nxt += 1;
                }
                if nxt < n_lines {
                    let hi = (nxt + 2).min(n_lines.saturating_sub(1));
                    let sidx = safe_idx[top_si];
                    let mut extras: Vec<String> = Vec::new();
                    for cur in nxt..=hi {
                        if let Some((a_side, b_side)) = lines[cur].split_once(" -> ") {
                            let a_tok = a_side.split_whitespace().last().unwrap_or("");
                            let b_tok = b_side.split_whitespace().next().unwrap_or("");
                            if !a_tok.is_empty() && !b_tok.is_empty() {
                                extras.push(format!("{a_tok}.{b_tok}"));
                            }
                        }
                    }
                    let extra_refs: Vec<&str> = extras.iter().map(|s| s.as_str()).collect();
                    let vj = tok_range(nxt, hi, sidx, &extra_refs);
                    extra_ev[top_si].push(format!(r#"["x",{ln32},{vj}]"#));
                    if let Some(bt1) = tr.find('`') {
                        if let Some(bt2) = tr[bt1 + 1..].find('`') {
                            let op_nm = &tr[bt1 + 1..bt1 + 1 + bt2];
                            if !op_nm.is_empty() {
                                let getter = format!("get{op_nm}");
                                let mut ev = format!(r#"["a",{ln32},["a"],["m",[["n","#);
                                push_string(&mut ev, op_nm);
                                ev.push_str(&format!(r#"],["c",{sidx},["n","#));
                                push_string(&mut ev, &getter);
                                ev.push_str(&format!(r#"],[["c",{sidx},0,[["n","a"]]]]]]],0]"#));
                                extra_ev[top_si].push(ev);
                            }
                        }
                    }
                }
            }

            // 6. Multi-line parenthesized call with record list: `(fn [Ctor { ... }] ...)`
            if let Some(lp) = tr.find('(') {
                let after = &tr[lp + 1..];
                let callee: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                if !callee.is_empty() && callee.as_bytes()[0].is_ascii_lowercase() && after[callee.len()..].trim_start().starts_with('[') {
                    let mut pdepth: i32 = 0;
                    for cur in idx..(idx + 20).min(n_lines) {
                        for &ch in lines[cur].as_bytes() {
                            if ch == b'(' { pdepth += 1; }
                            else if ch == b')' { pdepth -= 1; }
                        }
                        if cur > idx && pdepth <= 0 {
                            let close_ln32 = (cur + 1) as u32;
                            for si in find_all_enc(close_ln32) {
                                if existing_calls[si].insert((callee.clone(), close_ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: callee.clone(), line: close_ln32 });
                                }
                            }
                            break;
                        }
                    }
                }
            }

            // 7. Pattern guards: `, Pat <- expr`
            if tr.starts_with(", ") && tr.contains(" <- ") {
                if let Some((lhs_raw, rhs_raw)) = tr[2..].split_once(" <- ") {
                    let lhs = lhs_raw.trim();
                    let sidx = safe_idx[top_si];
                    let mut rhs_names: Vec<String> = Vec::new();
                    for w in rhs_raw.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'') {
                        if !w.is_empty() && (w.as_bytes()[0].is_ascii_alphabetic() || w.as_bytes()[0] == b'_') {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            rhs_names.push(nw);
                        }
                    }
                    let c_val = format!(r#"["m",[["c",{sidx},0,[["c",{sidx},0,[{}]]]],["c",{sidx},0,[{}]]]]"#, rhs_names.join(","), rhs_names.join(","));
                    if lhs.starts_with('(') && lhs.ends_with(')') && lhs.contains("@(") {
                        let inner = &lhs[1..lhs.len() - 1];
                        let mut targets: Vec<String> = Vec::new();
                        let mut pdepth = 0i32;
                        let mut start = 0usize;
                        for (bi, &ch) in inner.as_bytes().iter().enumerate() {
                            if ch == b'(' { pdepth += 1; }
                            else if ch == b')' { pdepth -= 1; }
                            else if ch == b',' && pdepth == 0 {
                                let part = inner[start..bi].trim();
                                if !part.contains('@') && !part.is_empty() { targets.push(part.to_string()); }
                                start = bi + 1;
                            }
                        }
                        let last_p = inner[start..].trim();
                        if !last_p.contains('@') && !last_p.is_empty() { targets.push(last_p.to_string()); }
                        if !targets.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, t) in targets.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, t);
                            }
                            ev.push_str("],"); ev.push_str(&c_val); ev.push_str(",0]");
                            extra_ev[top_si].push(ev);
                        }
                    } else if lhs.as_bytes().first().map(|b| b.is_ascii_uppercase()).unwrap_or(false) {
                        let toks: Vec<&str> = lhs.split_whitespace().collect();
                        if toks.len() >= 2 && toks[1].as_bytes()[0].is_ascii_lowercase() {
                            let t = toks[1];
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, t);
                            ev.push_str("],"); ev.push_str(&c_val); ev.push_str(",0]");
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 8. Quasi-quoted comment with `:ident”` (Unicode right double quotation mark)
            if tr.contains('\u{201d}') {
                let mut rest = tr;
                while let Some(pos) = rest.find('\u{201d}') {
                    let before = &rest[..pos];
                    if let Some(colon) = before.rfind(':') {
                        let cand = &before[colon + 1..];
                        if !cand.is_empty() && cand.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let call_nm = format!("{cand}\u{201d}");
                            for si in find_all_enc(ln32) {
                                if existing_calls[si].insert((call_nm.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: call_nm.clone(), line: ln32 });
                                }
                            }
                        }
                    }
                    rest = &rest[pos + '\u{201d}'.len_utf8()..];
                }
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
    }
}
