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
        for raw_line in text.lines() {
            let mut clean = String::with_capacity(raw_line.len());
            let mut code = String::with_capacity(raw_line.len());
            let chars: Vec<char> = raw_line.chars().collect();
            let mut q: Option<char> = None;
            let mut i = 0;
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

        // Pass 1: Add missing `function` / `filter` symbols (allowing hyphens like `test-1`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            let lower = code_tr.to_ascii_lowercase();
            let rest = if lower.starts_with("function ") {
                Some(&code_tr[9..])
            } else if lower.starts_with("filter ") {
                Some(&code_tr[7..])
            } else {
                None
            };
            if let Some(r) = rest {
                let raw_nm: String = r
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | ':'))
                    .collect();
                let nm = raw_nm.rsplit(':').next().unwrap_or(&raw_nm);
                if !nm.is_empty() && nm.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    for cand in [nm.to_string(), nm.to_ascii_lowercase()] {
                        if !self.facts.symbols.iter().any(|s| s.line == line && s.name == cand) {
                            self.add_symbol(cand, String::new(), 1, line, Vec::new());
                        }
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut fns: Vec<usize> = Vec::new();
            for &(si, sl, sk) in &sym_meta {
                if sl <= line && sk == 1 {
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
            if lower_tr.starts_with("function ") || lower_tr.starts_with("filter ") { continue; }
            let targets_syms = enclosing_syms(line);
            let trimmed_2a = cleaned_lines[idx].trim();
            let mut line_calls: Vec<String> = Vec::new();
            let mut add_call = |c: &str| {
                let c_keep_dash = c.trim_start_matches(['.', '-']).trim_end_matches('.');
                let c1 = c_keep_dash.trim_end_matches('-');
                if c1.is_empty() || is_pipe_kw(c1) { return; }
                if !c1.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') { return; }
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
                    if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' {
                        let st = pi;
                        while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || matches!(nb[pi], b'_' | b'.' | b'-')) {
                            pi += 1;
                        }
                        let tok = &norm[st..pi];
                        let mut nxt = pi;
                        while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                        let is_paren = nxt < nb.len() && (nb[nxt] == b'(' || (nxt == pi && matches!(nb[nxt], b'"' | b'\'' | b'@' | b'$')));
                        let is_cmd = !is_paren
                            && nxt > pi
                            && nxt < nb.len()
                            && (nb[nxt].is_ascii_alphanumeric()
                                || matches!(nb[nxt], b'$' | b'"' | b'\'' | b'-' | b'{' | b'(' | b'[' | b'@' | b'.' | b'/' | b'\\' | b'_' | b'='));
                        if is_paren || is_cmd {
                            add_call(tok);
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
            s.ends_with(['`', '|', '+', '-', '*', '/', ',', '=', '\\'])
        };

        // Pass 2b: Flat x/r/a events per line
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let trimmed = cleaned_lines[idx].trim();
            let code_tr = code_lines[idx].trim();
            if trimmed.is_empty() { continue; }
            let targets_syms = enclosing_syms(line);

            let mut base_parts: Vec<String> = Vec::new();
            let mut comma_count: usize = 0;
            let mut lparen_count: usize = 0;
            let add_ps_tokens = |parts: &mut Vec<String>, s: &str, cc: &mut usize, lc: &mut usize| {
                for &b in s.as_bytes() {
                    if b == b',' { *cc += 1; }
                    else if b == b'(' { *lc += 1; }
                }
                let push_n = |parts: &mut Vec<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) { return; }
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, nm);
                    n.push(']');
                    if !parts.contains(&n) { parts.push(n); }
                };
                let push_k = |parts: &mut Vec<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') { return; }
                    for cand in [nm.to_string(), nm.to_ascii_lowercase()] {
                        let mut k = String::from("[\"k\",");
                        push_string(&mut k, &cand);
                        k.push_str(",0]");
                        if !parts.contains(&k) { parts.push(k); }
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
                            if st < end { push_k(parts, &s[st..end]); }
                        }
                    }
                    j += 1;
                }
                let norm = s.replace("::", ".");
                for raw_tok in norm.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '-')) {
                    let tok = raw_tok.trim_matches(|c| c == '.' || c == '-');
                    if tok.is_empty() { continue; }
                    push_n(parts, tok);
                    let low = tok.to_ascii_lowercase();
                    if low != tok { push_n(parts, &low); }
                    if low == "this" { push_n(parts, "self"); }
                    if tok.contains('.') {
                        let segs: Vec<&str> = tok.split('.').collect();
                        for seg in &segs {
                            push_n(parts, seg);
                            let sl = seg.to_ascii_lowercase();
                            if sl != *seg { push_n(parts, &sl); }
                        }
                        if segs.len() >= 3 {
                            for w in segs.windows(2) {
                                push_n(parts, &format!("{}.{}", w[0], w[1]));
                            }
                        }
                    }
                }
            };

            add_ps_tokens(&mut base_parts, trimmed, &mut comma_count, &mut lparen_count);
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
            let mut here_end: Option<&str> = if trimmed.ends_with("@\"") {
                Some("\"@")
            } else if trimmed.ends_with("@'") {
                Some("'@")
            } else {
