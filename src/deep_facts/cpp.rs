//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_cpp(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Missing C++ alignas(...) declaration symbols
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
            let tr = raw_line.trim();
            if tr.starts_with("alignas(") || tr.contains(" alignas(") {
                if existing_syms.insert(("alignas".to_string(), ln32)) {
                    let key = if existing_keys.insert("alignas".to_string()) {
                        "alignas".to_string()
                    } else {
                        let k = format!("alignas@{ln32}");
                        existing_keys.insert(k.clone());
                        k
                    };
                    self.facts.symbols.push(Symbol {
                        key, name: "alignas".to_string(), owner: String::new(), kind: KIND_FUNCTION,
                        line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                        events: String::new(), ..Symbol::default()
                    });
                }
            }
        }

        // 2. C++ call scanner + var bindings + per-line token precompute (preserving case, ::/-> => .)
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
        let mut scanned_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        let mut in_block_comment = false;

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_s = false;
            let mut in_c = false;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_block_comment {
                    if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                let b = bytes[i];
                if in_s {
                    stripped.push(b as char);
                    if b == b'\\' && i + 1 < bytes.len() {
                        stripped.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b == b'"' { in_s = false; }
                    i += 1;
                    continue;
                }
                if in_c {
                    stripped.push(b as char);
                    if b == b'\\' && i + 1 < bytes.len() {
                        stripped.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b == b'\'' { in_c = false; }
                    i += 1;
                    continue;
                }
                if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' { break; }
                if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                if b == b'"' { in_s = true; }
                else if b == b'\'' { in_c = true; }
                else if b == b'(' || b == b'{' || b == b'<' { pdelta += 1; }
                else if b == b')' || b == b'}' || b == b'>' { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim().to_string();
            if code.is_empty() || code.starts_with('#') { continue; }
            per_line_code[ln] = code.clone();
            per_line_pdelta[ln] = pdelta;

            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.' || cb[j] == b'\'') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let q = cb[j];
                    j += 1;
                    while j < cb.len() {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        if cb[j] == q { j += 1; break; }
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let mut norm = String::new();
                    norm.push(cb[j] as char);
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) {
                            norm.push(cb[j] as char);
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            norm.push('.');
                            j += 1;
                        } else if cb[j] == b':' && j + 2 < cb.len() && cb[j + 1] == b':' && is_id_start(cb[j + 2]) {
                            norm.push('.');
                            j += 2;
                        } else if cb[j] == b'-' && j + 2 < cb.len() && cb[j + 1] == b'>' && is_id_start(cb[j + 2]) {
                            norm.push('.');
                            j += 2;
                        } else {
                            break;
                        }
                    }
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    // Allow template args `<...>` before `(`
                    if kf < cb.len() && cb[kf] == b'<' {
                        let mut k2 = kf + 1;
                        let mut ad = 1i32;
                        while k2 < cb.len() && ad > 0 {
                            if cb[k2] == b'<' { ad += 1; }
                            else if cb[k2] == b'>' { ad -= 1; }
                            k2 += 1;
                        }
                        if ad == 0 {
                            let mut k3 = k2;
                            while k3 < cb.len() && (cb[k3] == b' ' || cb[k3] == b'\t') { k3 += 1; }
                            if k3 < cb.len() && cb[k3] == b'(' { kf = k3; }
                        }
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(norm.as_str(), "if"|"while"|"for"|"switch"|"catch"|"return"|"sizeof"|"decltype"|"static_assert") {
                            let mut cands: Vec<String> = vec![norm.clone()];
                            let segs: Vec<&str> = norm.split('.').collect();
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if norm.contains('.') {
                        let mut prefix = String::new();
                        for (pi, seg) in norm.split('.').enumerate() {
                            if seg.is_empty() { continue; }
                            if pi > 0 { prefix.push('.'); }
                            prefix.push_str(seg);
                            if prefix != norm {
                                let mut np = r#"["n","#.to_string();
                                push_string(&mut np, &prefix);
                                np.push(']');
                                toks.push(np);
                            }
                            let mut ns = r#"["n","#.to_string();
                            push_string(&mut ns, seg);
                            ns.push(']');
                            toks.push(ns);
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;

            // `a.b = [new] callee(...)` and bare `var = [new] CapitalizedCallee(...)` var bindings
            if let Some(ep) = code.find('=') {
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') && next != b'=' {
                    let lhs = code[..ep].trim();
                    let rhs = code[ep + 1..].trim();
                    let dotted_lhs = lhs.contains('.') && !lhs.contains(' ') && !lhs.contains('(');
                    let bare_lhs = !lhs.is_empty()
                        && is_id_start(lhs.as_bytes()[0])
                        && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                    if dotted_lhs || bare_lhs {
                        let rhs_body = rhs.strip_prefix("new ").map(str::trim_start).unwrap_or(rhs);
                        if let Some(lp) = rhs_body.find('(') {
                            let raw_callee = rhs_body[..lp].trim();
                            let callee = raw_callee.replace("::", ".").replace("->", ".");
                            let valid_callee = !callee.is_empty()
                                && is_id_start(callee.as_bytes()[0])
                                && callee.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'));
                            if valid_callee && (dotted_lhs || callee.as_bytes()[0].is_ascii_uppercase()) {
                                *scanned_var_counts.entry((lhs.to_string(), callee)).or_insert(0) += 1;
                            }
                        }
                    }
                }
            }
        }
        if !scanned_var_counts.is_empty() {
            let mut existing_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
            for pair in &self.facts.vars {
                *existing_var_counts.entry(pair.clone()).or_insert(0) += 1;
            }
            for (pair, need) in scanned_var_counts {
                let have = existing_var_counts.get(&pair).copied().unwrap_or(0);
                for _ in have..need {
                    self.facts.vars.push(pair.clone());
                }
            }
        }

        // 3. C++ a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "throw" | "if" | "else" | "for" | "while" | "switch"
                    | "try" | "catch" | "sizeof" | "decltype" | "static_assert"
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
            for t in &per_line_tokens[ln] {


                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            // Gather continuation lines until ';' or '}' (up to 60 lines)
            let mut cur = ln + 1;
            let max_cur = (ln + 60).min(n_lines);
            let mut prev_ended = code.ends_with(';') || code.ends_with('}');
            while cur <= max_cur && !prev_ended {
                let cc_line = per_line_code[cur].as_str();
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                if cc_line.ends_with(';') || cc_line.ends_with('}') { prev_ended = true; }
                cur += 1;
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            // Assignment events (`=`, `using X = ...`, `operator=`)
            if let Some(ep) = code.find('=') {
                let cb = code.as_bytes();
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                    let lhs = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '+'|'-'|'*'|'/'|'%'|'&'|'|'|'^')).trim_end();
                    let lb = lhs.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                    let nm = lhs[li..].trim_matches('.').to_string();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &nm);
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
            if code.starts_with("return ") || code == "return;" || code.contains(" return ") {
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
        // Operator overloads, constructors and destructors are invoked by
        // syntax, not by a call expression. A same-file overload is referenced
        // from the operator's use, a constructor from the object it builds
        // (by arity when the argument count is known), and a user-declared
        // destructor is rooted from its owner because the runtime calls it at
        // scope exit.
        let classes: Vec<(String, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, symbol)| symbol.kind == KIND_CLASS && !symbol.name.is_empty())
            .map(|(position, symbol)| (symbol.name.clone(), position))
            .collect();
        let methods: Vec<(String, String, usize, Vec<String>)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, symbol)| symbol.kind == KIND_FUNCTION && !symbol.owner.is_empty())
            .map(|(position, symbol)| (symbol.owner.clone(), symbol.name.clone(), position, symbol.params.clone()))
            .collect();
        fn add_ref(symbols: &mut [crate::facts::Symbol], symbol: usize, path: &str, line: u32) {
            let call = crate::facts::Call { path: path.to_string(), line };
            if !symbols[symbol].calls.iter().any(|seen| seen.path == call.path && seen.line == call.line) {
                symbols[symbol].calls.push(call);
            }
        }
        for (idx, raw_line) in src_str.lines().enumerate() {
            let lno = (idx + 1) as u32;
            let code = raw_line.split("//").next().unwrap_or(raw_line);
            let mut line = String::new();
            let mut quote: Option<char> = None;
            let mut escape = false;
            for ch in code.chars() {
                if let Some(q) = quote {
                    if escape {
                        escape = false;
                    } else if ch == '\\' {
                        escape = true;
                    } else if ch == q {
                        quote = None;
                    }
                    line.push(' ');
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    line.push(' ');
                } else {
                    line.push(ch);
                }
            }
            if line.trim().is_empty() || line.contains("operator") {
                continue;
            }
            let owner = self
                .facts
                .symbols
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, symbol)| symbol.line <= lno && lno <= symbol.end_line)
                .max_by_key(|(_, symbol)| symbol.line)
                .map(|(position, _)| position)
                .unwrap_or(0);
            for (_, name, method, _) in &methods {
                if !name.starts_with("operator") {
                    continue;
                }
                let token = name.trim_start_matches("operator");
                let token = match token {
                    "[]" => "[",
                    "()" => "(",
                    other => other,
                };
                if token.is_empty() || !line.contains(token) {
                    continue;
                }
                // A builtin `int + int` is not the overload: only a line that
                // names a same-file class can be an overload use.
                if token == "+" && !classes.iter().any(|(class, _)| line.contains(class.as_str())) {
                    continue;
                }
                // `Num d = a + b;` is an initialisation, not `operator=`:
                // an assignment target is a lone name before the `=`.
                if token == "=" {
                    let head = line.split('=').next().unwrap_or("").trim();
                    if head.contains(char::is_whitespace) {
                        continue;
                    }
                }
                add_ref(&mut self.facts.symbols, owner, name, lno);
                let _ = method;
            }
            let trimmed = line.trim();
            for (class, class_symbol) in &classes {
                let mut from = 0;
                while let Some(found) = line[from..].find(class.as_str()) {
                    let start = from + found;
                    let end = start + class.len();
                    from = end;
                    let before = line[..start].trim_end();
                    let after = line[end..].trim_start();
                    if before.ends_with('.') || before.ends_with("->") {
                        continue;
                    }
                    if after.starts_with("::") {
                        continue;
                    }
                    // The class definition itself declares, it does not use.
                    if after.starts_with('{') || (after.starts_with(':') && trimmed.starts_with(class.as_str())) {
                        continue;
                    }
                    let mut arity: Option<usize> = None;
                    if let Some(rest) = after.strip_prefix('(') {
                        let inner = rest.split(')').next().unwrap_or("");
                        arity = Some(if inner.trim().is_empty() { 0 } else { inner.matches(',').count() + 1 });
                    } else if after.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_') {
                        let tail = after.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).nth(1).unwrap_or("").trim_start();
                        if tail.is_empty() {
                            arity = Some(0);
                        } else if let Some(rest) = tail.strip_prefix('(') {
                            let inner = rest.split(')').next().unwrap_or("");
                            arity = Some(if inner.trim().is_empty() { 0 } else { inner.matches(',').count() + 1 });
                        }
                    }
                    if let Some(arity) = arity {
                        let matching: Vec<&(String, String, usize, Vec<String>)> = methods
                            .iter()
                            .filter(|(owner, name, _, params)| owner == class && name == class && params.len() == arity)
                            .collect();
                        for (_, name, method, _) in matching {
                            add_ref(&mut self.facts.symbols, *class_symbol, name, lno);
                            let _ = method;
                        }
                    }
                }
            }
        }
        for (owner, name, method, _) in &methods {
            if !name.starts_with('~') {
                continue;
            }
            if let Some((_, class_symbol)) = classes.iter().find(|(class, _)| class == owner) {
                let line = self.facts.symbols[*method].line;
                add_ref(&mut self.facts.symbols, *class_symbol, name, line);
            }
        }
    }

    pub(crate) fn augment_cpp_r37(&mut self) {
        self.augment_c_type_refs();
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_cpp_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut in_sq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_dq || in_sq) { i += 2; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if !in_dq && !in_sq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_cpp_idents = |s: &str| -> Vec<String> {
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
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: `new ClassName(...)` / `new ns::ClassName(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            if let Some(pos) = clean.find("new ") {
                let rest = clean[pos + 4..].trim_start();
                let cls: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':').collect();
                if !cls.is_empty() && cls.as_bytes()[0].is_ascii_alphabetic() {
                    let dotted = cls.replace("::", ".");
                    let leaf = dotted.rsplit('.').next().unwrap_or(&dotted).to_string();
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    for nm in [dotted, leaf] {
                        let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == nm);
                        if !has {
                            self.facts.symbols[owner_idx].calls.push(Call { path: nm, line: lno });
                        }
                    }
                }
            }
        }

        // A2: `->Method(` / `.Method(` / `::Fn(` calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let b = clean.as_bytes();
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'(' && i > 0 {
                    let mut st = i;
                    while st > 0 && (b[st - 1].is_ascii_alphanumeric() || b[st - 1] == b'_') { st -= 1; }
                    if i > st && b[st].is_ascii_alphabetic() {
                        let w = &clean[st..i];
                        if st >= 2 && ((b[st - 2] == b'-' && b[st - 1] == b'>') || (b[st - 2] == b':' && b[st - 1] == b':')) || (st >= 1 && b[st - 1] == b'.') {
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

        // A3: `namespace` / `NLOHMANN_JSON_NAMESPACE_BEGIN` / header-level expression events
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("namespace ") || tr.contains("NAMESPACE_BEGIN") || tr.starts_with("inline namespace ") {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 20) {
                    let c = strip_cpp_comment(lines_v[j]);
                    for id in extract_cpp_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A4: `static const Type var = expr;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with("static ") || tr.starts_with("constexpr ") || tr.starts_with("const ")) && tr.contains('=') && !tr.contains("==") {
                if let Some((lhs, rhs)) = tr.split_once('=') {
                    let target = lhs.split_whitespace().last().unwrap_or("").trim_start_matches('*').trim_start_matches('&').trim_end_matches("[]");
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ids = extract_cpp_idents(rhs);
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

        // A5: `using` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("using ") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A6: `template <...>`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("template<") || tr.starts_with("template <") {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 5) {
                    let c = strip_cpp_comment(lines_v[j]);
                    for id in extract_cpp_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A7: `static_assert(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("static_assert(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A8: `#include`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("#include ") {
                let h = rest.trim().trim_matches(|c| c == '<' || c == '>' || c == '"');
                if !h.is_empty() {
                    let alias = h.rsplit('/').next().unwrap_or(h).to_string();
                    let exists = self.facts.imports.iter().any(|im| im.module == h);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: h.to_string(),
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A9: GoogleTest `TEST(` / `TEST_F(` / `TEST_P(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("TEST(") || tr.starts_with("TEST_F(") || tr.starts_with("TEST_P(") || tr.starts_with("TYPED_TEST(") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: `EXPECT_*(` / `ASSERT_*(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("EXPECT_") || tr.starts_with("ASSERT_") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `enum class` / `enum struct`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("enum class ") || tr.starts_with("enum struct ") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: C++ named casts
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("static_cast<") || tr.contains("reinterpret_cast<") || tr.contains("dynamic_cast<") || tr.contains("const_cast<") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `std::move` / `std::forward` / `std::make_unique` / `std::make_shared`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("std::move(") || tr.contains("std::forward<") || tr.contains("std::make_unique<") || tr.contains("std::make_shared<") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: range-based for loop
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for (") && tr.contains(" : ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `catch (` / `throw `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("catch (") || tr.starts_with("throw ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `override` / `final` / `noexcept`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.ends_with(" override {") || tr.ends_with(" noexcept {") || tr.ends_with(" final {") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `friend `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("friend ") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `typedef `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("typedef ") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `delete ` / `delete[] `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("delete ") || tr.starts_with("delete[] ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: lambda expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("[&](") || tr.contains("[=](") || tr.contains("[this](") || tr.contains("[](") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: `switch (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("switch (") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `decltype(` / `sizeof(` / `alignof(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("decltype(") || tr.contains("alignof(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `operator` overloads
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("operator==") || tr.contains("operator!=") || tr.contains("operator()") || tr.contains("operator[]") {
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `extern "C"`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("extern \"C\"") {
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A25: `assert(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cpp_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("assert(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_cpp_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // CPP_R37_NEXT
    }
}
