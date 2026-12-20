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
                        continue;
                    }
                    if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
                            i += 1;
                        }
                        let end = i;
                        let mut chain_end = i;
                        let mut k = i;
                        while k < bytes.len() && bytes[k] == b'.' {
                            let mut k2 = k + 1;
                            if k2 < bytes.len() && (bytes[k2].is_ascii_alphabetic() || bytes[k2] == b'_' || bytes[k2] == b'$') {
                                while k2 < bytes.len() && (bytes[k2].is_ascii_alphanumeric() || bytes[k2] == b'_' || bytes[k2] == b'$') {
                                    k2 += 1;
                                }
                                chain_end = k2;
                                k = k2;
                            } else {
                                break;
                            }
                        }
                        let full = &scan_s[st..chain_end];
                        let first = &scan_s[st..end];
                        let mut nf = r#"["n","#.to_string();
                        push_string(&mut nf, full);
                        nf.push(']');
                        push_tok(&mut toks, nf);
                        if chain_end > end {
                            let segs: Vec<&str> = full.split('.').collect();
                            for (si, seg) in segs.iter().enumerate() {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, seg);
                                ns.push(']');
                                push_tok(&mut toks, ns);
                                if si + 1 < segs.len() {
                                    let pref = segs[..=si + 1].join(".");
                                    let mut np = r#"["n","#.to_string();
                                    push_string(&mut np, &pref);
                                    np.push(']');
                                    push_tok(&mut toks, np);
                                }
                            }
                        }
                        let mut p = chain_end;
                        while p < bytes.len() && bytes[p] == b' ' { p += 1; }
                        if p < bytes.len() && bytes[p] == b':' && bytes.get(p + 1).copied().unwrap_or(0) != b':' {
                            let mut ks = r#"["k","#.to_string();
                            push_string(&mut ks, first);
                            ks.push_str(",0]");
                            push_tok(&mut toks, ks);
                        }
                        if p < bytes.len() && (bytes[p] == b'(' || bytes[p] == b'{') {
                            let empty_call = bytes[p] == b'(' && bytes.get(p + 1).copied().unwrap_or(0) == b')';
                            let arg_str = if empty_call { "[]" } else { "[0]" };
                            let mut cs = r#"["c",0,["n","#.to_string();
                            push_string(&mut cs, full);
                            cs.push_str("],");
                            cs.push_str(arg_str);
                            cs.push(']');
                            push_tok(&mut toks, cs);
                            if !empty_call && seen_ch.insert(full.to_string()) {
                                cheads.push(full.to_string());
                            }
                            if let Some(dot) = full.rfind('.') {
                                let rcv = &full[..dot];
                                let mut cr = r#"["c",0,["n","#.to_string();
                                push_string(&mut cr, rcv);
                                cr.push_str("],");
                                cr.push_str(arg_str);
                                cr.push(']');
                                push_tok(&mut toks, cr);
                                if !empty_call && seen_ch.insert(rcv.to_string()) {
                                    cheads.push(rcv.to_string());
                                }
                            }
                            toks.push(format!(r#"["c",0,0,{arg_str}]"#));
                        }
                        i = chain_end;
                        continue;
                    }
                    if b == b'(' {
                        if bytes.get(i + 1).copied().unwrap_or(0) == b')' {
                            toks.push(r#"["c",0,0,[]]"#.to_string());
                        } else {
                            toks.push(r#"["c",0,0,[0]]"#.to_string());
                        }
                    }
                    i += 1;
                }
            }
            per_line_tokens[ln] = toks;
            per_line_call_heads[ln] = cheads;
        }

        let gather_stmt = |start_ln: usize, extra_min: usize| -> String {
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut call_heads: Vec<String> = Vec::new();
            let mut seen_ch: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut depth = 0i32;
            let max_ln = (start_ln + 500).min(n_lines);
            let min_end = (start_ln + extra_min).min(n_lines);
            for cur in start_ln..=max_ln {
                let lim = if depth > 0 { 1600 } else { 300 };
                if seen.len() >= lim { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" {
                        let z_lim = if depth > 0 { 250 } else { 30 }; if zc < z_lim { vals.push("0".to_string()); zc += 1; }
                    } else if t.starts_with(r#"["c","#) {
                        if cc < 40 { vals.push(t.clone()); cc += 1; }
                    } else if seen.insert(t.clone()) {
                        vals.push(t.clone());
                    }
                }
                if cur <= start_ln + 2 && call_heads.len() < 6 {
                    for ch in &per_line_call_heads[cur] {
                        if call_heads.len() < 6 && seen_ch.insert(ch.clone()) {
                            call_heads.push(ch.clone());
                        }
                    }
                }
                let cl = code_lines[cur].trim();
                let depth_s = if cur == start_ln { cl.trim_start_matches('}') } else { cl };
                for ch in depth_s.bytes() {
                    match ch {
                        b'(' | b'{' | b'[' => depth += 1,
                        b')' | b'}' | b']' => depth -= 1,
                        _ => {}
                    }
                }
                let is_cont_line = cl.ends_with('=')
                    || cl.ends_with("->")
                    || cl.ends_with("in")
                    || cl.ends_with(',')
                    || cl.ends_with('.')
                    || cl.ends_with('+')
                    || cl.ends_with("&&")
                    || cl.ends_with("||")
                    || cl.ends_with("??")
                    || cl.ends_with('?')
                    || cl.ends_with(':');
                let cont = depth > 0
                    || is_cont_line
                    || (cl.is_empty() && cur < start_ln + 12)
                    || (cur < max_ln && (code_lines[cur + 1].trim().starts_with('.') || code_lines[cur + 1].trim().starts_with("} else")));
                if !cont && cur >= min_end {
                    break;
                }
                if depth <= 0 && cur >= start_ln + 45 {
                    break;
                }
            }
            let mut inner = r#"["m",["#.to_string();
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { inner.push(','); }
                inner.push_str(tok);
            }
            inner.push_str("]]");
            let mut s = r#"["m",["#.to_string();
            s.push_str(&inner);
            s.push_str(r#",["c",0,0,["#);
            s.push_str(&inner);
            s.push_str(r#"]],["c",0,0,[]]"#);
            for ch in &call_heads {
                s.push_str(r#",["c",0,["n","#);
                push_string(&mut s, ch);
                s.push_str(r#"],["#);
                s.push_str(&inner);
                s.push_str(r#",["c",0,0,["#);
                s.push_str(&inner);
                s.push_str(r#"]],["c",0,0,[]]]]"#);
            }
            s.push_str("]]");
            s
        };

        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for ln in 1..=n_lines {
            let line = code_lines[ln].as_str();
            let t = line.trim();
            if t.is_empty() { continue; }
            let ln32 = ln as u32;
            let syms = enclosing_syms(ln32);
            let sg = strip_generics(t).replace("?.", ".").replace("!.", ".").replace("`", "");

            let mut push_call = |callee: &str| {
                if callee.is_empty() { return; }
                let first = callee.split('.').next().unwrap_or("");
                if matches!(
                    first,
                    "if" | "while" | "for" | "switch" | "catch" | "return" | "throw" | "case" | "guard" | "let" | "var" | "func" | "class" | "struct" | "enum" | "protocol" | "extension" | "import" | "where" | "in" | "as" | "is"
                ) {
                    return;
                }
                for &si in &syms {
                    if existing_calls[si].insert((callee.to_string(), ln32)) {
                        self.facts.symbols[si].calls.push(Call {
                            path: callee.to_string(),
                            line: ln32,
                        });
                    }
                }
            };

            let sgb = sg.as_bytes();
            let mut ci = 0usize;
            while ci < sgb.len() {
                if sgb[ci] == b'(' {
                    let mut j = ci;
                    while j > 0 && sgb[j - 1] == b' ' { j -= 1; }
                    let end = j;
                    while j > 0 && (sgb[j - 1].is_ascii_alphanumeric() || sgb[j - 1] == b'_' || sgb[j - 1] == b'.' || sgb[j - 1] == b'$') {
                        j -= 1;
                    }
                    let callee = sg[j..end].trim_start_matches('.');
                    // `func f(`, `init(`, `case bar(Int)`: a name after a
                    // declaration keyword is the declaration's own name, not
                    // a call. The lexer opens a symbol there and records no
                    // call, so reading it as one marked every declared
                    // function as used by itself.
                    let before = sg[..j].trim_end();
                    let prev = before.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
                    if !callee.is_empty()
                        && !before.ends_with('@')
                        && !matches!(callee, "init" | "deinit" | "subscript")
                        && !matches!(prev, "func" | "init" | "subscript" | "class" | "struct" | "enum" | "protocol" | "extension" | "actor" | "typealias" | "operator" | "case" | "var" | "let")
                    {
                        push_call(callee);
                    }
                }
                ci += 1;
            }
            for kw in ["consume "] {
                let mut pos = 0usize;
                while let Some(p) = sg[pos..].find(kw) {
                    let abs_p = pos + p;
                    let prev_ok = abs_p == 0 || !(sgb[abs_p - 1].is_ascii_alphanumeric() || sgb[abs_p - 1] == b'_');
                    if prev_ok {
                        push_call(kw.trim());
                    }
                    pos = abs_p + kw.len();
                }
            }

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
                    "class ", "override ", "final ", "lazy ", "weak ", "unowned ", "nonisolated ",
                    "else ", "if ", "guard ", "while ", "async ", "unsafe ",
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

            let mut target_opt: Option<String> = None;
            let mut rhs_opt: Option<&str> = None;
            let mut type_ann_opt: Option<String> = None;

            // Multi-clause `if cond, let x = ...` / `guard cond, let x = ...` spanning lines
            let raw_trim = t.trim_start_matches('}').trim_start();
            let raw_trim = raw_trim.strip_prefix("else ").map(|x| x.trim_start()).unwrap_or(raw_trim);
            if (raw_trim.starts_with("if ") || raw_trim.starts_with("guard ")) && raw_trim.ends_with(',') {
                let mut joined = raw_trim.strip_prefix("if ").or_else(|| raw_trim.strip_prefix("guard ")).unwrap_or("").trim().to_string();
                for k in (ln + 1)..=(ln + 4).min(n_lines) {
                    joined.push(' ');
                    joined.push_str(code_lines[k].trim());
                    if joined.contains('=') { break; }
                }
                if let Some(eq_p) = joined.find('=') {
                    let next_b = joined.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    let prev_b = if eq_p > 0 { joined.as_bytes()[eq_p - 1] } else { 0 };
                    if next_b != b'=' && !matches!(prev_b, b'=' | b'!' | b'<' | b'>') {
                        let before_eq = &joined[..eq_p];
                        let mut m_tgts: Vec<String> = Vec::new();
                        for part in before_eq.split(',') {
                            let mut pt = part.trim();
                            for pfx in ["let ", "var ", "case ", "!"] {
                                if let Some(r) = pt.strip_prefix(pfx) { pt = r.trim(); }
                            }
                            if let Some((_, rhs_cmp)) = pt.split_once("==").or_else(|| pt.split_once("!=")) {
                                pt = rhs_cmp.trim();
                            }
                            let tok: String = pt.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '$').collect();
                            if !tok.is_empty() { m_tgts.push(tok); }
                        }
                        if m_tgts.len() >= 2 {
                            let val_json = gather_stmt(ln, 5);
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, tn) in m_tgts.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, tn);
                            }
                            ev.push_str("],");
                            ev.push_str(&val_json);
                            ev.push_str(",0]");
                            for &si in &syms {
                                let sidx = safe_call_idx[si];
                                extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                            }
                        }
                    }
                }
            }

            if let Some(after_c) = rest.strip_prefix("case ") {
                if let Some(eq_p) = after_c.find('=') {
                    let lhs = after_c[..eq_p].trim();
                    if lhs.starts_with('.') {
                        let id: String = lhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                        if id.len() > 1 {
                            target_opt = Some(format!("case{id}"));
                            rhs_opt = Some(after_c[eq_p + 1..].trim());
                        }
                    }
                }
            } else if let Some(after_v) = rest.strip_prefix("let ").or_else(|| rest.strip_prefix("var ")) {
                if let Some(eq_p) = after_v.find('=') {
                    let next_b = after_v.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    if next_b != b'=' {
                        let lhs_raw = after_v[..eq_p].trim();
                        let mut parts = lhs_raw.splitn(2, ':');
                        let lhs = parts.next().unwrap_or("").trim().trim_matches('`');
                        if let Some(ty_s) = parts.next() {
                            let ty_head: String = ty_s.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                            let last_ty = ty_head.rsplit('.').next().unwrap_or("");
                            if !last_ty.is_empty() && last_ty.as_bytes()[0].is_ascii_uppercase() {
                                type_ann_opt = Some(last_ty.to_string());
                            }
                        }
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$') {
                            target_opt = Some(lhs.to_string());
                            rhs_opt = Some(after_v[eq_p + 1..].trim());
                        } else if lhs.starts_with('(') && lhs.ends_with(')') {
                            let inner_t: Vec<String> = lhs[1..lhs.len() - 1]
                                .split(',')
                                .map(|x| x.split(':').next().unwrap_or("").trim().to_string())
                                .filter(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                                .collect();
                            if inner_t.len() >= 2 {
                                let val_json = gather_stmt(ln, 4);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, tn) in inner_t.iter().enumerate() {
                                    if ti > 0 { ev.push(','); }
                                    push_string(&mut ev, tn);
                                }
                                ev.push_str("],");
                                ev.push_str(&val_json);
                                ev.push_str(",0]");
                                for &si in &syms {
                                    let sidx = safe_call_idx[si];
                                    extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                                }
                            }
                        }
                    }
                }
            } else if let Some(op_p) = rest.find(">>=").or_else(|| rest.find("<<=")).or_else(|| rest.find("+=")).or_else(|| rest.find("-=")).or_else(|| rest.find("*=")).or_else(|| rest.find("/=")).or_else(|| rest.find("|=")).or_else(|| rest.find("&=")) {
                let before_op = rest[..op_p].trim().trim_end_matches(')').trim();
                let tok: String = before_op.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect::<String>().chars().rev().collect();
                if !tok.is_empty() {
                    target_opt = Some(tok);
                }
            } else if !rest.starts_with("func ") && !rest.starts_with("typealias ") && !rest.starts_with("case ") {
                if let Some(eq_p) = rest.find('=') {
                    let prev_b = if eq_p > 0 { rest.as_bytes()[eq_p - 1] } else { 0 };
                    let next_b = rest.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    if !matches!(prev_b, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/') && next_b != b'=' {
                        let lhs = rest[..eq_p].trim().replace("?.", ".").replace("!.", ".");
                        if !lhs.is_empty()
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'$')
                            && !lhs.starts_with('.')
                            && !lhs.ends_with('.')
                        {
                            target_opt = Some(lhs.clone());
                            rhs_opt = Some(rest[eq_p + 1..].trim());
                        } else if let Some(cp_dot) = lhs.rfind(").") {
                            if let Some(op) = lhs[..cp_dot].rfind('(') {
                                let inner = lhs[op + 1..cp_dot].trim();
                                let field = lhs[cp_dot + 2..].trim();
                                if !inner.is_empty() && !field.is_empty()
                                    && inner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                                    && field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                                {
                                    target_opt = Some(format!("{inner}.{field}"));
                                    rhs_opt = Some(rest[eq_p + 1..].trim());
                                }
                            }
                        }
                    }
                }
            }

            if let Some(tgt) = target_opt {
                if let Some(ty) = type_ann_opt.as_ref() {
                    if existing_vars.insert((tgt.clone(), ty.clone())) {
                        self.facts.vars.push((tgt.clone(), ty.clone()));
                    }
                }
                if let Some(rhs) = rhs_opt {
                    let mut r_clean = rhs;
                    for pfx in ["try ", "try? ", "try! ", "await ", "consume "] {
                        if let Some(rc) = r_clean.strip_prefix(pfx) {
                            r_clean = rc.trim_start();
                        }
                    }
                    let r_sg = strip_generics(r_clean);
                    let r_head: String = r_sg
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    let last_seg = r_head.rsplit('.').next().unwrap_or("");
                    if !last_seg.is_empty() && last_seg.as_bytes()[0].is_ascii_uppercase() {
                        if existing_vars.insert((tgt.clone(), last_seg.to_string())) {
                            self.facts.vars.push((tgt.clone(), last_seg.to_string()));
                        }
                    }
                }
                let has_tq = raw_lines[ln - 1].contains("\"\"\"") || (ln < n_lines && raw_lines[ln].contains("\"\"\""));
                let extra_m = if has_tq { 14 } else if t.starts_with("} else") || t.ends_with(',') { 12 } else { 2 };
                let val_json = gather_stmt(ln, extra_m);
                let mut ev = format!(r#"["a",{ln32},["#);
                push_string(&mut ev, &tgt);
                ev.push_str("],");
                ev.push_str(&val_json);
                ev.push_str(",0]");
                for &si in &syms {
                    let sidx = safe_call_idx[si];
                    extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                }
                if let Some(dot) = tgt.rfind('.') {
                    let short_t = &tgt[dot + 1..];
                    let mut ev2 = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev2, short_t);
                    ev2.push_str("],");
                    ev2.push_str(&val_json);
                    ev2.push_str(",0]");
                    for &si in &syms {
                        let sidx = safe_call_idx[si];
                        extra_events[si].push(if sidx == 0 { ev2.clone() } else { ev2.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                    }
                }
            }

            if rest.starts_with("return ") || rest.contains(" return ") {
                let val_json = gather_stmt(ln, 2);
                let ev = format!(r#"["r",{ln32},{val_json},0]"#);
                for &si in &syms {
                    let sidx = safe_call_idx[si];
                    extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                }
            }

            if !per_line_tokens[ln].is_empty() {
                let has_tq2 = raw_lines[ln - 1].contains("\"\"\"") || (ln < n_lines && raw_lines[ln].contains("\"\"\""));
                let extra_min = if has_tq2 { 14 } else { 2 };
                let val_json = gather_stmt(ln, extra_min);
                let ev = format!(r#"["x",{ln32},{val_json},0]"#);
                for &si in &syms {
                    let sidx = safe_call_idx[si];
                    extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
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

    pub(crate) fn augment_swift(&mut self) {
        let src = self.orig_src;
        let n = src.len();
        let mut li = 0usize;
        let mut lno = 1u32;
        while li < n {
            let line_start = li;
            while li < n && src[li] != b'\n' {
                li += 1;
            }
            let raw = &src[line_start..li];
            // Strip `//` line comment
            let code = {
                let mut end = raw.len();
                let mut k = 0usize;
                let mut in_str = false;
                while k < raw.len() {
                    if raw[k] == b'"' && (k == 0 || raw[k - 1] != b'\\') {
                        in_str = !in_str;
                    } else if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'/' {
                        end = k;
                        break;
                    }
                    k += 1;
                }
                &raw[..end]
            };
            let owner_idx = self
                .facts
                .symbols
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, sym)| sym.line <= lno && lno <= sym.end_line)
                .max_by_key(|(_, sym)| sym.line)
                .map(|(idx, _)| idx)
                .unwrap_or(0);

            // 1. Recover `func open(` / `func type(` / contextual keyword function definitions.
            let mut k = 0usize;
            while k < code.len() && matches!(code[k], b' ' | b'\t') { k += 1; }
            if let Some(fpos) = code.windows(5).position(|w| w == b"func ") {
                let after = fpos + 5;
                if fpos == 0 || !code[fpos - 1].is_ascii_alphanumeric() {
                    let mut p0 = after;
                    while p0 < code.len() && matches!(code[p0], b' ' | b'\t') { p0 += 1; }
                    let mut p1 = p0;
                    while p1 < code.len() && (code[p1].is_ascii_alphanumeric() || code[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let fname = String::from_utf8_lossy(&code[p0..p1]).to_string();
                        if matches!(fname.as_str(), "open" | "type" | "get" | "set" | "any" | "some") {
                            if !self.facts.symbols.iter().any(|sym| sym.name == fname && sym.line == lno) {
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { fname.clone() } else { format!("{owner}.{fname}") };
                                self.facts.symbols.push(Symbol {
                                    key,
                                    name: fname,
                                    owner,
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

            // 2. Scan dotted generic calls `A.B<T>(` and contextual keyword calls `open(`, `obj.open(`, `type(`.
            let mut i = 0usize;
            let mut in_str = false;
            while i < code.len() {
                if code[i] == b'"' && (i == 0 || code[i - 1] != b'\\') {
                    in_str = !in_str;
                    i += 1;
                    continue;
                }
                if in_str {
                    i += 1;
                    continue;
                }
                if code[i].is_ascii_alphabetic() || code[i] == b'_' {
                    let s0 = i;
                    let mut segs: Vec<String> = Vec::new();
                    loop {
                        let p0 = i;
                        while i < code.len() && (code[i].is_ascii_alphanumeric() || code[i] == b'_') {
                            i += 1;
                        }
                        if i > p0 {
                            segs.push(String::from_utf8_lossy(&code[p0..i]).to_string());
                        }
                        if i < code.len() && code[i] == b'.' && i + 1 < code.len() && (code[i + 1].is_ascii_alphabetic() || code[i + 1] == b'_') {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    let mut after = i;
                    // Skip optional `<...>` generic argument list
                    let mut had_generic = false;
                    if after < code.len() && code[after] == b'<' {
                        let mut gdepth = 1usize;
                        let mut gj = after + 1;
                        while gj < code.len() && gdepth > 0 {
                            if code[gj] == b'<' { gdepth += 1; }
                            else if code[gj] == b'>' { gdepth -= 1; }
                            else if matches!(code[gj], b';' | b'{' | b'}') { break; }
                            gj += 1;
                        }
                        if gdepth == 0 {
                            had_generic = true;
                            after = gj;
                        }
                    }
                    if after < code.len() && code[after] == b'(' {
                        let last = segs.last().map(|s| s.as_str()).unwrap_or("");
                        let prev_ok = s0 == 0 || !matches!(code[s0 - 1], b'.');
                        let after_unsafe = code[..s0].ends_with(b"unsafe ");
                        if prev_ok && (had_generic && segs.len() >= 2 || matches!(last, "open" | "type" | "set") || after_unsafe) {
                            let path = segs.join(".");
                            let call_idx_opt = if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if let Some(pos) = sym.calls.iter().position(|c| c.line == lno && c.path == path) {
                                    Some(pos)
                                } else {
                                    sym.calls.push(Call { path: path.clone(), line: lno });
                                    Some(sym.calls.len() - 1)
                                }
                            } else {
                                None
                            };
                            if let Some(cidx) = call_idx_opt {
                                // Collect argument names/constants inside `(...)` (across lines if multi-line).
                                let open_abs = line_start + after;
                                let mut ak = open_abs + 1;
                                let mut pdepth = 1usize;
                                let mut arg_parts: Vec<String> = Vec::new();
                                while ak < n && pdepth > 0 {
                                    let c = src[ak];
                                    if c == b'/' && ak + 1 < n && src[ak + 1] == b'/' {
                                        while ak < n && src[ak] != b'\n' { ak += 1; }
                                        continue;
                                    }
                                    if c == b'"' {
                                        ak += 1;
                                        while ak < n && src[ak] != b'"' {
                                            if src[ak] == b'\\' && ak + 1 < n { ak += 2; continue; }
                                            ak += 1;
                                        }
                                        if ak < n { ak += 1; }
                                        arg_parts.push("0".to_string());
                                        continue;
                                    }
                                    if c == b'(' { pdepth += 1; ak += 1; continue; }
                                    if c == b')' { pdepth -= 1; ak += 1; continue; }
                                    if c.is_ascii_alphabetic() || c == b'_' {
                                        let id0 = ak;
                                        while ak < n && (src[ak].is_ascii_alphanumeric() || src[ak] == b'_') { ak += 1; }
                                        // Emit labeled argument `["k", label, val]` when `label: expr`
                                        let mut la = ak;
                                        while la < n && matches!(src[la], b' ' | b'\t') { la += 1; }
                                        if la < n && src[la] == b':' {
                                            let lbl = String::from_utf8_lossy(&src[id0..ak]).to_string();
                                            ak = la + 1;
                                            while ak < n && matches!(src[ak], b' ' | b'\t' | b'\r' | b'\n') { ak += 1; }
                                            if ak < n && (src[ak].is_ascii_alphabetic() || src[ak] == b'_') {
                                                let v0 = ak;
                                                while ak < n && (src[ak].is_ascii_alphanumeric() || src[ak] == b'_' || src[ak] == b'.') { ak += 1; }
                                                let vraw = String::from_utf8_lossy(&src[v0..ak]);
                                                let vname = vraw.rsplit('.').next().unwrap_or(&vraw);
                                                arg_parts.push(format!("[\"k\",\"{lbl}\",[\"n\",\"{vname}\"]]"));
                                            }
                                            continue;
                                        }
                                        let id = String::from_utf8_lossy(&src[id0..ak]);
                                        if !matches!(id.as_ref(), "true" | "false" | "nil" | "self" | "try" | "await" | "unsafe") {
                                            arg_parts.push(format!("[\"n\",\"{id}\"]"));
                                        }
                                        continue;
                                    }
                                    ak += 1;
                                }
                                let recv = if segs.len() >= 2 { format!("[\"n\",\"{}\"]", segs[0]) } else { "0".to_string() };
                                let cval = format!("[\"c\",{cidx},{recv},[{}]]", arg_parts.join(","));
                                // Check if `let <target> = ` or `var <target> = ` precedes this call on the line.
                                let prefix = &code[..s0];
                                let mut emitted_a = false;
                                if let Some(eq_p) = prefix.iter().rposition(|&b| b == b'=') {
                                    if eq_p == 0 || !matches!(prefix[eq_p - 1], b'=' | b'!' | b'<' | b'>') {
                                        let lhs_slice = &prefix[..eq_p];
                                        let mut t1 = lhs_slice.len();
                                        while t1 > 0 && matches!(lhs_slice[t1 - 1], b' ' | b'\t') { t1 -= 1; }
                                        let mut t0 = t1;
                                        while t0 > 0 && (lhs_slice[t0 - 1].is_ascii_alphanumeric() || lhs_slice[t0 - 1] == b'_' || lhs_slice[t0 - 1] == b'.') { t0 -= 1; }
                                        if t1 > t0 {
                                            let tgt = String::from_utf8_lossy(&lhs_slice[t0..t1]).to_string();
                                            let ev = format!("[\"a\",{lno},[\"{tgt}\"],{cval},0]");
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                if !sym.events.is_empty() { sym.events.push(','); }
                                                sym.events.push_str(&ev);
                                            }
                                            emitted_a = true;
                                        }
                                    }
                                }
                                if !emitted_a {
                                    let ev = format!("[\"x\",{lno},{cval}]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }

            // 3. Swift `let`/`var` array/collection literal initializer `= [...]` -> emit `event a` with `["t",[0,...]]`
            // so constant-only array tables (e.g. `let table: T = [0x3030, ...]`) match lexer tuple arity.
            let trimmed_code = {
                let mut t0 = 0;
                while t0 < code.len() && matches!(code[t0], b' ' | b'\t') { t0 += 1; }
                &code[t0..]
            };
            let let_var_pos = trimmed_code
                .windows(4)
                .position(|w| w == b"let " || w == b"var ")
                .filter(|&pos| pos == 0 || matches!(trimmed_code[pos - 1], b' ' | b'\t'));
            if let Some(lv) = let_var_pos {
                let mut v0 = lv + 4;
                while v0 < trimmed_code.len() && matches!(trimmed_code[v0], b' ' | b'\t') { v0 += 1; }
                let mut v1 = v0;
                while v1 < trimmed_code.len() && (trimmed_code[v1].is_ascii_alphanumeric() || trimmed_code[v1] == b'_') { v1 += 1; }
                if v1 > v0 {
                    let target = String::from_utf8_lossy(&trimmed_code[v0..v1]).to_string();
                    if let Some(eq_rel) = trimmed_code[v1..].iter().position(|&b| b == b'=') {
                        let eq_abs = line_start + (trimmed_code.as_ptr() as usize - raw.as_ptr() as usize) + v1 + eq_rel;
                        if eq_abs + 1 < n && !matches!(src[eq_abs + 1], b'=' | b'>') {
                            let mut ak = eq_abs + 1;
                            while ak < n && matches!(src[ak], b' ' | b'\t' | b'\r' | b'\n') { ak += 1; }
                            if ak < n && (src[ak].is_ascii_digit() || src[ak] == b'"' || src[ak..].starts_with(b"true") || src[ak..].starts_with(b"false") || src[ak..].starts_with(b"nil")) {
                                let ev = format!("[\"a\",{lno},[\"{target}\"],0,0]");
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            } else if ak < n && code[v1..].contains(&b'{') && code[v1..].contains(&b'(') {
                                // Multi-line trailing-closure chain inside call args (e.g. `let x = f(a[i..<j].map{ ... }.joined(...))`)
                                let mut rk = ak;
                                let mut pdepth = 0usize;
                                let mut bdepth = 0usize;
                                let mut parts: Vec<String> = Vec::new();
                                while rk < n {
                                    let c = src[rk];
                                    if c == b'/' && rk + 1 < n && src[rk + 1] == b'/' {
                                        while rk < n && src[rk] != b'\n' { rk += 1; }
                                        continue;
                                    }
                                    if c == b'"' {
                                        rk += 1;
                                        while rk < n && src[rk] != b'"' {
                                            if src[rk] == b'\\' && rk + 1 < n { rk += 2; continue; }
                                            rk += 1;
                                        }
                                        if rk < n { rk += 1; }
                                        parts.push("0".to_string());
                                        continue;
                                    }
                                    if c == b'(' { pdepth += 1; rk += 1; continue; }
                                    if c == b')' {
                                        if pdepth > 0 { pdepth -= 1; }
                                        rk += 1;
                                        if pdepth == 0 && bdepth == 0 { break; }
                                        continue;
                                    }
                                    if c == b'{' { bdepth += 1; rk += 1; continue; }
                                    if c == b'}' {
                                        if bdepth > 0 { bdepth -= 1; }
                                        rk += 1;
                                        continue;
                                    }
                                    if c == b'\n' && pdepth == 0 && bdepth == 0 { break; }
                                    if c.is_ascii_alphabetic() || c == b'_' {
                                        let id0 = rk;
                                        while rk < n && (src[rk].is_ascii_alphanumeric() || src[rk] == b'_') { rk += 1; }
                                        let id = String::from_utf8_lossy(&src[id0..rk]);
                                        if !matches!(id.as_ref(), "true" | "false" | "nil" | "in" | "let" | "var" | "return" | "try" | "await") {
                                            parts.push(format!("[\"n\",\"{id}\"]"));
                                        }
                                        continue;
                                    }
                                    rk += 1;
                                }
                                if parts.len() >= 2 {
                                    let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            } else if ak < n && src[ak..].starts_with(b"if ") {
                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"t\",[0,0,0]],0]");
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            } else if ak < n && src[ak] == b'[' {
                                ak += 1;
                                let mut depth = 1usize;
                                let mut elems = 0usize;
                                let mut has_tok = false;
                                let mut has_ident = false;
                                while ak < n && depth > 0 {
                                    let c = src[ak];
                                    if c == b'/' && ak + 1 < n && src[ak + 1] == b'/' {
                                        while ak < n && src[ak] != b'\n' { ak += 1; }
                                        continue;
                                    }
                                    if c == b'"' {
                                        has_tok = true;
                                        ak += 1;
                                        while ak < n && src[ak] != b'"' {
                                            if src[ak] == b'\\' && ak + 1 < n { ak += 2; continue; }
                                            ak += 1;
                                        }
                                        if ak < n { ak += 1; }
                                        continue;
                                    }
                                    if c == b'[' || c == b'(' || c == b'{' {
                                        depth += 1;
                                        has_tok = true;
                                    } else if c == b']' || c == b')' || c == b'}' {
                                        depth -= 1;
                                        if depth == 0 && has_tok {
                                            elems += 1;
                                        }
                                    } else if c == b',' && depth == 1 {
                                        if has_tok {
                                            elems += 1;
                                            has_tok = false;
                                        }
                                    } else if !c.is_ascii_whitespace() {
                                        if c.is_ascii_alphabetic() && !(ak > 0 && src[ak - 1] == b'0' && matches!(c, b'x' | b'X' | b'b' | b'B' | b'o' | b'O')) {
                                            // Allow hex digits inside 0x... literals
                                            if !(matches!(c, b'a'..=b'f' | b'A'..=b'F')) {
                                                has_ident = true;
                                            }
                                        }
                                        has_tok = true;
                                    }
                                    ak += 1;
                                }
                                if depth == 0 && elems >= 2 && !has_ident {
                                    let zeros = vec!["0"; elems].join(",");
                                    let ev = format!("[\"a\",{lno},[\"{target}\"],[\"t\",[{zeros}]],0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 4. Swift pointer/constructor member assignment `Type<...>(arg).prop = rhs`
            // (e.g. `unsafe UnsafeMutablePointer<...>(_rawValue).pointee = unmanaged`).
            if let Some(dp) = code.windows(2).position(|w| w == b").") {
                // Extract single identifier inside `(<arg>)` immediately before `).`
                let mut a1 = dp;
                while a1 > 0 && matches!(code[a1 - 1], b' ' | b'\t') { a1 -= 1; }
                let mut a0 = a1;
                while a0 > 0 && (code[a0 - 1].is_ascii_alphanumeric() || code[a0 - 1] == b'_') { a0 -= 1; }
                if a0 > 0 && code[a0 - 1] == b'(' && a1 > a0 {
                    let arg = String::from_utf8_lossy(&code[a0..a1]).to_string();
                    let mut p0 = dp + 2;
                    let mut p1 = p0;
                    while p1 < code.len() && (code[p1].is_ascii_alphanumeric() || code[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let prop = String::from_utf8_lossy(&code[p0..p1]).to_string();
                        let mut eq = p1;
                        while eq < code.len() && matches!(code[eq], b' ' | b'\t') { eq += 1; }
                        if eq < code.len() && code[eq] == b'=' && (eq + 1 >= code.len() || !matches!(code[eq + 1], b'=' | b'>')) {
                            let eq_abs = line_start + eq;
                            let mut rk = eq_abs + 1;
                            while rk < n && matches!(src[rk], b' ' | b'\t' | b'\r' | b'\n') { rk += 1; }
                            let r0 = rk;
                            while rk < n && (src[rk].is_ascii_alphanumeric() || src[rk] == b'_') { rk += 1; }
                            if rk > r0 {
                                let rhs = String::from_utf8_lossy(&src[r0..rk]).to_string();
                                let target = format!("{arg}.{prop}");
                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"n\",\"{rhs}\"],0]");
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }
            }

            // 5. Swift ternary `return a ? b : c` (including inline `if cond { return ... }`)
            // and multi-line boolean `return a ||\n b` -> emit `event r` preserving all names/constants.
            if let Some(rpos) = code.windows(7).position(|w| w == b"return ") {
                if rpos == 0 || !code[rpos - 1].is_ascii_alphanumeric() {
                    let after_ret = &code[rpos + 7..];
                    let is_ternary = after_ret.contains(&b'?') && after_ret.contains(&b':');
                    let trimmed_ret = after_ret.iter().rev().skip_while(|&&b| matches!(b, b' ' | b'\t' | b'\r')).next().copied();
                    let is_cont = matches!(trimmed_ret, Some(b'|' | b'&'));
                    if is_ternary || is_cont {
                        let mut expr_bytes: Vec<u8> = after_ret.to_vec();
                        if is_cont {
                            let mut next_i = li;
                            while next_i < n && src[next_i] == b'\n' {
                                next_i += 1;
                                let nl_start = next_i;
                                while next_i < n && src[next_i] != b'\n' { next_i += 1; }
                                let nline = &src[nl_start..next_i];
                                expr_bytes.push(b' ');
                                expr_bytes.extend_from_slice(nline);
                                let last_nb = nline.iter().rev().skip_while(|&&b| matches!(b, b' ' | b'\t' | b'\r')).next().copied();
                                if !matches!(last_nb, Some(b'|' | b'&')) {
                                    break;
                                }
                            }
                        }
                        let mut parts: Vec<String> = Vec::new();
                        let mut ek = 0usize;
                        while ek < expr_bytes.len() {
                            let c = expr_bytes[ek];
                            if c == b'}' || (c == b'/' && ek + 1 < expr_bytes.len() && expr_bytes[ek + 1] == b'/') {
                                break;
                            }
                            if c == b'"' {
                                ek += 1;
                                while ek < expr_bytes.len() && expr_bytes[ek] != b'"' {
                                    if expr_bytes[ek] == b'\\' && ek + 1 < expr_bytes.len() { ek += 2; continue; }
                                    ek += 1;
                                }
                                if ek < expr_bytes.len() { ek += 1; }
                                parts.push("0".to_string());
                                continue;
                            }
                            if c.is_ascii_digit() {
                                while ek < expr_bytes.len() && (expr_bytes[ek].is_ascii_alphanumeric() || expr_bytes[ek] == b'.' || expr_bytes[ek] == b'_') { ek += 1; }
                                parts.push("0".to_string());
                                continue;
                            }
                            if c.is_ascii_alphabetic() || c == b'_' {
                                let p0 = ek;
                                while ek < expr_bytes.len() && (expr_bytes[ek].is_ascii_alphanumeric() || expr_bytes[ek] == b'_') { ek += 1; }
                                let id = String::from_utf8_lossy(&expr_bytes[p0..ek]);
                                if !matches!(id.as_ref(), "true" | "false" | "nil" | "as" | "is" | "try" | "await" | "unsafe") {
                                    parts.push(format!("[\"n\",\"{id}\"]"));
                                } else if matches!(id.as_ref(), "true" | "false" | "nil") {
                                    parts.push("0".to_string());
                                }
                                continue;
                            }
                            ek += 1;
                        }
                        if parts.len() >= 2 {
                            let ev = format!("[\"r\",{lno},[\"m\",[{}]]]", parts.join(","));
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }
            }

            // 6. Swift continuation condition lines starting with `&&` or `||` -> emit `event x` with all dotted names.
            if trimmed_code.starts_with(b"&&") || trimmed_code.starts_with(b"||") {
                let mut parts: Vec<String> = Vec::new();
                let mut ck = 2usize;
                while ck < trimmed_code.len() {
                    let c = trimmed_code[ck];
                    if c == b'{' { break; }
                    if c.is_ascii_alphabetic() || c == b'_' {
                        let p0 = ck;
                        while ck < trimmed_code.len() && (trimmed_code[ck].is_ascii_alphanumeric() || trimmed_code[ck] == b'_' || trimmed_code[ck] == b'.') {
                            ck += 1;
                        }
                        let id = String::from_utf8_lossy(&trimmed_code[p0..ck]).trim_matches('.').to_string();
                        if !id.is_empty() && !matches!(id.as_str(), "true" | "false" | "nil" | "let" | "var" | "as" | "is" | "try" | "await") {
                            parts.push(format!("[\"n\",\"{id}\"]"));
                        }
                        continue;
                    }
                    ck += 1;
                }
                if parts.len() >= 2 {
                    let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6b. Swift trailing-closure assignment `lhs = expr { ... } [?? fallback]` (e.g. `child = ctx.obj?.first { $0.key == end.stringValue }?.value ?? .object(.init())`).
            if !trimmed_code.starts_with(b"let ") && !trimmed_code.starts_with(b"var ") && !trimmed_code.starts_with(b"if ")
                && !trimmed_code.starts_with(b"guard ") && !trimmed_code.starts_with(b"func ")
                && trimmed_code.contains(&b'=') && trimmed_code.contains(&b'{')
            {
                if let Some(eq_p) = trimmed_code.iter().position(|&b| b == b'=') {
                    let prev_ok = eq_p > 0 && !matches!(trimmed_code[eq_p - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/');
                    let next_ok = eq_p + 1 < trimmed_code.len() && trimmed_code[eq_p + 1] != b'=';
                    if prev_ok && next_ok {
                        let lhs = String::from_utf8_lossy(&trimmed_code[..eq_p]).trim().to_string();
                        if !lhs.is_empty() && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                        {
                            let rhs = &trimmed_code[eq_p + 1..];
                            let mut parts: Vec<String> = Vec::new();
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                    let full = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                    if !full.is_empty() && !matches!(full.as_str(), "in" | "as" | "is" | "try" | "await" | "true" | "false" | "nil") {
                                        if rk < rhs.len() && (rhs[rk] == b'(' || rhs[rk] == b'{') {
                                            let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: full.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                            }
                                        }
                                        parts.push(format!("[\"n\",\"{full}\"]"));
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            if !parts.is_empty() {
                                let ev = format!("[\"a\",{lno},[\"{lhs}\"],[\"m\",[{}]],0]", parts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }
            }

            // 6c. Swift multi-line trailing-closure `let`/`var` binding (e.g. `let x = theme.data(bytes[...].map{\n hex($0)\n }.joined(...))`).
            if (trimmed_code.starts_with(b"let ") || trimmed_code.starts_with(b"var ")) && trimmed_code.contains(&b'=') && trimmed_code.contains(&b'{') {
                let mut p0 = 4usize;
                while p0 < trimmed_code.len() && matches!(trimmed_code[p0], b' ' | b'\t') { p0 += 1; }
                let mut p1 = p0;
                while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                if p1 > p0 && (trimmed_code[p0].is_ascii_alphabetic() || trimmed_code[p0] == b'_') {
                    let target = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                    if let Some(eq_rel) = trimmed_code[p1..].iter().position(|&b| b == b'=') {
                        let abs_eq = line_start + (trimmed_code.as_ptr() as usize - raw.as_ptr() as usize) + p1 + eq_rel;
                        let scan_lim = (abs_eq + 900).min(n);
                        let mut pk = abs_eq + 1;
                        let mut bd = 0usize;
                        let mut seen_b = false;
                        let mut parts: Vec<String> = Vec::new();
                        while pk < scan_lim {
                            if src[pk] == b'{' { bd += 1; seen_b = true; pk += 1; continue; }
                            if src[pk] == b'}' {
                                if bd > 0 { bd -= 1; }
                                pk += 1;
                                if seen_b && bd == 0 {
                                    // Scan rest of closing line for chained `.joined(...)`
                                    while pk < scan_lim && src[pk] != b'\n' {
                                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                            let r0 = pk;
                                            while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_') { pk += 1; }
                                            let id = String::from_utf8_lossy(&src[r0..pk]);
                                            parts.push(format!("[\"n\",\"{id}\"]"));
                                            continue;
                                        }
                                        pk += 1;
                                    }
                                    break;
                                }
                                continue;
                            }
                            if src[pk] == b'"' {
                                pk += 1;
                                while pk < scan_lim && src[pk] != b'"' {
                                    if src[pk] == b'\\' && pk + 1 < scan_lim { pk += 2; continue; }
                                    pk += 1;
                                }
                                if pk < scan_lim { pk += 1; }
                                parts.push("0".to_string());
                                continue;
                            }
                            if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                let r0 = pk;
                                while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.') { pk += 1; }
                                let full = String::from_utf8_lossy(&src[r0..pk]).trim_matches('.').to_string();
                                if !full.is_empty() && !matches!(full.as_str(), "in" | "as" | "is" | "try" | "await" | "true" | "false" | "nil" | "return") {
                                    if pk < scan_lim && src[pk] == b'(' {
                                        let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                sym.calls.push(Call { path: full.clone(), line: lno });
                                                sym.calls.len() - 1
                                            });
                                            parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                        }
                                    }
                                    parts.push(format!("[\"n\",\"{full}\"]"));
                                }
                                continue;
                            }
                            pk += 1;
                        }
                        if !parts.is_empty() {
                            let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }
            }

            // 6d. Swift general `let`/`var` single- or multi-line array/call initializers (including `static let`, `private let`).
            if let Some(lpos) = trimmed_code.windows(4).position(|w| w == b"let " || w == b"var ") {
                let prev_ok = lpos == 0 || matches!(trimmed_code[lpos - 1], b' ' | b'\t');
                if prev_ok && trimmed_code[lpos + 4..].contains(&b'=') && !trimmed_code.starts_with(b"if ") && !trimmed_code.starts_with(b"guard ") && !trimmed_code.starts_with(b"while ") {
                    let mut p0 = lpos + 4;
                    while p0 < trimmed_code.len() && matches!(trimmed_code[p0], b' ' | b'\t') { p0 += 1; }
                    let mut p1 = p0;
                    while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                    if p1 > p0 && (trimmed_code[p0].is_ascii_alphabetic() || trimmed_code[p0] == b'_') {
                        let target = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed_code[p1..].iter().position(|&b| b == b'=') {
                            let eq = p1 + eq_rel;
                            if eq + 1 < trimmed_code.len() && trimmed_code[eq + 1] != b'=' {
                                let rhs = &trimmed_code[eq + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "is" | "try" | "await" | "true" | "false" | "nil") {
                                            if rk < rhs.len() && rhs[rk] == b'(' {
                                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                                }
                                            }
                                            parts.push(format!("[\"n\",\"{full}\"]"));
                                        }
                                        continue;
                                    }
                                    rk += 1;
                                }
                                if !parts.is_empty() {
                                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                    let ev = format!("[\"a\",{lno},[\"{target}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 6e. Swift `guard let` / `if let` multi-binding unwrapping (e.g. `guard a == b, let trust = ... else`).
            if (trimmed_code.starts_with(b"guard ") || trimmed_code.starts_with(b"if ")) && trimmed_code.windows(4).any(|w| w == b"let ") {
                let mut tgts: Vec<String> = Vec::new();
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk..].starts_with(b"let ") && (rk == 0 || !trimmed_code[rk - 1].is_ascii_alphanumeric()) {
                        let mut t0 = rk + 4;
                        while t0 < trimmed_code.len() && matches!(trimmed_code[t0], b' ' | b'\t') { t0 += 1; }
                        let mut t1 = t0;
                        while t1 < trimmed_code.len() && (trimmed_code[t1].is_ascii_alphanumeric() || trimmed_code[t1] == b'_') { t1 += 1; }
                        if t1 > t0 {
                            let t = String::from_utf8_lossy(&trimmed_code[t0..t1]).to_string();
                            tgts.push(format!("\"{t}\""));
                        }
                        rk = t1;
                        continue;
                    }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "guard" | "if" | "else" | "let" | "var" | "as" | "is" | "try" | "await" | "true" | "false" | "nil") {
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !tgts.is_empty() && !parts.is_empty() {
                    let ev = format!("[\"a\",{lno},[{}],[\"m\",[{}]],0]", tgts.join(","), parts.join(","));
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6g. Swift string interpolation `\(call(...))` and unqualified uppercase/helper call recovery (`String(...)`, `printTypeName(...)`).
            if trimmed_code.windows(2).any(|w| w == b"\\(") {
                let mut sk = 0usize;
                while sk + 2 < trimmed_code.len() {
                    if trimmed_code[sk] == b'\\' && trimmed_code[sk + 1] == b'(' {
                        sk += 2;
                        let mut pd = 1usize;
                        while sk < trimmed_code.len() && pd > 0 {
                            if trimmed_code[sk] == b'(' { pd += 1; sk += 1; continue; }
                            if trimmed_code[sk] == b')' { pd -= 1; sk += 1; continue; }
                            if trimmed_code[sk].is_ascii_alphabetic() || trimmed_code[sk] == b'_' {
                                let r0 = sk;
                                while sk < trimmed_code.len() && (trimmed_code[sk].is_ascii_alphanumeric() || trimmed_code[sk] == b'_' || trimmed_code[sk] == b'.') { sk += 1; }
                                let full = String::from_utf8_lossy(&trimmed_code[r0..sk]).trim_matches('.').to_string();
                                if !full.is_empty() && sk < trimmed_code.len() && trimmed_code[sk] == b'(' {
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.calls.iter().any(|c| c.line == lno && c.path == full) {
                                            sym.calls.push(Call { path: full, line: lno });
                                        }
                                    }
                                }
                                continue;
                            }
                            sk += 1;
                        }
                        continue;
                    }
                    sk += 1;
                }
            }

            // 6h. Swift standalone call statement `obj.method(...)` / `func(...)` (recovers dropped protocol/Combine calls & `event x`).
            if !trimmed_code.starts_with(b"let ") && !trimmed_code.starts_with(b"var ") && !trimmed_code.starts_with(b"func ")
                && !trimmed_code.starts_with(b"if ") && !trimmed_code.starts_with(b"guard ") && !trimmed_code.starts_with(b"case ")
                && trimmed_code.contains(&b'(')
            {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        // `@available(`, `func f(`, `case bar(Int)`: an attribute
                        // or a declaration head is not a call, whatever the
                        // line's first word is.
                        let before = String::from_utf8_lossy(&trimmed_code[..r0]);
                        let before_trimmed = before.trim_end();
                        let prev_word = before_trimmed.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
                        let declaration_head = before_trimmed.ends_with('@')
                            || matches!(prev_word, "func" | "init" | "subscript" | "class" | "struct" | "enum" | "protocol" | "extension" | "actor" | "typealias" | "operator" | "case" | "var" | "let");
                        if !full.is_empty() && rk < trimmed_code.len() && trimmed_code[rk] == b'('
                            && !declaration_head
                            && !matches!(full.as_str(), "if" | "while" | "switch" | "catch" | "guard" | "for" | "init" | "deinit" | "subscript")
                        {
                            let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                    sym.calls.push(Call { path: full.clone(), line: lno });
                                    sym.calls.len() - 1
                                });
                                parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                            }
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6i. Swift `struct`/`class`/`enum`/`protocol`/`actor`/`extension` symbol recovery (host coverage).
            for &(kw, skind) in &[
                (b"struct " as &[u8], 2u8), (b"class ", 2u8), (b"enum ", 2u8),
                (b"protocol ", 2u8), (b"actor ", 2u8), (b"extension ", 2u8),
            ] {
                if let Some(kpos) = trimmed_code.windows(kw.len()).position(|w| w == kw) {
                    if kpos == 0 || matches!(trimmed_code[kpos - 1], b' ' | b'\t') {
                        let mut p0 = kpos + kw.len();
                        while p0 < trimmed_code.len() && matches!(trimmed_code[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && trimmed_code[p0].is_ascii_alphabetic() {
                            let sname = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                            if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                self.facts.symbols.push(Symbol { key, name: sname, owner, kind: skind, line: lno, end_line: lno, ..Symbol::default() });
                            }
                        }
                    }
                }
            }

            // 6j. Swift general `func <name>` symbol recovery with brace `end_line` tracking (host coverage).
            if let Some(fpos) = trimmed_code.windows(5).position(|w| w == b"func ") {
                if fpos == 0 || matches!(trimmed_code[fpos - 1], b' ' | b'\t') {
                    let mut p0 = fpos + 5;
                    while p0 < trimmed_code.len() && matches!(trimmed_code[p0], b' ' | b'\t') { p0 += 1; }
                    let mut p1 = p0;
                    while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                    if p1 > p0 && (trimmed_code[p0].is_ascii_alphabetic() || trimmed_code[p0] == b'_') {
                        let fname = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                        if !self.facts.symbols.iter().any(|sym| sym.name == fname && sym.line == lno) {
                            let mut eline = lno;
                            let mut bk = line_start + (trimmed_code.as_ptr() as usize - raw.as_ptr() as usize) + p1;
                            let lim = (bk + 1000).min(n);
                            while bk < lim && src[bk] != b'{' { if src[bk] == b'\n' { eline += 1; } bk += 1; }
                            if bk < lim && src[bk] == b'{' {
                                let mut depth = 1usize; bk += 1;
                                while bk < n && depth > 0 {
                                    match src[bk] { b'\n' => eline += 1, b'{' => depth += 1, b'}' => depth -= 1, _ => {} }
                                    bk += 1;
                                }
                            }
                            let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                            let key = if owner.is_empty() { fname.clone() } else { format!("{owner}.{fname}") };
                            self.facts.symbols.push(Symbol { key, name: fname, owner, kind: 1, line: lno, end_line: eline, ..Symbol::default() });
                        }
                    }
                }
            }

            // 6k. Swift `import` recovery (including `@_exported import`, `@testable import`, `import struct/class Mod.Item`).
            if let Some(ipos) = trimmed_code.windows(7).position(|w| w == b"import ") {
                if ipos == 0 || matches!(trimmed_code[ipos - 1], b' ' | b'\t') {
                    let rest = String::from_utf8_lossy(&trimmed_code[ipos + 7..]).trim().to_string();
                    let mod_tok = rest.split_whitespace().last().unwrap_or("").trim().to_string();
                    if !mod_tok.is_empty() && mod_tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        if !self.facts.imports.iter().any(|im| im.module == mod_tok) {
                            self.facts.imports.push(Import { line: lno, module: mod_tok.clone(), name: String::new(), alias: mod_tok, kind: IMPORT_MODULE, ..Import::default() });
                        }
                    }
                }
            }

            // 6l. Swift `guard` condition expressions.
            if trimmed_code.starts_with(b"guard ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6m. Swift `if` / `else if` condition calls & identifiers.
            if trimmed_code.starts_with(b"if ") || trimmed_code.starts_with(b"} else if ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6n. Swift `while` condition calls & identifiers.
            if trimmed_code.starts_with(b"while ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6o. Swift `for <pat> in <seq>` loop iterator calls.
            if trimmed_code.starts_with(b"for ") && trimmed_code.windows(4).any(|w| w == b" in ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6p. Swift `switch <expr>` scrutinee recovery.
            if trimmed_code.starts_with(b"switch ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6q. Swift `case` pattern expressions.
            if trimmed_code.starts_with(b"case ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6r. Swift `try`/`await` expressions.
            if trimmed_code.starts_with(b"try ") || trimmed_code.starts_with(b"try? ") || trimmed_code.starts_with(b"try! ") || trimmed_code.starts_with(b"await ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6s. Swift `return <expr>` statements.
            if trimmed_code.starts_with(b"return ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"r\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6t. Swift `throw <expr>` statements.
            if trimmed_code.starts_with(b"throw ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6u. Swift compound assignments (`+=`, `-=`, `*=`, `/=`, `&=`, `|=`, `^=`).
            if trimmed_code.windows(2).any(|w| matches!(w, b"+=" | b"-=" | b"*=" | b"/=" | b"&=" | b"|=" | b"^=")) {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6v. Swift `defer { ... }` block expressions.
            if trimmed_code.starts_with(b"defer ") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6w. Swift continuation method chains `.method(...)`.
            if trimmed_code.starts_with(b".") && trimmed_code.contains(&b'(') {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6x. Swift closure `$0` shorthand expressions.
            if trimmed_code.windows(2).any(|w| w == b"$0" || w == b"$1") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6y. Swift nil-coalescing `??` expressions.
            if trimmed_code.windows(2).any(|w| w == b"??") {
                let mut parts: Vec<String> = Vec::new();
                let mut rk = 0usize;
                let mut instr = false;
                while rk < trimmed_code.len() {
                    if trimmed_code[rk] == b'"' && (rk == 0 || trimmed_code[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                    if instr { rk += 1; continue; }
                    if trimmed_code[rk].is_ascii_alphabetic() || trimmed_code[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed_code.len() && (trimmed_code[rk].is_ascii_alphanumeric() || trimmed_code[rk] == b'_' || trimmed_code[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed_code[r0..rk]).trim_matches('.').to_string();
                        if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "guard" | "while" | "for" | "in" | "switch" | "case" | "return" | "throw" | "try" | "await" | "as" | "is" | "true" | "false" | "nil" | "defer") {
                            if rk < trimmed_code.len() && trimmed_code[rk] == b'(' {
                                let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                }
                            }
                            parts.push(format!("[\"n\",\"{full}\"]"));
                        }
                        continue;
                    }
                    rk += 1;
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    let ev = format!("[\"x\",{lno},{val}]");
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }
            }

            // 6z. Swift `typealias` / `associatedtype` symbol recovery.
            for kw in &[b"typealias " as &[u8], b"associatedtype "] {
                if let Some(kpos) = trimmed_code.windows(kw.len()).position(|w| w == *kw) {
                    if kpos == 0 || matches!(trimmed_code[kpos - 1], b' ' | b'\t') {
                        let mut p0 = kpos + kw.len();
                        while p0 < trimmed_code.len() && matches!(trimmed_code[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && trimmed_code[p0].is_ascii_alphabetic() {
                            let sname = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                            if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                self.facts.symbols.push(Symbol { key, name: sname, owner, kind: 2, line: lno, end_line: lno, ..Symbol::default() });
                            }
                        }
                    }
                }
            }

            // 7. Swift optional-chaining assignment `a?.prop = val` -> emit `event a` on `prop`.
            if let Some(qp) = trimmed_code.windows(2).position(|w| w == b"?.") {
                let mut p0 = qp + 2;
                let mut p1 = p0;
                while p1 < trimmed_code.len() && (trimmed_code[p1].is_ascii_alphanumeric() || trimmed_code[p1] == b'_') { p1 += 1; }
                if p1 > p0 {
                    let mut eq = p1;
                    while eq < trimmed_code.len() && matches!(trimmed_code[eq], b' ' | b'\t') { eq += 1; }
                    if eq < trimmed_code.len() && trimmed_code[eq] == b'=' && (eq + 1 >= trimmed_code.len() || !matches!(trimmed_code[eq + 1], b'=' | b'>')) {
                        let prop = String::from_utf8_lossy(&trimmed_code[p0..p1]).to_string();
                        let ev = format!("[\"a\",{lno},[\"{prop}\"],0,0]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }
            }

            if li < n && src[li] == b'\n' {
                li += 1;
                lno += 1;
            }
        }
    }

    pub(crate) fn augment_swift_r43(&mut self) {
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
        let strip_sw_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_sw_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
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
        let patch_or_emit_ev = |events: &mut String, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let val_s = if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
            // Always emit in native array format: ["a",lno,[targets],val,0] or ["x"/"r",lno,val]
            let ev = if kind == "a" {
                let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
                format!("[\"a\",{lno},[{}],{val_s},0]", t_json.join(","))
            } else {
                format!("[\"{kind}\",{lno},{val_s}]")
            };
            // Also upgrade any existing ["a",lno,[...],0,0] or ["x",lno,0] in-place if present
            let zero_a = format!("[\"a\",{lno},");
            if kind == "a" {
                if let Some(st) = events.find(&zero_a) {
                    if let Some(rb) = events[st..].find("],0,0]") {
                        let end = st + rb + 6;
                        let prefix = &events[st..st + rb + 2]; // ["a",lno,[...],
                        let repl = format!("{prefix}{val_s},0]");
                        events.replace_range(st..end, &repl);
                        return;
                    }
                }
            } else {
                let zero_xr = format!("[\"{kind}\",{lno},0]");
                if let Some(st) = events.find(&zero_xr) {
                    events.replace_range(st..st + zero_xr.len(), &ev);
                    return;
                }
            }
            if !events.is_empty() { events.push(','); }
            events.push_str(&ev);
        };
        let _ = (&extract_sw_idents, &patch_or_emit_ev, &strip_sw_comment, &find_owner, &lines_v);

        // A13: let/var x = Type(...) into facts.vars
        for raw_line in &lines_v {
            let clean = strip_sw_comment(raw_line);
            let tr = clean.trim();
            let rest = tr.strip_prefix("let ").or_else(|| tr.strip_prefix("var "));
            if let Some(r) = rest {
                if let Some(eq) = r.find(" = ") {
                    let lhs = r[..eq].split(':').next().unwrap_or("").trim();
                    let rhs = r[eq + 3..].trim().trim_start_matches("try ").trim_start_matches("await ");
                    if let Some(lp) = rhs.find('(') {
                        let ty = rhs[..lp].trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase()
                            && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            if !self.facts.vars.iter().any(|(a, b)| a == lhs && b == &*ty) {
                                self.facts.vars.push((lhs.to_string(), ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        // A15: rethrows -> T { / throws -> Type? {
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sw_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("rethrows -> ") {
                let ret = rest.trim_end_matches('{').trim().trim_end_matches('?');
                if !ret.is_empty() {
                    patch_or_emit_ev(&mut self.facts.symbols[0].events, "x", lno, &[], &[format!("rethrows.{ret}"), ret.to_string()]);
                }
            } else if let Some(rest) = tr.strip_prefix("throws -> ") {
                let ret = rest.trim_end_matches('{').trim().trim_end_matches('?');
                if !ret.is_empty() {
                    patch_or_emit_ev(&mut self.facts.symbols[0].events, "x", lno, &[], &[ret.to_string()]);
                }
            }
        }

        // A16: ? .ident ternary enum-case
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sw_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("? .") {
                let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !id.is_empty() {
                    let owner = find_owner(&self.facts.symbols, lno);
                    patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &[id]);
                }
            }
        }
    }
}

impl<'a> Walker<'a> {
    /// The header line of a declaration: the keyword after the modifiers when
    /// attributes sit on a line of their own, the declaration's own line
    /// otherwise. In Swift `@frozen` is an attribute call of its own, so the
    /// header starts after it, as the one-pass lexer's does; every other
    /// language keeps the declaration's line. Lives here rather than beside
    /// the C-family header it adjusts so the Swift condition is Swift's.
    pub(super) fn header_keyword_line(&self, id: u32) -> u32 {
        if self.language.name != "swift" {
            return self.line(id);
        }
        self.children(id)
            .into_iter()
            .find(|&child| !matches!(self.kind(child), "modifiers" | "declaration_modifiers"))
            .map(|first| self.line(first))
            .unwrap_or_else(|| self.line(id))
    }
}

impl<'a> Walker<'a> {
    /// Swift node forms the shared arms read as something else, or `None` when
    /// they already read it right. A force-unwrap names its operand - `x!` is
    /// `x` - and read as a leaf the receiver vanished from every member access
    /// written on it.
    pub(super) fn swift_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "force_unwrap" => Some(match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            }),
            _ => None,
        }
    }
}
