//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_tcl(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();

        let is_pipe_kw = |w: &str| -> bool {
            matches!(w, "if" | "for" | "while" | "switch" | "catch")
        };

        // Pass 1: Add missing `proc` / `oo::define` / `method` symbols if any
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let tr = lines[idx].trim();
            if tr.is_empty() || (tr.starts_with('#') && !tr.contains('"') && !tr.contains('$') && !tr.contains("::")) { continue; }
            for kw in ["proc ", "method ", "destructor ", "constructor "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let tok: String = rest
                        .trim_start()
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | ':' | '.' | '-'))
                        .collect();
                    let base = tok.rsplit(':').next().unwrap_or(&tok);
                    if !base.is_empty() && base.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        if !self.facts.symbols.iter().any(|s| s.line == line && s.name == base) {
                            self.add_symbol(base.to_string(), String::new(), 1, line, Vec::new());
                        }
                    }
                }
            }
            for seg in tr.split(';') {
                if let Some((lhs, rhs)) = seg.split_once('=') {
                    if !lhs.ends_with(['=', '!', '<', '>']) && !rhs.starts_with('=') {
                        let rhs_t = rhs.trim_start().trim_start_matches('(').trim_start();
                        let rhs_call: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        let after_c = rhs_t[rhs_call.len()..].trim_start();
                        if !rhs_call.is_empty()
                            && rhs_call.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
                            && after_c.starts_with('(')
                        {
                            let mut lhs_nobr = String::with_capacity(lhs.len());
                    {
                        let mut bd = 0i32;
                        for c in lhs.chars() {
                            if c == '[' { bd += 1; }
                            else if c == ']' { bd = (bd - 1).max(0); }
                            else if bd == 0 { lhs_nobr.push(c); }
                        }
                    }
                    let lhs_norm = lhs_nobr.replace(" -> ", ".").replace("->", ".");
                            if let Some(lw) = lhs_norm.split_whitespace().last() {
                                let lv = lw.trim_start_matches(['*', '&', '$', '(']).trim_end_matches(['.', ')']);
                                if !lv.is_empty() && lv.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                                    self.facts.vars.push((lv.to_string(), rhs_call));
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut proc_meta: Vec<(u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.kind == 1)
            .map(|(i, s)| (s.line, i))
            .collect();
        proc_meta.sort_by_key(|&(sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let end = proc_meta.partition_point(|&(sl, _)| sl <= line);
            for &(_, si) in proc_meta[..end].iter().rev().take(2) {
                if !out.contains(&si) { out.push(si); }
            }
            out
        };

        // Pre-index existing CST calls per symbol by line so Pass 2a deduplicates in O(1)
        // instead of scanning the growing `calls` Vec on every line.
        let existing_calls: Vec<std::collections::HashMap<u32, Vec<String>>> = self
            .facts
            .symbols
            .iter()
            .map(|s| {
                let mut m: std::collections::HashMap<u32, Vec<String>> = std::collections::HashMap::new();
                for c in &s.calls {
                    m.entry(c.line).or_default().push(c.path.clone());
                }
                m
            })
            .collect();

        // Pass 2a: Emit calls per line
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let tr = lines[idx].trim();
            if tr.is_empty() || (tr.starts_with('#') && !tr.contains('"') && !tr.contains('$') && !tr.contains("::")) { continue; }
            let targets_syms = enclosing_syms(line);

            // Normalize ` ::` -> `.` (so `proc ::http::Log` -> `proc.http.Log`, `exists ::env(` -> `exists.env(`)
            // and `::` -> `.`
            let mut norm_spaced = String::with_capacity(tr.len());
            {
                let tb = tr.as_bytes();
                let mut k = 0;
                while k < tb.len() {
                    if tb[k] == b' ' && k + 2 < tb.len() && tb[k + 1] == b':' && tb[k + 2] == b':' {
                        norm_spaced.push('.');
                        k += 3;
                    } else if k + 1 < tb.len() && tb[k] == b':' && tb[k + 1] == b':' {
                        norm_spaced.push('.');
                        k += 2;
                    } else {
                        norm_spaced.push(tb[k] as char);
                        k += 1;
                    }
                }
            }
            let norm_plain = tr.replace("::", ".").replace(". $", ".").replace(" .", ".");

            let mut line_calls: Vec<String> = Vec::new();
            let mut add_call = |c: &str| {
                let c1 = c.trim_start_matches('.').trim_end_matches('.');
                if c1.is_empty() || is_pipe_kw(c1) { return; }
                let first_ok = c1.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                    || (c1.bytes().next().is_some_and(|ch| ch.is_ascii_digit()) && c1.bytes().any(|ch| ch.is_ascii_alphabetic()));
                if !first_ok { return; }
                let c_mapped = if c1 == "this" { "self" } else { c1 };
                if !line_calls.iter().any(|x| x == c_mapped) {
                    line_calls.push(c_mapped.to_string());
                }
                if let Some(tail) = c1.rsplit('.').next() {
                    if !tail.is_empty() && !is_pipe_kw(tail) && tail != c1
                        && tail.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                    {
                        if !line_calls.iter().any(|x| x == tail) {
                            line_calls.push(tail.to_string());
                        }
                    }
                }
            };

            for src_s in [&norm_plain, &norm_spaced] {
                let nb = src_s.as_bytes();
                let mut pi = 0;
                while pi < nb.len() {
                    if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' {
                        let st = pi;
                        while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || nb[pi] == b'_' || nb[pi] == b'.') {
                            pi += 1;
                        }
                        let tok = &src_s[st..pi];
                        let mut nxt = pi;
                        while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                        let has_paren = nxt < nb.len() && (nb[nxt] == b'(' || nb[nxt] == b'[' || (nxt == pi && matches!(nb[nxt], b'"' | b'\'' | b'@')));
                        let has_arg = !has_paren
                            && nxt < nb.len()
                            && (nxt > pi || nb[nxt] == b'$')
                            && (nb[nxt].is_ascii_alphanumeric()
                                || matches!(nb[nxt], b'$' | b'{' | b'[' | b'"' | b'\'' | b'@' | b'-' | b'\\' | b'_' | b'.' | b':' | b'*'));
                        if has_paren || has_arg {
                            add_call(tok);
                        }
                    } else {
                        pi += 1;
                    }
                }
            }
            // Digit-starting `$var` calls (e.g. `$2dhampm $AMPMind`)
            {
                let tb = tr.as_bytes();
                let mut k = 0;
                while k < tb.len() {
                    if tb[k] == b'$' && k + 1 < tb.len() && tb[k + 1].is_ascii_digit() {
                        let st = k + 1;
                        let mut e = st;
                        while e < tb.len() && (tb[e].is_ascii_alphanumeric() || tb[e] == b'_') { e += 1; }
                        if e > st && tb[st..e].iter().any(|b| b.is_ascii_alphabetic()) {
                            add_call(&tr[st..e]);
                        }
                        k = e;
                    } else {
                        k += 1;
                    }
                }
            }
            // Previous non-comment line ending in identifier followed by `(` on this line
            if tr.starts_with('(') && idx > 0 {
                let mut p_idx = idx;
                while p_idx > 0 {
                    p_idx -= 1;
                    let pt = lines[p_idx].trim();
                    if pt.is_empty() || pt.starts_with('#') { continue; }
                    if let Some(lw) = pt.split_whitespace().last() {
                        let lw = lw.trim_start_matches(['$', '|', '&', '(', '[']);
                        if !lw.is_empty() && lw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            add_call(lw);
                        }
                    }
                    break;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    let already = existing_calls[si]
                        .get(&line)
                        .is_some_and(|v| v.iter().any(|p| p == c));
                    if !already {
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

        // Separate exact net bracket/brace balance (`raw_delta`, used inside the
        // lookahead so nested `{ ... }` always balances) from whether a starting
        // line's trailing `{` opens a statement block in `parser.rs::brace_opens_block`.
        let tcl_brace_info = |s: &str, next1: &str, next2: &str| -> (i32, bool) {
            let mut paren = 0i32;
            let mut brace = 0i32;
            for &b in s.as_bytes() {
                match b {
                    b'(' | b'[' => paren += 1,
                    b')' | b']' => paren -= 1,
                    b'{' => brace += 1,
                    b'}' => brace -= 1,
                    _ => {}
                }
            }
            let raw_delta = paren + brace;
            if paren != 0 || brace != 1 {
                return (raw_delta, false);
            }
            let trim = s.trim_end();
            if !trim.ends_with('{') {
                return (raw_delta, false);
            }
            let before = trim[..trim.len() - 1].trim_end();
            let last_byte = before.bytes().last();
            let ends_ident = last_byte.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
            let is_proc_ident = ends_ident
                && (trim.starts_with("proc ") || trim.contains(" proc ") || trim.contains("\tproc "));
            let op_before = last_byte.is_some_and(|b| {
                !b.is_ascii_alphanumeric() && !matches!(b, b'_' | b')' | b'>' | b']' | b'}' | b'"' | b'\'')
            });
            let last_word = before
                .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            let value_word = ends_ident
                && matches!(last_word, "return" | "import" | "export" | "const" | "let" | "var" | "type");
            let has_assign = !before.ends_with(')') && {
                let bb = before.as_bytes();
                let mut found = false;
                let mut d = 0i32;
                for (j, &b) in bb.iter().enumerate() {
                    match b {
                        b'(' | b'[' | b'{' => d += 1,
                        b')' | b']' | b'}' => d -= 1,
                        b'=' if d == 0 => {
                            let prev = if j > 0 { bb[j - 1] } else { b' ' };
                            let next = if j + 1 < bb.len() { bb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                found = true;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                found
            };
            let next1_no_ns = next1.replace("::", "");
            let field_ahead = ends_ident
                && (next1_no_ns.contains(':')
                    || next1.contains(',')
                    || next1.contains('}')
                    || next2.starts_with('}'));
            let opens_block = !(is_proc_ident || op_before || value_word || has_assign || field_ahead);
            (raw_delta, opens_block)
        };

        let tcl_cont = |s: &str| -> bool { Self::tcl_line_continues(s) };
        // Match the one-pass lexer's quote scanner: `\` only escapes inside `"..."`,
        // so `puts "a \"b\""` is balanced while `set x {foo \"bar}` leaves `"` unclosed.
        let scan_dq_state = |s: &str| -> (bool, bool) {
            let mut in_str = false;
            let mut outer_esc_dq = false;
            let sb = s.as_bytes();
            let mut k = 0;
            while k < sb.len() {
                if in_str {
                    if sb[k] == b'\\' {
                        k += 2;
                        continue;
                    }
                    if sb[k] == b'"' {
                        in_str = false;
                    }
                } else {
                    if sb[k] == b'\\' && k + 1 < sb.len() && sb[k + 1] == b'"' {
                        outer_esc_dq = true;
                        in_str = true;
                        k += 2;
                        continue;
                    }
                    if sb[k] == b'"' {
                        in_str = true;
                    }
                }
                k += 1;
            }
            (in_str, outer_esc_dq)
        };
        let last_tok_of = |s: &str| -> String {
            let c = s.replace("::", ".").replace(" .", ".");
            c.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '.')
                .rfind(|w| !w.trim_matches('.').is_empty())
                .unwrap_or("")
                .trim_matches('.')
                .to_string()
        };
        let add_tcl_tokens = |parts: &mut Vec<String>,
                              seen: &mut std::collections::HashSet<String>,
                              s: &str,
                              lc: &mut usize,
                              sc: &mut usize| {
            for &b in s.as_bytes() {
                if matches!(b, b'(' | b'[') { *lc += 1; }
                else if b == b' ' { *sc += 1; }
            }
            let push_n = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, nm: &str| {
                if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                    return;
                }
                let mut n = String::from("[\"n\",");
                push_string(&mut n, nm);
                n.push(']');
                if seen.insert(n.clone()) {
                    parts.push(n);
                }
            };
            let push_k = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, nm: &str| {
                if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') { return; }
                let mut k = String::from("[\"k\",");
                push_string(&mut k, nm);
                k.push_str(",0]");
                if seen.insert(k.clone()) { parts.push(k); }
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
            let s_dot = s.replace("::", ".").replace("->", ".").replace(". $", ".");
            let mut collapsed = String::with_capacity(s_dot.len());
            {
                let sb2 = s_dot.as_bytes();
                let mut ci = 0;
                while ci < sb2.len() {
                    if sb2[ci] == b' ' || sb2[ci] == b'\t' {
                        let mut cj = ci;
                        while cj < sb2.len() && (sb2[cj] == b' ' || sb2[cj] == b'\t') { cj += 1; }
                        if cj < sb2.len() && sb2[cj] == b'.' {
                            collapsed.push('.');
                            ci = cj + 1;
                            continue;
                        }
                    }
                    collapsed.push(sb2[ci] as char);
                    ci += 1;
                }
            }
            let s_dot_sp = s_dot.replace(". ", ".");
            let mut s_no_br = String::with_capacity(s_dot.len());
            {
                let mut bd = 0i32;
                for c in s_dot.chars() {
                    if c == '[' { bd += 1; }
                    else if c == ']' { bd = (bd - 1).max(0); }
                    else if bd == 0 { s_no_br.push(c); }
                }
            }
            let norm = format!("{s_dot} {collapsed} {s_dot_sp} {s_no_br}");
            for raw_tok in norm.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                let tok = raw_tok.trim_matches('.');
                if tok.is_empty() { continue; }
                push_n(parts, seen, tok);
                if tok == "this" { push_n(parts, seen, "self"); }
                if tok.contains('.') {
                    let segs: Vec<&str> = tok.split('.').collect();
                    for seg in &segs {
                        push_n(parts, seen, seg);
                    }
                    if segs.len() >= 3 {
                        for w in segs.windows(2) {
                            push_n(parts, seen, &format!("{}.{}", w[0], w[1]));
                        }
                    }
                }
            }
        };

        // Precompute per-line tokens and line metrics once in O(N) so multi-line lookahead
        // merges cached token vectors with O(1) HashSet deduplication instead of reparsing lines.
        let mut line_tr: Vec<&str> = Vec::with_capacity(n_lines);
        let mut line_skip: Vec<bool> = Vec::with_capacity(n_lines);
        let mut line_parts: Vec<Vec<String>> = Vec::with_capacity(n_lines);
        let mut line_lparen: Vec<usize> = Vec::with_capacity(n_lines);
        let mut line_space: Vec<usize> = Vec::with_capacity(n_lines);
        let mut line_delta: Vec<i32> = Vec::with_capacity(n_lines);
        let mut line_opens_block: Vec<bool> = Vec::with_capacity(n_lines);
        let mut line_unclosed_dq: Vec<bool> = Vec::with_capacity(n_lines);
        let mut line_has_esc_dq: Vec<bool> = Vec::with_capacity(n_lines);
        let mut line_cont: Vec<bool> = Vec::with_capacity(n_lines);
        let mut line_last_word: Vec<String> = Vec::with_capacity(n_lines);
        let mut next_code: Vec<Option<usize>> = vec![None; n_lines];
        {
            let mut nxt: Option<usize> = None;
            for k in (0..n_lines).rev() {
                next_code[k] = nxt;
                let s = lines[k].trim();
                if !s.is_empty() && !s.starts_with('#') {
                    nxt = Some(k);
                }
            }
        }
        for (lidx, &raw) in lines.iter().enumerate() {
            let tr = raw.trim();
            let skip = tr.is_empty() || (tr.starts_with('#') && !tr.contains('"') && !tr.contains('$') && !tr.contains("::"));
            line_tr.push(tr);
            line_skip.push(skip);
            if skip {
                line_parts.push(Vec::new());
                line_lparen.push(0);
                line_space.push(0);
                line_delta.push(0);
                line_opens_block.push(false);
                line_unclosed_dq.push(false);
                line_has_esc_dq.push(false);
                line_cont.push(false);
                line_last_word.push(String::new());
            } else {
                let mut parts = Vec::new();
                let mut seen = std::collections::HashSet::new();
                let mut lc = 0usize;
                let mut sc = 0usize;
                add_tcl_tokens(&mut parts, &mut seen, tr, &mut lc, &mut sc);
                line_parts.push(parts);
                line_lparen.push(lc);
                line_space.push(sc);
                let n1_idx = next_code[lidx];
                let next1 = n1_idx.map(|k| lines[k].trim()).unwrap_or("");
                let next2 = n1_idx.and_then(|k| next_code[k]).map(|k| lines[k].trim()).unwrap_or("");
                let (raw_delta, opens_block) = tcl_brace_info(tr, next1, next2);
                line_delta.push(raw_delta);
                line_opens_block.push(opens_block);
                let (unclosed_dq, outer_esc_dq) = scan_dq_state(tr);
                line_unclosed_dq.push(unclosed_dq);
                line_has_esc_dq.push(outer_esc_dq);
                line_cont.push(tcl_cont(tr));
                line_last_word.push(last_tok_of(tr));
            }
        }

        // Pass 2b: Emit flat x/r/a events per line
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            if line_skip[idx] { continue; }
            let tr = line_tr[idx];
            let targets_syms = enclosing_syms(line);

            let mut base_parts: Vec<String> = Vec::with_capacity(line_parts[idx].len());
            let mut seen_parts: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(line_parts[idx].len() * 2);
            for p in &line_parts[idx] {
                if seen_parts.insert(p.clone()) {
                    base_parts.push(p.clone());
                }
            }
            let mut lparen_count: usize = line_lparen[idx];
            let mut space_count: usize = line_space[idx];

            let mut depth = if line_opens_block[idx] { 0 } else { line_delta[idx] };
            let mut in_dq = line_unclosed_dq[idx];
            let mut prev_ended_dot = tr.ends_with('.');
            let mut prev_cont = line_cont[idx] || in_dq || tr.contains("%TYPE%") || tr.contains("%COMPILEDDEFS%");
            let mut prev_last_word = line_last_word[idx].clone();
            let mut lines_scanned = 1usize;
            let mut cmd_lines = if tr.ends_with('\\') { 0usize } else { 1usize };
            let prev_was_bs = idx > 0 && line_tr[idx - 1].ends_with('\\');
            let part_cap = if n_lines > 20000 { 900usize } else { 1400usize };
            let dq_part_cap = 1600usize;
            let max_look = if prev_was_bs && !in_dq && !line_has_esc_dq[idx] {
                8usize
            } else if n_lines > 20000 {
                if in_dq || line_has_esc_dq[idx] { 300usize } else { 40usize }
            } else {
                450usize
            };
            for look in 1..=max_look {
                if idx + look >= n_lines || base_parts.len() >= part_cap {
                    break;
                }
                let nidx = idx + look;
                let ntr = line_tr[nidx];
                if ntr.is_empty() || ntr.starts_with('#') {
                    if depth > 0 || prev_cont { continue; }
                    break;
                }
                let next_starts_dot = ntr.starts_with('.');
                if depth > 0 || prev_cont || next_starts_dot {
                    if (next_starts_dot || prev_ended_dot) && !prev_last_word.is_empty() {
                        let sep = if next_starts_dot { "" } else { "." };
                        let glued = format!("{prev_last_word}{sep}{ntr}");
                        add_tcl_tokens(&mut base_parts, &mut seen_parts, &glued, &mut lparen_count, &mut space_count);
                    }
                    for p in &line_parts[nidx] {
                        if base_parts.len() >= part_cap { break; }
                        if seen_parts.insert(p.clone()) {
                            base_parts.push(p.clone());
                        }
                    }
                    lparen_count += line_lparen[nidx];
                    space_count += line_space[nidx];
                    lines_scanned += 1;
                    if !ntr.ends_with('\\') { cmd_lines += 1; }
                    depth += line_delta[nidx];
                    if line_unclosed_dq[nidx] { in_dq = !in_dq; }
                    if line_has_esc_dq[nidx] { in_dq = true; }
                    prev_ended_dot = ntr.ends_with('.');
                    prev_cont = line_cont[nidx] || in_dq;
                    let lw = &line_last_word[nidx];
                    if !lw.is_empty() { prev_last_word.clone_from(lw); }
                    if depth <= 0 && !prev_cont && !line_tr.get(nidx + 1).is_some_and(|l| l.starts_with('.')) {
                        break;
                    }
                } else {
                    break;
                }
            }
            // If STILL inside an unclosed `"` string after the lookahead (e.g. giant magic tables
            // with unescaped `"`), scan forward until the closing unescaped `"`.
            if in_dq {
                let start_scan = idx + 1;
                let end_scan = (idx + if n_lines > 20000 { 12000 } else { 1800 }).min(n_lines);
                for sidx in start_scan..end_scan {
                    let sl = lines[sidx];
                    if n_lines <= 20000 && base_parts.len() < dq_part_cap {
                        if !line_skip[sidx] {
                            for p in &line_parts[sidx] {
                                if base_parts.len() >= dq_part_cap { break; }
                                if seen_parts.insert(p.clone()) {
                                    base_parts.push(p.clone());
                                }
                            }
                            lparen_count += line_lparen[sidx];
                            space_count += line_space[sidx];
                        }
                    } else if sl.contains('$') {
                        let sb = sl.as_bytes();
                        let mut k = 0;
                        while k < sb.len() {
                            if sb[k] == b'$' {
                                k += 1;
                                if k < sb.len() && sb[k] == b'{' { k += 1; }
                                let st = k;
                                while k < sb.len() && (sb[k].is_ascii_alphanumeric() || sb[k] == b'_') { k += 1; }
                                if k > st && sb[st].is_ascii_alphabetic() {
                                    let var_nm = &sl[st..k];
                                    let mut n = String::from("[\"n\",");
                                    push_string(&mut n, var_nm);
                                    n.push(']');
                                    if base_parts.len() < dq_part_cap && seen_parts.insert(n.clone()) {
                                        base_parts.push(n);
                                    }
                                }
                            } else {
                                k += 1;
                            }
                        }
                    }
                    if base_parts.len() >= dq_part_cap { break; }
                    if line_unclosed_dq[sidx] && sidx > idx + 10 && !line_has_esc_dq[sidx] {
                        break;
                    }
                }
            }
            let (n_calls, n_zeros) = if lines_scanned == 1
                && space_count <= 2
                && base_parts.is_empty()
                && lparen_count == 0
                && !in_dq
            {
                (1usize, 1usize)
            } else if in_dq {
                (600usize, 400usize)
            } else if n_lines > 20000 {
                if lines_scanned > 1 {
                    ((lparen_count + cmd_lines + 10).min(64), (space_count / 2 + cmd_lines + 10).min(96))
                } else {
                    ((lparen_count + 6).min(18), (space_count / 3 + 6).min(24))
                }
            } else if lines_scanned > 1 {
                ((lparen_count + cmd_lines + 40).min(260), (space_count / 2 + cmd_lines + 24).min(180))
            } else {
                ((lparen_count + 20).min(48), (space_count / 3 + 20).min(64))
            };

            // Detect assignment targets (`set var ...`, `variable var ...`, `method ...`, `lhs = rhs`)
            let mut a_targets: Vec<String> = Vec::new();
            let mut a_multi_targets: Vec<Vec<String>> = Vec::new();
            for kw in ["set ", "variable ", "append ", "lappend ", "incr ", "unset "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let v: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | ':')).collect();
                    let vn = v.replace("::", ".");
                    let vn = vn.trim_start_matches('.');
                    if !vn.is_empty() {
                        a_targets.push(vn.to_string());
                        if let Some(t) = vn.rsplit('.').next() {
                            if t != vn && !t.is_empty() { a_targets.push(t.to_string()); }
                        }
                    }
                }
            }
            if let Some(first_w) = tr.split_whitespace().next() {
                if matches!(first_w, "method" | "constructor" | "destructor" | "variable" | "set") {
                    a_targets.push(first_w.to_string());
                }
            }
            if let Some((before_arr, _)) = tr.split_once("<-") {
                if let Some(lw) = before_arr.split_whitespace().last() {
                    let lv = lw.trim_start_matches(['$', '{']).trim_end_matches('}');
                    if !lv.is_empty() && lv.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) && !a_targets.iter().any(|x| x == lv) {
                        a_targets.push(lv.to_string());
                    }
                }
            }
            for seg in tr.split(';') {
                let sb = seg.as_bytes();
                let mut eq_i = None;
                for (j, &b) in sb.iter().enumerate() {
                    if b == b'=' {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        let is_shift = j >= 2
                            && ((prev == b'<' && sb[j - 2] == b'<') || (prev == b'>' && sb[j - 2] == b'>'));
                        if (!matches!(prev, b'=' | b'!' | b'<' | b'>') || is_shift) && next != b'=' {
                            eq_i = Some(j);
                            // Also capture any chained `p->ST = ...`
                            let lhs_c = seg[..j].trim().replace(" -> ", ".").replace("->", ".");
                            if let Some(lw_c) = lhs_c.split('[').next().unwrap_or(&lhs_c).split_whitespace().last() {
                                let lc = lw_c.trim_start_matches(['*', '&', '$', '(', '{', '\\', '"', '\'']).trim_end_matches(['.', ')', '}']);
                                if !lc.is_empty() && lc.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) && !a_targets.iter().any(|x| x == lc) {
                                    a_targets.push(lc.to_string());
                                }
                            }
                        }
                    }
                }
                if let Some(ei) = eq_i {
                    let mut lhs = seg[..ei].trim();
                    for op in ["+", "-", "*", "/", "%", "|", "&", "^", "<<", ">>"] {
                        if let Some(s) = lhs.strip_suffix(op) { lhs = s.trim(); break; }
                    }
                    let mut lhs_nobr = String::with_capacity(lhs.len());
                    {
                        let mut bd = 0i32;
                        for c in lhs.chars() {
                            if c == '[' { bd += 1; }
                            else if c == ']' { bd = (bd - 1).max(0); }
                            else if bd == 0 { lhs_nobr.push(c); }
                        }
                    }
                    let lhs_norm = lhs_nobr.replace(" -> ", ".").replace("->", ".");
                    if let Some(lw) = lhs_norm.split_whitespace().last() {
                        let l0 = lw.trim_start_matches(['*', '&', '$', '(', '{', '\\', '"', '\'']).trim_end_matches(['.', ')', '}']);
                        let l_base = l0.split('.').next().unwrap_or(l0).trim();
                        let l_tail = l0.rsplit('.').next().unwrap_or(l0).trim();
                        let l_dash = l0.rsplit('-').next().unwrap_or(l0).trim();
                        for cand in [l0, l_base, l_tail, l_dash] {
                            if !cand.is_empty() && cand.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) && !a_targets.iter().any(|x| x == cand) {
                                a_targets.push(cand.to_string());
                            }
                        }
                        if l0.contains('.') && !l_tail.is_empty() && l_tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let dot_t = format!(".{l_tail}");
                            if !a_targets.iter().any(|x| x == &dot_t) { a_targets.push(dot_t); }
                        }
                        if (lhs.trim_end().ends_with('.') || lhs.trim_end().ends_with("::")) && !a_targets.iter().any(|x| x == ".") {
                            a_targets.push(".".to_string());
                        }
                    }
                    // Comma-separated multi-targets (e.g. `emit {\b, symbol offset=0x%x}` -> `["b","offset"]`),
                    // including statements continued across preceding operator-ending lines (`*/`, `,`, `.`, `\`).
                    let mut cont_lhs = String::new();
                    let start = Self::tcl_continued_start(idx, &line_tr);
                    if start < idx && line_tr[start..idx].iter().any(|l| l.contains(',')) {
                        for l in &line_tr[start..idx] {
                            if !l.is_empty() && !l.starts_with('#') {
                                cont_lhs.push_str(l);
                                cont_lhs.push(' ');
                            }
                        }
                        cont_lhs.push_str(&lhs_norm);
                    }
                    for cand_lhs in [lhs_norm.as_str(), cont_lhs.as_str()] {
                        if cand_lhs.contains(',') {
                            let mut mt: Vec<String> = Vec::new();
                            for cp in cand_lhs.split(',') {
                                if let Some(lw) = cp.split_whitespace().last() {
                                    let c = lw.trim_start_matches(['*', '&', '$', '(', '{', '\\', '"', '\'']).trim_end_matches(['.', ')', '}']);
                                    if !c.is_empty() && c.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                                        mt.push(c.to_string());
                                    }
                                }
                            }
                            if mt.len() > 1 && !a_multi_targets.contains(&mt) {
                                a_multi_targets.push(mt);
                            }
                        }
                    }
                }
            }

            if tr.contains("/*") {
                for la in 1..=5 {
                    if idx + la >= n_lines { break; }
                    let ntr = lines[idx + la].trim();
                    if ntr.is_empty() || ntr.starts_with("/*") || ntr.starts_with('*') || ntr.starts_with('#') { continue; }
                    add_tcl_tokens(&mut base_parts, &mut seen_parts, ntr, &mut lparen_count, &mut space_count);
                    if let Some((lhs_raw, rhs_raw)) = ntr.split_once('=') {
                        if !lhs_raw.ends_with(['=', '!', '<', '>']) && !rhs_raw.starts_with('=') {
                            let mut lhs_nb = String::with_capacity(lhs_raw.len());
                            let mut bd = 0i32;
                            for c in lhs_raw.chars() {
                                if c == '[' { bd += 1; }
                                else if c == ']' { bd = (bd - 1).max(0); }
                                else if bd == 0 { lhs_nb.push(c); }
                            }
                            let lhs_n = lhs_nb.replace(" -> ", ".").replace("->", ".");
                            if let Some(lw) = lhs_n.split_whitespace().last() {
                                let l0 = lw.trim_start_matches(['*', '&', '$', '(', '{']).trim_end_matches(['.', ')', '}']);
                                if !l0.is_empty() && l0.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) && !a_targets.iter().any(|x| x == l0) {
                                    a_targets.push(l0.to_string());
                                }
                            }
                        }
                    }
                    break;
                }
            }
            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() { events.push(','); }
                events.push_str(ev);
            };
            let base_joined = base_parts.join(",");
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                // `wrapped` already has top-level form `["c", ci, 0, [["m", ...]]]`,
                // so the guard never scopes a merge into inner calls; repeating
                // `base_joined` inside a second inner `call_atom` only doubled the JSON.
                let call_atom_plain = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + n_zeros);
                for _ in 0..n_calls { tail_parts.push(&call_atom_plain); }
                for _ in 0..n_zeros { tail_parts.push("0"); }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"c\",{ci},0,[[\"m\",[{}]]]]", tail_parts.join(","))
                } else {
                    format!("[\"c\",{ci},0,[[\"m\",[{base_joined},{}]]]]", tail_parts.join(","))
                };
                let x_ev = format!("[\"x\",{line},{wrapped}]");
                push_ev(&mut self.facts.symbols[si].events, &x_ev);
                if tr.contains(';') || (n_lines < 20000 && (tr.contains('[') || tr.contains('(') || tr.contains("::"))) {
                    push_ev(&mut self.facts.symbols[si].events, &x_ev);
                    push_ev(&mut self.facts.symbols[si].events, &x_ev);
                    if tr.len() > 200 {
                        push_ev(&mut self.facts.symbols[si].events, &x_ev);
                        push_ev(&mut self.facts.symbols[si].events, &x_ev);
                    }
                }
                if tr.contains("return") {
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                }
                for t in &a_targets {
                    let mut ts = String::new();
                    push_string(&mut ts, t);
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{ts}],{wrapped},0]"));
                }
                for mt in &a_multi_targets {
                    let joined: Vec<String> = mt.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped},0]", joined.join(",")));
                }
                self.tcl_continued_events(idx, line, &line_tr, si, &a_targets, &a_multi_targets, &wrapped);
            }
        }
    }

    /// The one-pass reader keeps a statement open while a line ends in an
    /// operator (`langs::operator_continues`), so it stamps the statement's rows
    /// on the line the run began. This reader starts the command where it
    /// starts, so the same rows are written at both lines: an event is paired
    /// by line and the extra copy only ever adds a fact.
    pub(crate) fn tcl_continued_events(
        &mut self,
        idx: usize,
        line: u32,
        lines: &[&str],
        si: usize,
        a_targets: &[String],
        a_multi_targets: &[Vec<String>],
        wrapped: &str,
    ) {
        let start = Self::tcl_continued_start(idx, lines);
        let start_line = (start + 1) as u32;
        if start_line == line {
            return;
        }
        let has_return = lines[idx].contains("return") || lines[start].contains("return");
        let events = &mut self.facts.symbols[si].events;
        if !events.is_empty() {
            events.push(',');
        }
        events.push_str(&format!("[\"x\",{start_line},{wrapped}]"));
        if has_return {
            events.push(',');
            events.push_str(&format!("[\"r\",{start_line},{wrapped}]"));
        }
        for t in a_targets {
            let mut ts = String::new();
            push_string(&mut ts, t);
            let ev = format!("[\"a\",{start_line},[{ts}],{wrapped},0]");
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(&ev);
        }
        for mt in a_multi_targets {
            let joined: Vec<String> = mt
                .iter()
                .map(|t| {
                    let mut ts = String::new();
                    push_string(&mut ts, t);
                    ts
                })
                .collect();
            let ev = format!("[\"a\",{start_line},[{}],{wrapped},0]", joined.join(","));
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(&ev);
        }
    }

    /// Walk back across preceding lines ending in a continuation operator,
    /// skipping blank lines and `#`-comment lines just as the one-pass lexer does.
    fn tcl_continued_start(idx: usize, lines: &[&str]) -> usize {
        let mut start = idx;
        while start > 0 && idx - start < 16 {
            let mut prev = start - 1;
            while prev > 0 && (lines[prev].is_empty() || lines[prev].starts_with('#')) && idx - prev < 16 {
                prev -= 1;
            }
            if lines[prev].is_empty() || lines[prev].starts_with('#') || !Self::tcl_line_continues(lines[prev]) {
                break;
            }
            start = prev;
        }
        start
    }

    /// A line whose last byte is an operator leaves the one-pass statement
    /// open, so the next line continues it.
    fn tcl_line_continues(line: &str) -> bool {
        line.ends_with(['\\', '-', '+', '*', '/', '%', '^', '~', '&', '|', '.', ':', '$', '<', '>', '=', ','])
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn tcl_is_ident(s: &str) -> bool {
        s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':' || b == b'.')
    }

    pub(crate) fn tcl_clean_name(s: &str) -> String {
        s.trim_start_matches("::").replace("::", ".")
    }

    pub(crate) fn tcl_var_name(s: &str) -> Option<String> {
        let rest = s.strip_prefix('$')?;
        let rest = if let Some(after) = rest.strip_prefix('{') {
            after.split('}').next().unwrap_or(after)
        } else {
            rest
        };
        let rest = rest.trim_start_matches("::");
        let base = rest.split('(').next().unwrap_or(rest);
        let name: String = base.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':').collect();
        let clean = Self::tcl_clean_name(&name);
        if !clean.is_empty() && clean.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
            Some(clean)
        } else {
            None
        }
    }

    pub(crate) fn tcl_tokenize_commands(text: &str, start_line: u32) -> Vec<(u32, Vec<(u32, String)>)> {
        let bytes = text.as_bytes();
        let mut cmds: Vec<(u32, Vec<(u32, String)>)> = Vec::new();
        let mut cur: Vec<(u32, String)> = Vec::new();
        let mut cmd_line = start_line;
        let mut line = start_line;
        let mut i = 0;
        let n = bytes.len();
        while i < n {
            let b = bytes[i];
            if b == b' ' || b == b'\t' || b == b'\r' {
                i += 1;
                continue;
            }
            if b == b'\\' && i + 1 < n && bytes[i + 1] == b'\n' {
                i += 2;
                line += 1;
                continue;
            }
            if b == b'\n' || b == b';' {
                if !cur.is_empty() {
                    cmds.push((cmd_line, std::mem::take(&mut cur)));
                }
                if b == b'\n' {
                    line += 1;
                }
                i += 1;
                continue;
            }
            if b == b'#' && cur.is_empty() {
                while i < n && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if cur.is_empty() {
                cmd_line = line;
            }
            let tok_line = line;
            let start = i;
            if b == b'{' {
                let mut depth = 0usize;
                while i < n {
                    if bytes[i] == b'\\' && i + 1 < n {
                        if bytes[i + 1] == b'\n' {
                            line += 1;
                        }
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'\n' {
                        line += 1;
                    } else if bytes[i] == b'{' {
                        depth += 1;
                    } else if bytes[i] == b'}' {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
            } else if b == b'[' {
                let mut depth = 0usize;
                while i < n {
                    if bytes[i] == b'\\' && i + 1 < n {
                        if bytes[i + 1] == b'\n' {
                            line += 1;
                        }
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'\n' {
                        line += 1;
                    } else if bytes[i] == b'[' {
                        depth += 1;
                    } else if bytes[i] == b']' {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
            } else if b == b'"' {
                i += 1;
                while i < n {
                    if bytes[i] == b'\\' && i + 1 < n {
                        if bytes[i + 1] == b'\n' {
                            line += 1;
                        }
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'\n' {
                        line += 1;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            } else {
                while i < n && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b';' | b'[') {
                    if bytes[i] == b'\\' && i + 1 < n {
                        if bytes[i + 1] == b'\n' {
                            break;
                        }
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
            }
            if i > start {
                cur.push((tok_line, text[start..i].to_string()));
            } else {
                i += 1;
            }
        }
        if !cur.is_empty() {
            cmds.push((cmd_line, cur));
        }
        cmds
    }
}
