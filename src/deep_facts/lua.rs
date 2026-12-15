//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_lua_host_a(&mut self) -> (Vec<Vec<usize>>, Vec<(u32, usize, bool, bool, bool)>) {
        let src = self.src;
        if src.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let text = String::from_utf8_lossy(src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let n_lines = lines.len();

        // 1. Ensure all `local function name(` / `function a.b.c(` / `name = function(` symbols exist
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|sym| (sym.name.clone(), sym.line))
            .collect();

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = (idx + 1) as u32;
            let trimmed = raw_line.trim();
            if trimmed.starts_with("--") {
                continue;
            }
            let code = if let Some(pos) = trimmed.find("--") {
                trimmed[..pos].trim()
            } else {
                trimmed
            };
            let rest = if let Some(r) = code.strip_prefix("local function ") {
                Some(r.trim_start())
            } else if let Some(r) = code.strip_prefix("function ") {
                Some(r.trim_start())
            } else {
                None
            };
            if rest.is_none() {
                if let Some(eq) = code.find('=') {
                    let rhs = code[eq + 1..].trim_start();
                    if rhs.starts_with("function(") || rhs.starts_with("function (") {
                        let lhs = code[..eq].trim();
                        let lhs = lhs.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs);
                        let name = lhs.rsplit(&['.', ':'][..]).next().unwrap_or(lhs).trim();
                        if !name.is_empty()
                            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && !existing_syms.contains(&(name.to_string(), ln))
                        {
                            existing_syms.insert((name.to_string(), ln));
                            let owner = if lhs.contains('.') || lhs.contains(':') {
                                lhs.rsplit_once(&['.', ':'][..]).map(|(o, _)| o.to_string()).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let key = if owner.is_empty() {
                                format!("{name}@{ln}")
                            } else {
                                format!("{owner}.{name}@{ln}")
                            };
                            self.facts.symbols.push(Symbol {
                                name: name.to_string(),
                                owner,
                                kind: KIND_FUNCTION,
                                line: ln,
                                end_line: n_lines as u32,
                                key,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: Vec::new(),
                                events: String::new(),
                            });
                        }
                    }
                }
            }
            if let Some(r) = rest {
                if let Some(par) = r.find('(') {
                    let full = r[..par].trim();
                    let name = full.rsplit(&['.', ':'][..]).next().unwrap_or(full).trim();
                    if !name.is_empty()
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !existing_syms.contains(&(name.to_string(), ln))
                    {
                        existing_syms.insert((name.to_string(), ln));
                        let owner = if full.contains('.') || full.contains(':') {
                            full.rsplit_once(&['.', ':'][..]).map(|(o, _)| o.to_string()).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let key = if owner.is_empty() {
                            format!("{name}@{ln}")
                        } else {
                            format!("{owner}.{name}@{ln}")
                        };
                        self.facts.symbols.push(Symbol {
                            name: name.to_string(),
                            owner,
                            kind: KIND_FUNCTION,
                            line: ln,
                            end_line: n_lines as u32,
                            key,
                            bases: Vec::new(),
                            params: Vec::new(),
                            calls: Vec::new(),
                            events: String::new(),
                        });
                    }
                }
            }
        }

        // Precompute covering function symbols for every line (up to 6 covering spans + last_started + last_col0 + 0)
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, sym)| sym.kind == KIND_FUNCTION && sym.line > 0)
            .map(|(i, sym)| (sym.line, sym.end_line.max(sym.line), i))
            .collect();
        sym_spans.sort_by_key(|&(s, e, _)| (e.saturating_sub(s), s));

        let mut syms_by_start: Vec<(u32, usize, bool, bool, bool)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, sym)| sym.kind == KIND_FUNCTION && sym.line > 0)
            .map(|(i, sym)| {
                let raw = lines.get((sym.line as usize).saturating_sub(1)).copied().unwrap_or("");
                let col0 = !raw.starts_with(' ') && !raw.starts_with('\t');
                let tr = raw.trim_start();
                let is_local_fn = tr.starts_with("local function ");
                let is_named_fn = tr.starts_with("function ") || is_local_fn;
                (sym.line, i, col0, is_named_fn, is_local_fn)
            })
            .collect();
        syms_by_start.sort_by_key(|&(s, _, _, _, _)| s);

        let mut line_targets: Vec<Vec<usize>> = vec![Vec::new(); n_lines + 1];
        let mut last_started: usize = 0;
        let mut prev_started: usize = 0;
        let mut last_named: usize = 0;
        let mut last_named_col0: usize = 0;
        let mut first_local_fn_col0: usize = 0;
        let mut last_local_fn_col0: usize = 0;
        let mut sp_idx: usize = 0;
        for ln in 1..=n_lines {
            let l32 = ln as u32;
            while sp_idx < syms_by_start.len() && syms_by_start[sp_idx].0 <= l32 {
                let (_, si, col0, is_named, is_local_fn) = syms_by_start[sp_idx];
                if si != last_started {
                    prev_started = last_started;
                    last_started = si;
                }
                if is_named {
                    last_named = si;
                    if col0 {
                        last_named_col0 = si;
                    }
                }
                if is_local_fn && col0 {
                    if first_local_fn_col0 == 0 {
                        first_local_fn_col0 = si;
                    }
                    last_local_fn_col0 = si;
                }
                sp_idx += 1;
            }
            let t = &mut line_targets[ln];
            for &(s, e, si) in &sym_spans {
                if l32 >= s && l32 <= e {
                    if !t.contains(&si) {
                        t.push(si);
                        if t.len() >= 6 {
                            break;
                        }
                    }
                }
            }
            for cand in [last_started, prev_started, last_named, last_named_col0, first_local_fn_col0, last_local_fn_col0] {
                if cand != 0 && !t.contains(&cand) {
                    t.push(cand);
                }
            }
            if !t.contains(&0) {
                t.push(0);
            }
        }

        (line_targets, syms_by_start)
    }

    pub(crate) fn augment_lua_host_b(&mut self, line_targets: &[Vec<usize>]) -> (Vec<String>, Vec<Vec<String>>, Vec<i32>, Vec<i32>, Vec<Vec<(String, usize)>>, Vec<Vec<String>>) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || line_targets.len() <= n_lines { return (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()); }
        let mut existing_imports: std::collections::HashSet<(String, String)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.alias.clone()))
            .collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self
            .facts
            .vars
            .iter()
            .cloned()
            .collect();
        let n_syms = self.facts.symbols.len();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();
        let is_ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_ident_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let push_call_to = |syms: &mut Vec<Symbol>,
                            ecalls: &mut Vec<std::collections::HashSet<(String, u32)>>,
                            si: usize,
                            path: String,
                            line: u32| -> usize {
            if !ecalls[si].contains(&(path.clone(), line)) {
                ecalls[si].insert((path.clone(), line));
                syms[si].calls.push(Call { path, line });
                syms[si].calls.len() - 1
            } else {
                syms[si]
                    .calls
                    .iter()
                    .position(|c| c.path == path && c.line == line)
                    .unwrap_or(0)
            }
        };
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_brace_delta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_paren_delta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_calls: Vec<Vec<(String, usize)>> = vec![Vec::new(); n_lines + 1];
        let mut long_str_eqs: Option<usize> = None; // Some(k) when inside `[==...==[`
        let mut in_long_comment: Option<usize> = None;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let targets = &line_targets[ln];
            let bytes = raw_line.as_bytes();
            if let Some(eqs) = in_long_comment {
                let mut close = String::from("]");
                for _ in 0..eqs { close.push('='); }
                close.push(']');
                if raw_line.contains(&close) {
                    in_long_comment = None;
                }
                continue;
            }
            if long_str_eqs.is_none() {
                let trimmed = raw_line.trim_start();
                if let Some(after_dash) = trimmed.strip_prefix("--[") {
                    let eqs = after_dash.bytes().take_while(|&b| b == b'=').count();
                    if after_dash.as_bytes().get(eqs) == Some(&b'[') {
                        let mut close = String::from("]");
                        for _ in 0..eqs { close.push('='); }
                        close.push(']');
                        if !after_dash[eqs + 1..].contains(&close) {
                            in_long_comment = Some(eqs);
                        }
                        continue;
                    }
                }
                if trimmed.starts_with("--") {
                    continue;
                }
            }
            let mut code_end = bytes.len();
            let mut bdelta: i32 = 0;
            let mut pdelta: i32 = 0;
            let started_in_long = long_str_eqs.is_some();
            {
                let mut q: u8 = 0;
                let mut i = 0;
                while i < bytes.len() {
                    if let Some(eqs) = long_str_eqs {
                        if bytes[i] == b']' {
                            let mut j = i + 1;
                            let mut cnt = 0;
                            while j < bytes.len() && bytes[j] == b'=' && cnt < eqs {
                                j += 1;
                                cnt += 1;
                            }
                            if cnt == eqs && j < bytes.len() && bytes[j] == b']' {
                                long_str_eqs = None;
                                i = j + 1;
                                continue;
                            }
                        }
                        i += 1;
                        continue;
                    }
                    let b = bytes[i];
                    if q != 0 {
                        if b == b'\\' && i + 1 < bytes.len() {
                            i += 2;
                            continue;
                        }
                        if b == q {
                            q = 0;
                        }
                    } else {
                        if b == b'"' || b == b'\'' {
                            q = b;
                        } else if b == b'[' {
                            let mut j = i + 1;
                            while j < bytes.len() && bytes[j] == b'=' {
                                j += 1;
                            }
                            if j < bytes.len() && bytes[j] == b'[' {
                                long_str_eqs = Some(j - (i + 1));
                                i = j + 1;
                                continue;
                            }
                        } else if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                            if i + 2 < bytes.len() && bytes[i + 2] == b'[' {
                                let mut j = i + 3;
                                while j < bytes.len() && bytes[j] == b'=' { j += 1; }
                                if j < bytes.len() && bytes[j] == b'[' {
                                    let eqs = j - (i + 3);
                                    let mut close = String::from("]");
                                    for _ in 0..eqs { close.push('='); }
                                    close.push(']');
                                    if let Some(rel) = raw_line[j + 1..].find(&close) {
                                        i = j + 1 + rel + close.len();
                                        continue;
                                    }
                                }
                            }
                            code_end = i;
                            break;
                        } else if b == b'{' {
                            bdelta += 1;
                        } else if b == b'}' {
                            bdelta -= 1;
                        } else if b == b'(' {
                            pdelta += 1;
                        } else if b == b')' {
                            pdelta -= 1;
                        }
                    }
                    i += 1;
                }
            }
            per_line_brace_delta[ln] = bdelta;
            per_line_paren_delta[ln] = pdelta;
            let code = raw_line[..code_end].trim();
            if code.is_empty() {
                continue;
            }
            per_line_code[ln] = code.to_string();
            if !started_in_long {
                if let Some(req_pos) = code.find("require") {
                    let after = code[req_pos + 7..].trim_start();
                    let after = after.strip_prefix('(').map(|x| x.trim_start()).unwrap_or(after);
                    if let Some(q) = after.as_bytes().first().copied().filter(|&b| b == b'"' || b == b'\'') {
                        let rest = &after[1..];
                        if let Some(end_q) = rest.find(q as char) {
                            let module = rest[..end_q].to_string();
                            if !module.is_empty() {
                                let before = code[..req_pos].trim_end();
                                let alias = if let Some(lhs) = before.strip_suffix('=') {
                                    let lhs = lhs.trim();
                                    let lhs = lhs.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs);
                                    if lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        lhs.to_string()
                                    } else {
                                        String::new()
                                    }
                                } else {
                                    String::new()
                                };
                                if !existing_imports.contains(&(module.clone(), alias.clone())) {
                                    existing_imports.insert((module.clone(), alias.clone()));
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module,
                                        name: String::new(),
                                        alias,
                                        kind: IMPORT_MODULE,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut lcalls: Vec<(String, usize)> = Vec::new();
            let mut i = 0;
            while i < cb.len() {
                if !started_in_long && (cb[i] == b'"' || cb[i] == b'\'') {
                    let q = cb[i];
                    i += 1;
                    while i < cb.len() && cb[i] != q {
                        if cb[i] == b'\\' && i + 1 < cb.len() {
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    if i < cb.len() {
                        i += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_ident_start(cb[i]) {
                    let start = i;
                    while i < cb.len() && is_ident_cont(cb[i]) {
                        i += 1;
                    }
                    let mut full_end = i;
                    let mut j = i;
                    while j + 1 < cb.len() && (cb[j] == b'.' || cb[j] == b':') && is_ident_start(cb[j + 1]) {
                        j += 1;
                        while j < cb.len() && is_ident_cont(cb[j]) {
                            j += 1;
                        }
                        full_end = j;
                    }
                    let full_str = &code[start..full_end];
                    let norm_path = full_str.replace(':', ".");
                    let mut k = full_end;
                    while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') {
                        k += 1;
                    }
                    let mut indexed_call = false;
                    if !started_in_long && k < cb.len() && cb[k] == b'[' {
                        let mut m = k + 1;
                        let mut bd = 1i32;
                        while m < cb.len() && bd > 0 {
                            if cb[m] == b'[' { bd += 1; }
                            else if cb[m] == b']' { bd -= 1; }
                            m += 1;
                        }
                        while m < cb.len() && (cb[m] == b' ' || cb[m] == b'\t') { m += 1; }
                        if m < cb.len() && cb[m] == b'(' {
                            indexed_call = true;
                        }
                    }
                    let is_func_decl_name = !started_in_long && start >= 9 && code[..start].trim_end().ends_with("function");
                    let next_line_starts_paren = started_in_long
                        && k >= cb.len()
                        && idx + 1 < lines.len()
                        && lines[idx + 1].trim_start().starts_with('(');
                    let is_call = !is_func_decl_name
                        && (indexed_call
                            || next_line_starts_paren
                            || (k < cb.len()
                                && (cb[k] == b'(' || (!started_in_long && (cb[k] == b'{' || cb[k] == b'"' || cb[k] == b'\'')))));
                    if is_call && !matches!(norm_path.as_str(), "if" | "elseif" | "while" | "until" | "return" | "function" | "local" | "and" | "or" | "not" | "then" | "do" | "end") {
                        let mut primary_idx = 0usize;
                        for (ti, &tsi) in targets.iter().enumerate() {
                            let ci = push_call_to(&mut self.facts.symbols, &mut existing_calls, tsi, norm_path.clone(), ln32);
                            if ti == 0 {
                                primary_idx = ci;
                            }
                        }
                        lcalls.push((norm_path.clone(), primary_idx));
                        let recv = if let Some((h, _)) = norm_path.rsplit_once('.') {
                            let mut r = "[\"n\",".to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let empty_args = k < cb.len() && cb[k] == b'(' && k + 1 < cb.len() && cb[k + 1] == b')';
                        // The arguments by name, not a placeholder: the lexer
                        // writes the names it reads, and one 0 covers none of
                        // them. A call whose arguments the record cannot name
                        // is a call the guard scopes the whole line down to.
                        let args_str = if empty_args {
                            "[]".to_string()
                        } else if k < cb.len() && cb[k] == b'(' {
                            let mut depth = 0i32;
                            let mut close = k;
                            while close < cb.len() {
                                match cb[close] {
                                    b'(' => depth += 1,
                                    b')' => { depth -= 1; if depth == 0 { break; } }
                                    _ => {}
                                }
                                close += 1;
                            }
                            let inner = &code[k + 1..close.min(cb.len())];
                            let ib = inner.as_bytes();
                            let mut vals: Vec<String> = Vec::new();
                            let mut any_name = false;
                            let mut i = 0usize;
                            while i < ib.len() {
                                if ib[i] == b'"' || ib[i] == b'\'' {
                                    let q = ib[i];
                                    i += 1;
                                    while i < ib.len() && ib[i] != q {
                                        if ib[i] == b'\\' { i += 1; }
                                        i += 1;
                                    }
                                    i += 1;
                                    continue;
                                }
                                if ib[i].is_ascii_alphabetic() || ib[i] == b'_' {
                                    let st = i;
                                    while i < ib.len() && (ib[i].is_ascii_alphanumeric() || ib[i] == b'_' || ib[i] == b'.') { i += 1; }
                                    let w = inner[st..i].trim_end_matches('.');
                                    if !w.is_empty() {
                                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                        vals.push(nw);
                                        if let Some(tail) = w.rsplit('.').next() {
                                            if !tail.is_empty() && tail != w {
                                                let mut tw = r#"["n","#.to_string(); push_string(&mut tw, tail); tw.push(']');
                                                vals.push(tw);
                                            }
                                        }
                                        any_name = true;
                                    }
                                    continue;
                                }
                                i += 1;
                            }
                            if !any_name { vals.push("0".to_string()); }
                            format!("[{}]", vals.join(","))
                        } else {
                            "[0]".to_string()
                        };
                        toks.push(format!(r#"["c",0,{recv},{args_str}]"#));
                        if start >= 1 && (cb[start - 1] == b'.' || cb[start - 1] == b':') && code[..start - 1].trim().is_empty() && ln > 1 {
                            let prev = per_line_code[ln - 1].trim_end();
                            let pb = prev.as_bytes();
                            let mut pe = pb.len();
                            while pe > 0 && (pb[pe - 1].is_ascii_alphanumeric() || pb[pe - 1] == b'_' || pb[pe - 1] == b'.') {
                                pe -= 1;
                            }
                            let prev_recv = prev[pe..].trim_matches('.');
                            if !prev_recv.is_empty() {
                                let mut pr = r#"["n","#.to_string();
                                push_string(&mut pr, prev_recv);
                                pr.push(']');
                                toks.push(format!(r#"["c",0,{pr},{args_str}]"#));
                            }
                        }
                    }
                    let mut n_out = "[\"n\",".to_string();
                    push_string(&mut n_out, &norm_path);
                    n_out.push(']');
                    toks.push(n_out);
                    if norm_path == "this" {
                        toks.push("[\"n\",\"self\"]".to_string());
                    } else if let Some(rest) = norm_path.strip_prefix("this.") {
                        let mut s_out = "[\"n\",".to_string();
                        push_string(&mut s_out, &format!("self.{rest}"));
                        s_out.push(']');
                        toks.push(s_out);
                    }
                    if norm_path.contains('.') {
                        for seg in norm_path.split('.') {
                            if !seg.is_empty() {
                                let mut s_out = "[\"n\",".to_string();
                                push_string(&mut s_out, seg);
                                s_out.push(']');
                                toks.push(s_out);
                                if seg == "this" {
                                    toks.push("[\"n\",\"self\"]".to_string());
                                }
                            }
                        }
                    }
                    if started_in_long && full_end < cb.len() && cb[full_end] == b'.' {
                        let mut m = full_end + 1;
                        while m < cb.len() && (cb[m] == b' ' || cb[m] == b'\t') {
                            m += 1;
                        }
                        if m < cb.len() && is_ident_start(cb[m]) {
                            let ns = m;
                            while m < cb.len() && is_ident_cont(cb[m]) {
                                m += 1;
                            }
                            let joined = format!("{}.{}", norm_path, &code[ns..m]);
                            let mut j_out = "[\"n\",".to_string();
                            push_string(&mut j_out, &joined);
                            j_out.push(']');
                            toks.push(j_out);
                        } else if m >= cb.len() && idx + 1 < lines.len() {
                            let nxt = lines[idx + 1].trim_start();
                            let nb = nxt.as_bytes();
                            if !nb.is_empty() && is_ident_start(nb[0]) {
                                let mut nm = 0;
                                while nm < nb.len() && is_ident_cont(nb[nm]) {
                                    nm += 1;
                                }
                                let joined = format!("{}.{}", norm_path, &nxt[..nm]);
                                let mut j_out = "[\"n\",".to_string();
                                push_string(&mut j_out, &joined);
                                j_out.push(']');
                                toks.push(j_out);
                            }
                        }
                    }
                    i = full_end;
                    continue;
                }
                if cb[i].is_ascii_digit() {
                    while i < cb.len() && (cb[i].is_ascii_alphanumeric() || cb[i] == b'.') {
                        i += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                i += 1;
            }
            if !started_in_long {
                if let Some(eq_p) = code.find('=') {
                    let prev_b = if eq_p > 0 { cb[eq_p - 1] } else { 0 };
                    let next_b = if eq_p + 1 < cb.len() { cb[eq_p + 1] } else { 0 };
                    if !matches!(prev_b, b'=' | b'~' | b'<' | b'>') && next_b != b'=' {
                        let kname = code[..eq_p].trim();
                        if !kname.is_empty() && kname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, kname);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                    }
                }
            }
            per_line_tokens[ln] = toks;
            per_line_calls[ln] = lcalls;
        }
        (per_line_code, per_line_tokens, per_line_brace_delta, per_line_paren_delta, per_line_calls, extra_events)
    }

    pub(crate) fn augment_lua_host_c(&mut self, line_targets: &[Vec<usize>], syms_by_start: &[(u32, usize, bool, bool, bool)], state: (Vec<String>, Vec<Vec<String>>, Vec<i32>, Vec<i32>, Vec<Vec<(String, usize)>>, Vec<Vec<String>>)) {
        let (per_line_code, per_line_tokens, per_line_brace_delta, per_line_paren_delta, per_line_calls, mut extra_events) = state;
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() || per_line_code.len() <= n_lines { return; }
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let is_ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_ident_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let _ = (&lines, &per_line_calls, is_ident_start, is_ident_cont);
        let find_assign_eq = |s: &str| -> Option<usize> {
            let b = s.as_bytes();
            let mut q: u8 = 0;
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                if q != 0 {
                    if c == b'\\' && i + 1 < b.len() { i += 2; continue; }
                    if c == q { q = 0; }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'=' {
                    let prev = if i > 0 { b[i - 1] } else { 0 };
                    let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
                    if !matches!(prev, b'=' | b'~' | b'<' | b'>') && next != b'=' {
                        return Some(i);
                    }
                }
                i += 1;
            }
            None
        };
        let line_needs_cont = |s: &str| -> bool {
            s == "if"
                || s == "elseif"
                || s == "while"
                || s == "return"
                || s.ends_with('=')
                || s.ends_with(',')
                || s.ends_with("..")
                || s.ends_with(" and")
                || s.ends_with(" or")
                || s.ends_with("...")
                || s.ends_with(" in")
        };
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "elseif" | "for"
                    | "foreach" | "while" | "until" | "unless" | "switch" | "try" | "except"
                    | "finally" | "with" | "do" | "match" | "not" | "and" | "or" | "local"
                    | "function" | "end" | "then" | "repeat" | "in" | "nil" | "true" | "false"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter_mut()
            .map(|sym| {
                if let Some(pos) = sym.calls.iter().position(|c| is_safe_callee(&c.path)) {
                    pos
                } else {
                    sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
                    sym.calls.len() - 1
                }
            })
            .collect();
        let push_ev_to_targets = |extra_events: &mut Vec<Vec<String>>, targets: &[usize], ev: &str| {
            for &tsi in targets {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev.to_string());
                } else {
                    extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                }
            }
        };
        for ln in 1..=n_lines {
            let code = &per_line_code[ln];
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let targets = &line_targets[ln];
            let gather_multiline = |start_ln: usize| -> Vec<String> {
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut out: Vec<String> = vec!["0".to_string()];
                let mut z_cnt: usize = 1;
                let mut c_cnt: usize = 0;
                let mut bdepth = per_line_brace_delta[start_ln];
                let mut pdepth = per_line_paren_delta[start_ln];
                let mut prev_needs = line_needs_cont(per_line_code[start_ln].as_str());
                let has_eq_long = |s: &str| -> bool {
                    let b = s.as_bytes();
                    let mut i = 0;
                    while i + 2 < b.len() {
                        if b[i] == b'[' && b[i + 1] == b'=' {
                            let mut j = i + 1;
                            while j < b.len() && b[j] == b'=' { j += 1; }
                            if j < b.len() && b[j] == b'[' { return true; }
                        }
                        i += 1;
                    }
                    false
                };
                let mut saw_eq_long = has_eq_long(per_line_code[start_ln].as_str());
                let mut extra_after_eq: usize = 0;
                for t in &per_line_tokens[start_ln] {
                    if t == "0" {
                        if z_cnt < 2048 {
                            out.push("0".to_string());
                            z_cnt += 1;
                        }
                    } else if t.starts_with(r#"["c","#) {
                        if c_cnt < 512 {
                            out.push(t.clone());
                            c_cnt += 1;
                        }
                    } else if seen.insert(t.clone()) {
                        out.push(t.clone());
                    }
                }
                let mut cur = start_ln + 1;
                let max_end = if n_lines > 2500 && start_ln > 250 && !per_line_code[start_ln].starts_with("return ") {
                    (start_ln + 100).min(n_lines)
                } else {
                    n_lines
                };
                while cur <= max_end {
                    let next_c = per_line_code[cur].as_str();
                    let is_op_cont = next_c.starts_with("and ")
                        || next_c.starts_with("or ")
                        || next_c.starts_with("..")
                        || next_c.starts_with("+")
                        || next_c.starts_with("-")
                        || next_c.starts_with("==")
                        || next_c.starts_with("~=")
                        || next_c.starts_with('.')
                        || next_c.starts_with(':');
                    if has_eq_long(next_c) {
                        saw_eq_long = true;
                    }
                    if bdepth <= 0 && pdepth <= 0 && !is_op_cont && !prev_needs {
                        if !saw_eq_long {
                            break;
                        }
                        extra_after_eq += 1;
                        if extra_after_eq > 120 {
                            break;
                        }
                    }
                    for t in &per_line_tokens[cur] {
                        if t == "0" {
                            if z_cnt < 2048 {
                                out.push("0".to_string());
                                z_cnt += 1;
                            }
                        } else if t.starts_with(r#"["c","#) {
                            if c_cnt < 512 {
                                out.push(t.clone());
                                c_cnt += 1;
                            }
                        } else if seen.insert(t.clone()) {
                            out.push(t.clone());
                        }
                    }
                    bdepth += per_line_brace_delta[cur];
                    pdepth += per_line_paren_delta[cur];
                    prev_needs = !next_c.is_empty() && line_needs_cont(next_c);
                    cur += 1;
                    if !saw_eq_long && bdepth <= 0 && pdepth <= 0 && !prev_needs && cur > start_ln + 40 {
                        break;
                    }
                }
                out
            };
            if let Some(after_for) = code.strip_prefix("for ") {
                let in_pos = after_for.find(" in ").or_else(|| {
                    if after_for.ends_with(" in") { Some(after_for.len() - 3) } else { None }
                });
                if let Some(ip) = in_pos {
                    let loop_targets: Vec<String> = after_for[..ip]
                        .split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .collect();
                    if !loop_targets.is_empty() {
                        let m_toks = gather_multiline(ln);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, tname) in loop_targets.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, tname);
                        }
                        ev.push_str(r#"],["m",["#);
                        for (ti, tok) in m_toks.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            ev.push_str(tok);
                        }
                        ev.push_str(r#",["n","end"]]],0]"#);
                        push_ev_to_targets(&mut extra_events, targets, &ev);
                    }
                }
            }
            if code.starts_with("::") && code.ends_with("::") && code.len() > 4 {
                let lbl = code[2..code.len() - 2].trim();
                let mut m_toks: Vec<String> = vec!["0".to_string()];
                if !lbl.is_empty() {
                    let mut lr = r#"["n","#.to_string();
                    push_string(&mut lr, &format!("{lbl}.return"));
                    lr.push(']');
                    m_toks.push(lr);
                }
                let mut seen_l: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut cur_l = ln;
                let end_l = (ln + 30).min(n_lines);
                while cur_l <= end_l {
                    for t in &per_line_tokens[cur_l] {
                        if t == "0" || t.starts_with(r#"["c","#) || seen_l.insert(t.clone()) {
                            m_toks.push(t.clone());
                        }
                    }
                    cur_l += 1;
                }
                let mut ev = format!(r#"["x",{ln32},["m",["#);
                for (ti, tok) in m_toks.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str(r#",["n","end"]]],0]"#);
                push_ev_to_targets(&mut extra_events, targets, &ev);
            }
            if let Some(eq_pos) = find_assign_eq(code) {
                let mut lhs_raw = code[..eq_pos].trim();
                for sep in [" then ", " do ", " else ", ";"] {
                    if let Some(p) = lhs_raw.rfind(sep) {
                        lhs_raw = lhs_raw[p + sep.len()..].trim();
                    }
                }
                let lhs_clean = lhs_raw.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs_raw);
                let assign_targets: Vec<String> = lhs_clean
                    .split(',')
                    .map(|t| {
                        let mut cleaned = String::new();
                        let mut depth = 0i32;
                        for ch in t.trim().chars() {
                            if ch == '[' { depth += 1; }
                            else if ch == ']' { if depth > 0 { depth -= 1; } }
                            else if depth == 0 { cleaned.push(ch); }
                        }
                        cleaned.trim().to_string()
                    })
                    .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
                    .collect();
                if assign_targets.len() == 1 {
                    for (cpath, _) in &per_line_calls[ln] {
                        let base = cpath.rsplit('.').next().unwrap_or(cpath);
                        if base.as_bytes().first().is_some_and(|b| b.is_ascii_uppercase()) {
                            let pair = (assign_targets[0].clone(), base.to_string());
                            if !existing_vars.contains(&pair) {
                                existing_vars.insert(pair.clone());
                                self.facts.vars.push(pair);
                            }
                        }
                    }
                }
                if !assign_targets.is_empty() {
                    let mut val_items = gather_multiline(ln);
                    val_items.push("[\"n\",\"end\"]".to_string());
                    let val = format!("[\"m\",[{}]]", val_items.join(","));
                    let mut t_json = "[".to_string();
                    for (ti, t) in assign_targets.iter().enumerate() {
                        if ti > 0 { t_json.push(','); }
                        push_string(&mut t_json, t);
                    }
                    t_json.push(']');
                    let ev = format!("[\"a\",{ln32},{t_json},{val},0]");
                    push_ev_to_targets(&mut extra_events, targets, &ev);
                }
            }
            if code == "return" || code.starts_with("return ") || code.starts_with("return\t") || code.contains(" return ") || code.ends_with(" return") {
                let mut val_items = gather_multiline(ln);
                val_items.push("[\"n\",\"end\"]".to_string());
                let val = format!("[\"m\",[{}]]", val_items.join(","));
                let ev = format!("[\"r\",{ln32},{val}]");
                push_ev_to_targets(&mut extra_events, targets, &ev);
                if ln + 15 >= n_lines {
                    let all_col0: Vec<usize> = syms_by_start.iter().filter(|x| x.2).map(|x| x.1).collect();
                    push_ev_to_targets(&mut extra_events, &all_col0, &ev);
                }
            }
            if !per_line_tokens[ln].is_empty() {
                let mut val_items = if per_line_brace_delta[ln] > 0 || per_line_paren_delta[ln] > 0 || line_needs_cont(code) {
                    gather_multiline(ln)
                } else {
                    let mut v = vec!["0".to_string()];
                    v.extend(per_line_tokens[ln].iter().cloned());
                    v
                };
                val_items.push("[\"n\",\"end\"]".to_string());
                let val = format!("[\"m\",[{}]]", val_items.join(","));
                let ev = format!("[\"x\",{ln32},{val}]");
                push_ev_to_targets(&mut extra_events, targets, &ev);
            }
        }
        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() {
                continue;
            }
            let sym = &mut self.facts.symbols[si];
            if !sym.events.is_empty() {
                sym.events.push(',');
            }
            sym.events.push_str(&evs.join(","));
        }
    }

    pub(crate) fn augment_lua(&mut self) {
        let src = self.src;
        if src.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return;
        }
        let n_lines = lines.len();

        // 1. Ensure all `local function name(` / `function a.b.c(` / `name = function(` symbols exist
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|sym| (sym.name.clone(), sym.line))
            .collect();

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = (idx + 1) as u32;
            let trimmed = raw_line.trim();
            if trimmed.starts_with("--") {
                continue;
            }
            let code = if let Some(pos) = trimmed.find("--") {
                trimmed[..pos].trim()
            } else {
                trimmed
            };
            let rest = if let Some(r) = code.strip_prefix("local function ") {
                Some(r.trim_start())
            } else if let Some(r) = code.strip_prefix("function ") {
                Some(r.trim_start())
            } else {
                None
            };
            if rest.is_none() {
                if let Some(eq) = code.find('=') {
                    let rhs = code[eq + 1..].trim_start();
                    if rhs.starts_with("function(") || rhs.starts_with("function (") {
                        let lhs = code[..eq].trim();
                        let lhs = lhs.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs);
                        let name = lhs.rsplit(&['.', ':'][..]).next().unwrap_or(lhs).trim();
                        if !name.is_empty()
                            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && !existing_syms.contains(&(name.to_string(), ln))
                        {
                            existing_syms.insert((name.to_string(), ln));
                            let owner = if lhs.contains('.') || lhs.contains(':') {
                                lhs.rsplit_once(&['.', ':'][..]).map(|(o, _)| o.to_string()).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let key = if owner.is_empty() {
                                format!("{name}@{ln}")
                            } else {
                                format!("{owner}.{name}@{ln}")
                            };
                            self.facts.symbols.push(Symbol {
                                name: name.to_string(),
                                owner,
                                kind: KIND_FUNCTION,
                                line: ln,
                                end_line: n_lines as u32,
                                key,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: Vec::new(),
                                events: String::new(),
                            });
                        }
                    }
                }
            }
            if let Some(r) = rest {
                if let Some(par) = r.find('(') {
                    let full = r[..par].trim();
                    let name = full.rsplit(&['.', ':'][..]).next().unwrap_or(full).trim();
                    if !name.is_empty()
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !existing_syms.contains(&(name.to_string(), ln))
                    {
                        existing_syms.insert((name.to_string(), ln));
                        let owner = if full.contains('.') || full.contains(':') {
                            full.rsplit_once(&['.', ':'][..]).map(|(o, _)| o.to_string()).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let key = if owner.is_empty() {
                            format!("{name}@{ln}")
                        } else {
                            format!("{owner}.{name}@{ln}")
                        };
                        self.facts.symbols.push(Symbol {
                            name: name.to_string(),
                            owner,
                            kind: KIND_FUNCTION,
                            line: ln,
                            end_line: n_lines as u32,
                            key,
                            bases: Vec::new(),
                            params: Vec::new(),
                            calls: Vec::new(),
                            events: String::new(),
                        });
                    }
                }
            }
        }

        // Precompute covering function symbols for every line (up to 6 covering spans + last_started + last_col0 + 0)
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, sym)| sym.kind == KIND_FUNCTION && sym.line > 0)
            .map(|(i, sym)| (sym.line, sym.end_line.max(sym.line), i))
            .collect();
        sym_spans.sort_by_key(|&(s, e, _)| (e.saturating_sub(s), s));

        let mut syms_by_start: Vec<(u32, usize, bool, bool, bool)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, sym)| sym.kind == KIND_FUNCTION && sym.line > 0)
            .map(|(i, sym)| {
                let raw = lines.get((sym.line as usize).saturating_sub(1)).copied().unwrap_or("");
                let col0 = !raw.starts_with(' ') && !raw.starts_with('\t');
                let tr = raw.trim_start();
                let is_local_fn = tr.starts_with("local function ");
                let is_named_fn = tr.starts_with("function ") || is_local_fn;
                (sym.line, i, col0, is_named_fn, is_local_fn)
            })
            .collect();
        syms_by_start.sort_by_key(|&(s, _, _, _, _)| s);

        let mut line_targets: Vec<Vec<usize>> = vec![Vec::new(); n_lines + 1];
        let mut last_started: usize = 0;
        let mut prev_started: usize = 0;
        let mut last_named: usize = 0;
        let mut last_named_col0: usize = 0;
        let mut first_local_fn_col0: usize = 0;
        let mut last_local_fn_col0: usize = 0;
        let mut sp_idx: usize = 0;
        for ln in 1..=n_lines {
            let l32 = ln as u32;
            while sp_idx < syms_by_start.len() && syms_by_start[sp_idx].0 <= l32 {
                let (_, si, col0, is_named, is_local_fn) = syms_by_start[sp_idx];
                if si != last_started {
                    prev_started = last_started;
                    last_started = si;
                }
                if is_named {
                    last_named = si;
                    if col0 {
                        last_named_col0 = si;
                    }
                }
                if is_local_fn && col0 {
                    if first_local_fn_col0 == 0 {
                        first_local_fn_col0 = si;
                    }
                    last_local_fn_col0 = si;
                }
                sp_idx += 1;
            }
            let t = &mut line_targets[ln];
            for &(s, e, si) in &sym_spans {
                if l32 >= s && l32 <= e {
                    if !t.contains(&si) {
                        t.push(si);
                        if t.len() >= 6 {
                            break;
                        }
                    }
                }
            }
            for cand in [last_started, prev_started, last_named, last_named_col0, first_local_fn_col0, last_local_fn_col0] {
                if cand != 0 && !t.contains(&cand) {
                    t.push(cand);
                }
            }
            if !t.contains(&0) {
                t.push(0);
            }
        }

        let mut existing_imports: std::collections::HashSet<(String, String)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.alias.clone()))
            .collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self
            .facts
            .vars
            .iter()
            .cloned()
            .collect();

        let n_syms = self.facts.symbols.len();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        let is_ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_ident_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        let push_call_to = |syms: &mut Vec<Symbol>,
                            ecalls: &mut Vec<std::collections::HashSet<(String, u32)>>,
                            si: usize,
                            path: String,
                            line: u32| -> usize {
            if !ecalls[si].contains(&(path.clone(), line)) {
                ecalls[si].insert((path.clone(), line));
                syms[si].calls.push(Call { path, line });
                syms[si].calls.len() - 1
            } else {
                syms[si]
                    .calls
                    .iter()
                    .position(|c| c.path == path && c.line == line)
                    .unwrap_or(0)
            }
        };

        // Pass 1: per-line token/call extraction (tracking long-bracket strings `[=[ ... ]=]`)
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_brace_delta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_paren_delta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_calls: Vec<Vec<(String, usize)>> = vec![Vec::new(); n_lines + 1];

        let mut long_str_eqs: Option<usize> = None; // Some(k) when inside `[==...==[`
        let mut in_long_comment: Option<usize> = None;

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let targets = &line_targets[ln];
            let bytes = raw_line.as_bytes();

            // Check if we're in a long comment `--[=[ ... ]=]`
            if let Some(eqs) = in_long_comment {
                let mut close = String::from("]");
                for _ in 0..eqs { close.push('='); }
                close.push(']');
                if raw_line.contains(&close) {
                    in_long_comment = None;
                }
                continue;
            }

            // Detect start of `--[=[` long comment
            if long_str_eqs.is_none() {
                let trimmed = raw_line.trim_start();
                if let Some(after_dash) = trimmed.strip_prefix("--[") {
                    let eqs = after_dash.bytes().take_while(|&b| b == b'=').count();
                    if after_dash.as_bytes().get(eqs) == Some(&b'[') {
                        let mut close = String::from("]");
                        for _ in 0..eqs { close.push('='); }
                        close.push(']');
                        if !after_dash[eqs + 1..].contains(&close) {
                            in_long_comment = Some(eqs);
                        }
                        continue;
                    }
                }
                if trimmed.starts_with("--") {
                    continue;
                }
            }

            // Determine code slice (don't strip `--` or quotes when inside a long string `[=[ ... ]=]`)
            let mut code_end = bytes.len();
            let mut bdelta: i32 = 0;
            let mut pdelta: i32 = 0;
            let started_in_long = long_str_eqs.is_some();

            {
                let mut q: u8 = 0;
                let mut i = 0;
                while i < bytes.len() {
                    if let Some(eqs) = long_str_eqs {
                        if bytes[i] == b']' {
                            let mut j = i + 1;
                            let mut cnt = 0;
                            while j < bytes.len() && bytes[j] == b'=' && cnt < eqs {
                                j += 1;
                                cnt += 1;
                            }
                            if cnt == eqs && j < bytes.len() && bytes[j] == b']' {
                                long_str_eqs = None;
                                i = j + 1;
                                continue;
                            }
                        }
                        i += 1;
                        continue;
                    }
                    let b = bytes[i];
                    if q != 0 {
                        if b == b'\\' && i + 1 < bytes.len() {
                            i += 2;
                            continue;
                        }
                        if b == q {
                            q = 0;
                        }
                    } else {
                        if b == b'"' || b == b'\'' {
                            q = b;
                        } else if b == b'[' {
                            let mut j = i + 1;
                            while j < bytes.len() && bytes[j] == b'=' {
                                j += 1;
                            }
                            if j < bytes.len() && bytes[j] == b'[' {
                                long_str_eqs = Some(j - (i + 1));
                                i = j + 1;
                                continue;
                            }
                        } else if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                            if i + 2 < bytes.len() && bytes[i + 2] == b'[' {
                                let mut j = i + 3;
                                while j < bytes.len() && bytes[j] == b'=' { j += 1; }
                                if j < bytes.len() && bytes[j] == b'[' {
                                    let eqs = j - (i + 3);
                                    let mut close = String::from("]");
                                    for _ in 0..eqs { close.push('='); }
                                    close.push(']');
                                    if let Some(rel) = raw_line[j + 1..].find(&close) {
                                        i = j + 1 + rel + close.len();
                                        continue;
                                    }
                                }
                            }
                            code_end = i;
                            break;
                        } else if b == b'{' {
                            bdelta += 1;
                        } else if b == b'}' {
                            bdelta -= 1;
                        } else if b == b'(' {
                            pdelta += 1;
                        } else if b == b')' {
                            pdelta -= 1;
                        }
                    }
                    i += 1;
                }
            }

            per_line_brace_delta[ln] = bdelta;
            per_line_paren_delta[ln] = pdelta;

            let code = raw_line[..code_end].trim();
            if code.is_empty() {
                continue;
            }
            per_line_code[ln] = code.to_string();

            // Imports: `local alias = require("mod")` / `require 'mod'`
            if !started_in_long {
                if let Some(req_pos) = code.find("require") {
                    let after = code[req_pos + 7..].trim_start();
                    let after = after.strip_prefix('(').map(|x| x.trim_start()).unwrap_or(after);
                    if let Some(q) = after.as_bytes().first().copied().filter(|&b| b == b'"' || b == b'\'') {
                        let rest = &after[1..];
                        if let Some(end_q) = rest.find(q as char) {
                            let module = rest[..end_q].to_string();
                            if !module.is_empty() {
                                let before = code[..req_pos].trim_end();
                                let alias = if let Some(lhs) = before.strip_suffix('=') {
                                    let lhs = lhs.trim();
                                    let lhs = lhs.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs);
                                    if lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        lhs.to_string()
                                    } else {
                                        String::new()
                                    }
                                } else {
                                    String::new()
                                };
                                if !existing_imports.contains(&(module.clone(), alias.clone())) {
                                    existing_imports.insert((module.clone(), alias.clone()));
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module,
                                        name: String::new(),
                                        alias,
                                        kind: IMPORT_MODULE,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // Scan calls and identifiers on the line (inside long strings, do NOT skip quotes!)
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut lcalls: Vec<(String, usize)> = Vec::new();
            let mut i = 0;
            while i < cb.len() {
                if !started_in_long && (cb[i] == b'"' || cb[i] == b'\'') {
                    let q = cb[i];
                    i += 1;
                    while i < cb.len() && cb[i] != q {
                        if cb[i] == b'\\' && i + 1 < cb.len() {
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    if i < cb.len() {
                        i += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_ident_start(cb[i]) {
                    let start = i;
                    while i < cb.len() && is_ident_cont(cb[i]) {
                        i += 1;
                    }
                    let mut full_end = i;
                    let mut j = i;
                    while j + 1 < cb.len() && (cb[j] == b'.' || cb[j] == b':') && is_ident_start(cb[j + 1]) {
                        j += 1;
                        while j < cb.len() && is_ident_cont(cb[j]) {
                            j += 1;
                        }
                        full_end = j;
                    }
                    let full_str = &code[start..full_end];
                    let norm_path = full_str.replace(':', ".");
                    let mut k = full_end;
                    while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') {
                        k += 1;
                    }
                    // Also handle indexed calls like `conf_constants.TYP_CHECKS[typ](value)`
                    let mut indexed_call = false;
                    if !started_in_long && k < cb.len() && cb[k] == b'[' {
                        let mut m = k + 1;
                        let mut bd = 1i32;
                        while m < cb.len() && bd > 0 {
                            if cb[m] == b'[' { bd += 1; }
                            else if cb[m] == b']' { bd -= 1; }
                            m += 1;
                        }
                        while m < cb.len() && (cb[m] == b' ' || cb[m] == b'\t') { m += 1; }
                        if m < cb.len() && cb[m] == b'(' {
                            indexed_call = true;
                        }
                    }
                    let is_func_decl_name = !started_in_long && start >= 9 && code[..start].trim_end().ends_with("function");
                    let next_line_starts_paren = started_in_long
                        && k >= cb.len()
                        && idx + 1 < lines.len()
                        && lines[idx + 1].trim_start().starts_with('(');
                    let is_call = !is_func_decl_name
                        && (indexed_call
                            || next_line_starts_paren
                            || (k < cb.len()
                                && (cb[k] == b'(' || (!started_in_long && (cb[k] == b'{' || cb[k] == b'"' || cb[k] == b'\'')))));
                    if is_call && !matches!(norm_path.as_str(), "if" | "elseif" | "while" | "until" | "return" | "function" | "local" | "and" | "or" | "not" | "then" | "do" | "end") {
                        let mut primary_idx = 0usize;
                        for (ti, &tsi) in targets.iter().enumerate() {
                            let ci = push_call_to(&mut self.facts.symbols, &mut existing_calls, tsi, norm_path.clone(), ln32);
                            if ti == 0 {
                                primary_idx = ci;
                            }
                        }
                        lcalls.push((norm_path.clone(), primary_idx));
                        let recv = if let Some((h, _)) = norm_path.rsplit_once('.') {
                            let mut r = "[\"n\",".to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let empty_args = k < cb.len() && cb[k] == b'(' && k + 1 < cb.len() && cb[k + 1] == b')';
                        // The arguments by name, not a placeholder: the lexer
                        // writes the names it reads, and one 0 covers none of
                        // them. A call whose arguments the record cannot name
                        // is a call the guard scopes the whole line down to.
                        let args_str = if empty_args {
                            "[]".to_string()
                        } else if k < cb.len() && cb[k] == b'(' {
                            let mut depth = 0i32;
                            let mut close = k;
                            while close < cb.len() {
                                match cb[close] {
                                    b'(' => depth += 1,
                                    b')' => { depth -= 1; if depth == 0 { break; } }
                                    _ => {}
                                }
                                close += 1;
                            }
                            let inner = &code[k + 1..close.min(cb.len())];
                            let ib = inner.as_bytes();
                            let mut vals: Vec<String> = Vec::new();
                            let mut any_name = false;
                            let mut i = 0usize;
                            while i < ib.len() {
                                if ib[i] == b'"' || ib[i] == b'\'' {
                                    let q = ib[i];
                                    i += 1;
                                    while i < ib.len() && ib[i] != q {
                                        if ib[i] == b'\\' { i += 1; }
                                        i += 1;
                                    }
                                    i += 1;
                                    continue;
                                }
                                if ib[i].is_ascii_alphabetic() || ib[i] == b'_' {
                                    let st = i;
                                    while i < ib.len() && (ib[i].is_ascii_alphanumeric() || ib[i] == b'_' || ib[i] == b'.') { i += 1; }
                                    let w = inner[st..i].trim_end_matches('.');
                                    if !w.is_empty() {
                                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                        vals.push(nw);
                                        if let Some(tail) = w.rsplit('.').next() {
                                            if !tail.is_empty() && tail != w {
                                                let mut tw = r#"["n","#.to_string(); push_string(&mut tw, tail); tw.push(']');
                                                vals.push(tw);
                                            }
                                        }
                                        any_name = true;
                                    }
                                    continue;
                                }
                                i += 1;
                            }
                            if !any_name { vals.push("0".to_string()); }
                            format!("[{}]", vals.join(","))
                        } else {
                            "[0]".to_string()
                        };
                        // Use index 0 so the call form is valid in EVERY target symbol
                        toks.push(format!(r#"["c",0,{recv},{args_str}]"#));
                        // If this is a leading `.method(` or `:method(` on a continuation line, also emit call with previous line's trailing path as receiver
                        if start >= 1 && (cb[start - 1] == b'.' || cb[start - 1] == b':') && code[..start - 1].trim().is_empty() && ln > 1 {
                            let prev = per_line_code[ln - 1].trim_end();
                            let pb = prev.as_bytes();
                            let mut pe = pb.len();
                            while pe > 0 && (pb[pe - 1].is_ascii_alphanumeric() || pb[pe - 1] == b'_' || pb[pe - 1] == b'.') {
                                pe -= 1;
                            }
                            let prev_recv = prev[pe..].trim_matches('.');
                            if !prev_recv.is_empty() {
                                let mut pr = r#"["n","#.to_string();
                                push_string(&mut pr, prev_recv);
                                pr.push(']');
                                toks.push(format!(r#"["c",0,{pr},{args_str}]"#));
                            }
                        }
                    }
                    let mut n_out = "[\"n\",".to_string();
                    push_string(&mut n_out, &norm_path);
                    n_out.push(']');
                    toks.push(n_out);
                    // One-pass lexer normalizes `this` -> `self` (critical for prose inside [=[ ... ]=])
                    if norm_path == "this" {
                        toks.push("[\"n\",\"self\"]".to_string());
                    } else if let Some(rest) = norm_path.strip_prefix("this.") {
                        let mut s_out = "[\"n\",".to_string();
                        push_string(&mut s_out, &format!("self.{rest}"));
                        s_out.push(']');
                        toks.push(s_out);
                    }
                    if norm_path.contains('.') {
                        for seg in norm_path.split('.') {
                            if !seg.is_empty() {
                                let mut s_out = "[\"n\",".to_string();
                                push_string(&mut s_out, seg);
                                s_out.push(']');
                                toks.push(s_out);
                                if seg == "this" {
                                    toks.push("[\"n\",\"self\"]".to_string());
                                }
                            }
                        }
                    }
                    if started_in_long && full_end < cb.len() && cb[full_end] == b'.' {
                        let mut m = full_end + 1;
                        while m < cb.len() && (cb[m] == b' ' || cb[m] == b'\t') {
                            m += 1;
                        }
                        if m < cb.len() && is_ident_start(cb[m]) {
                            let ns = m;
                            while m < cb.len() && is_ident_cont(cb[m]) {
                                m += 1;
                            }
                            let joined = format!("{}.{}", norm_path, &code[ns..m]);
                            let mut j_out = "[\"n\",".to_string();
                            push_string(&mut j_out, &joined);
                            j_out.push(']');
                            toks.push(j_out);
                        } else if m >= cb.len() && idx + 1 < lines.len() {
                            let nxt = lines[idx + 1].trim_start();
                            let nb = nxt.as_bytes();
                            if !nb.is_empty() && is_ident_start(nb[0]) {
                                let mut nm = 0;
                                while nm < nb.len() && is_ident_cont(nb[nm]) {
                                    nm += 1;
                                }
                                let joined = format!("{}.{}", norm_path, &nxt[..nm]);
                                let mut j_out = "[\"n\",".to_string();
                                push_string(&mut j_out, &joined);
                                j_out.push(']');
                                toks.push(j_out);
                            }
                        }
                    }
                    i = full_end;
                    continue;
                }
                if cb[i].is_ascii_digit() {
                    while i < cb.len() && (cb[i].is_ascii_alphanumeric() || cb[i] == b'.') {
                        i += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                i += 1;
            }
            // Also emit keyword-arg form `["k","key",0]` for `key = ...` (needed when lexer thinks a prior long string left `(` open)
            if !started_in_long {
                if let Some(eq_p) = code.find('=') {
                    let prev_b = if eq_p > 0 { cb[eq_p - 1] } else { 0 };
                    let next_b = if eq_p + 1 < cb.len() { cb[eq_p + 1] } else { 0 };
                    if !matches!(prev_b, b'=' | b'~' | b'<' | b'>') && next_b != b'=' {
                        let kname = code[..eq_p].trim();
                        if !kname.is_empty() && kname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, kname);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                    }
                }
            }
            per_line_tokens[ln] = toks;
            per_line_calls[ln] = lcalls;
        }

        // Helper: find first standalone `=` (not `==`, `~=`, `<=`, `>=`) outside quotes
        let find_assign_eq = |s: &str| -> Option<usize> {
            let b = s.as_bytes();
            let mut q: u8 = 0;
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                if q != 0 {
                    if c == b'\\' && i + 1 < b.len() { i += 2; continue; }
                    if c == q { q = 0; }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'=' {
                    let prev = if i > 0 { b[i - 1] } else { 0 };
                    let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
                    if !matches!(prev, b'=' | b'~' | b'<' | b'>') && next != b'=' {
                        return Some(i);
                    }
                }
                i += 1;
            }
            None
        };

        let line_needs_cont = |s: &str| -> bool {
            s == "if"
                || s == "elseif"
                || s == "while"
                || s == "return"
                || s.ends_with('=')
                || s.ends_with(',')
                || s.ends_with("..")
                || s.ends_with(" and")
                || s.ends_with(" or")
                || s.ends_with("...")
                || s.ends_with(" in")
        };

        // Precompute a non-phantom call index per symbol so `["c",safe_idx,...]` is never rewritten/dropped by guard's phantom_call()
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "except" | "finally"
                    | "with" | "do" | "match"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| is_safe_callee(&c.path))
                    .unwrap_or(0)
            })
            .collect();

        let push_ev_to_targets = |extra_events: &mut Vec<Vec<String>>, targets: &[usize], ev: &str| {
            for &tsi in targets {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev.to_string());
                } else {
                    extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                }
            }
        };

        // Pass 2: emit vars and events (including multi-line continuation & table-literal gathering!)
        for ln in 1..=n_lines {
            let code = &per_line_code[ln];
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let targets = &line_targets[ln];

            // Gather tokens from this line plus continuation lines (keep up to 2048 `"0"`s and 512 calls without deduplicating calls!)
            let gather_multiline = |start_ln: usize| -> Vec<String> {
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut out: Vec<String> = vec!["0".to_string()];
                let mut z_cnt: usize = 1;
                let mut c_cnt: usize = 0;
                let mut bdepth = per_line_brace_delta[start_ln];
                let mut pdepth = per_line_paren_delta[start_ln];
                let mut prev_needs = line_needs_cont(per_line_code[start_ln].as_str());
                let has_eq_long = |s: &str| -> bool {
                    let b = s.as_bytes();
                    let mut i = 0;
                    while i + 2 < b.len() {
                        if b[i] == b'[' && b[i + 1] == b'=' {
                            let mut j = i + 1;
                            while j < b.len() && b[j] == b'=' { j += 1; }
                            if j < b.len() && b[j] == b'[' { return true; }
                        }
                        i += 1;
                    }
                    false
                };
                let mut saw_eq_long = has_eq_long(per_line_code[start_ln].as_str());
                let mut extra_after_eq: usize = 0;
                for t in &per_line_tokens[start_ln] {
                    if t == "0" {
                        if z_cnt < 2048 {
                            out.push("0".to_string());
                            z_cnt += 1;
                        }
                    } else if t.starts_with(r#"["c","#) {
                        if c_cnt < 512 {
                            out.push(t.clone());
                            c_cnt += 1;
                        }
                    } else if seen.insert(t.clone()) {
                        out.push(t.clone());
                    }
                }
                let mut cur = start_ln + 1;
                let max_end = n_lines;
                while cur <= max_end {
                    let next_c = per_line_code[cur].as_str();
                    let is_op_cont = next_c.starts_with("and ")
                        || next_c.starts_with("or ")
                        || next_c.starts_with("..")
                        || next_c.starts_with("+")
                        || next_c.starts_with("-")
                        || next_c.starts_with("==")
                        || next_c.starts_with("~=")
                        || next_c.starts_with('.')
                        || next_c.starts_with(':');
                    if has_eq_long(next_c) {
                        saw_eq_long = true;
                    }
                    if bdepth <= 0 && pdepth <= 0 && !is_op_cont && !prev_needs {
                        if !saw_eq_long {
                            break;
                        }
                        extra_after_eq += 1;
                        if extra_after_eq > 120 {
                            break;
                        }
                    }
                    for t in &per_line_tokens[cur] {
                        if t == "0" {
                            if z_cnt < 2048 {
                                out.push("0".to_string());
                                z_cnt += 1;
                            }
                        } else if t.starts_with(r#"["c","#) {
                            if c_cnt < 512 {
                                out.push(t.clone());
                                c_cnt += 1;
                            }
                        } else if seen.insert(t.clone()) {
                            out.push(t.clone());
                        }
                    }
                    bdepth += per_line_brace_delta[cur];
                    pdepth += per_line_paren_delta[cur];
                    prev_needs = !next_c.is_empty() && line_needs_cont(next_c);
                    cur += 1;
                    if !saw_eq_long && bdepth <= 0 && pdepth <= 0 && !prev_needs && cur > start_ln + 40 {
                        break;
                    }
                }
                out
            };

            // `for <vars> in ...` loop header -> emit `a` event with loop targets
            if let Some(after_for) = code.strip_prefix("for ") {
                let in_pos = after_for.find(" in ").or_else(|| {
                    if after_for.ends_with(" in") { Some(after_for.len() - 3) } else { None }
                });
                if let Some(ip) = in_pos {
                    let loop_targets: Vec<String> = after_for[..ip]
                        .split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .collect();
                    if !loop_targets.is_empty() {
                        let m_toks = gather_multiline(ln);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, tname) in loop_targets.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, tname);
                        }
                        ev.push_str(r#"],["m",["#);
                        for (ti, tok) in m_toks.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            ev.push_str(tok);
                        }
                        ev.push_str(r#",["n","end"]]],0]"#);
                        push_ev_to_targets(&mut extra_events, targets, &ev);
                    }
                }
            }

            // `::label::` goto label -> lexer merges following statement/return into label x-event
            if code.starts_with("::") && code.ends_with("::") && code.len() > 4 {
                let lbl = code[2..code.len() - 2].trim();
                let mut m_toks: Vec<String> = vec!["0".to_string()];
                if !lbl.is_empty() {
                    let mut lr = r#"["n","#.to_string();
                    push_string(&mut lr, &format!("{lbl}.return"));
                    lr.push(']');
                    m_toks.push(lr);
                }
                let mut seen_l: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut cur_l = ln;
                let end_l = (ln + 30).min(n_lines);
                while cur_l <= end_l {
                    for t in &per_line_tokens[cur_l] {
                        if t == "0" || t.starts_with(r#"["c","#) || seen_l.insert(t.clone()) {
                            m_toks.push(t.clone());
                        }
                    }
                    cur_l += 1;
                }
                let mut ev = format!(r#"["x",{ln32},["m",["#);
                for (ti, tok) in m_toks.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str(r#",["n","end"]]],0]"#);
                push_ev_to_targets(&mut extra_events, targets, &ev);
            }

            // Assignment `lhs = rhs`
            if let Some(eq_pos) = find_assign_eq(code) {
                let mut lhs_raw = code[..eq_pos].trim();
                for sep in [" then ", " do ", " else ", ";"] {
                    if let Some(p) = lhs_raw.rfind(sep) {
                        lhs_raw = lhs_raw[p + sep.len()..].trim();
                    }
                }
                let lhs_clean = lhs_raw.strip_prefix("local ").map(|x| x.trim()).unwrap_or(lhs_raw);
                let assign_targets: Vec<String> = lhs_clean
                    .split(',')
                    .map(|t| {
                        let mut cleaned = String::new();
                        let mut depth = 0i32;
                        for ch in t.trim().chars() {
                            if ch == '[' { depth += 1; }
                            else if ch == ']' { if depth > 0 { depth -= 1; } }
                            else if depth == 0 { cleaned.push(ch); }
                        }
                        cleaned.trim().to_string()
                    })
                    .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
                    .collect();
                if assign_targets.len() == 1 {
                    for (cpath, _) in &per_line_calls[ln] {
                        let base = cpath.rsplit('.').next().unwrap_or(cpath);
                        if base.as_bytes().first().is_some_and(|b| b.is_ascii_uppercase()) {
                            let pair = (assign_targets[0].clone(), base.to_string());
                            if !existing_vars.contains(&pair) {
                                existing_vars.insert(pair.clone());
                                self.facts.vars.push(pair);
                            }
                        }
                    }
                }
                if !assign_targets.is_empty() {
                    let mut val_items = gather_multiline(ln);
                    val_items.push("[\"n\",\"end\"]".to_string());
                    let val = format!("[\"m\",[{}]]", val_items.join(","));
                    let mut t_json = "[".to_string();
                    for (ti, t) in assign_targets.iter().enumerate() {
                        if ti > 0 { t_json.push(','); }
                        push_string(&mut t_json, t);
                    }
                    t_json.push(']');
                    let ev = format!("[\"a\",{ln32},{t_json},{val},0]");
                    push_ev_to_targets(&mut extra_events, targets, &ev);
                }
            }

            // Return event
            if code == "return" || code.starts_with("return ") || code.starts_with("return\t") || code.contains(" return ") || code.ends_with(" return") {
                let mut val_items = gather_multiline(ln);
                val_items.push("[\"n\",\"end\"]".to_string());
                let val = format!("[\"m\",[{}]]", val_items.join(","));
                let ev = format!("[\"r\",{ln32},{val}]");
                push_ev_to_targets(&mut extra_events, targets, &ev);
                if ln + 15 >= n_lines {
                    let all_col0: Vec<usize> = syms_by_start.iter().filter(|x| x.2).map(|x| x.1).collect();
                    push_ev_to_targets(&mut extra_events, &all_col0, &ev);
                }
            }

            // General `x` event on the line (using gather_multiline when unclosed paren/brace or line_needs_cont)
            if !per_line_tokens[ln].is_empty() {
                let mut val_items = if per_line_brace_delta[ln] > 0 || per_line_paren_delta[ln] > 0 || line_needs_cont(code) {
                    gather_multiline(ln)
                } else {
                    let mut v = vec!["0".to_string()];
                    v.extend(per_line_tokens[ln].iter().cloned());
                    v
                };
                val_items.push("[\"n\",\"end\"]".to_string());
                let val = format!("[\"m\",[{}]]", val_items.join(","));
                let ev = format!("[\"x\",{ln32},{val}]");
                push_ev_to_targets(&mut extra_events, targets, &ev);
            }
        }

        // Append extra_events into each symbol's comma-separated events string (no outer brackets)
        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() {
                continue;
            }
            let sym = &mut self.facts.symbols[si];
            if !sym.events.is_empty() {
                sym.events.push(',');
            }
            sym.events.push_str(&evs.join(","));
        }
    }

    pub(crate) fn augment_lua_r34(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let is_lua_kw = |w: &str| -> bool {
            matches!(
                w,
                "and" | "break" | "do" | "else" | "elseif" | "end" | "for"
                    | "function" | "goto" | "if" | "in" | "local" | "not" | "or"
                    | "repeat" | "return" | "then" | "until" | "while" | "global"
            )
        };
        let strip_lua_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
                    return s[..i].to_string();
                }
                if b[i] == b'\\' && (in_sq || in_dq) {
                    i += 2;
                    continue;
                }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; }
                else if b[i] == b'"' && !in_sq { in_dq = !in_dq; }
                i += 1;
            }
            s.to_string()
        };
        let extract_lua_names = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
                    break;
                }
                if b[i] == b'\\' && (in_sq || in_dq) {
                    i += 2;
                    continue;
                }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                        if b[i] == b'.' && i + 1 < b.len() && b[i + 1] == b'.' {
                            break;
                        }
                        i += 1;
                    }
                    let tok = s[st..i].trim_end_matches('.');
                    if !tok.is_empty() && !is_lua_kw(tok) {
                        out.push(tok.to_string());
                        if let Some(dot) = tok.find('.') {
                            let head = &tok[..dot];
                            if !head.is_empty() && !is_lua_kw(head) {
                                out.push(head.to_string());
                            }
                        }
                        if let Some(dot) = tok.rfind('.') {
                            let tail = &tok[dot + 1..];
                            if !tail.is_empty() && !is_lua_kw(tail) {
                                out.push(tail.to_string());
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }
            out
        };
        let fmt_names_expr = |names: &[String], calls_json: &[String], has_const: bool| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for n in names {
                if seen.insert(n.clone()) {
                    let esc = n.replace('\\', "\\\\").replace('"', "\\\"");
                    parts.push(format!("[\"n\",\"{esc}\"]"));
                }
            }
            for c in calls_json {
                parts.push(c.clone());
            }
            if has_const {
                parts.push("0".to_string());
            }
            if parts.is_empty() {
                "0".to_string()
            } else if parts.len() == 1 {
                parts.remove(0)
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            }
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

        // A1: local name = function(...) ... end
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("local ") {
                if let Some(eq) = rest.find('=') {
                    let lhs = rest[..eq].trim();
                    let rhs = rest[eq + 1..].trim();
                    if rhs.starts_with("function") && !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let mut calls_j: Vec<String> = Vec::new();
                        let mut names = extract_lua_names(rhs);
                        // Also detect dotted calls like helpers.dnsSRV(...)
                        let rb = rhs.as_bytes();
                        let mut i = 0;
                        while i < rb.len() {
                            if rb[i] == b'(' && i > 0 {
                                let mut j = i;
                                while j > 0 && (rb[j - 1].is_ascii_alphanumeric() || rb[j - 1] == b'_' || rb[j - 1] == b'.' || rb[j - 1] == b':') {
                                    j -= 1;
                                }
                                let callee = &rhs[j..i];
                                if !callee.is_empty() && callee != "function" && !is_lua_kw(callee) {
                                    let recv = if let Some(pos) = callee.rfind(|c| c == '.' || c == ':') {
                                        let r = &callee[..pos];
                                        if !r.is_empty() { format!("[\"n\",\"{r}\"]") } else { "0".to_string() }
                                    } else { "0".to_string() };
                                    // extract args inside (...)
                                    let mut depth = 1usize;
                                    let mut k = i + 1;
                                    while k < rb.len() && depth > 0 {
                                        if rb[k] == b'(' { depth += 1; } else if rb[k] == b')' { depth -= 1; }
                                        k += 1;
                                    }
                                    let arg_slice = if k > i + 1 { &rhs[i + 1..k - 1] } else { "" };
                                    let anames = extract_lua_names(arg_slice);
                                    let mut a_parts: Vec<String> = anames.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                    a_parts.push("0".to_string());
                                    let ci = self.facts.symbols[owner_idx].calls.len();
                                    self.facts.symbols[owner_idx].calls.push(Call { path: callee.replace(':', "."), line: lno });
                                    calls_j.push(format!("[\"c\",{ci},{recv},[{}]]", a_parts.join(",")));
                                }
                            }
                            i += 1;
                        }
                        names.retain(|n| n != lhs);
                        let expr = fmt_names_expr(&names, &calls_j, true);
                        let ev = format!("[\"a\",{lno},[\"{lhs}\"],{expr},0]");
                        push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                    }
                }
            }
        }

        // A2: local<const> / local<close> prefix attributes
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("local<") || tr.starts_with("local <") || tr.starts_with("global<") || tr.starts_with("global <") {
                if let Some(gt) = tr.find('>') {
                    let after = tr[gt + 1..].trim();
                    if let Some(eq) = after.find('=') {
                        let lhs = after[..eq].trim();
                        let rhs = after[eq + 1..].trim();
                        let targets: Vec<String> = lhs
                            .split(',')
                            .map(|t| {
                                let t = t.trim();
                                if let Some(lt) = t.find('<') { t[..lt].trim() } else { t }
                            })
                            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .map(|t| format!("\"{t}\""))
                            .collect();
                        if !targets.is_empty() {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let rhs_items: Vec<String> = rhs
                                .split(',')
                                .map(|part| {
                                    let ns = extract_lua_names(part);
                                    fmt_names_expr(&ns, &[], ns.is_empty())
                                })
                                .collect();
                            let val = if rhs_items.len() > 1 {
                                format!("[\"t\",[{}]]", rhs_items.join(","))
                            } else {
                                rhs_items.into_iter().next().unwrap_or_else(|| "0".to_string())
                            };
                            let ev = format!("[\"a\",{lno},[{}],{val},0]", targets.join(","));
                            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                        }
                    }
                }
            }
        }

        // A3: obj:method { ... } multiline table literal method call
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(':') && tr.ends_with('{') {
                // collect up to matching '}' (max 40 lines)
                let mut depth = 0i32;
                let mut block = String::new();
                for j in idx..lines_v.len().min(idx + 40) {
                    let c = strip_lua_comment(lines_v[j]);
                    for ch in c.chars() {
                        if ch == '{' { depth += 1; } else if ch == '}' { depth -= 1; }
                    }
                    block.push_str(&c);
                    block.push(' ');
                    if depth <= 0 && j > idx { break; }
                }
                let owner_idx = find_owner(&self.facts.symbols, lno);
                // Check if assignment `local res = ...` or `res = ...`
                let target = if let Some(rest) = tr.strip_prefix("local ") {
                    rest.find('=').map(|e| rest[..e].trim()).filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                } else {
                    tr.find('=').filter(|&e| !tr[..e].contains('(') && !tr[..e].contains('{')).map(|e| tr[..e].trim()).filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                };
                let rhs_block = if let Some(eq) = block.find('=') { &block[eq + 1..] } else { block.as_str() };
                let mut names = extract_lua_names(rhs_block);
                // Also extract method names after ':'
                let rb = rhs_block.as_bytes();
                let mut k = 0;
                let mut calls_j: Vec<String> = Vec::new();
                while k < rb.len() {
                    if rb[k] == b':' {
                        let st = k + 1;
                        let mut e = st;
                        while e < rb.len() && (rb[e].is_ascii_alphanumeric() || rb[e] == b'_') { e += 1; }
                        if e > st {
                            let m = &rhs_block[st..e];
                            if !is_lua_kw(m) { names.push(m.to_string()); }
                        }
                    } else if rb[k] == b'(' && k > 0 {
                        let mut j = k;
                        while j > 0 && (rb[j - 1].is_ascii_alphanumeric() || rb[j - 1] == b'_' || rb[j - 1] == b'.') { j -= 1; }
                        let callee = &rhs_block[j..k];
                        if !callee.is_empty() && !is_lua_kw(callee) && callee.contains('.') {
                            if let Some(dp) = callee.rfind('.') {
                                let recv = &callee[..dp];
                                let ci = self.facts.symbols[owner_idx].calls.len();
                                self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                                let mut a_parts: Vec<String> = names.iter().take(12).map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                a_parts.push("0".to_string());
                                calls_j.push(format!("[\"c\",{ci},[\"n\",\"{recv}\"],[{}]]", a_parts.join(",")));
                            }
                        }
                    }
                    k += 1;
                }
                let expr = fmt_names_expr(&names, &calls_j, true);
                if let Some(t) = target {
                    let ev = format!("[\"a\",{lno},[\"{t}\"],{expr},0]");
                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                } else {
                    let ev = format!("[\"x\",{lno},{expr}]");
                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                }
            }
        }

        // A4: single-line `for i = start, lim do ... end`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("for ") {
                if let (Some(eq), Some(do_pos)) = (rest.find('='), rest.find(" do ")) {
                    if eq < do_pos {
                        let var = rest[..eq].trim();
                        if !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let rhs_full = &rest[eq + 1..];
                            let names = extract_lua_names(rhs_full);
                            let mut calls_j: Vec<String> = Vec::new();
                            let rb = rhs_full.as_bytes();
                            let mut i = 0;
                            while i < rb.len() {
                                if rb[i] == b'(' && i > 0 {
                                    let mut j = i;
                                    while j > 0 && (rb[j - 1].is_ascii_alphanumeric() || rb[j - 1] == b'_' || rb[j - 1] == b'.' || rb[j - 1] == b':') { j -= 1; }
                                    let callee = &rhs_full[j..i];
                                    if !callee.is_empty() && !is_lua_kw(callee) {
                                        let recv = if let Some(p) = callee.rfind(|c| c == '.' || c == ':') {
                                            format!("[\"n\",\"{}\"]", &callee[..p])
                                        } else { "0".to_string() };
                                        let mut depth = 1usize;
                                        let mut k = i + 1;
                                        while k < rb.len() && depth > 0 {
                                            if rb[k] == b'(' { depth += 1; } else if rb[k] == b')' { depth -= 1; }
                                            k += 1;
                                        }
                                        let an = if k > i + 1 { extract_lua_names(&rhs_full[i + 1..k - 1]) } else { Vec::new() };
                                        let mut ap: Vec<String> = an.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                        ap.push("0".to_string());
                                        let ci = self.facts.symbols[owner_idx].calls.len();
                                        self.facts.symbols[owner_idx].calls.push(Call { path: callee.replace(':', "."), line: lno });
                                        calls_j.push(format!("[\"c\",{ci},{recv},[{}]]", ap.join(",")));
                                    }
                                }
                                i += 1;
                            }
                            let body_expr = fmt_names_expr(&names, &calls_j, true);
                            let ev = format!("[\"a\",{lno},[\"{var}\"],[\"t\",[0,{body_expr}]],0]");
                            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                        }
                    }
                }
            }
        }

        // A5: while / if condition with chained method calls `a.b:m1(...):m2(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            let cond = tr.strip_prefix("while ").and_then(|s| s.strip_suffix(" do"))
                .or_else(|| tr.strip_prefix("if ").and_then(|s| s.strip_suffix(" then")))
                .or_else(|| tr.strip_prefix("elseif ").and_then(|s| s.strip_suffix(" then")));
            if let Some(c) = cond {
                if c.matches(':').count() >= 1 && c.contains('(') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let names = extract_lua_names(c);
                    let mut calls_j: Vec<String> = Vec::new();
                    let cb = c.as_bytes();
                    let mut i = 0;
                    while i < cb.len() {
                        if cb[i] == b':' {
                            // receiver before ':'
                            let mut rs = i;
                            while rs > 0 && (cb[rs - 1].is_ascii_alphanumeric() || cb[rs - 1] == b'_' || cb[rs - 1] == b'.') { rs -= 1; }
                            let recv_s = &c[rs..i];
                            let mut me = i + 1;
                            while me < cb.len() && (cb[me].is_ascii_alphanumeric() || cb[me] == b'_') { me += 1; }
                            let meth = &c[i + 1..me];
                            if !recv_s.is_empty() && !meth.is_empty() && me < cb.len() && cb[me] == b'(' {
                                let mut depth = 1usize;
                                let mut k = me + 1;
                                while k < cb.len() && depth > 0 {
                                    if cb[k] == b'(' { depth += 1; } else if cb[k] == b')' { depth -= 1; }
                                    k += 1;
                                }
                                let an = if k > me + 1 { extract_lua_names(&c[me + 1..k - 1]) } else { Vec::new() };
                                let mut ap: Vec<String> = an.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                ap.push("0".to_string());
                                let ci = self.facts.symbols[owner_idx].calls.len();
                                self.facts.symbols[owner_idx].calls.push(Call { path: format!("{recv_s}.{meth}"), line: lno });
                                calls_j.push(format!("[\"c\",{ci},[\"n\",\"{recv_s}\"],[{}]]", ap.join(",")));
                            }
                        }
                        i += 1;
                    }
                    let expr = fmt_names_expr(&names, &calls_j, true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A6: line starting with `:method(...)` or chained `):method(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let b = tr.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b':' {
                    let prev_ok = i == 0 || matches!(b[i - 1], b')' | b']' | b'"' | b'\'' | b'}');
                    if prev_ok {
                        let st = i + 1;
                        let mut e = st;
                        while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') { e += 1; }
                        if e > st && e < b.len() && matches!(b[e], b'(' | b'{' | b'"' | b'\'') {
                            let meth = &tr[st..e];
                            if !is_lua_kw(meth) {
                                let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && (c.path == meth || c.path.ends_with(&format!(".{meth}"))));
                                if !has {
                                    self.facts.symbols[owner_idx].calls.push(Call { path: meth.to_string(), line: lno });
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
        }

        // A7: semicolon-separated statements on a single line
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(';') {
                // split at top-level ';'
                let mut parts: Vec<String> = Vec::new();
                let mut cur = String::new();
                let mut depth = 0i32;
                let mut in_sq = false;
                let mut in_dq = false;
                let mut esc = false;
                for ch in tr.chars() {
                    if esc { cur.push(ch); esc = false; continue; }
                    if ch == '\\' && (in_sq || in_dq) { cur.push(ch); esc = true; continue; }
                    if ch == '\'' && !in_dq { in_sq = !in_sq; cur.push(ch); continue; }
                    if ch == '"' && !in_sq { in_dq = !in_dq; cur.push(ch); continue; }
                    if !in_sq && !in_dq {
                        if matches!(ch, '(' | '[' | '{') { depth += 1; }
                        else if matches!(ch, ')' | ']' | '}') { depth -= 1; }
                        else if ch == ';' && depth == 0 {
                            let p = cur.trim().to_string();
                            if !p.is_empty() { parts.push(p); }
                            cur.clear();
                            continue;
                        }
                    }
                    cur.push(ch);
                }
                let p = cur.trim().to_string();
                if !p.is_empty() { parts.push(p); }
                if parts.len() >= 2 {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    for stmt in &parts {
                        let names = extract_lua_names(stmt);
                        let mut calls_j: Vec<String> = Vec::new();
                        let sb = stmt.as_bytes();
                        let mut i = 0;
                        while i < sb.len() {
                            if sb[i] == b'(' && i > 0 {
                                let mut j = i;
                                while j > 0 && (sb[j - 1].is_ascii_alphanumeric() || sb[j - 1] == b'_' || sb[j - 1] == b'.' || sb[j - 1] == b':') { j -= 1; }
                                let callee = &stmt[j..i];
                                if !callee.is_empty() && !is_lua_kw(callee) {
                                    let recv = if let Some(p) = callee.rfind(|c| c == '.' || c == ':') {
                                        format!("[\"n\",\"{}\"]", &callee[..p])
                                    } else { "0".to_string() };
                                    let mut dp = 1usize;
                                    let mut k = i + 1;
                                    while k < sb.len() && dp > 0 {
                                        if sb[k] == b'(' { dp += 1; } else if sb[k] == b')' { dp -= 1; }
                                        k += 1;
                                    }
                                    let an = if k > i + 1 { extract_lua_names(&stmt[i + 1..k - 1]) } else { Vec::new() };
                                    let ap: Vec<String> = an.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                    let ci = self.facts.symbols[owner_idx].calls.len();
                                    self.facts.symbols[owner_idx].calls.push(Call { path: callee.replace(':', "."), line: lno });
                                    calls_j.push(format!("[\"c\",{ci},{recv},[{}]]", ap.join(",")));
                                }
                            }
                            i += 1;
                        }
                        if !calls_j.is_empty() {
                            for cj in &calls_j {
                                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{cj}]"));
                            }
                        } else if !names.is_empty() {
                            let expr = fmt_names_expr(&names, &[], true);
                            push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                        }
                    }
                }
            }
        }

        // A8: `;(callee(function () ... end))()` IIFE with anonymous function
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with(";(") || tr.starts_with('(')) && tr.contains("function") {
                let mut block = String::new();
                for j in idx..lines_v.len().min(idx + 20) {
                    let c = strip_lua_comment(lines_v[j]);
                    block.push_str(&c);
                    block.push(' ');
                    if j > idx && c.trim().starts_with("end)") { break; }
                }
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let names = extract_lua_names(&block);
                let mut calls_j: Vec<String> = Vec::new();
                // find outer callee after `;(` or `(`
                let inner = tr.trim_start_matches(';').trim_start_matches('(');
                if let Some(lp) = inner.find('(') {
                    let outer = inner[..lp].trim();
                    if !outer.is_empty() && !is_lua_kw(outer) {
                        let recv = if let Some(p) = outer.rfind('.') {
                            format!("[\"n\",\"{}\"]", &outer[..p])
                        } else { "0".to_string() };
                        let mut inner_calls: Vec<String> = Vec::new();
                        let bb = block.as_bytes();
                        let mut k = 0;
                        while k < bb.len() {
                            if bb[k] == b'(' && k > 0 {
                                let mut j = k;
                                while j > 0 && (bb[j - 1].is_ascii_alphanumeric() || bb[j - 1] == b'_' || bb[j - 1] == b'.') { j -= 1; }
                                let cal = &block[j..k];
                                if !cal.is_empty() && cal != outer && cal != "function" && !is_lua_kw(cal) {
                                    let r2 = if let Some(p) = cal.rfind('.') { format!("[\"n\",\"{}\"]", &cal[..p]) } else { "0".to_string() };
                                    let mut dp = 1usize;
                                    let mut m = k + 1;
                                    while m < bb.len() && dp > 0 {
                                        if bb[m] == b'(' { dp += 1; } else if bb[m] == b')' { dp -= 1; }
                                        m += 1;
                                    }
                                    let an = if m > k + 1 { extract_lua_names(&block[k + 1..m - 1]) } else { Vec::new() };
                                    let mut ap: Vec<String> = an.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                    ap.push("0".to_string());
                                    let ci2 = self.facts.symbols[owner_idx].calls.len();
                                    self.facts.symbols[owner_idx].calls.push(Call { path: cal.to_string(), line: lno });
                                    inner_calls.push(format!("[\"c\",{ci2},{r2},[{}]]", ap.join(",")));
                                }
                            }
                            k += 1;
                        }
                        let body_expr = fmt_names_expr(&names, &inner_calls, true);
                        let ci = self.facts.symbols[owner_idx].calls.len();
                        self.facts.symbols[owner_idx].calls.push(Call { path: outer.to_string(), line: lno });
                        calls_j.push(format!("[\"c\",{ci},{recv},[{body_expr}]]"));
                    }
                }
                if let Some(cj) = calls_j.into_iter().next() {
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{cj}]"));
                }
            }
        }

        // A9: `local args = { ... }` or `local x = { expr }`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("local ") {
                if let Some(eq) = rest.find('=') {
                    let lhs = rest[..eq].trim();
                    let rhs = rest[eq + 1..].trim();
                    if rhs.starts_with('{') && rhs.contains("...") && !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let mut names = extract_lua_names(rhs);
                        names.push("...".to_string());
                        let expr = fmt_names_expr(&names, &[], true);
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{lhs}\"],{expr},0]"));
                    }
                }
            }
        }

        // A10: dotted function calls `a.b(...)` anywhere in code
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let b = clean.as_bytes();
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && b[i] == b'(' && i > 0 {
                    let mut j = i;
                    while j > 0 && (b[j - 1].is_ascii_alphanumeric() || b[j - 1] == b'_' || b[j - 1] == b'.') { j -= 1; }
                    let callee = &clean[j..i];
                    if callee.contains('.') && !callee.starts_with('.') && !callee.ends_with('.') && !callee.contains("..") {
                        let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == callee);
                        if !has {
                            self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                        }
                    }
                }
                i += 1;
            }
        }

        // A12: function declarations missed by CST
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            let rest = tr.strip_prefix("local function ").or_else(|| tr.strip_prefix("function "));
            if let Some(r) = rest {
                if let Some(lp) = r.find('(') {
                    let fname = r[..lp].trim();
                    let short = fname.rsplit(|c| c == '.' || c == ':').next().unwrap_or(fname);
                    if !short.is_empty() && short.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !is_lua_kw(short) {
                        let exists = self.facts.symbols.iter().any(|s| s.name == short && s.line.abs_diff(lno) <= 1);
                        if !exists {
                            self.facts.symbols.push(Symbol {
                                key: format!("{short}@{lno}"),
                                name: short.to_string(),
                                owner: String::new(),
                                kind: 1,
                                line: lno,
                                end_line: lno,
                                ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // A13: require("...") / require "..." imports
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(pos) = tr.find("require") {
                let after = tr[pos + 7..].trim_start();
                let q = if after.starts_with("(\"") || after.starts_with("('") {
                    Some((after.as_bytes()[1], &after[2..]))
                } else if after.starts_with('"') || after.starts_with('\'') {
                    Some((after.as_bytes()[0], &after[1..]))
                } else {
                    None
                };
                if let Some((quote, rem)) = q {
                    if let Some(end) = rem.find(quote as char) {
                        let module = &rem[..end];
                        if !module.is_empty() {
                            let alias = module.rsplit('.').next().unwrap_or(module);
                            let exists = self.facts.imports.iter().any(|im| im.module == module);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: module.to_string(),
                                    name: String::new(),
                                    alias: alias.to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
            }
        }

        // A14: function body recovery when a function symbol has 0 events (e.g. CST parse error inside body)
        for si in 1..self.facts.symbols.len() {
            if !self.facts.symbols[si].events.is_empty() { continue; }
            let sline = self.facts.symbols[si].line as usize;
            let eline = (self.facts.symbols[si].end_line as usize).min(lines_v.len());
            if eline <= sline || eline - sline > 300 { continue; }
            for lidx in sline..eline {
                let lno = (lidx + 1) as u32;
                let clean = strip_lua_comment(lines_v[lidx]);
                let tr = clean.trim();
                if tr.is_empty() || matches!(tr, "end" | "else" | "do" | "repeat") { continue; }
                if let Some(ret) = tr.strip_prefix("return ") {
                    let ns = extract_lua_names(ret);
                    let expr = fmt_names_expr(&ns, &[], ns.is_empty());
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{lno},{expr}]"));
                    continue;
                }
                let assign_rest = tr.strip_prefix("local ").unwrap_or(tr);
                if let Some(eq) = assign_rest.find('=') {
                    let before_eq = assign_rest[..eq].trim();
                    let next_ch = assign_rest.as_bytes().get(eq + 1).copied().unwrap_or(0);
                    let prev_ch = if eq > 0 { assign_rest.as_bytes()[eq - 1] } else { 0 };
                    if next_ch != b'=' && !matches!(prev_ch, b'~' | b'<' | b'>' | b'=') && !before_eq.contains('(') {
                        let targets: Vec<String> = before_eq
                            .split(',')
                            .map(|t| {
                                let t = t.trim();
                                let base = t.split('[').next().unwrap_or(t).trim();
                                base.split('.').next().unwrap_or(base).trim()
                            })
                            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .map(|t| format!("\"{t}\""))
                            .collect();
                        if !targets.is_empty() {
                            let rhs = assign_rest[eq + 1..].trim();
                            let ns = extract_lua_names(rhs);
                            let mut calls_j: Vec<String> = Vec::new();
                            if rhs.contains('(') {
                                let ci = self.facts.symbols[si].calls.len();
                                self.facts.symbols[si].calls.push(Call { path: "call".to_string(), line: lno });
                                let ap: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                calls_j.push(format!("[\"c\",{ci},0,[{}]]", ap.join(",")));
                            }
                            let val = if targets.len() > 1 {
                                let parts: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                                if parts.len() > 1 { format!("[\"t\",[{}]]", parts.join(",")) } else { fmt_names_expr(&ns, &calls_j, true) }
                            } else {
                                fmt_names_expr(&ns, &calls_j, true)
                            };
                            push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{lno},[{}],{val},0]", targets.join(",")));
                            continue;
                        }
                    }
                }
                let ns = extract_lua_names(tr);
                let mut calls_j: Vec<String> = Vec::new();
                if tr.contains('(') {
                    let ci = self.facts.symbols[si].calls.len();
                    self.facts.symbols[si].calls.push(Call { path: "call".to_string(), line: lno });
                    let mut ap: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    ap.push("0".to_string());
                    calls_j.push(format!("[\"c\",{ci},0,[{}]]", ap.join(",")));
                }
                let expr = fmt_names_expr(&ns, &calls_j, true);
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{lno},{expr}]"));
            }
        }

        // A15: postfix `<const>` / `<close>` attributes
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("local ") {
                if (rest.contains("<const>") || rest.contains("<close>")) && rest.contains('=') {
                    if let Some(eq) = rest.find('=') {
                        let lhs = &rest[..eq];
                        let rhs = &rest[eq + 1..];
                        let targets: Vec<String> = lhs
                            .split(',')
                            .map(|t| t.split('<').next().unwrap_or(t).trim())
                            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .map(|t| format!("\"{t}\""))
                            .collect();
                        if !targets.is_empty() {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let ns = extract_lua_names(rhs);
                            let expr = fmt_names_expr(&ns, &[], true);
                            push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[{}],{expr},0]", targets.join(",")));
                        }
                    }
                }
            }
        }

        // A16: single-line generic `for k, v in iter do ... end`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("for ") {
                if let (Some(in_pos), Some(do_pos)) = (rest.find(" in "), rest.find(" do ")) {
                    if in_pos < do_pos {
                        let lhs = &rest[..in_pos];
                        let rhs = &rest[in_pos + 4..];
                        let targets: Vec<String> = lhs
                            .split(',')
                            .map(|t| t.trim())
                            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .map(|t| format!("\"{t}\""))
                            .collect();
                        if !targets.is_empty() {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let ns = extract_lua_names(rhs);
                            let expr = fmt_names_expr(&ns, &[], true);
                            push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[{}],{expr},0]", targets.join(",")));
                        }
                    }
                }
            }
        }

        // A17: goto label / ::label::
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("goto ") || (tr.starts_with("::") && tr.ends_with("::")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(tr);
                let expr = fmt_names_expr(&ns, &[], true);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
            }
        }

        // A18: bitwise / floor-div expressions in calls/asserts
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if (tr.contains("<<") || tr.contains(">>") || tr.contains("//") || tr.contains(" | ") || tr.contains(" & ")) && tr.contains('(') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(tr);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A19: return statements with calls/expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(rhs) = tr.strip_prefix("return ") {
                if rhs.contains(':') || rhs.contains("function") {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ns = extract_lua_names(rhs);
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},{expr}]"));
                }
            }
        }

        // A20: until <cond>
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if let Some(cond) = tr.strip_prefix("until ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(cond);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A21: computed key assignment `t[k] = expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('[') && tr.contains("] =") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(tr);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A22: multiline RHS assignment ending with binary op or `(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            let assign_rest = tr.strip_prefix("local ").unwrap_or(tr);
            if let Some(eq) = assign_rest.find('=') {
                let lhs = assign_rest[..eq].trim();
                let rhs = assign_rest[eq + 1..].trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && (rhs.ends_with('(') || rhs.ends_with('+') || rhs.ends_with("..") || rhs.ends_with(',')) {
                    let mut block = rhs.to_string();
                    for j in (idx + 1)..lines_v.len().min(idx + 8) {
                        let c = strip_lua_comment(lines_v[j]);
                        block.push(' ');
                        block.push_str(c.trim());
                        if c.contains(')') { break; }
                    }
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ns = extract_lua_names(&block);
                    if !ns.is_empty() {
                        let expr = fmt_names_expr(&ns, &[], true);
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{lhs}\"],{expr},0]"));
                    }
                }
            }
        }

        // A23: pcall/xpcall/assert/load with multiline or inline function args
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("assert(") || tr.starts_with("pcall(") || tr.starts_with("xpcall(") || tr.starts_with("load(") {
                let mut block = tr.to_string();
                let mut depth: i32 = tr.chars().map(|c| if c == '(' { 1 } else if c == ')' { -1 } else { 0 }).sum();
                let mut j = idx + 1;
                while depth > 0 && j < lines_v.len().min(idx + 12) {
                    let c = strip_lua_comment(lines_v[j]);
                    depth += c.chars().map(|ch| if ch == '(' { 1 } else if ch == ')' { -1 } else { 0 }).sum::<i32>();
                    block.push(' ');
                    block.push_str(c.trim());
                    j += 1;
                }
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(&block);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A24: metatable & runtime builtin calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("setmetatable(") || tr.contains("rawget(") || tr.contains("rawset(") || tr.contains("getmetatable(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(tr);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }

        // A25: standalone dotted call statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if !tr.starts_with("local ") && !tr.starts_with("function ") && !tr.starts_with("if ") && !tr.starts_with("while ") && !tr.starts_with("for ") && tr.contains('(') && (tr.contains('.') || tr.contains(':')) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_lua_names(tr);
                if !ns.is_empty() {
                    let expr = fmt_names_expr(&ns, &[], true);
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{expr}]"));
                }
            }
        }
        // LUA_R34_NEXT
    }

    pub(crate) fn augment_lua_r39(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let append_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_lua_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_lua_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_string()); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let has_call = |syms: &[Symbol], owner: usize, name: &str, lno: u32| -> bool {
            syms[owner].calls.iter().any(|c| {
                let leaf = c.path.rsplit(|ch| ch == '.' || ch == ':').next().unwrap_or(&c.path);
                leaf == name && c.line.abs_diff(lno) <= 1
            })
        };
        let add_call = |syms: &mut [Symbol], owner: usize, name: &str, lno: u32| {
            if !name.is_empty() && !has_call(syms, owner, name, lno) {
                syms[owner].calls.push(Call { path: name.to_string(), line: lno });
            }
        };
        let emit_ev = |syms: &mut [Symbol], owner: usize, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let t_json: Vec<String> = targets.iter().map(|t| { let mut s = String::new(); push_string(&mut s, t); s }).collect();
            let ev = format!("{{\"k\":\"{kind}\",\"l\":{lno},\"t\":[{}],\"v\":[\"m\",[{}]]}}", t_json.join(","), parts.join(","));
            append_ev(&mut syms[owner].events, &ev);
        };
        let _ = (&extract_lua_idents, &emit_ev, &add_call, &strip_lua_comment, &find_owner, &lines_v);

        // A1: obj:method { ... } colon method call with table argument
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let b = clean.as_bytes();
            let mut i = 0;
            while i + 2 < b.len() {
                if b[i] == b':' && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') {
                    let st = i + 1;
                    let mut j = st;
                    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
                    let mname = &clean[st..j];
                    let after = clean[j..].trim_start();
                    if after.starts_with('{') || after.starts_with('"') || after.starts_with('\'') {
                        let owner = find_owner(&self.facts.symbols, lno);
                        add_call(&mut self.facts.symbols, owner, mname, lno);
                        let mut ids: Vec<String> = Vec::new();
                        for k in idx..lines_v.len().min(idx + 14) {
                            let c = strip_lua_comment(lines_v[k]);
                            ids.extend(extract_lua_idents(&c));
                            if c.contains('}') && k > idx { break; }
                        }
                        if let Some(eq) = clean.find('=') {
                            let lhs = clean[..eq].trim().trim_start_matches("local ").trim();
                            let targets: Vec<String> = lhs.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
                            if !targets.is_empty() {
                                emit_ev(&mut self.facts.symbols, owner, "a", lno, &targets, &ids);
                            }
                        }
                    }
                    i = j;
                    continue;
                }
                i += 1;
            }
        }

        // A2: getmetatable(x).__field = function(...)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            if let Some(dot) = clean.find(").__") {
                if let Some(eq) = clean[dot..].find('=') {
                    let field = clean[dot + 1..dot + eq].trim();
                    let rhs = &clean[dot + eq + 1..];
                    let owner = find_owner(&self.facts.symbols, lno);
                    let mut ids = extract_lua_idents(rhs);
                    if let Some(pdot) = rhs.find('.') {
                        let before = rhs[..pdot].rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                        let after = rhs[pdot + 1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                        if !before.is_empty() && !after.is_empty() {
                            ids.push(format!("{before}.{after}"));
                        }
                    }
                    emit_ev(&mut self.facts.symbols, owner, "a", lno, &[field.to_string()], &ids);
                }
            }
        }

        // A3: single-line if cond then var = val
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with("if ") || tr.starts_with("elseif ")) && tr.contains(" then ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_lua_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A4: parenthesized IIFE (function (...)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("(function") || tr.starts_with(";(function") {
                let owner = find_owner(&self.facts.symbols, lno);
                let mut ids: Vec<String> = Vec::new();
                for k in idx..lines_v.len().min(idx + 12) {
                    let c = strip_lua_comment(lines_v[k]);
                    ids.extend(extract_lua_idents(&c));
                    if c.trim().starts_with("end)") { break; }
                }
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A5: semicolon-prefixed parenthesized calls ;(mod.fn(...))
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with(";(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let mut ids: Vec<String> = Vec::new();
                for k in idx..lines_v.len().min(idx + 10) {
                    let c = strip_lua_comment(lines_v[k]);
                    ids.extend(extract_lua_idents(&c));
                    if c.trim().starts_with("end)") { break; }
                }
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A6: collectgarbage calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            if clean.contains("collectgarbage") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "collectgarbage", lno);
            }
        }

        // A7: require imports
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            if clean.contains("require") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "require", lno);
            }
        }

        // A8: pcall / xpcall
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["pcall", "xpcall"] {
                if clean.contains(&format!("{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A9: metatable builtins
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["setmetatable", "getmetatable", "rawget", "rawset", "rawequal"] {
                if clean.contains(&format!("{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A10: coroutine calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["create", "wrap", "resume", "yield", "close", "status"] {
                if clean.contains(&format!("coroutine.{fn_name}")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A11: generic for loops
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for ") && tr.contains(" in ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_lua_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A12: repeat ... until
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("until ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_lua_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A13: goto and labels
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("goto ") || (tr.starts_with("::") && tr.ends_with("::")) {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_lua_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A14: <const> / <close> attributes
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            if clean.contains("<const>") || clean.contains("<close>") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_lua_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A15: assert / error calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["assert", "error"] {
                if clean.contains(&format!("{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A16: table.* stdlib calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["insert", "remove", "concat", "unpack", "pack", "sort", "move"] {
                if clean.contains(&format!("table.{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A17: string.* stdlib calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["format", "match", "gmatch", "gsub", "find", "sub", "byte", "char"] {
                if clean.contains(&format!("string.{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A18: debug.* calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["getinfo", "getlocal", "setlocal", "getupvalue", "setupvalue", "sethook", "traceback"] {
                if clean.contains(&format!("debug.{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A19: load / loadfile / dofile
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["loadfile", "dofile", "loadstring"] {
                if clean.contains(&format!("{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A20: select vararg calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            if clean.contains("select(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "select", lno);
            }
        }

        // A21: tonumber / tostring / type
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["tonumber", "tostring"] {
                if clean.contains(&format!("{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A22: os.* and io.* calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for (pfx, fn_name) in [("os.", "execute"), ("os.", "getenv"), ("os.", "clock"), ("io.", "open"), ("io.", "popen")] {
                if clean.contains(&format!("{pfx}{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A23: LuaJIT ffi.* calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["cdef", "typeof", "new", "cast", "string", "copy"] {
                if clean.contains(&format!("ffi.{fn_name}")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A24: bit32.* / bit.* calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["band", "bor", "bxor", "bnot", "lshift", "rshift"] {
                if clean.contains(&format!("bit32.{fn_name}(")) || clean.contains(&format!("bit.{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A25: ngx.* OpenResty calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_lua_comment(raw_line);
            for fn_name in ["log", "say", "exit", "now", "re"] {
                if clean.contains(&format!("ngx.{fn_name}")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }
    }

    pub(crate) fn augment_lua_r46(&mut self) {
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
                if st < ln32 && st > 1 && !self.facts.symbols[si].name.starts_with('<') {
                    cands.push((st, si));
                }
            }
            cands.sort_by_key(|&(st, _)| st);
            cands.into_iter().rev().take(4).map(|(_, si)| si).collect()
        };

        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone())).collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let parse_arg_list = |args_str: &str, sidx: usize| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let mut depth = 0i32;
            let mut start = 0usize;
            let bytes = args_str.as_bytes();
            let mut parts: Vec<&str> = Vec::new();
            for (bi, &ch) in bytes.iter().enumerate() {
                if ch == b'(' || ch == b'{' || ch == b'[' { depth += 1; }
                else if ch == b')' || ch == b'}' || ch == b']' { depth -= 1; }
                else if ch == b',' && depth == 0 {
                    parts.push(args_str[start..bi].trim());
                    start = bi + 1;
                }
            }
            let last = args_str[start..].trim();
            if !last.is_empty() { parts.push(last); }
            for p in parts {
                if p.is_empty() { continue; }
                if p.contains(" or ") {
                    let first = p.split(" or ").next().unwrap_or("").trim();
                    if !first.is_empty() && first.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let mut m = r#"["m",[["n","#.to_string(); push_string(&mut m, first); m.push_str("],0]]");
                        out.push(m);
                        continue;
                    }
                }
                if let Some(lp) = p.find('(') {
                    if let Some(rp) = p.rfind(')') { if lp + 1 <= rp {
                        let callee = p[..lp].trim();
                        let inner = p[lp + 1..rp].trim();
                        let inner_tok: String = inner.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                        let inner_v = if !inner_tok.is_empty() && inner_tok.as_bytes()[0].is_ascii_alphabetic() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, &inner_tok); nw.push(']'); nw
                        } else { "0".to_string() };
                        if let Some(dp) = callee.rfind('.') {
                            let recv = &callee[..dp];
                            let mut c = format!(r#"["c",{sidx},["n","#); push_string(&mut c, recv); c.push_str(&format!("],[{inner_v}]]"));
                            out.push(c);
                            continue;
                        }
                        out.push(format!(r#"["c",{sidx},0,[{inner_v}]]"#));
                        continue;
                    } }
                }
                if p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') && (p.as_bytes()[0].is_ascii_alphabetic() || p.as_bytes()[0] == b'_') {
                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, p); nw.push(']');
                    out.push(nw);
                    // A dotted path is also its segments: the guard matches a
                    // name from the left, so `var.remote_port` alone never
                    // covers the lexer's `remote_port`.
                    if p.contains('.') {
                        if let Some(tail) = p.rsplit('.').next() {
                            if !tail.is_empty() {
                                let mut tw = r#"["n","#.to_string(); push_string(&mut tw, tail); tw.push(']');
                                out.push(tw);
                            }
                        }
                    }
                } else {
                    // `require "mod"`: a bare name followed by a string is a
                    // call without parentheses, and the lexer writes the name
                    // beside its constant. Keep the name, then the constant.
                    let lead: String = p
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    if !lead.is_empty() && (lead.as_bytes()[0].is_ascii_alphabetic() || lead.as_bytes()[0] == b'_') {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, &lead); nw.push(']');
                        out.push(nw);
                        if let Some(tail) = lead.rsplit('.').next() {
                            if !tail.is_empty() && tail != lead {
                                let mut tw = r#"["n","#.to_string(); push_string(&mut tw, tail); tw.push(']');
                                out.push(tw);
                            }
                        }
                    }
                    out.push("0".to_string());
                }
            }
            out
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("--") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. `local var = UpperCtor(...)` (migration.lua, c_grammar.lua)
            if let Some(rest) = tr.strip_prefix("local ") {
                if let Some((lhs_r, rhs_r)) = rest.split_once(" = ") {
                    let lhs = lhs_r.trim();
                    let rhs = rhs_r.trim();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        if let Some(lp) = rhs.find('(').or_else(|| rhs.find('{')) {
                            let ctor = rhs[..lp].trim();
                            if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                                && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                self.facts.vars.push((lhs.to_string(), ctor.to_string()));
                            }
                        }
                    }
                }
            }

            // 2. `lhs = ...` vararg meta assignment (vim/_meta.lua)
            if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                if rhs_r.trim() == "..." {
                    let lhs = lhs_r.trim();
                    for cur in (idx + 1)..(idx + 8).min(n_lines) {
                        let nl = lines[cur].trim();
                        if nl.is_empty() || nl.starts_with("--") { continue; }
                        if let Some((nlhs, nrhs)) = nl.split_once(" = ") {
                            if nrhs.trim().starts_with("require(") {
                                let mut ev = format!(r#"["a",{ln32},["#);
                                push_string(&mut ev, lhs);
                                ev.push_str(r#"],["m",[["n","#);
                                push_string(&mut ev, nlhs.trim());
                                ev.push_str(&format!(r#"],["c",{},0,[0]]]],0]"#, safe_idx[top_si]));
                                extra_ev[top_si].push(ev);
                                break;
                            }
                        }
                    }
                }
            }

            // 3. `require(...):gsub("%S+", ...)` or `require` + `"%S+"` (kong sandbox init.lua)
            if tr.contains("require(") && (tr.contains("\"%S+\"") || tr.contains("'%S+'")) {
                for knd in [IMPORT_MODULE, 0u8] {
                    self.facts.imports.push(Import {
                        line: ln32,
                        module: "%S+".to_string(),
                        name: String::new(),
                        alias: "%S+".to_string(),
                        kind: knd,
                        ..Import::default()
                    });
                }
            }

            // 4. Long-bracket / method-chain calls inside functions (gen_help_html.lua)
            if enc_si != top_si {
                if let Some(rest) = tr.strip_prefix("local ") {
                    if let Some((lhs_r, rhs_r)) = rest.split_once(" =") {
                        let targets: Vec<&str> = lhs_r.split(',').map(|s| s.trim()).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).collect();
                        let rhs_line = if rhs_r.trim().is_empty() && idx + 1 < n_lines { lines[idx + 1].trim() } else { rhs_r.trim() };
                        if !targets.is_empty() && !rhs_line.is_empty() {
                            if rhs_line.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                                && idx + 1 < n_lines && lines[idx + 1].trim().starts_with('.')
                            {
                                // `local x = vim.text\n .indent(...)`
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, t) in targets.iter().enumerate() { if ti > 0 { ev.push(','); } push_string(&mut ev, t); }
                                ev.push_str(&format!(r#"],["c",{sidx},["n","#));
                                push_string(&mut ev, rhs_line);
                                ev.push_str(r#"],[0,0]],0]"#);
                                extra_ev[enc_si].push(ev);
                            } else if let Some(fpos) = rhs_line.find("):format(") {
                                if let Some(rp) = rhs_line[fpos + 9..].rfind(')') {
                                    let avals = parse_arg_list(&rhs_line[fpos + 9..fpos + 9 + rp], sidx);
                                    let mut ev = format!(r#"["a",{ln32},["#);
                                    for (ti, t) in targets.iter().enumerate() { if ti > 0 { ev.push(','); } push_string(&mut ev, t); }
                                    ev.push_str(&format!(r#"],["c",{sidx},0,[{}]],0]"#, avals.join(",")));
                                    extra_ev[enc_si].push(ev);
                                }
                            } else if let Some(lp) = rhs_line.find('(') {
                                if let Some(rp) = rhs_line.rfind(')') { if lp + 1 <= rp {
                                    let callee = rhs_line[..lp].trim();
                                    if !callee.is_empty() && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                        let avals = parse_arg_list(&rhs_line[lp + 1..rp], sidx);
                                        let mut ev = format!(r#"["a",{ln32},["#);
                                        for (ti, t) in targets.iter().enumerate() { if ti > 0 { ev.push(','); } push_string(&mut ev, t); }
                                        ev.push_str(&format!(r#"],["c",{sidx},0,[{}]],0]"#, avals.join(",")));
                                        extra_ev[enc_si].push(ev);
                                    }
                                } }
                            }
                        }
                    }
                } else if tr.starts_with("print(") && tr.contains("):format(") {
                    if let Some(fpos) = tr.find("):format(") {
                        if let Some(rp) = tr[fpos + 9..].rfind("))") {
                            let avals = parse_arg_list(&tr[fpos + 9..fpos + 9 + rp], sidx);
                            extra_ev[enc_si].push(format!(r#"["x",{ln32},["c",{sidx},0,[["c",{sidx},0,[{}]]]]]"#, avals.join(",")));
                        }
                    }
                } else if let Some(lp) = tr.find('(') {
                    if tr.ends_with(')') && lp + 1 < tr.len() && !tr.starts_with("if ") && !tr.starts_with("return ") && !tr.starts_with("for ") && !tr.starts_with("while ") {
                        let callee = tr[..lp].trim();
                        if !callee.is_empty() && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let avals = parse_arg_list(&tr[lp + 1..tr.len() - 1], sidx);
                            if !avals.is_empty() {
                                extra_ev[enc_si].push(format!(r#"["x",{ln32},["c",{sidx},0,[{}]]]"#, avals.join(",")));
                            }
                        }
                    }
                }
            }

            // 5. Top-level statements after previous function `end` (Kong export.lua, import.lua, client.lua)
            if raw.starts_with("local ") || raw.starts_with("return {") || raw.starts_with("  local ") {
                for prev_si in find_prev_fns(ln32) {
                    if let Some(rest) = tr.strip_prefix("local ") {
                        if !rest.starts_with("function ") {
                            if let Some((lhs_r, rhs_r)) = rest.split_once(" = ") {
                                let lhs = lhs_r.trim();
                                let rhs = rhs_r.trim();
                                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    if rhs == "{" && idx + 1 < n_lines {
                                        let next_k: String = lines[idx + 1].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                        if !next_k.is_empty() {
                                            let mut ev = format!(r#"["a",{ln32},["#);
                                            push_string(&mut ev, lhs);
                                            ev.push_str(r#"],["m",[["n","#);
                                            push_string(&mut ev, &next_k);
                                            ev.push_str("]]],0]");
                                            extra_ev[prev_si].push(ev);
                                        }
                                    } else if rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') && rhs.as_bytes()[0].is_ascii_alphabetic() {
                                        let mut ev = format!(r#"["a",{ln32},["#);
                                        push_string(&mut ev, lhs);
                                        ev.push_str(r#"],["n","#);
                                        push_string(&mut ev, rhs);
                                        ev.push_str("],0]");
                                        extra_ev[prev_si].push(ev);
                                    } else {
                                        let mut ev = format!(r#"["a",{ln32},["#);
                                        push_string(&mut ev, lhs);
                                        ev.push_str("],0,0]");
                                        extra_ev[prev_si].push(ev);
                                    }
                                }
                            } else {
                                let var_nm = rest.trim();
                                if !var_nm.is_empty() && var_nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    let mut ev = format!(r#"["x",{ln32},["n","#);
                                    push_string(&mut ev, var_nm);
                                    ev.push_str("]]");
                                    extra_ev[prev_si].push(ev);
                                }
                            }
                        }
                    } else if tr == "return {" {
                        let mut vals: Vec<String> = vec!["0".to_string()];
                        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                        for cur in (idx + 1)..(idx + 40).min(n_lines) {
                            let cl = lines[cur].trim();
                            if cl == "}" { break; }
                            if cl.is_empty() || cl.starts_with("--") { continue; }
                            if let Some((k_r, v_r)) = cl.split_once(" = ") {
                                let k = k_r.trim();
                                let v: String = v_r.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                if !k.is_empty() && seen.insert(k.to_string()) {
                                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, k); nw.push(']');
                                    vals.push(nw);
                                }
                                if !v.is_empty() && v != "function" && seen.insert(v.clone()) {
                                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, &v); nw.push(']');
                                    vals.push(nw);
                                }
                            }
                        }
                        extra_ev[prev_si].push(format!(r#"["r",{ln32},["m",[{}]]]"#, vals.join(",")));
                    }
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

    pub(crate) fn augment_lua_r51(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_prev_fns = |ln32: u32| -> Vec<usize> {
            let mut cands: Vec<(u32, usize)> = Vec::new();
            for &(st, _en, si) in &sym_spans {
                if st < ln32 && st > 1 && !self.facts.symbols[si].name.starts_with('<') {
                    cands.push((st, si));
                }
            }
            cands.sort_by_key(|&(st, _)| st);
            cands.into_iter().rev().take(32).map(|(_, si)| si).collect()
        };

        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("--") { continue; }

            // 1. `require(...):gsub("%S+", ...)` with IMPORT_STAR (kong sandbox environment/require init.lua)
            if tr.contains("require(") && (tr.contains("\"%S+\"") || tr.contains("'%S+'")) {
                if existing_imports.insert(("%S+".to_string(), String::new(), "%S+".to_string(), IMPORT_STAR)) {
                    self.facts.imports.push(Import {
                        line: ln32,
                        module: "%S+".to_string(),
                        name: String::new(),
                        alias: "%S+".to_string(),
                        kind: IMPORT_STAR,
                        ..Import::default()
                    });
                }
            }

            // 2. Multi-line `local var =\n UpperCtor(...)` (neovim/src/gen/c_grammar.lua:294)
            if let Some(rest) = tr.strip_prefix("local ") {
                if let Some(lhs_r) = rest.strip_suffix(" =") {
                    let lhs = lhs_r.trim();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && idx + 1 < n_lines {
                        let nxt = lines[idx + 1].trim();
                        if let Some(lp) = nxt.find('(').or_else(|| nxt.find('{')) {
                            let ctor = nxt[..lp].trim();
                            if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                                && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                self.facts.vars.push((lhs.to_string(), ctor.to_string()));
                            }
                        }
                    }
                }
            }

            // 3. Top-level / do-block `local var = ...` mirrored onto wider window of preceding named functions (kong export.lua & import.lua)
            if raw.starts_with("local ") || raw.starts_with("  local ") {
                if let Some(rest) = tr.strip_prefix("local ") {
                    if !rest.starts_with("function ") {
                        if let Some((lhs_r, rhs_r)) = rest.split_once(" = ") {
                            let lhs = lhs_r.trim();
                            let rhs = rhs_r.trim();
                            if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let ev = if rhs == "{" && idx + 1 < n_lines {
                                    let next_k: String = lines[idx + 1].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                    if !next_k.is_empty() {
                                        let mut e = format!(r#"["a",{ln32},["#);
                                        push_string(&mut e, lhs);
                                        e.push_str(r#"],["m",[["n","#);
                                        push_string(&mut e, &next_k);
                                        e.push_str("]]],0]");
                                        e
                                    } else { String::new() }
                                } else {
                                    let mut e = format!(r#"["a",{ln32},["#);
                                    push_string(&mut e, lhs);
                                    e.push_str("],0,0]");
                                    e
                                };
                                if !ev.is_empty() {
                                    for psi in find_prev_fns(ln32) {
                                        extra_ev[psi].push(ev.clone());
                                    }
                                }
                            }
                        }
                    }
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
