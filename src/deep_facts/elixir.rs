//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_elixir(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0xC0;
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!' || b >= 0x80;

        // Precompute multi-line heredoc spans (`"""..."""` and `'''...'''`) so
        // import/symbol scanners skip heredoc text and Pass 4 follows past closing `"""`.
        let mut in_heredoc_body: Vec<bool> = vec![false; n_lines + 1];
        let mut heredoc_end: Vec<usize> = vec![0; n_lines + 1];
        {
            let src = self.src;
            let len = src.len();
            let mut p = 0usize;
            while p < len {
                let b = src[p];
                if b == b'#' && src.get(p + 1) != Some(&b'{') {
                    while p < len && src[p] != b'\n' { p += 1; }
                    continue;
                }
                if b == b'?' && (p == 0 || !is_id_cont(src[p - 1])) && p + 1 < len && !src[p + 1].is_ascii_whitespace() {
                    p = elixir_skip_char_lit(src, p, len);
                    continue;
                }
                if let Some((next, _, _, _)) = elixir_skip_literal(src, p, len) {
                    let is_heredoc = matches!(src.get(p..p + 3), Some(b"\"\"\"" | b"'''"))
                        || (b == b'~' && {
                            let mut q = p + 1;
                            while q < len && src[q].is_ascii_alphabetic() { q += 1; }
                            matches!(src.get(q..q + 3), Some(b"\"\"\"" | b"'''"))
                        });
                    if is_heredoc {
                        let s_ln = self.line_starts.partition_point(|&s| (s as usize) <= p);
                        let e_ln = self.line_starts.partition_point(|&s| (s as usize) <= next.saturating_sub(1));
                        if e_ln > s_ln && s_ln <= n_lines {
                            let e_clamped = e_ln.min(n_lines);
                            heredoc_end[s_ln] = heredoc_end[s_ln].max(e_clamped);
                            for slot in in_heredoc_body.iter_mut().take(e_clamped + 1).skip(s_ln + 1) {
                                *slot = true;
                            }
                        }
                    }
                    p = next.max(p + 1);
                    continue;
                }
                p += 1;
            }
        }

        let strip_ex_comment = |raw: &str| -> String {
            let b = raw.as_bytes();
            let mut in_s = false;
            let mut i = 0usize;
            while i < b.len() {
                if in_s {
                    if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
                    if b[i] == b'"' { in_s = false; }
                    i += 1;
                    continue;
                }
                if b[i] == b'?' && (i == 0 || !is_id_cont(b[i - 1])) && i + 1 < b.len() && !b[i + 1].is_ascii_whitespace() {
                    i = elixir_skip_char_lit(b, i, b.len());
                    continue;
                }
                if b[i] == b'"' { in_s = true; i += 1; continue; }
                if b[i] == b'#' && (i + 1 >= b.len() || b[i + 1] != b'{') {
                    return raw[..i].trim().to_string();
                }
                i += 1;
            }
            raw.trim().to_string()
        };

        // 1. Missing Elixir imports (`import`, `use`, `alias`, `require`)
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            if in_heredoc_body[idx + 1] { continue; }
            let ln32 = (idx + 1) as u32;
            let tr = strip_ex_comment(raw_line);
            for kw in ["import ", "use ", "alias ", "require "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    if rest.starts_with('=') || rest.starts_with('(') { continue; }
                    if let Some(brace) = rest.find(".{") {
                        let base = rest[..brace].trim().trim_start_matches(':');
                        let mut group_buf = rest[brace + 2..].to_string();
                        let mut end_b = group_buf.find('}');
                        let mut next_ln = idx + 1;
                        while end_b.is_none() && next_ln < n_lines && next_ln <= idx + 32 {
                            group_buf.push(' ');
                            group_buf.push_str(&strip_ex_comment(lines[next_ln]));
                            end_b = group_buf.find('}');
                            next_ln += 1;
                        }
                        if let Some(end_b) = end_b {
                            for sub in group_buf[..end_b].split(',') {
                                let sub = sub.trim();
                                if sub.is_empty() { continue; }
                                let (sub_prefix, leaf) = match sub.rsplit_once('.') {
                                    Some((p, l)) => (p.trim(), l.trim()),
                                    None => ("", sub),
                                };
                                if leaf.is_empty() || !is_id_start(leaf.as_bytes()[0]) { continue; }
                                let item_mod = if sub_prefix.is_empty() {
                                    base.to_string()
                                } else {
                                    format!("{base}.{sub_prefix}")
                                };
                                if existing_imports.insert((item_mod.clone(), leaf.to_string(), leaf.to_string(), 0)) {
                                    self.facts.imports.push(Import {
                                        module: item_mod, name: leaf.to_string(), alias: leaf.to_string(), kind: 0, line: ln32,
                                    });
                                }
                            }
                            continue;
                        }
                    }
                    let rest_mod = rest.strip_prefix(':').unwrap_or(rest);
                    let mod_path: String = rest_mod
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    let mod_path = mod_path.trim_end_matches('.');
                    if mod_path.is_empty() || !is_id_start(mod_path.as_bytes()[0]) { continue; }
                    let mut alias_nm = mod_path.rsplit('.').next().unwrap_or(mod_path).to_string();
                    if let Some(as_pos) = rest.find("as:") {
                        let after_as = rest[as_pos + 3..].trim_start();
                        let custom: String = after_as
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                            .collect();
                        if !custom.is_empty() { alias_nm = custom; }
                    }
                    if existing_imports.insert((mod_path.to_string(), String::new(), alias_nm.clone(), 0)) {
                        self.facts.imports.push(Import {
                            module: mod_path.to_string(), name: String::new(), alias: alias_nm, kind: 0, line: ln32,
                        });
                    }
                }
            }
        }

        // 2. Missing Elixir def/defp/defmacro/defmacrop/defguard/defdelegate/defmodule/defprotocol symbols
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
            if in_heredoc_body[idx + 1] { continue; }
            let ln32 = (idx + 1) as u32;
            let tr = strip_ex_comment(raw_line);
            for (kw, kind) in [
                ("def ", KIND_FUNCTION),
                ("defp ", KIND_FUNCTION),
                ("defmacro ", KIND_FUNCTION),
                ("defmacrop ", KIND_FUNCTION),
                ("defguard ", KIND_FUNCTION),
                ("defguardp ", KIND_FUNCTION),
                ("defdelegate ", KIND_FUNCTION),
                ("defmodule ", KIND_CLASS),
                ("defprotocol ", KIND_CLASS),
            ] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '?' || *c == '!').collect();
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

        // 3. Elixir call scanner + keyword-arg `k` tokens + per-line token precompute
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

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let line_start = self.line_starts.get(idx).copied().unwrap_or(0) as usize;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            // Inside `"""..."""` heredocs, a line starting with `# ` may hold
            // `#{call(...)}` interpolations that `strip_ex_comment` would drop.
            if raw_line.contains("#{") {
                let rb = raw_line.as_bytes();
                let mut p = 0usize;
                while p + 1 < rb.len() {
                    if rb[p] == b'\\' { p += 2; continue; }
                    if rb[p] == b'#' && rb[p + 1] == b'{' {
                        let bs = p + 2;
                        let (mut k, mut nest) = (bs, 1i32);
                        while k < rb.len() && nest > 0 {
                            match rb[k] {
                                b'\\' if k + 1 < rb.len() => k += 2,
                                b'{' => { nest += 1; k += 1; }
                                b'}' => { nest -= 1; k += 1; }
                                _ => k += 1,
                            }
                        }
                        let be = if nest == 0 { k - 1 } else { rb.len() };
                        let slice = &raw_line[bs..be];
                        let sb = slice.as_bytes();
                        let mut sj = 0usize;
                        while sj < sb.len() {
                            if is_id_start(sb[sj]) {
                                let st = sj;
                                sj += 1;
                                while sj < sb.len() {
                                    if is_id_cont(sb[sj]) { sj += 1; }
                                    else if sb[sj] == b'.' && sj + 1 < sb.len() && is_id_start(sb[sj + 1]) { sj += 1; }
                                    else { break; }
                                }
                                let raw_id = &slice[st..sj];
                                if sj < sb.len() && sb[sj] == b'(' && !matches!(raw_id, "if" | "case" | "cond" | "with" | "for" | "fn" | "receive" | "try") {
                                    for &si in &target_syms {
                                        if si < n_syms && existing_calls[si].insert((raw_id.to_string(), ln32)) {
                                            self.facts.symbols[si].calls.push(Call { path: raw_id.to_string(), line: ln32 });
                                        }
                                        if let Some((_, tail)) = raw_id.rsplit_once('.') {
                                            if si < n_syms && existing_calls[si].insert((tail.to_string(), ln32)) {
                                                self.facts.symbols[si].calls.push(Call { path: tail.to_string(), line: ln32 });
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                            sj += 1;
                        }
                        p = k;
                        continue;
                    }
                    p += 1;
                }
            }

            let code = strip_ex_comment(raw_line);
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();

            let mut pdelta = 0i32;
            {
                let cb_p = code.as_bytes();
                let mut pi = 0usize;
                while pi < cb_p.len() {
                    if cb_p[pi] == b'?' && (pi == 0 || !is_id_cont(cb_p[pi - 1])) && pi + 1 < cb_p.len() && !cb_p[pi + 1].is_ascii_whitespace() {
                        pi = elixir_skip_char_lit(cb_p, pi, cb_p.len());
                        continue;
                    }
                    if matches!(cb_p[pi], b'"' | b'\'') && !(pi + 2 < cb_p.len() && cb_p[pi + 1] == cb_p[pi] && cb_p[pi + 2] == cb_p[pi]) {
                        let q = cb_p[pi];
                        pi += 1;
                        while pi < cb_p.len() {
                            if cb_p[pi] == b'\\' && pi + 1 < cb_p.len() { pi += 2; continue; }
                            if cb_p[pi] == q { pi += 1; break; }
                            pi += 1;
                        }
                        continue;
                    }
                    if matches!(cb_p[pi], b'(' | b'[' | b'{') { pdelta += 1; }
                    else if matches!(cb_p[pi], b')' | b']' | b'}') { pdelta -= 1; }
                    pi += 1;
                }
            }
            per_line_pdelta[ln] = pdelta;

            let lead_ws = raw_line.len().saturating_sub(raw_line.trim_start().len());
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    j = elixir_skip_number(cb, j);
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'?' && (j == 0 || !is_id_cont(cb[j - 1])) && j + 1 < cb.len() && !cb[j + 1].is_ascii_whitespace() {
                    toks.push("0".to_string());
                    j = elixir_skip_char_lit(cb, j, cb.len());
                    continue;
                }
                if cb[j] == b'(' {
                    // `(expr).method(args)` or `(expr).(args)` where the receiver is parenthesized.
                    let lp_abs = line_start + lead_ws + j;
                    if self.src.get(lp_abs) == Some(&b'(') {
                        let limit = (lp_abs + 4096).min(self.src.len());
                        let rp = elixir_balanced_end(self.src, lp_abs + 1, limit, false);
                        if rp < limit && self.src[rp] == b')' && self.src.get(rp + 1) == Some(&b'.') {
                            let mut call_lp = None;
                            if self.src.get(rp + 2) == Some(&b'(') {
                                call_lp = Some(rp + 2);
                            } else if rp + 2 < limit && is_id_start(self.src[rp + 2]) {
                                let mut m_end = rp + 2;
                                while m_end < limit && is_id_cont(self.src[m_end]) { m_end += 1; }
                                if m_end < limit && self.src[m_end] == b'(' {
                                    call_lp = Some(m_end);
                                }
                            }
                            if let Some(clp) = call_lp {
                                let mut rs = ExScanState::new();
                                elixir_scan_expr(self.src, lp_abs + 1, rp, 0, &mut rs);
                                let recv_json = match rs.items.len() {
                                    0 => "0".to_string(),
                                    1 => rs.items.pop().unwrap(),
                                    _ => format!(r#"["m",[{}]]"#, rs.items.join(",")),
                                };
                                let (ca, _) = elixir_call_args(self.src, clp, 0);
                                toks.push(format!(r#"["c",0,{recv_json},{ca}]"#));
                            }
                        }
                    }
                    j += 1;
                    continue;
                }
                if matches!(cb[j], b'[' | b'{') {
                    let close = if cb[j] == b'[' { b']' } else { b'}' };
                    let mut k = j + 1;
                    while k < cb.len() && cb[k].is_ascii_whitespace() { k += 1; }
                    if k < cb.len() && cb[k] == close {
                        toks.push("0".to_string());
                        j = k + 1;
                        continue;
                    }
                }
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let q = cb[j];
                    if j + 2 < cb.len() && cb[j + 1] == q && cb[j + 2] == q {
                        let raw_sigil = j >= 2 && cb[j - 1].is_ascii_uppercase() && {
                            let mut k = j - 1;
                            while k > 0 && cb[k - 1].is_ascii_alphabetic() { k -= 1; }
                            k > 0 && cb[k - 1] == b'~'
                        };
                        if q == b'"' && !raw_sigil {
                            let h_abs = line_start + lead_ws + j;
                            if self.src.get(h_abs..h_abs + 3) == Some(b"\"\"\"") {
                                let limit = (h_abs + 16_384).min(self.src.len());
                                if let Some((_, true, bs, be)) = elixir_skip_literal(self.src, h_abs, limit) {
                                    let mut st = ExScanState::new();
                                    elixir_scan_interp(self.src, bs, be, 0, &mut st);
                                    toks.extend(st.items);
                                }
                            }
                        }
                        toks.push("0".to_string());
                        j += 3;
                        continue;
                    }
                    toks.push("0".to_string());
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
                    if kf < cb.len() && cb[kf] == b'[' {
                        let mut k2 = kf + 1;
                        while k2 < cb.len() && cb[k2] != b']' { k2 += 1; }
                        if k2 < cb.len() && cb[k2] == b']' {
                            kf = k2 + 1;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                        }
                    }
                    let dot_call = kf + 1 < cb.len() && cb[kf] == b'.' && cb[kf + 1] == b'(';
                    let lp_off = if dot_call { kf + 1 } else { kf };
                    if lp_off < cb.len() && cb[lp_off] == b'(' {
                        if !matches!(raw_id, "if" | "case" | "cond" | "with" | "for" | "fn" | "receive" | "try") {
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
                        let recv = if dot_call {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, raw_id);
                            r.push(']');
                            r
                        } else if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let lparen_abs = line_start + lead_ws + lp_off;
                        let (args_s, mut after) = if self.src.get(lparen_abs) == Some(&b'(') {
                            elixir_call_args(self.src, lparen_abs, 0)
                        } else if lp_off + 1 < cb.len() && cb[lp_off + 1] == b')' {
                            ("[]".to_string(), lparen_abs + 2)
                        } else {
                            ("[0]".to_string(), lparen_abs + 1)
                        };
                        let mut call_json = format!(r#"["c",0,{recv},{args_s}]"#);
                        toks.push(call_json.clone());
                        // Follow chained calls (`unquote(m).unquote(f)(x)`, `f(a)(b)`).
                        let src_len = self.src.len();
                        for _ in 0..6 {
                            if after < src_len && self.src[after] == b'(' {
                                let (ca, next_after) = elixir_call_args(self.src, after, 0);
                                call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                                toks.push(call_json.clone());
                                after = next_after;
                            } else if after + 1 < src_len && self.src[after] == b'.' && self.src[after + 1] == b'(' {
                                let (ca, next_after) = elixir_call_args(self.src, after + 1, 0);
                                call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                                toks.push(call_json.clone());
                                after = next_after;
                            } else if after + 1 < src_len && self.src[after] == b'.' && is_id_start(self.src[after + 1]) {
                                let mut m_end = after + 1;
                                while m_end < src_len && is_id_cont(self.src[m_end]) { m_end += 1; }
                                if m_end < src_len && self.src[m_end] == b'(' {
                                    let (ca, next_after) = elixir_call_args(self.src, m_end, 0);
                                    call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                                    toks.push(call_json.clone());
                                    after = next_after;
                                } else {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    } else if j < cb.len() && cb[j] == b':' && (j + 1 >= cb.len() || cb[j + 1] != b':') {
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
        }

        // 4. Elixir a/x event pass (map/tuple/list destructuring + `=` line continuation)
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty()
                && !matches!(
                    path,
                    "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete" | "new"
                        | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach" | "while"
                        | "until" | "unless" | "switch" | "try" | "except" | "finally" | "with" | "do"
                        | "match" | "case" | "cond" | "fn" | "receive" | "var!"
                )
        };
        let is_non_pos_line = |ln: u32| -> bool {
            let c = per_line_code.get(ln as usize).map(String::as_str).unwrap_or("");
            !c.is_empty()
                && !c.starts_with("def")
                && !c.starts_with('@')
                && !c.starts_with("use ")
                && !c.starts_with("import ")
                && !c.starts_with("alias ")
                && !c.starts_with("require ")
                && !c.contains("->")
                && !c.contains("=>")
                && !c.contains(") =")
                && !c.contains(")=")
                && !c.contains(" when ")
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| is_safe_callee(&c.path) && c.line != sym.line && c.path != sym.name && is_non_pos_line(c.line))
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path) && c.line != sym.line && is_non_pos_line(c.line)))
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path) && is_non_pos_line(c.line)))
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path) && c.line != sym.line))
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path)))
                    .unwrap_or(0)
            })
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let elixir_line_continues = |s: &str| -> bool {
            s.ends_with('=') || s.ends_with(',') || s.ends_with('|')
                || ["<>", "++", "--", "<-", "::", "|>", "&&", "||", " +", " -", " *", " /", " and", " or"]
                    .iter()
                    .any(|op| s.ends_with(op))
        };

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
            let mut cont = elixir_line_continues(code);
            let mut h_end = heredoc_end[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 512 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 1024 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = if h_end > ln { h_end } else { ln + 1 };
            let mut max_cur = (cur + if pdepth > 0 || cont || h_end > ln { 400 } else { 10 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && !cont && cur > ln + 2 && cur > h_end { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 512 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 1024 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                if heredoc_end[cur] > cur {
                    h_end = h_end.max(heredoc_end[cur]);
                    cur = heredoc_end[cur];
                    max_cur = max_cur.max((cur + 20).min(n_lines));
                    continue;
                }
                pdepth += per_line_pdelta[cur];
                let cc_line = per_line_code[cur].as_str();
                cont = elixir_line_continues(cc_line);
                cur += 1;
            }


            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let mut emitted_a: std::collections::HashSet<Vec<String>> = std::collections::HashSet::new();
            let assign_line = if heredoc_end[ln] > ln && !code.contains('=') {
                per_line_code[heredoc_end[ln]].as_str()
            } else {
                code
            };
            let cb = assign_line.as_bytes();
            let mut scan_from = 0usize;
            while let Some(rel_ep) = assign_line[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'!' | b'<' | b'>') || matches!(next, b'=' | b'>') { continue; }
                let lhs = assign_line[..ep].trim_end();
                let mut tlists: Vec<Vec<String>> = Vec::new();
                if lhs.starts_with("assert ") || lhs == "assert" {
                    tlists.push(vec!["assert".to_string()]);
                } else if lhs.starts_with("refute ") || lhs == "refute" {
                    tlists.push(vec!["refute".to_string()]);
                }
                let lhs_no_assert = lhs
                    .strip_prefix("assert ")
                    .or_else(|| lhs.strip_prefix("refute "))
                    .unwrap_or(lhs)
                    .trim_start();
                let lhs_unpct = if let Some(after_pct) = lhs_no_assert.strip_prefix('%') {
                    if let Some(brace) = after_pct.find('{') {
                        let sname = after_pct[..brace].trim();
                        if sname.is_empty() || sname.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'^')) {
                            &after_pct[brace..]
                        } else {
                            after_pct
                        }
                    } else {
                        after_pct
                    }
                } else if lhs_no_assert.ends_with('}') && !lhs_no_assert.starts_with('{') {
                    lhs_no_assert.rfind('{').map_or(lhs_no_assert, |p| &lhs_no_assert[p..])
                } else {
                    lhs_no_assert
                };
                if (lhs_unpct.starts_with('{') && lhs_unpct.ends_with('}'))
                    || (lhs_unpct.starts_with('[') && lhs_unpct.ends_with(']'))
                    || (lhs_unpct.starts_with("<<") && lhs_unpct.ends_with(">>"))
                {
                    let is_bitstr = lhs_unpct.starts_with("<<");
                    let inner = if is_bitstr {
                        &lhs_unpct[2..lhs_unpct.len() - 2]
                    } else {
                        &lhs_unpct[1..lhs_unpct.len() - 1]
                    };
                    let mut top_parts: Vec<&str> = Vec::new();
                    let (ib, mut p_st, mut dep) = (inner.as_bytes(), 0usize, 0i32);
                    for (pi, &ch) in ib.iter().enumerate() {
                        match ch {
                            b'{' | b'[' | b'(' => dep += 1,
                            b'}' | b']' | b')' => dep = (dep - 1).max(0),
                            b',' if dep == 0 => { top_parts.push(&inner[p_st..pi]); p_st = pi + 1; }
                            _ => {}
                        }
                    }
                    top_parts.push(&inner[p_st..]);
                    let flat_parts: Vec<&str> = inner.split(',').collect();
                    let mut collect = |parts: &[&str]| {
                        let (mut list_full, mut list_nolit, mut list_cons, mut list_nospec, mut list_vals) =
                            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
                        for &part in parts {
                            let has_bar = part.contains('|');
                            let subparts: Vec<&str> = part.split('|').collect();
                            for (si, raw_p) in subparts.iter().enumerate() {
                                let pt = raw_p.trim().trim_matches(|c| matches!(c, '{' | '}' | '[' | ']' | '(' | ')')).trim();
                                if pt.is_empty() || pt.starts_with('"') || pt.starts_with('\'') { continue; }
                                if let Some(colon) = pt.find(':') {
                                    if colon > 0 && pt.as_bytes().get(colon + 1) != Some(&b':') {
                                        let kt = pt[..colon]
                                            .trim_end()
                                            .rsplit(['{', '[', '(', ' ', '\t', '%', '^'])
                                            .next()
                                            .unwrap_or("");
                                        if !kt.is_empty() && is_id_start(kt.as_bytes()[0]) && kt.bytes().all(is_id_cont) {
                                            tlists.push(vec![kt.to_string()]);
                                            list_full.push(kt.to_string());
                                            list_nolit.push(kt.to_string());
                                            list_cons.push(kt.to_string());
                                            let val_clean = pt[colon + 1..]
                                                .trim()
                                                .trim_matches(|c| matches!(c, '{' | '}' | '[' | ']' | '(' | ')'))
                                                .trim()
                                                .trim_start_matches([':', '^']);
                                            if !val_clean.is_empty()
                                                && is_id_start(val_clean.as_bytes()[0])
                                                && val_clean.bytes().all(|b| is_id_cont(b) || b == b'.')
                                                && !matches!(val_clean, "true" | "false" | "nil")
                                            {
                                                list_vals.push(val_clean.to_string());
                                            }
                                            continue;
                                        }
                                    }
                                }
                                let has_spec = pt.contains("::");
                                let clean = pt.split("::").next().unwrap_or(pt).trim().trim_start_matches([':', '^']);
                                if !clean.is_empty() && is_id_start(clean.as_bytes()[0]) && clean.bytes().all(|b| is_id_cont(b) || b == b'.') {
                                    list_full.push(clean.to_string());
                                    if !matches!(clean, "true" | "false" | "nil") {
                                        list_nolit.push(clean.to_string());
                                        list_vals.push(clean.to_string());
                                    }
                                    if !has_bar || si + 1 == subparts.len() { list_cons.push(clean.to_string()); }
                                    if is_bitstr && !has_spec { list_nospec.push(clean.to_string()); }
                                }
                            }
                        }
                        for l in [list_full, list_nolit, list_cons, list_nospec, list_vals] {
                            if !l.is_empty() { tlists.push(l); }
                        }
                    };
                    collect(&flat_parts);
                    collect(&top_parts);
                } else if lhs.contains(',') && lhs.contains("->") {
                    let c_targs: Vec<String> = lhs.split(',').filter_map(|seg| {
                        let st = seg.trim_end();
                        let sb = st.as_bytes();
                        let mut si = sb.len();
                        while si > 0 && is_id_cont(sb[si - 1]) { si -= 1; }
                        let w = &st[si..];
                        (!w.is_empty() && is_id_start(w.as_bytes()[0])).then(|| w.to_string())
                    }).collect();
                    if !c_targs.is_empty() { tlists.push(c_targs); }
                }
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let nm = lhs[li..].trim_start_matches('.');
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    tlists.push(vec![nm.to_string()]);
                    if let Some((_, tail)) = nm.rsplit_once('.') {
                        if !tail.is_empty() && is_id_start(tail.as_bytes()[0]) {
                            tlists.push(vec![tail.to_string()]);
                        }
                    }
                }
                for tlist in tlists {
                    if emitted_a.insert(tlist.clone()) {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, nm) in tlist.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, nm);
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
            }
            // Multi-line destructuring LHS (`%{`, `assert [`, `assert %Struct{`, `{...`):
            // when `=` sits on the closing `}`/`]` line, emit the `a` event on `ln`.
            if emitted_a.is_empty() && per_line_pdelta[ln] > 0 {
                let mut md = per_line_pdelta[ln];
                let mut close_ln = None;
                for mcur in (ln + 1)..=(ln + 60).min(n_lines) {
                    md += per_line_pdelta[mcur];
                    if md <= 0 {
                        let cl = per_line_code[mcur].as_str();
                        let clb = cl.as_bytes();
                        let mut has_assign = false;
                        for (ep, &b) in clb.iter().enumerate() {
                            if b == b'='
                                && !(ep > 0 && matches!(clb[ep - 1], b'=' | b'!' | b'<' | b'>'))
                                && !(ep + 1 < clb.len() && matches!(clb[ep + 1], b'=' | b'>'))
                            {
                                has_assign = true;
                                break;
                            }
                        }
                        if has_assign { close_ln = Some(mcur); }
                        break;
                    }
                }
                if let Some(cln) = close_ln {
                    let mut mtlists: Vec<Vec<String>> = Vec::new();
                    if code.starts_with("assert ") || code == "assert" {
                        mtlists.push(vec!["assert".to_string()]);
                    } else if code.starts_with("refute ") || code == "refute" {
                        mtlists.push(vec!["refute".to_string()]);
                    }
                    let mut mplain: Vec<String> = Vec::new();
                    let mut mnested: Vec<String> = Vec::new();
                    let mut got_ml_key = false;
                    for mcur in ln..=cln {
                        let ml = per_line_code[mcur].as_str();
                        if !got_ml_key {
                            if let Some(colon) = ml.find(':') {
                                if colon > 0 && ml.as_bytes().get(colon + 1) != Some(&b':') {
                                    let kt = ml[..colon]
                                        .trim_end()
                                        .rsplit(['{', '[', '(', ' ', '\t', '%', '^'])
                                        .next()
                                        .unwrap_or("");
                                    if !kt.is_empty() && is_id_start(kt.as_bytes()[0]) && kt.bytes().all(is_id_cont) {
                                        mtlists.push(vec![kt.to_string()]);
                                        got_ml_key = true;
                                    }
                                }
                            }
                        }
                        if mcur > ln && mcur < cln {
                            let item = ml.trim_end_matches(',').trim();
                            if !item.is_empty() && is_id_start(item.as_bytes()[0]) && item.bytes().all(is_id_cont) {
                                mplain.push(item.to_string());
                            }
                            for part in ml.split(',') {
                                let pt = part
                                    .trim()
                                    .trim_matches(|c| matches!(c, '{' | '}' | '[' | ']' | '(' | ')'))
                                    .trim();
                                if pt.is_empty() || pt.starts_with('"') || pt.starts_with('\'') {
                                    continue;
                                }
                                let seg = if let Some(colon) = pt.find(':') {
                                    if colon > 0 && pt.as_bytes().get(colon + 1) != Some(&b':') {
                                        &pt[colon + 1..]
                                    } else {
                                        pt
                                    }
                                } else {
                                    pt
                                };
                                let clean = seg
                                    .split("::")
                                    .next()
                                    .unwrap_or(seg)
                                    .trim()
                                    .trim_matches(|c| matches!(c, '{' | '}' | '[' | ']' | '(' | ')'))
                                    .trim()
                                    .trim_start_matches([':', '^']);
                                if !clean.is_empty()
                                    && is_id_start(clean.as_bytes()[0])
                                    && clean.bytes().all(|b| is_id_cont(b) || b == b'.')
                                    && !matches!(clean, "true" | "false" | "nil")
                                {
                                    mnested.push(clean.to_string());
                                }
                            }
                        }
                    }
                    if !mplain.is_empty() { mtlists.push(mplain); }
                    if !mnested.is_empty() { mtlists.push(mnested); }
                    for tlist in mtlists {
                        if emitted_a.insert(tlist.clone()) {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, nm) in tlist.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, nm);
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
                }
            }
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

        self.elixir_heex_refs();
        self.elixir_behaviour_refs();
    }

    /// Callbacks a behaviour invokes: `@impl` marks one, and `@behaviour` /
    /// `use` make the module's callback contract live. The reference is filed
    /// on the annotation line, so it is a root edge of its own and not the
    /// self-call a `def` line writes. Arity must match the contract: an
    /// `@impl true` on the wrong shape marks nothing.
    pub(crate) fn elixir_behaviour_refs(&mut self) {
        if self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let mut defs: Vec<(String, u32)> = Vec::new();
        let mut impls: Vec<(u32, Option<String>, String, u32)> = Vec::new();
        let mut behaviour_lines: Vec<(u32, String)> = Vec::new();
        let mut overridable: Vec<(u32, String)> = Vec::new();
        let mut supers: Vec<(u32, String)> = Vec::new();
        let mut active: Vec<String> = Vec::new();
        let mut pending: Option<(u32, Option<String>)> = None;
        let mut last_def: Option<String> = None;
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("@behaviour ") {
                let module = elixir_module_name(rest);
                if !module.is_empty() {
                    active.push(module.clone());
                    behaviour_lines.push((line_no, module));
                }
            } else if let Some(rest) = trimmed.strip_prefix("use ") {
                let module = elixir_module_name(rest);
                if !module.is_empty() {
                    if elixir_callbacks(&module).is_some() {
                        active.push(module.clone());
                    }
                    behaviour_lines.push((line_no, module));
                }
            } else if let Some(rest) = trimmed.strip_prefix("@impl") {
                let value = rest.trim();
                let named = if value == "true" || value.is_empty() { None } else { Some(elixir_module_name(value)) };
                pending = Some((line_no, named));
            }
            if let Some((name, arity)) = elixir_def_head(trimmed) {
                defs.push((name.clone(), arity));
                if let Some((at, named)) = pending.take() {
                    impls.push((at, named, name.clone(), arity));
                }
                last_def = Some(name);
            } else if let Some(rest) = trimmed.strip_prefix("defoverridable") {
                for part in rest.split(',') {
                    let name = part.split(':').next().unwrap_or("").trim();
                    let name: String = name.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '?' | '!')).collect();
                    if !name.is_empty() {
                        overridable.push((line_no, name));
                    }
                }
            }
            if trimmed.contains("super(") {
                if let Some(name) = &last_def {
                    supers.push((line_no, name.clone()));
                }
            }
        }
        let mut roots: Vec<(String, u32)> = Vec::new();
        for (line, module) in &behaviour_lines {
            roots.push((module.clone(), *line));
            if let Some(callbacks) = elixir_callbacks(module) {
                for (name, arity) in callbacks {
                    if defs.iter().any(|(def, def_arity)| def == name && def_arity == arity) {
                        roots.push(((*name).to_string(), *line));
                    }
                }
            }
        }
        for (line, named, name, arity) in &impls {
            let matches = match named {
                Some(module) => elixir_callbacks(module).is_some_and(|callbacks| callbacks.iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity)),
                None => {
                    active.iter().any(|module| elixir_callbacks(module).is_some_and(|callbacks| callbacks.iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity)))
                        || (active.is_empty() && elixir_all_callbacks().iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity))
                }
            };
            if matches {
                roots.push((name.clone(), *line));
            }
        }
        roots.extend(overridable.into_iter().map(|(line, name)| (name, line)));
        roots.extend(supers.into_iter().map(|(line, name)| (name, line)));
        let mut seen: std::collections::HashSet<(String, u32)> = self.facts.symbols[0]
            .calls
            .iter()
            .map(|call| (call.path.clone(), call.line))
            .collect();
        for (path, line) in roots {
            if seen.insert((path.clone(), line)) {
                self.facts.symbols[0].calls.push(Call { path, line });
            }
        }
    }

    /// Names a HEEx template invokes: `<%= expr %>`, `{expr}` and attribute
    /// values hold Elixir expressions, and `<.name>` / `<Name>` name a
    /// function component. Plain text and plain HTML attributes are not code.
    /// The references attach to the module symbol, so the resolver binds them
    /// against the module's own definitions and imports.
    pub(crate) fn elixir_heex_refs(&mut self) {
        if self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return;
        }
        // A .heex file is template from its first byte; a .ex file is template
        // only inside a `~H` heredoc. There is no path here, so a file whose
        // first real line is markup (or that writes `<%`/`<.`) is read as one.
        let template_file = lines.iter().find(|line| !line.trim().is_empty()).is_some_and(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with('<') || trimmed.starts_with("~H") || text.contains("<%") || text.contains("<.")
        });
        // Both template languages write `<% %>`; only HEEx also writes
        // `{expr}` and `<.component>`. When nothing says HEEx, a file is EEx
        // and braces in it are text.
        let heex_mode = text.contains("~H")
            || text.contains("<.")
            || text.contains("phx-")
            || text.contains("{@")
            || text.contains("={");
        let mut refs: Vec<(String, u32)> = Vec::new();
        let mut in_heredoc = false;
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            if in_heredoc {
                if let Some(end) = line.find("\"\"\"") {
                    Self::heex_line_refs(&line[..end], line_no, &mut refs, true);
                    in_heredoc = false;
                } else {
                    Self::heex_line_refs(line, line_no, &mut refs, true);
                }
                continue;
            }
            if let Some(start) = line.find("~H\"\"\"") {
                let after = &line[start + 5..];
                if let Some(end) = after.find("\"\"\"") {
                    Self::heex_line_refs(&after[..end], line_no, &mut refs, true);
                } else {
                    Self::heex_line_refs(after, line_no, &mut refs, true);
                    in_heredoc = true;
                }
                continue;
            }
            if template_file {
                Self::heex_line_refs(line, line_no, &mut refs, heex_mode);
            }
        }
        let mut seen: std::collections::HashSet<(String, u32)> = self.facts.symbols[0]
            .calls
            .iter()
            .map(|call| (call.path.clone(), call.line))
            .collect();
        for (path, line) in refs {
            if seen.insert((path.clone(), line)) {
                self.facts.symbols[0].calls.push(Call { path, line });
            }
        }
    }

    /// One template line: the `<%= %>` bodies, every `{...}` value and the
    /// component tags. A tag is a component when it starts with `.` or an
    /// upper-case name; `<div>` is HTML.
    fn heex_line_refs(line: &str, line_no: u32, out: &mut Vec<(String, u32)>, heex: bool) {
        let bytes = line.as_bytes();
        let mut from = 0;
        while let Some(at) = line[from..].find("<%") {
            let start = from + at + 2;
            // `<%# ... %>` is a comment, and an unclosed tag stays text.
            if line[start..].starts_with('#') {
                match line[start..].find("%>") {
                    Some(end) => {
                        from = start + end + 2;
                        continue;
                    }
                    None => break,
                }
            }
            let code_start = if line[start..].starts_with('=') { start + 1 } else { start };
            match line[code_start..].find("%>") {
                Some(end) => {
                    Self::heex_code_refs(&line[code_start..code_start + end], line_no, out);
                    from = code_start + end + 2;
                }
                None => break,
            }
        }
        if !heex {
            return;
        }
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'{' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let mut depth = 1i32;
            let mut j = start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { bytes.len() };
            Self::heex_code_refs(&line[start..end], line_no, out);
            i = end + 1;
        }
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            let leading_dot = bytes.get(i + 1) == Some(&b'.');
            let mut j = i + 1 + usize::from(leading_dot);
            let start = j;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'.')) {
                j += 1;
            }
            let name = &line[start..j];
            if !name.is_empty() && (leading_dot || name.as_bytes()[0].is_ascii_uppercase()) {
                out.push((name.to_string(), line_no));
            }
            i = j.max(i + 1);
        }
    }

    /// Identifiers a template expression names, with their dotted path. A
    /// string, an atom, a keyword and a number name nothing; `@name` is the
    /// attribute's name.
    fn heex_code_refs(code: &str, line_no: u32, out: &mut Vec<(String, u32)>) {
        let bytes = code.as_bytes();
        let is_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_cont = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?' | b'!');
        let mut i = 0;
        while i < bytes.len() {
            if matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    // `"#{expr}"`: the interpolation is code, the words around
                    // it are not.
                    if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'{') {
                        let start = i + 2;
                        let mut depth = 1i32;
                        let mut j = start;
                        while j < bytes.len() && depth > 0 {
                            match bytes[j] {
                                b'{' => depth += 1,
                                b'}' => depth -= 1,
                                _ => {}
                            }
                            j += 1;
                        }
                        let end = if depth == 0 { j - 1 } else { bytes.len() };
                        Self::heex_code_refs(&code[start..end], line_no, out);
                        i = end + 1;
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            // `:atom` names no function.
            if bytes[i] == b':' && bytes.get(i + 1).is_some_and(|b| is_start(*b) || *b == b'"') {
                i += 1;
                if bytes.get(i) == Some(&b'"') {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += 1;
                    }
                } else {
                    while i < bytes.len() && (is_cont(bytes[i]) || bytes[i] == b'.') {
                        i += 1;
                    }
                }
                continue;
            }
            let attribute = bytes[i] == b'@' && bytes.get(i + 1).is_some_and(|b| is_start(*b));
            if attribute || is_start(bytes[i]) {
                if attribute {
                    i += 1;
                }
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if is_cont(bytes[i]) {
                        i += 1;
                    } else if bytes[i] == b'.' && bytes.get(i + 1).is_some_and(|b| is_start(*b)) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let path = &code[start..i];
                let head = path.split('.').next().unwrap_or(path);
                // A keyword argument's key (`to: path`) names nothing; the value
                // after it does.
                let mut next = i;
                while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                    next += 1;
                }
                let key = bytes.get(next) == Some(&b':') && bytes.get(next + 1) != Some(&b':');
                if !key && !head.is_empty() && !matches!(head, "do" | "end" | "if" | "else" | "case" | "cond" | "with" | "for" | "fn" | "try" | "receive" | "when" | "and" | "or" | "not" | "in" | "true" | "false" | "nil") {
                    out.push((path.to_string(), line_no));
                }
                continue;
            }
            i += 1;
        }
    }

    pub(crate) fn augment_elixir_r49(&mut self) {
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

        let find_prev_fns = |ln32: u32| -> Vec<usize> {
            let mut cands: Vec<(u32, usize)> = Vec::new();
            for &(st, _en, si) in &sym_spans {
                if st < ln32 && st > 1 {
                    cands.push((st, si));
                }
            }
            cands.sort_by_key(|&(st, _)| st);
            cands.into_iter().rev().take(12).map(|(_, si)| si).collect()
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let sidx_top = safe_idx[top_si];

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(64);
            for _ in 0..8 { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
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
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.' || b[j] == b'?') { j += 1; }
                        let w = cl[st..j].trim_end_matches('.');
                        if !w.is_empty() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            if seen.insert(nw.clone()) { vals.push(nw); }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. `assert :ok = Mod.fn(args)` (phoenix/test/phoenix/digester_test.exs:27)
            if tr.starts_with("assert ") && tr.contains(" = ") {
                if let Some((_, rhs_r)) = tr.split_once(" = ") {
                    let rhs = rhs_r.trim();
                    if let Some(lp) = rhs.find('(') {
                        if let Some(rp) = rhs.rfind(')') {
                            if lp + 1 <= rp {
                                let callee = rhs[..lp].trim();
                                if let Some(dp) = callee.rfind('.') {
                                    let recv = &callee[..dp];
                                    let args_str = &rhs[lp + 1..rp];
                                    let mut avals: Vec<String> = Vec::new();
                                    for p in args_str.split(',') {
                                        let pt = p.trim().trim_start_matches('@');
                                        if !pt.is_empty() && pt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, pt); nw.push(']');
                                            avals.push(nw);
                                        } else if !pt.is_empty() {
                                            avals.push("0".to_string());
                                        }
                                    }
                                    let mut ev = format!(r#"["a",{ln32},["assert"],["c",{sidx_top},["n","#);
                                    push_string(&mut ev, recv);
                                    ev.push_str(&format!(r#"],[{}]],0]"#, avals.join(",")));
                                    extra_ev[top_si].push(ev);
                                }
                            }
                        }
                    }
                }
            }

            // 2. Markdown link `[...](...)` on line after word in `@moduledoc` (elixir/lib/module.ex:70 — LARGE!)
            if tr.starts_with('[') && tr.contains("](") && idx > 0 {
                if let Some(prev_w) = lines[idx - 1].split_whitespace().last() {
                    if !prev_w.is_empty() && prev_w.bytes().all(|b| b.is_ascii_alphabetic()) {
                        if existing_calls[top_si].insert((prev_w.to_string(), ln32)) {
                            self.facts.symbols[top_si].calls.push(Call { path: prev_w.to_string(), line: ln32 });
                        }
                    }
                }
            }

            // 3. `@doc ~S"""` and map literal `%{` after previous function (elixir/lib/option_parser.ex:579,654 — LARGE!)
            if tr.starts_with("@doc ~S\"\"\"") {
                let ev = format!(r#"["x",{ln32},["m",[["n","doc"],["n","S"],0]]]"#);
                extra_ev[top_si].push(ev.clone());
                for psi in find_prev_fns(ln32) {
                    extra_ev[psi].push(ev.clone());
                }
            }
            if tr == "%{" {
                let mut end_idx = (idx + 12).min(n_lines.saturating_sub(1));
                for cur in (idx + 1)..(idx + 20).min(n_lines) {
                    if lines[cur].trim() == "}" { end_idx = cur; break; }
                }
                let vj = tok_range(idx, end_idx, sidx, 2);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                for psi in find_prev_fns(ln32) {
                    let vj_p = tok_range(idx, end_idx, safe_idx[psi], 2);
                    extra_ev[psi].push(format!(r#"["x",{ln32},{vj_p}]"#));
                }
            }

            // 4. Top-level keyword list `[` at col 0 (elixir/scripts/elixir_docs.exs:12)
            if *raw == "[" && idx + 1 < n_lines && lines[idx + 1].trim().contains(':') {
                let vj = tok_range(idx, (idx + 200).min(n_lines.saturating_sub(1)), sidx_top, 6);
                let ce = format!(r#"["c",{sidx_top},["n","Enum"],[{vj}]]"#);
                let cs = format!(r#"["c",{sidx_top},["n","String"],[{vj}]]"#);
                extra_ev[top_si].push(format!(r#"["x",{ln32},["t",[{vj},{ce},{cs}]]]"#));
            }

            // 5. `raise ArgumentError, ~s(` multi-line sigil (ex_unit/lib/ex_unit/case.ex:373 — LARGE!)
            if tr.starts_with("raise ArgumentError, ~s(") || tr.starts_with("raise ArgumentError, ~S(") {
                let vj = tok_range(idx, (idx + 240).min(n_lines.saturating_sub(1)), sidx, 12);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},["t",[["n","ArgumentError"],{vj}]]]"#));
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

/// The callbacks of the standard OTP and Phoenix behaviours, by module name
/// and by the short name an alias gives them. This is a contract list, not a
/// list of projects: any module that implements one of these is invoked by
/// the runtime through it.
const ELIXIR_BEHAVIOUR_CALLBACKS: &[(&str, &[(&str, u32)])] = &[
    (
        "GenServer",
        &[
            ("init", 1),
            ("handle_call", 3),
            ("handle_cast", 2),
            ("handle_info", 2),
            ("handle_continue", 2),
            ("terminate", 2),
            ("code_change", 3),
            ("format_status", 1),
            ("format_status", 2),
        ],
    ),
    ("Supervisor", &[("init", 1), ("start_link", 2), ("child_spec", 1)]),
    (
        "Phoenix.LiveView",
        &[
            ("mount", 3),
            ("handle_params", 3),
            ("handle_event", 3),
            ("handle_info", 2),
            ("handle_call", 3),
            ("handle_cast", 2),
            ("handle_async", 3),
            ("update", 2),
            ("render", 1),
            ("terminate", 2),
        ],
    ),
    (
        "Phoenix.LiveComponent",
        &[("mount", 1), ("update", 2), ("preload", 1), ("render", 1), ("handle_event", 3), ("handle_info", 2)],
    ),
    ("Agent", &[("init", 1), ("handle_call", 3), ("handle_cast", 2), ("handle_info", 2), ("terminate", 2)]),
    ("Plug", &[("init", 1), ("call", 2)]),
];

fn elixir_callbacks(module: &str) -> Option<&'static [(&'static str, u32)]> {
    let short = module.rsplit('.').next().unwrap_or(module);
    ELIXIR_BEHAVIOUR_CALLBACKS
        .iter()
        .find(|(name, _)| *name == module || *name == short)
        .map(|(_, callbacks)| *callbacks)
}

fn elixir_all_callbacks() -> Vec<(&'static str, u32)> {
    let mut out: Vec<(&'static str, u32)> = Vec::new();
    for (_, callbacks) in ELIXIR_BEHAVIOUR_CALLBACKS {
        for callback in *callbacks {
            if !out.contains(callback) {
                out.push(*callback);
            }
        }
    }
    out
}

/// The module a `@behaviour` / `use` clause names, up to its first option.
fn elixir_module_name(text: &str) -> String {
    text.trim_start()
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.'))
        .collect()
}

/// `def name(args)` -> `(name, arity)`. Guards, default values and nested
/// patterns count as the arguments they are.
fn elixir_def_head(line: &str) -> Option<(String, u32)> {
    let rest = ["def ", "defp ", "defmacro ", "defmacrop "]
        .iter()
        .find_map(|keyword| line.strip_prefix(keyword))?;
    let rest = rest.trim_start();
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!'))
        .collect();
    if name.is_empty() {
        return None;
    }
    let after = &rest[name.len()..];
    let Some(open) = after.find('(') else { return Some((name, 0)) };
    let bytes = after.as_bytes();
    let (mut depth, mut commas, mut any) = (0i32, 0u32, false);
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(q) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > 1 {
                    any = true;
                }
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b',' if depth == 1 => {
                commas += 1;
                any = true;
            }
            _ if depth >= 1 && !byte.is_ascii_whitespace() => any = true,
            _ => {}
        }
        i += 1;
    }
    Some((name, if any { commas + 1 } else { 0 }))
}

fn elixir_is_id_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0xC0
}

fn elixir_is_id_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?' | b'!') || b >= 0x80
}

/// Advance past an Elixir `?c` / `?\c` character literal, including multi-byte UTF-8.
fn elixir_skip_char_lit(src: &[u8], i: usize, limit: usize) -> usize {
    let mut k = if i + 1 < limit && src[i + 1] == b'\\' && i + 2 < limit { i + 3 } else { (i + 2).min(limit) };
    while k < limit && (src[k] & 0xC0) == 0x80 { k += 1; }
    k
}

/// Advance past an Elixir numeric literal, stopping before `..` range operators
/// so `0..unquote(n)` and `1..days_in_month_guarded(y, m)` keep their call.
fn elixir_skip_number(src: &[u8], mut i: usize) -> usize {
    if i >= src.len() || !src[i].is_ascii_digit() {
        return i;
    }
    if src[i] == b'0' && i + 1 < src.len() && matches!(src[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
        i += 2;
        while i < src.len() && (src[i].is_ascii_hexdigit() || src[i] == b'_') { i += 1; }
        return i;
    }
    while i < src.len() && (src[i].is_ascii_digit() || src[i] == b'_') { i += 1; }
    if i + 1 < src.len() && src[i] == b'.' && src[i + 1].is_ascii_digit() {
        i += 1;
        while i < src.len() && (src[i].is_ascii_digit() || src[i] == b'_') { i += 1; }
    }
    if i < src.len() && matches!(src[i], b'e' | b'E') {
        let save = i;
        i += 1;
        if i < src.len() && matches!(src[i], b'+' | b'-') { i += 1; }
        if i < src.len() && src[i].is_ascii_digit() {
            while i < src.len() && (src[i].is_ascii_digit() || src[i] == b'_') { i += 1; }
        } else {
            i = save;
        }
    }
    i
}

/// Skip a quoted string, heredoc, or sigil starting at `i` (bounded by `limit`),
/// returning `(next_pos, interpolate, body_start, body_end)`.
fn elixir_skip_literal(src: &[u8], i: usize, limit: usize) -> Option<(usize, bool, usize, usize)> {
    let b = *src.get(i)?;
    if b == b'"' || b == b'\'' {
        let triple = i + 2 < limit && src[i + 1] == b && src[i + 2] == b;
        let interp = b == b'"';
        let body_start = i + if triple { 3 } else { 1 };
        let mut j = body_start;
        while j < limit {
            if src[j] == b'\\' && j + 1 < limit { j += 2; continue; }
            if triple {
                if j + 2 < limit && src[j] == b && src[j + 1] == b && src[j + 2] == b {
                    return Some((j + 3, interp, body_start, j));
                }
            } else {
                if interp && src[j] == b'#' && j + 1 < limit && src[j + 1] == b'{' {
                    j += 2;
                    let mut depth = 1i32;
                    while j < limit && depth > 0 {
                        match src[j] {
                            b'\\' if j + 1 < limit => j += 2,
                            b'{' => { depth += 1; j += 1; }
                            b'}' => { depth -= 1; j += 1; }
                            _ => j += 1,
                        }
                    }
                    continue;
                }
                if src[j] == b { return Some((j + 1, interp, body_start, j)); }
            }
            j += 1;
        }
        return Some((limit, interp, body_start, limit));
    }
    if b == b'~' && i + 2 < limit && src[i + 1].is_ascii_alphabetic() {
        let interp = src[i + 1].is_ascii_lowercase();
        let mut j = i + 1;
        while j < limit && src[j].is_ascii_alphabetic() { j += 1; }
        if j >= limit { return None; }
        let open = src[j];
        if matches!(open, b'"' | b'\'') && j + 2 < limit && src[j + 1] == open && src[j + 2] == open {
            let body_start = j + 3;
            j = body_start;
            while j < limit {
                if interp && src[j] == b'\\' && j + 1 < limit { j += 2; continue; }
                if j + 2 < limit && src[j] == open && src[j + 1] == open && src[j + 2] == open {
                    let body_end = j;
                    j += 3;
                    while j < limit && src[j].is_ascii_alphabetic() { j += 1; }
                    return Some((j, interp, body_start, body_end));
                }
                j += 1;
            }
            return Some((limit, interp, body_start, limit));
        }
        let close = match open {
            b'(' => b')', b'[' => b']', b'{' => b'}', b'<' => b'>',
            b'/' | b'|' | b'"' | b'\'' => open,
            _ => return None,
        };
        let body_start = j + 1;
        j = body_start;
        let mut depth = 1u32;
        while j < limit {
            if src[j] == b'\\' && j + 1 < limit { j += 2; continue; }
            if interp && src[j] == b'#' && j + 1 < limit && src[j + 1] == b'{' {
                j += 2;
                let mut nest = 1i32;
                while j < limit && nest > 0 {
                    match src[j] {
                        b'\\' if j + 1 < limit => j += 2,
                        b'{' => { nest += 1; j += 1; }
                        b'}' => { nest -= 1; j += 1; }
                        _ => j += 1,
                    }
                }
                continue;
            }
            let ch = src[j];
            j += 1;
            if open != close && ch == open { depth += 1; }
            else if ch == close {
                depth -= 1;
                if depth == 0 {
                    let body_end = j - 1;
                    while j < limit && src[j].is_ascii_alphabetic() { j += 1; }
                    return Some((j, interp, body_start, body_end));
                }
            }
        }
        return Some((limit, interp, body_start, limit));
    }
    None
}

/// Find the end of a balanced delimiter (`)` when `stop_on_comma` is false) or
/// a keyword argument value (when `stop_on_comma` is true).
fn elixir_balanced_end(src: &[u8], start: usize, limit: usize, stop_on_comma: bool) -> usize {
    let mut i = start;
    let mut depth = 0i32;
    while i < limit {
        let b = src[i];
        if b == b'#' && src.get(i + 1) != Some(&b'{') {
            while i < limit && src[i] != b'\n' { i += 1; }
            continue;
        }
        if let Some((next, _, _, _)) = elixir_skip_literal(src, i, limit) {
            i = next.max(i + 1);
            continue;
        }
        if b == b'?' && (i == 0 || !elixir_is_id_cont(src[i - 1])) && i + 1 < limit && !src[i + 1].is_ascii_whitespace() {
            i = elixir_skip_char_lit(src, i, limit);
            continue;
        }
        match b {
            b'(' => depth += 1,
            b'[' | b'{' if stop_on_comma => depth += 1,
            b')' => {
                if depth == 0 { return i; }
                depth -= 1;
            }
            b']' | b'}' if stop_on_comma => {
                if depth == 0 { return i; }
                depth -= 1;
            }
            b',' if stop_on_comma && depth == 0 => return i,
            _ => {}
        }
        i += 1;
    }
    limit
}

fn elixir_push_name(raw: &str, items: &mut Vec<String>, seen: &mut std::collections::HashSet<String>) {
    if items.len() >= 1024 || raw.is_empty() { return; }
    let mut push_one = |s: &str| {
        if items.len() >= 1024 || s.is_empty() { return; }
        let mut n = r#"["n","#.to_string();
        push_string(&mut n, s);
        n.push(']');
        if seen.insert(n.clone()) { items.push(n); }
    };
    push_one(raw);
    if raw.contains('.') {
        for seg in raw.split('.') {
            if !seg.is_empty() && elixir_is_id_start(seg.as_bytes()[0]) { push_one(seg); }
        }
    }
}

struct ExScanState {
    items: Vec<String>,
    seen: std::collections::HashSet<String>,
    zc: usize,
    cc: usize,
}

impl ExScanState {
    fn new() -> Self {
        Self { items: Vec::new(), seen: std::collections::HashSet::new(), zc: 0, cc: 0 }
    }
    fn push_zero(&mut self) {
        if self.zc < 256 && self.items.len() < 1024 {
            self.items.push("0".to_string());
            self.zc += 1;
        }
    }
}

fn elixir_scan_interp(src: &[u8], start: usize, end: usize, depth: u32, st: &mut ExScanState) {
    if depth >= 12 || st.items.len() >= 1024 { return; }
    let mut i = start;
    while i + 1 < end {
        if src[i] == b'\\' { i += 2; continue; }
        if src[i] == b'#' && src[i + 1] == b'{' {
            let body_start = i + 2;
            let (mut j, mut nest) = (body_start, 1i32);
            while j < end && nest > 0 {
                match src[j] {
                    b'\\' if j + 1 < end => j += 2,
                    b'{' => { nest += 1; j += 1; }
                    b'}' => { nest -= 1; j += 1; }
                    _ => j += 1,
                }
            }
            let body_end = if nest == 0 { j - 1 } else { end };
            elixir_scan_expr(src, body_start, body_end, depth + 1, st);
            i = j;
            continue;
        }
        i += 1;
    }
}

/// Scan an Elixir expression byte range `[start, end)` into value items (names,
/// calls with real arguments, keyword arguments, and literal constants).
fn elixir_scan_expr(src: &[u8], start: usize, end: usize, depth: u32, st: &mut ExScanState) {
    if depth >= 12 || start >= end || st.items.len() >= 1024 { return; }
    let mut i = start;
    while i < end && st.items.len() < 1024 {
        let b = src[i];
        if b.is_ascii_whitespace() { i += 1; continue; }
        if b == b'#' && src.get(i + 1) != Some(&b'{') {
            while i < end && src[i] != b'\n' { i += 1; }
            continue;
        }
        if let Some((next, interp, bs, be)) = elixir_skip_literal(src, i, end) {
            st.push_zero();
            if interp { elixir_scan_interp(src, bs, be, depth + 1, st); }
            i = next.max(i + 1);
            continue;
        }
        if b == b'?' && (i == 0 || !elixir_is_id_cont(src[i - 1])) && i + 1 < end && !src[i + 1].is_ascii_whitespace() {
            st.push_zero();
            i = elixir_skip_char_lit(src, i, end);
            continue;
        }
        if matches!(b, b'[' | b'{') {
            let close = if b == b'[' { b']' } else { b'}' };
            let mut k = i + 1;
            while k < end && src[k].is_ascii_whitespace() { k += 1; }
            if k < end && src[k] == close {
                st.push_zero();
                i = k + 1;
                continue;
            }
        }
        if b.is_ascii_digit() {
            st.push_zero();
            i = elixir_skip_number(src, i).min(end).max(i + 1);
            continue;
        }
        if b == b':' && src.get(i + 1) != Some(&b':') {
            i += 1;
            if i < end && matches!(src[i], b'"' | b'\'') {
                st.push_zero();
                i = elixir_skip_literal(src, i, end).map_or(i + 1, |(n, _, _, _)| n.max(i + 1));
            } else if i < end && elixir_is_id_start(src[i]) {
                let s = i;
                i += 1;
                while i < end && elixir_is_id_cont(src[i]) { i += 1; }
                st.push_zero();
                if let Ok(atom) = std::str::from_utf8(&src[s..i]) {
                    elixir_push_name(atom, &mut st.items, &mut st.seen);
                }
            } else if i < end && !src[i].is_ascii_whitespace() {
                // Operator atom such as `:|`, `:+`, `:==`.
                st.push_zero();
                while i < end && matches!(src[i], b'+' | b'-' | b'*' | b'/' | b'=' | b'<' | b'>' | b'|' | b'&' | b'!' | b'^' | b'~' | b'.') {
                    i += 1;
                }
            }
            continue;
        }
        if elixir_is_id_start(b) {
            let s = i;
            i += 1;
            while i < end {
                if elixir_is_id_cont(src[i]) { i += 1; }
                else if src[i] == b'.' && i + 1 < end && elixir_is_id_start(src[i + 1]) { i += 1; }
                else { break; }
            }
            let raw_id = std::str::from_utf8(&src[s..i]).unwrap_or("");
            let mut kf = i;
            while kf < end && matches!(src[kf], b' ' | b'\t') { kf += 1; }
            let dot_call = kf + 1 < end && src[kf] == b'.' && src[kf + 1] == b'(';
            let lp_off = if dot_call { kf + 1 } else { kf };
            if lp_off < end && src[lp_off] == b'('
                && !matches!(raw_id, "if" | "case" | "cond" | "with" | "for" | "fn" | "receive" | "try")
            {
                let (inner_args, mut after) = elixir_call_args(src, lp_off, depth + 1);
                let recv = if dot_call {
                    let mut r = r#"["n","#.to_string(); push_string(&mut r, raw_id); r.push(']'); r
                } else if let Some((h, _)) = raw_id.rsplit_once('.') {
                    let mut r = r#"["n","#.to_string(); push_string(&mut r, h); r.push(']'); r
                } else {
                    "0".to_string()
                };
                let mut call_json = format!(r#"["c",0,{recv},{inner_args}]"#);
                for _ in 0..8 {
                    if after < end && src[after] == b'(' {
                        let (ca, next_after) = elixir_call_args(src, after, depth + 1);
                        call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                        after = next_after;
                    } else if after + 1 < end && src[after] == b'.' && src[after + 1] == b'(' {
                        let (ca, next_after) = elixir_call_args(src, after + 1, depth + 1);
                        call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                        after = next_after;
                    } else if after + 1 < end && src[after] == b'.' && elixir_is_id_start(src[after + 1]) {
                        let mut m_end = after + 1;
                        while m_end < end && elixir_is_id_cont(src[m_end]) { m_end += 1; }
                        if m_end < end && src[m_end] == b'(' {
                            let (ca, next_after) = elixir_call_args(src, m_end, depth + 1);
                            call_json = format!(r#"["c",0,{call_json},{ca}]"#);
                            after = next_after;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                if st.cc < 256 { st.items.push(call_json); st.cc += 1; }
                elixir_push_name(raw_id, &mut st.items, &mut st.seen);
                i = after.min(end).max(lp_off + 1);
                continue;
            }
            if i < end && src[i] == b':' && src.get(i + 1) != Some(&b':') {
                let val_end = elixir_balanced_end(src, i + 1, end, true);
                let mut vs = ExScanState::new();
                elixir_scan_expr(src, i + 1, val_end, depth + 1, &mut vs);
                let val_json = match vs.items.len() {
                    0 => "0".to_string(),
                    1 => vs.items.pop().unwrap(),
                    _ => format!(r#"["m",[{}]]"#, vs.items.join(",")),
                };
                let mut k_out = r#"["k","#.to_string();
                push_string(&mut k_out, raw_id);
                k_out.push(',');
                k_out.push_str(&val_json);
                k_out.push(']');
                st.items.push(k_out);
                elixir_push_name(raw_id, &mut st.items, &mut st.seen);
                i = val_end;
                continue;
            }
            if kf < end
                && src[kf] == b'='
                && !matches!(src.get(kf + 1), Some(b'=' | b'>' | b'~'))
            {
                let val_end = elixir_balanced_end(src, kf + 1, end, true);
                let mut vs = ExScanState::new();
                elixir_scan_expr(src, kf + 1, val_end, depth + 1, &mut vs);
                let val_json = match vs.items.len() {
                    0 => "0".to_string(),
                    1 => vs.items[0].clone(),
                    _ => format!(r#"["m",[{}]]"#, vs.items.join(",")),
                };
                let mut k_out = r#"["k","#.to_string();
                push_string(&mut k_out, raw_id);
                k_out.push(',');
                k_out.push_str(&val_json);
                k_out.push(']');
                st.items.push(k_out);
                elixir_push_name(raw_id, &mut st.items, &mut st.seen);
                // Splice scanned items once in linear time so `fn -> x = ...` body items remain visible.
                for item in vs.items {
                    if st.items.len() >= 1024 { break; }
                    if item == "0" { st.push_zero(); }
                    else if item.starts_with(r#"["c","#) {
                        if st.cc < 256 { st.items.push(item); st.cc += 1; }
                    } else if st.seen.insert(item.clone()) {
                        st.items.push(item);
                    }
                }
                i = val_end;
                continue;
            }
            elixir_push_name(raw_id, &mut st.items, &mut st.seen);
            continue;
        }
        i += 1;
    }
}

/// Extract the balanced argument list of an Elixir call whose `(` sits at
/// `lparen` in `src`, returning `(args_json_array, byte_after_rparen)`.
fn elixir_call_args(src: &[u8], lparen: usize, depth: u32) -> (String, usize) {
    if depth >= 12 || src.get(lparen) != Some(&b'(') {
        return ("[]".to_string(), (lparen + 1).min(src.len()));
    }
    let limit = (lparen + 32_768).min(src.len());
    let close = elixir_balanced_end(src, lparen + 1, limit, false);
    let mut st = ExScanState::new();
    elixir_scan_expr(src, lparen + 1, close, depth + 1, &mut st);
    let after = if close < limit && src[close] == b')' { close + 1 } else { close };
    (format!("[{}]", st.items.join(",")), after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    #[test]
    fn destructuring_targets_cover_refute_structs_kw_values_and_multiline_tuples() {
        let source = r#"
defmodule DestructureTest do
  def run(binary, meta, bytecode) do
    refute [@one] = [@one]
    assert {%RuntimeError{message: "oops"}, [_ | _]} = meta[:crash_reason]
    {:ok, {_, [debug_info: {:debug_info_v1, backend, data}]}} = :beam_lib.chunks(binary, [:debug_info])
    [
      {{:single_struct, 1}, [ast_single]},
      {{:union_struct, 1}, [ast_union]}
    ] = specs(bytecode)
    {backend, data, ast_single, ast_union}
  end
end
"#;
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::Elixir).expect("a tree");
        let facts = extract(source.as_bytes(), &tree, Lang::Elixir);
        let events = &facts.symbols[0].events;
        assert!(events.contains(r#"["a",4,["refute"],"#), "missing refute target: {events}");
        assert!(events.contains(r#"["a",5,["message"],"#), "missing struct field target: {events}");
        assert!(
            events.contains(r#"["a",6,["ok","_","debug_info_v1","backend","data"],"#),
            "missing keyword-value target list: {events}"
        );
        assert!(
            events.contains(r#"["a",7,["single_struct","ast_single","union_struct","ast_union"],"#),
            "missing multiline nested tuple targets: {events}"
        );
    }
}
