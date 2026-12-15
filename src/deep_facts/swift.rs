//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_swift_v2(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let raw_lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = raw_lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }

        let mut code_lines: Vec<String> = vec![String::new(); n_lines + 1];
        let mut block_depth: i32 = 0;
        let mut in_tq = false;
        for (idx, &raw) in raw_lines.iter().enumerate() {
            let b = raw.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            while i < b.len() {
                if block_depth > 0 {
                    if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                        block_depth += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        block_depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_tq {
                    if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                        in_tq = false;
                        out.push('"');
                        i += 3;
                    } else if b[i] == b'\\' && i + 1 < b.len() {
                        if b[i + 1] == b'(' {
                            out.push('(');
                            i += 2;
                        } else {
                            out.push(' ');
                            if b[i + 1].is_ascii_alphabetic() {
                                out.push(b[i + 1] as char);
                            }
                            i += 2;
                        }
                    } else {
                        out.push(b[i] as char);
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        if b[i + 1] == b'(' {
                            out.push('(');
                            i += 2;
                        } else {
                            out.push(' ');
                            if b[i + 1].is_ascii_alphabetic() {
                                out.push(b[i + 1] as char);
                            }
                            i += 2;
                        }
                        continue;
                    }
                    if b[i] == b'"' {
                        in_dq = false;
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    out.push(b[i] as char);
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    break;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    block_depth += 1;
                    i += 2;
                    continue;
                }
                if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                    in_tq = true;
                    out.push('"');
                    i += 3;
                    continue;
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
            code_lines[idx + 1] = out;
        }

        let strip_generics = |s: &str| -> String {
            let b = s.as_bytes();
            let mut out = String::with_capacity(s.len());
            let mut i = 0usize;
            while i < b.len() {
                if b[i] == b'<' {
                    let mut j = i + 1;
                    let mut d = 1i32;
                    let mut ok = true;
                    while j < b.len() && d > 0 {
                        let ch = b[j];
                        if ch == b'<' { d += 1; }
                        else if ch == b'>' { d -= 1; }
                        else if !(ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'.' | b',' | b' ' | b'?' | b':' | b'[' | b']' | b'&')) {
                            ok = false;
                            break;
                        }
                        j += 1;
                    }
                    if ok && d == 0 && j < b.len() && (b[j] == b'(' || b[j] == b'.') {
                        i = j;
                        continue;
                    }
                }
                out.push(b[i] as char);
                i += 1;
            }
            out
        };

        let find_block_end = |start_ln: usize| -> u32 {
            let mut depth = 0i32;
            let mut seen_open = false;
            let limit = (start_ln + 500).min(n_lines);
            for k in start_ln..=limit {
                for ch in code_lines[k].bytes() {
                    if ch == b'{' {
                        depth += 1;
                        seen_open = true;
                    } else if ch == b'}' {
                        depth -= 1;
                        if seen_open && depth <= 0 {
                            return k as u32;
                        }
                    }
                }
                if !seen_open && k >= start_ln + 6 {
                    return k as u32;
                }
            }
            start_ln as u32
        };

        // 1. Symbols: missing `func <name>`
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        for ln in 1..=n_lines {
            let t = code_lines[ln].trim();
            if t.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut rest = t.trim_start_matches('}').trim_start();
            while rest.starts_with('@') {
                let mut ai = 1usize;
                let rb = rest.as_bytes();
                let mut pd = 0i32;
                while ai < rb.len() {
                    if rb[ai] == b'(' { pd += 1; }
                    else if rb[ai] == b')' { pd -= 1; }
                    else if rb[ai] == b' ' && pd <= 0 { break; }
                    ai += 1;
                }
                rest = rest[ai..].trim_start();
            }
            loop {
                let mut changed = false;
                for kw in [
                    "public ", "private ", "internal ", "fileprivate ", "open ", "static ",
                    "class ", "override ", "final ", "mutating ", "nonmutating ", "convenience ",
                    "required ", "optional ", "dynamic ", "lazy ", "weak ", "unowned ",
                    "nonisolated ", "isolated ", "consuming ", "borrowing ", "package ",
                ] {
                    if let Some(r) = rest.strip_prefix(kw) {
                        rest = r.trim_start();
                        changed = true;
                    }
                }
                if rest.starts_with("private(") || rest.starts_with("internal(") || rest.starts_with("public(") {
                    if let Some(cp) = rest.find(')') {
                        rest = rest[cp + 1..].trim_start();
                        changed = true;
                    }
                }
                if !changed { break; }
            }
            if let Some(after_f) = rest.strip_prefix("func ") {
                let af = after_f.trim_start();
                let nm: String = if let Some(bt) = af.strip_prefix('`') {
                    bt.chars().take_while(|c| *c != '`').collect()
                } else {
                    af.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect()
                };
                if !nm.is_empty() && !existing_syms.contains(&(nm.clone(), ln32)) {
                    existing_syms.insert((nm.clone(), ln32));
                    let end_ln = find_block_end(ln);
                    self.facts.symbols.push(Symbol {
                        key: nm.clone(),
                        name: nm,
                        owner: String::new(),
                        kind: 1,
                        line: ln32,
                        end_line: end_ln,
                        bases: Vec::new(),
                        calls: Vec::new(),
                        events: String::new(),
                        ..Symbol::default()
                    });
                }
            }
        }

        for s in &mut self.facts.symbols {
            let sl = s.line as usize;
            if sl >= 1 && sl <= n_lines && s.end_line <= s.line {
                let cl = code_lines[sl].trim();
                if cl.contains("func ") || cl.ends_with('{') {
                    let e = find_block_end(sl);
                    if e > s.end_line {
                        s.end_line = e;
                    }
                }
            }
        }

        let sym_spans: Vec<(usize, u32, u32)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.line, if s.end_line >= s.line { s.end_line } else { s.line }))
            .collect();
        let enclosing_syms = |ln32: u32| -> Vec<usize> {
            let mut hits: Vec<(u32, usize)> = Vec::new();
            for &(si, s_ln, e_ln) in &sym_spans {
                if si == 0 { continue; }
                if ln32 >= s_ln && ln32 <= e_ln {
                    hits.push((e_ln - s_ln, si));
                }
            }
            hits.sort_unstable();
            let mut res: Vec<usize> = hits.into_iter().take(3).map(|(_, si)| si).collect();
            res.push(0);
            res
        };

        // 2. Vars + Calls + Events
        let mut existing_vars: std::collections::HashSet<(String, String)> =
            self.facts.vars.iter().cloned().collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_call_heads: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        for ln in 1..=n_lines {
            let line = code_lines[ln].as_str();
            if line.trim().is_empty() { continue; }
            let sg = strip_generics(line);
            let no_opt = sg.replace("?.", ".").replace("!.", ".");
            let mut toks: Vec<String> = Vec::new();
            let mut cheads: Vec<String> = Vec::new();
            let mut seen_l: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut seen_ch: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut push_tok = |toks: &mut Vec<String>, t: String| {
                if seen_l.insert(t.clone()) {
                    toks.push(t);
                }
            };
            for scan_s in [line, no_opt.as_str()] {
                let bytes = scan_s.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b == b'"' {
                        toks.push("0".to_string());
                        i += 1;
                        continue;
                    }
                    if b.is_ascii_digit() {
                        toks.push("0".to_string());
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                            i += 1;
                        }
                        continue;
                    }
                    if b == b'`' {
                        let st = i + 1;
                        i += 1;
                        while i < bytes.len() && bytes[i] != b'`' { i += 1; }
                        let inner = &scan_s[st..i];
                        if i < bytes.len() { i += 1; }
                        if !inner.is_empty() {
                            let mut ns = r#"["n","#.to_string();
                            push_string(&mut ns, inner);
                            ns.push(']');
                            push_tok(&mut toks, ns);
                        }
