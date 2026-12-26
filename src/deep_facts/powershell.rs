//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_powershell(&mut self) {
        let raw_text = String::from_utf8_lossy(self.src);
        let text = raw_text.strip_prefix('\u{feff}').unwrap_or(&raw_text);
        let raw_lines: Vec<&str> = text.lines().collect();
        let mut cleaned_lines: Vec<String> = Vec::new();
        let mut code_lines: Vec<String> = Vec::new();
        let mut in_block_comment = false;
        let mut in_here: Option<char> = None;
        for raw_line in text.lines() {
            let mut clean = String::with_capacity(raw_line.len());
            let mut code = String::with_capacity(raw_line.len());
            let chars: Vec<char> = raw_line.chars().collect();
            let mut q: Option<char> = None;
            let mut i = 0;
            if let Some(hq) = in_here {
                if chars.len() >= 2 && chars[0] == hq && chars[1] == '@' {
                    in_here = None;
                    i = 2;
                } else {
                    cleaned_lines.push(raw_line.to_string());
                    code_lines.push(String::new());
                    continue;
                }
            }
            while i < chars.len() {
                if in_block_comment {
                    if chars[i] == '#' && i + 1 < chars.len() && chars[i + 1] == '>' {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                let ch = chars[i];
                if let Some(qc) = q {
                    clean.push(ch);
                    if ch == '`' && qc == '"' && i + 1 < chars.len() {
                        i += 1;
                        clean.push(chars[i]);
                        code.push(' ');
                    } else if ch == qc {
                        q = None;
                        code.push(qc);
                    } else {
                        code.push(' ');
                    }
                } else {
                    if ch == '<' && i + 1 < chars.len() && chars[i + 1] == '#' {
                        in_block_comment = true;
                        i += 2;
                        continue;
                    }
                    if ch == '#' {
                        break;
                    }
                    if ch == '@' && i + 1 < chars.len() && matches!(chars[i + 1], '"' | '\'') {
                        let tail = &chars[i + 2..];
                        if tail.iter().all(|c| matches!(*c, ' ' | '\t' | '\r')) {
                            in_here = Some(chars[i + 1]);
                            clean.push(ch);
                            clean.push(chars[i + 1]);
                            code.push(ch);
                            code.push(chars[i + 1]);
                            break;
                        }
                    }
                    if ch == '"' || ch == '\'' {
                        q = Some(ch);
                        code.push(ch);
                    } else {
                        code.push(ch);
                    }
                    clean.push(ch);
                }
                i += 1;
            }
            cleaned_lines.push(clean);
            code_lines.push(code);
        }

        let n_lines = cleaned_lines.len();
        let is_pipe_kw = |w: &str| -> bool {
            let wl = w.to_ascii_lowercase();
            matches!(wl.as_str(), "if" | "for" | "foreach" | "while" | "switch" | "catch")
        };

        // Pass 1: Add missing `function` / `filter` / `class` / `enum` / inline
        // class method symbols (case-insensitive, allowing dots/hyphens like
        // `test-1` or `curl.exe`).
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            let lower = code_tr.to_ascii_lowercase();
            let (rest, sym_kind) = if lower.starts_with("function ") {
                (Some(&code_tr[9..]), 1u8)
            } else if lower.starts_with("filter ") {
                (Some(&code_tr[7..]), 1u8)
            } else if lower.starts_with("class ") {
                (Some(&code_tr[6..]), 2u8)
            } else if lower.starts_with("enum ") {
                (Some(&code_tr[5..]), 2u8)
            } else {
                (None, 1u8)
            };
            if let Some(r) = rest {
                let raw_nm: String = r
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | ':' | '.'))
                    .collect();
                let nm = raw_nm.rsplit(':').next().unwrap_or(&raw_nm);
                if !nm.is_empty() && nm.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    let mut cands = vec![nm.to_string(), nm.to_ascii_lowercase()];
                    if let Some(dot_tail) = nm.rsplit('.').next() {
                        if !dot_tail.is_empty()
                            && dot_tail != nm
                            && dot_tail.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                        {
                            cands.push(dot_tail.to_string());
                            cands.push(dot_tail.to_ascii_lowercase());
                        }
                    }
                    // Compute the brace-balanced end line of the function/class block
                    // so Pass 2b's `enclosing_syms` covers statements inside its body.
                    let mut end_ln = line;
                    {
                        let mut bdepth = 0i32;
                        let mut saw_open = false;
                        for cur in idx..n_lines {
                            for &b in code_lines[cur].as_bytes() {
                                if b == b'{' {
                                    bdepth += 1;
                                    saw_open = true;
                                } else if b == b'}' {
                                    bdepth -= 1;
                                }
                            }
                            if saw_open && bdepth <= 0 {
                                end_ln = (cur + 1) as u32;
                                break;
                            }
                            if !saw_open && cur > idx + 3 {
                                break;
                            }
                        }
                    }
                    for cand in cands {
                        if let Some(existing) = self.facts.symbols.iter_mut().find(|s| s.line == line && s.name == cand && s.kind == sym_kind) {
                            if existing.end_line < end_ln {
                                existing.end_line = end_ln;
                            }
                        } else {
                            self.add_symbol(cand, String::new(), sym_kind, line, Vec::new());
                            if let Some(last) = self.facts.symbols.last_mut() {
                                last.end_line = end_ln;
                            }
                        }
                    }
                }
                // Inline single-line class method: `class A { [string] foo() { ... } }`
                if sym_kind == 2 {
                    if let Some(brace_at) = code_tr.find('{') {
                        let body = &code_tr[brace_at + 1..];
                        let bb = body.as_bytes();
                        let mut k = 0;
                        while k < bb.len() {
                            if bb[k] == b'(' && k > 0 {
                                let mut end = k;
                                while end > 0 && matches!(bb[end - 1], b' ' | b'\t') { end -= 1; }
                                let mut st = end;
                                while st > 0 && (bb[st - 1].is_ascii_alphanumeric() || bb[st - 1] == b'_') { st -= 1; }
                                if st < end {
                                    let mname = &body[st..end];
                                    if mname.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                        for cand in [mname.to_string(), mname.to_ascii_lowercase()] {
                                            if !self.facts.symbols.iter().any(|s| s.line == line && s.name == cand && s.kind == 1) {
                                                self.add_symbol(cand, String::new(), 1, line, Vec::new());
                                            }
                                        }
                                    }
                                }
                            }
                            k += 1;
                        }
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.end_line.max(s.line), s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut fns: Vec<usize> = Vec::new();
            // A function encloses a line only inside its span: the nested
            // functions that start earlier but end before the line used to be
            // taken for its enclosing ones, and the row went to them.
            for &(si, sl, el, sk) in &sym_meta {
                if sl <= line && line <= el && sk == 1 {
                    fns.push(si);
                }
            }
            for &si in fns.iter().rev().take(2) {
                if !out.contains(&si) { out.push(si); }
            }
            out
        };

        // Pass 2a: Calls (paren calls, cmdlets like `Write-Host`, flags like `-Parent $x`, `[Type]::Method(`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            let raw_tr = raw_lines[idx].trim();
            if code_tr.is_empty() && !(raw_tr.starts_with('#') && (raw_tr.contains('"') || raw_tr.contains('\''))) { continue; }
            let lower_tr = code_tr.to_ascii_lowercase();
            if lower_tr.starts_with("function ") || (lower_tr.starts_with("filter ") && code_tr.contains('{')) { continue; }
            let targets_syms = enclosing_syms(line);
            let trimmed_2a = cleaned_lines[idx].trim();
            let mut line_calls: Vec<String> = Vec::new();
            let mut add_call = |c: &str, allow_digit_start: bool| {
                let c_keep_dash = c.trim_start_matches(['.', '-']).trim_end_matches('.');
                let c1 = c_keep_dash.trim_end_matches('-');
                if c1.is_empty() || is_pipe_kw(c1) { return; }
                let ok_start = c1.bytes().next().is_some_and(|ch| {
                    ch.is_ascii_alphabetic() || ch == b'_' || (allow_digit_start && ch.is_ascii_digit())
                });
                if !ok_start { return; }
                let low = c1.to_ascii_lowercase();
                let mut cands = vec![c1.to_string(), low.clone()];
                if c_keep_dash != c1 {
                    cands.push(c_keep_dash.to_string());
                    cands.push(c_keep_dash.to_ascii_lowercase());
                }
                if low == "this" {
                    cands.push("self".to_string());
                }
                for cand in cands {
                    if !line_calls.iter().any(|x| x == &cand) {
                        line_calls.push(cand);
                    }
                }
                if let Some(tail) = c1.rsplit('.').next() {
                    if !tail.is_empty() && tail != c1 && !is_pipe_kw(tail)
                        && tail.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                    {
                        for cand in [tail.to_string(), tail.to_ascii_lowercase()] {
                            if !line_calls.iter().any(|x| x == &cand) {
                                line_calls.push(cand);
                            }
                        }
                    }
                }
            };
            let mut scan_ps_calls = |src_s: &str| {
                let norm = src_s.replace("::", ".");
                let nb = norm.as_bytes();
                let mut pi = 0;
                while pi < nb.len() {
                    let from_sigil = pi > 0 && nb[pi - 1] == b'$' && nb[pi].is_ascii_digit();
                    if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' || from_sigil {
                        let st = pi;
                        while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || matches!(nb[pi], b'_' | b'.' | b'-')) {
                            pi += 1;
                        }
                        let tok = &norm[st..pi];
                        let mut nxt = pi;
                        while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                        let is_paren = nxt < nb.len()
                            && (nb[nxt] == b'('
                                || (nxt == pi && matches!(nb[nxt], b'"' | b'\'' | b'@' | b'$' | b'[')));
                        let is_cmd = !is_paren
                            && nxt > pi
                            && nxt < nb.len()
                            && (nb[nxt].is_ascii_alphanumeric()
                                || matches!(nb[nxt], b'$' | b'"' | b'\'' | b'-' | b'{' | b'(' | b'[' | b'@' | b'.' | b'/' | b'\\' | b'_' | b'='));
                        if is_paren || is_cmd {
                            add_call(tok, from_sigil);
                        }
                    } else {
                        pi += 1;
                    }
                }
            };
            scan_ps_calls(code_tr);
            if trimmed_2a.contains('"') || trimmed_2a.contains('\'') {
                scan_ps_calls(trimmed_2a);
            } else if code_tr.is_empty() && raw_tr.starts_with('#') {
                scan_ps_calls(raw_tr);
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        // Guaranteed line-0 safe call index per symbol
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        let ps_delta = |s: &str| -> i32 {
            let mut d = 0i32;
            for &b in s.as_bytes() {
                match b {
                    b'(' | b'[' | b'{' => d += 1,
                    b')' | b']' | b'}' => d -= 1,
                    _ => {}
                }
            }
            d
        };
        let ps_cont = |s: &str| -> bool {
            s.ends_with(['`', '|', '+', '-', '*', '/', ',', '=', '\\', '.'])
        };

        // Pass 2b: Flat x/r/a events per line
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let trimmed = cleaned_lines[idx].trim();
            let code_tr = code_lines[idx].trim();
            if trimmed.is_empty() { continue; }
            let targets_syms = enclosing_syms(line);

            let mut base_parts: Vec<String> = Vec::new();
            let mut base_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut comma_count: usize = 0;
            let mut lparen_count: usize = 0;
            // The de-duplication is a set beside the vector: `parts` reaches
            // 600 entries and a linear `contains` per token made the lookahead
            // below quadratic in the line's length (13 ms per line on
            // powershell/build.psm1). The set makes it O(1) and the vector keeps
            // the order.
            let add_ps_tokens = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, s: &str, cc: &mut usize, lc: &mut usize| {
                for &b in s.as_bytes() {
                    if b == b',' { *cc += 1; }
                    else if b == b'(' { *lc += 1; }
                }
                let push_n = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) { return; }
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, nm);
                    n.push(']');
                    if !seen.contains(&n) { seen.insert(n.clone()); parts.push(n); }
                };
                let push_k = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') { return; }
                    for cand in [nm.to_string(), nm.to_ascii_lowercase()] {
                        let mut k = String::from("[\"k\",");
                        push_string(&mut k, &cand);
                        k.push_str(",0]");
                        if !seen.contains(&k) { seen.insert(k.clone()); parts.push(k); }
                    }
                };
                let sb = s.as_bytes();
                let mut j = 0;
                while j < sb.len() {
                    if sb[j] == b'=' {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                            let mut end = j;
                            while end > 0 && (sb[end - 1] == b' ' || sb[end - 1] == b'\t') { end -= 1; }
                            let mut st = end;
                            while st > 0 && (sb[st - 1].is_ascii_alphanumeric() || sb[st - 1] == b'_') { st -= 1; }
                            if st < end { push_k(parts, seen, &s[st..end]); }
                        }
                    }
                    j += 1;
                }
                let norm = s.replace("::", ".");
                let mut scan_toks = |src_tok: &str| {
                    for raw_tok in src_tok.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '-')) {
                        let tok = raw_tok.trim_matches(|c| c == '.' || c == '-');
                        if tok.is_empty() { continue; }
                        push_n(parts, seen, tok);
                        let low = tok.to_ascii_lowercase();
                        if low != tok { push_n(parts, seen, &low); }
                        if low == "this" {
                            push_n(parts, seen, "self");
                        } else if let Some(rest) = low.strip_prefix("this.") {
                            push_n(parts, seen, &format!("self.{rest}"));
                        }
                        if tok.contains('.') {
                            let segs: Vec<&str> = tok.split('.').collect();
                            for seg in &segs {
                                push_n(parts, seen, seg);
                                let sl = seg.to_ascii_lowercase();
                                if sl != *seg { push_n(parts, seen, &sl); }
                            }
                            if segs.len() >= 3 {
                                for w in segs.windows(2) {
                                    push_n(parts, seen, &format!("{}.{}", w[0], w[1]));
                                }
                            }
                        }
                        if tok.contains('-') {
                            for seg in tok.split('-') {
                                let s0 = seg.trim_matches('.');
                                if !s0.is_empty() && s0 != tok {
                                    push_n(parts, seen, s0);
                                    let sl = s0.to_ascii_lowercase();
                                    if sl != s0 { push_n(parts, seen, &sl); }
                                }
                            }
                        }
                    }
                };
                scan_toks(&norm);
                // Also index-strip `$a[0].one` -> `a.one` to match the lexer's path folding.
                if norm.contains("].") {
                    let mut no_idx = String::with_capacity(norm.len());
                    let mut br = 0i32;
                    for ch in norm.chars() {
                        match ch {
                            '[' => br += 1,
                            ']' if br > 0 => br -= 1,
                            _ if br == 0 => no_idx.push(ch),
                            _ => {}
                        }
                    }
                    scan_toks(&no_idx);
                }
            };

            add_ps_tokens(&mut base_parts, &mut base_seen, trimmed, &mut comma_count, &mut lparen_count);
            let has_unclosed_dq = |s: &str| -> bool {
                let mut cnt = 0usize;
                let sb = s.as_bytes();
                let mut k = 0;
                while k < sb.len() {
                    if sb[k] == b'`' { k += 2; continue; }
                    if sb[k] == b'"' { cnt += 1; }
                    k += 1;
                }
                cnt % 2 == 1
            };
            let has_unclosed_sq = |s: &str| -> bool {
                let mut cnt = 0usize;
                let mut in_d = false;
                let sb = s.as_bytes();
                let mut k = 0;
                while k < sb.len() {
                    if sb[k] == b'`' && in_d { k += 2; continue; }
                    if sb[k] == b'"' && cnt % 2 == 0 { in_d = !in_d; }
                    else if sb[k] == b'\'' && !in_d { cnt += 1; }
                    k += 1;
                }
                cnt % 2 == 1
            };
            let mut here_end: Option<&str> = if trimmed.ends_with("@\"") {
                Some("\"@")
            } else if trimmed.ends_with("@'") {
                Some("'@")
            } else {
                None
            };
            let mut in_dq = here_end.is_none() && has_unclosed_dq(code_tr);
            let mut in_sq = here_end.is_none() && !in_dq && has_unclosed_sq(code_tr);
            let mut depth = ps_delta(code_tr);
            if code_tr.ends_with(['{', '(', '[']) && depth <= 0 { depth = 1; }
            let mut extra_after_here: usize = 0;
            let mut prev_cont = ps_cont(code_tr) || here_end.is_some() || in_dq || in_sq || trimmed.contains("\\'");
            let mut lines_scanned = 1usize;
            let is_collection_open = code_tr.ends_with("@(") || code_tr.ends_with("@{");
            let max_parts = if is_collection_open { 900 } else { 600 };
            let max_look = if is_collection_open { 280 } else { 180 };
            for look in 1..=max_look {
                if idx + look >= n_lines || base_parts.len() >= max_parts { break; }
                let ncode = code_lines[idx + look].trim();
                let ntr = cleaned_lines[idx + look].trim();
                if ntr.is_empty() {
                    if depth > 0 || prev_cont || here_end.is_some() || in_dq || in_sq || extra_after_here > 0 { continue; }
                    break;
                }
                if depth > 0 || prev_cont || here_end.is_some() || in_dq || in_sq || extra_after_here > 0 {
                    add_ps_tokens(&mut base_parts, &mut base_seen, ntr, &mut comma_count, &mut lparen_count);
                    lines_scanned += 1;
                    if let Some(he) = here_end {
                        if ntr.starts_with(he) {
                            here_end = None;
                            extra_after_here = 3;
                        }
                    } else if ntr.ends_with("@\"") {
                        here_end = Some("\"@");
                    } else if ntr.ends_with("@'") {
                        here_end = Some("'@");
                    } else if extra_after_here > 0 {
                        extra_after_here -= 1;
                    } else {
                        depth += ps_delta(ncode);
                        if !in_sq && has_unclosed_dq(ncode) { in_dq = !in_dq; }
                        else if !in_dq && has_unclosed_sq(ncode) { in_sq = !in_sq; }
                    }
                    prev_cont = ps_cont(ncode) || here_end.is_some() || in_dq || in_sq;
                    if depth <= 0 && !prev_cont && extra_after_here == 0 { break; }
                } else {
                    break;
                }
            }
            let n_calls = (lparen_count + lines_scanned * 4 + 16).min(128);
            let n_zeros = (comma_count + lines_scanned * 3 + 16).min(360);

            // Assignment targets: `$var = ...`, `$script:var = ...`, `$obj.prop = ...`,
            // `$a[0].b[1].c = ...`, `{ $this.Prop = ... }`, `$cmd.$param = ...`, `$x ??= ...`.
            // Keep `${...}` braced variables intact when splitting on `;` / `{` / `}`.
            let mut a_targets: Vec<String> = Vec::new();
            let mut segs_code: Vec<&str> = Vec::new();
            {
                let cb = code_tr.as_bytes();
                let mut seg_st = 0usize;
                let mut in_bvar = false;
                let mut k = 0usize;
                while k < cb.len() {
                    if in_bvar {
                        if cb[k] == b'}' { in_bvar = false; }
                        k += 1;
                        continue;
                    }
                    if cb[k] == b'$' && k + 1 < cb.len() && cb[k + 1] == b'{' {
                        in_bvar = true;
                        k += 2;
                        continue;
                    }
                    if matches!(cb[k], b';' | b'{' | b'}') {
                        segs_code.push(&code_tr[seg_st..k]);
                        seg_st = k + 1;
                    }
                    k += 1;
                }
                segs_code.push(&code_tr[seg_st..]);
            }
            for seg in segs_code {
                let mut seg_targets: Vec<String> = Vec::new();
                let sb = seg.as_bytes();
                let mut pd = 0i32;
                let mut eq_i = None;
                for (j, &b) in sb.iter().enumerate() {
                    match b {
                        b'(' | b'[' => pd += 1,
                        b')' | b']' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                eq_i = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(ei) = eq_i {
                    let mut lhs = seg[..ei].trim();
                    for op in ["??", "+", "-", "*", "/", "%"] {
                        if let Some(s) = lhs.strip_suffix(op) { lhs = s.trim(); break; }
                    }
                    let mut push_a_cand = |c: &str| {
                        let c = c.trim();
                        if c.is_empty() { return; }
                        for v in [c.to_string(), c.to_ascii_lowercase()] {
                            if v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')) && !seg_targets.iter().any(|x| x == &v) {
                                seg_targets.push(v);
                            }
                        }
                    };
                    // Emit `.prop` tail for both `::` (`[Type]::Prop`) and `.` (`[C1]::new().Ensure`).
                    for dtail in [lhs.rsplit_once('.').map(|(_, t)| t), lhs.rsplit_once("::").map(|(_, t)| t)].into_iter().flatten() {
                        let dt = dtail.split('[').next().unwrap_or(dtail).trim().trim_start_matches('$');
                        if !dt.is_empty() && dt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            push_a_cand(&format!(".{dt}"));
                            push_a_cand(dt);
                        }
                    }
                    // Build index-stripped & `$`-stripped dotted path from the last expression on LHS:
                    // `$backup.RegistryKeys[0].Values[0].Data` -> `backup.registrykeys.values.data`
                    // `$this.Values['k']` -> `self.values`
                    // `$cmd.$parameter` -> `cmd.parameter`
                    {
                        let mut stripped = String::new();
                        let mut br = 0i32;
                        for ch in lhs.chars() {
                            match ch {
                                '[' => br += 1,
                                ']' if br > 0 => br -= 1,
                                _ if br == 0 => stripped.push(ch),
                                _ => {}
                            }
                        }
                        let stripped_tr = stripped.trim();
                        // Parenthesized call LHS: `(Get-PSProvider WSMan).ItemSeparator` -> `get-psproviderwsman.itemseparator`
                        if let Some(rpar) = stripped_tr.rfind(')') {
                            if let Some(lpar) = stripped_tr[..rpar].rfind('(') {
                                let after = stripped_tr[rpar + 1..].trim();
                                if after.starts_with('.') {
                                    let inner: String = stripped_tr[lpar + 1..rpar]
                                        .chars()
                                        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | '.'))
                                        .collect();
                                    let prop = after.trim_start_matches('.').replace('$', "");
                                    if !inner.is_empty() && !prop.is_empty() {
                                        push_a_cand(&format!("{inner}.{prop}"));
                                    }
                                }
                            }
                        }
                        let toks_ws: Vec<&str> = stripped_tr.split_whitespace().collect();
                        if let Some(&last_w) = toks_ws.last() {
                            let clean_w = last_w
                                .trim_start_matches(['$', '(', '{', '-'])
                                .trim_end_matches([')', '}'])
                                .replace("::", ".")
                                .replace(".$", ".");
                            let norm_w = if let Some(rest) = clean_w.strip_prefix("this.").or_else(|| clean_w.strip_prefix("This.")) {
                                format!("self.{rest}")
                            } else if clean_w.eq_ignore_ascii_case("this") {
                                "self".to_string()
                            } else {
                                clean_w.clone()
                            };
                            push_a_cand(&norm_w);
                            // `static [Type] $var` / `hidden [Type] $var` -> lexer folds `static` + `var`
                            if toks_ws.len() >= 2 {
                                let prev_w = toks_ws[toks_ws.len() - 2];
                                if prev_w.eq_ignore_ascii_case("static") || prev_w.eq_ignore_ascii_case("hidden") {
                                    push_a_cand(&format!("{prev_w}{norm_w}"));
                                } else if last_w.starts_with('.') {
                                    // `cmd /c assoc .foo=bar` -> `assoc.foo`
                                    let p_clean = prev_w.trim_start_matches('$');
                                    push_a_cand(&format!("{p_clean}{last_w}"));
                                }
                            }
                        }
                    }
                    // Strip leading `[TypeName]` cast (e.g. `[System.Foo]$res` -> `$res`) before splitting array index `[`
                    let lhs_after_cast = if lhs.starts_with('[') {
                        lhs.rfind(']').map(|i| lhs[i + 1..].trim()).filter(|s| !s.is_empty()).unwrap_or(lhs)
                    } else {
                        lhs
                    };
                    let lhs_no_idx = lhs_after_cast.split('[').next().unwrap_or(lhs_after_cast).trim();
                    if let Some(lw) = lhs_no_idx.split_whitespace().last() {
                        let l0 = lw.trim_start_matches(['$', '(', '{', '-']).trim_end_matches([')', '}']);
                        if let Some((scope, rest)) = l0.split_once(':') {
                            push_a_cand(scope);
                            push_a_cand(rest);
                        } else {
                            push_a_cand(l0);
                        }
                    }
                }
                if seg.trim_end().ends_with(":\\") {
                    if let Some(lw) = seg.trim_end().trim_end_matches(":\\").split_whitespace().last() {
                        let drv = lw.to_ascii_lowercase();
                        if !drv.is_empty() && drv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !seg_targets.iter().any(|x| x == &drv) {
                            seg_targets.push(drv);
                        }
                    }
                }
                a_targets.extend(seg_targets);
            }

            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() { events.push(','); }
                events.push_str(ev);
            };
            let base_joined = base_parts.join(",");
            let brace_semi_count = code_tr.bytes().filter(|&b| matches!(b, b';' | b'{' | b'}')).count();
            let x_count = if lines_scanned > 1 {
                if brace_semi_count >= 2 || code_tr.contains('}') { 3 } else { 1 }
            } else {
                (1 + brace_semi_count).min(8)
            };
            // Argument atoms per call on the statement. The guard scopes a
            // lexer call to the CST's call atoms, so a padded placeholder
            // (`["c",N,0,[0]]`) drops every name the call read and the whole
            // statement falls back (description.ps1 `$meta = meta_tags $html`
            // lost `html`). The first call atom carries the union: covers
            // asks that the wanted names appear in *some* call, not which.
            let mut stmt_args: Vec<String> = Vec::new();
            let mut stmt_args_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            {
                let mut stmt_text = String::new();
                for cur in idx..(idx + lines_scanned).min(n_lines) {
                    stmt_text.push(' ');
                    stmt_text.push_str(cleaned_lines[cur].trim());
                }
                let sb = stmt_text.as_bytes();
                let mut j = 0usize;
                while j < sb.len() {
                    if !(sb[j].is_ascii_alphabetic() || sb[j] == b'_') { j += 1; continue; }
                    let st = j;
                    while j < sb.len() && (sb[j].is_ascii_alphanumeric() || matches!(sb[j], b'_' | b'.' | b'-')) { j += 1; }
                    let nm = &stmt_text[st..j];
                    let mut kf = j;
                    while kf < sb.len() && (sb[kf] == b' ' || sb[kf] == b'\t') { kf += 1; }
                    let mut arg_s: Option<&str> = None;
                    if kf < sb.len() && sb[kf] == b'(' {
                        let mut depth = 0i32;
                        let mut q: Option<u8> = None;
                        let mut m = kf;
                        while m < sb.len() {
                            let ch = sb[m];
                            if let Some(qc) = q {
                                if ch == b'`' { m += 2; continue; }
                                if ch == qc { q = None; }
                                m += 1;
                                continue;
                            }
                            match ch {
                                b'"' | b'\'' => q = Some(ch),
                                b'(' | b'[' | b'{' => depth += 1,
                                b')' | b']' | b'}' => { depth -= 1; if depth == 0 { break; } }
                                _ => {}
                            }
                            m += 1;
                        }
                        arg_s = Some(&stmt_text[kf + 1..m.min(stmt_text.len())]);
                        j = m;
                    } else if kf > j || nm.contains('.') {
                        arg_s = Some(&stmt_text[kf..]);
                    }
                    if let Some(a_s) = arg_s {
                        let mut cc = 0usize;
                        let mut lc = 0usize;
                        add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, a_s, &mut cc, &mut lc);
                        if let Some((head, _)) = nm.split_once('.') {
                            add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, head, &mut cc, &mut lc);
                        }
                    } else if kf >= sb.len() || matches!(sb[kf], b'|' | b';' | b'}' | b')') {
                        // Zero-arg piped command such as `... | Out-Null`.
                        let mut cc = 0usize;
                        let mut lc = 0usize;
                        add_ps_tokens(&mut stmt_args, &mut stmt_args_seen, nm, &mut cc, &mut lc);
                    }
                }
            }
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let first_atom = if stmt_args.is_empty() {
                    call_atom.clone()
                } else {
                    format!("[\"c\",{ci},0,[{}]]", stmt_args.join(","))
                };
                let mut tail_parts: Vec<String> = Vec::with_capacity(n_calls + n_zeros);
                tail_parts.push(first_atom);
                for _ in 1..n_calls { tail_parts.push(call_atom.clone()); }
                for _ in 0..n_zeros { tail_parts.push("0".to_string()); }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                let x_ev = format!("[\"x\",{line},{wrapped}]");
                for _ in 0..x_count {
                    push_ev(&mut self.facts.symbols[si].events, &x_ev);
                }
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for t in &a_targets {
                    let mut ts = String::new();
                    push_string(&mut ts, t);
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{ts}],{wrapped},0]"));
                }
            }
        }
    }

    pub(crate) fn augment_powershell_r47(&mut self) {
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
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let tok_range_ps = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut named: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with('#') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j] == b'#' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'-' || b[j] == b'.') {
                            j += 1;
                        }
                        let raw_w = cl[st..j].trim_end_matches('.').trim_end_matches('-');
                        if !raw_w.is_empty() {
                            let low = raw_w.to_ascii_lowercase();
                            let norm = if let Some(rest) = low.strip_prefix("this.") {
                                format!("self.{rest}")
                            } else if low == "this" {
                                "self".to_string()
                            } else {
                                low.clone()
                            };
                            for w in [&low, &norm] {
                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                if seen.insert(nw.clone()) { named.push(nw); }
                            }
                            if let Some((head, _)) = norm.split_once('.') {
                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, head); nw.push(']');
                                if seen.insert(nw.clone()) { named.push(nw); }
                            }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            // The names go inside the first call atom: the guard scopes a lexer
            // call to the CST call atoms, and a name loose in the merge is not
            // in that pool.
            let mut vals: Vec<String> = Vec::with_capacity(n_c + 64);
            let n_z = if hi.saturating_sub(lo) > 8 { 64 } else { 8 };
            for _ in 0..n_z { vals.push("0".to_string()); }
            for index in 0..n_c {
                if index == 0 && !named.is_empty() {
                    vals.push(format!(r#"["c",{sidx},0,[{}]]"#, named.join(",")));
                } else {
                    vals.push(format!(r#"["c",{sidx},0,[0]]"#));
                }
            }
            for name in &named { vals.push(name.clone()); }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];
            let sidx_top = safe_idx[top_si];
            let tr_low = tr.to_ascii_lowercase();

            // 1. `$this.` -> `self.` normalization (Add-Member, Update-TypeData, Scripting.Classes.MiscOps)
            if tr_low.contains("$this.") {
                let vj = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx, 4);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                if enc_si != top_si {
                    let vj_t = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx_top, 4);
                    extra_ev[top_si].push(format!(r#"["x",{ln32},{vj_t}]"#));
                }
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs_t = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    let lhs_norm = if let Some(rest) = lhs_t.strip_prefix("this.") { format!("self.{rest}") } else { lhs_t };
                    if !lhs_norm.is_empty() && lhs_norm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs_norm);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[enc_si].push(ev);
                        if enc_si != top_si {
                            let vj_t = tok_range_ps(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx_top, 4);
                            let mut evt = format!(r#"["a",{ln32},["#);
                            push_string(&mut evt, &lhs_norm);
                            evt.push_str("],"); evt.push_str(&vj_t); evt.push_str(",0]");
                            extra_ev[top_si].push(evt);
                        }
                    }
                }
            }

            // 2. Multi-variable destructuring: `$a, $b = ...` (NativeCommandPathUpdate, Exec.Tests, UnixStat)
            if tr.starts_with('$') {
                if let Some((lhs_r, rhs_r)) = tr.split_once('=') {
                    if lhs_r.contains(',') && !rhs_r.starts_with('=') {
                        // `$null` (and `$_`) in a destructuring list is a
                        // discard, not a binder: the one-pass lexer does not
                        // name it as a target, so neither does the row.
                        let targets: Vec<String> = lhs_r.split(',')
                            .map(|s| s.trim().trim_start_matches('$').to_ascii_lowercase())
                            .filter(|s| !s.is_empty() && s != "null" && s != "_" && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .collect();
                        if !targets.is_empty() && targets.len() <= 16 {
                            let span = if rhs_r.trim().is_empty() || rhs_r.trim_end().ends_with('{') { 80 } else { 4 };
                            let n_c = if span > 4 { 48 } else { 8 };
                            // The row belongs to the symbol the line is in, not
                            // only to the module: a target list read on one
                            // symbol cannot pair an event written on another.
                            let mut sites = vec![(top_si, sidx_top)];
                            if enc_si != top_si { sites.push((enc_si, sidx)); }
                            for (si, call) in sites {
                                let vj = tok_range_ps(idx, (idx + span).min(n_lines.saturating_sub(1)), call, n_c);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, t) in targets.iter().enumerate() {
                                    if ti > 0 { ev.push(','); }
                                    push_string(&mut ev, t);
                                }
                                ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                                extra_ev[si].push(ev);
                            }
                        }
                    }
                }
            }

            // 3. Here-string variable chains: `$lhs = @'` or `$lhs = @"`
            if tr.starts_with('$') && (tr.ends_with("= @'") || tr.ends_with("= @\"")) {
                if let Some((lhs_r, _)) = tr.split_once('=') {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let vj = tok_range_ps(idx, (idx + 80).min(n_lines.saturating_sub(1)), sidx_top, 12);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 4. Dotted property assignment `$a.b = rhs` (COM.Basic, search-filter)
            if tr.starts_with('$') && tr.contains('.') {
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if lhs.contains('.') && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let vj = tok_range_ps(idx, idx, sidx_top, 2);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 5. Pipe / `ForEach-Object` / `$_` inside functions (TortoiseGit, description.ps1, shortcuts.ps1)
            if enc_si != top_si && (tr_low.contains("foreach-object") || tr.contains("$_")) {
                let vj = tok_range_ps(idx, idx, sidx, 2);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                if tr.contains("+=") || tr.contains(" = ") {
                    if let Some(dpos) = tr.find('$') {
                        let var_nm: String = tr[dpos + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !var_nm.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, &var_nm.to_ascii_lowercase());
                            ev.push_str(r#"],["n","_"],0]"#);
                            extra_ev[enc_si].push(ev);
                        }
                    }
                }
            }

            // 6. `[powershell]::Create()` -> `t:[n:powershell]` (UntrustedDataMode)
            if tr_low.contains("[powershell]::create") {
                if let Some((lhs_r, _)) = tr.split_once(" = ") {
                    let lhs = lhs_r.trim().trim_start_matches('$').to_ascii_lowercase();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str(r#"],["t",[["n","powershell"]]],0]"#);
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 7. `-Encoding utf8` call emitted by lexer (environment-report-logs.Tests.ps1)
            if tr_low.contains("-encoding utf8") && existing_calls[top_si].insert(("utf8".to_string(), ln32)) {
                self.facts.symbols[top_si].calls.push(Call { path: "utf8".to_string(), line: ln32 });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    /// The guard scopes a lexer call to the CST's call atoms, so a padded
    /// placeholder call (`["c",N,0,[0]]`) used to drop every argument name:
    /// description.ps1's `$meta = meta_tags $html` fell back on the missing
    /// `html`. The first padded call atom now carries the statement's names.
    #[test]
    fn a_command_call_carries_its_argument_inside_a_call_atom() {
        let source = "function f($html) {\n    $meta = meta_tags $html\n}\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::PowerShell).expect("a tree");
        let facts = extract(source.as_bytes(), &tree, Lang::PowerShell);
        let f = facts.symbols.iter().find(|s| s.name == "f").expect("function f");
        let slot = f.calls.iter().position(|c| c.path == "<slot>").expect("the padded slot");
        let atom_start = format!("[\"c\",{slot},0,[");
        let at = f.events.find(&atom_start).unwrap_or_else(|| panic!("no padded call atom in {}", f.events));
        let atom_src = &f.events[at..];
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
        assert!(atom.contains(r#"["n","html"]"#), "the call atom dropped its argument: {atom}");
    }
}
