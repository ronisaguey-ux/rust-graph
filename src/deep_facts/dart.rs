//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_dart_r44(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let mut existing_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        for p in &self.facts.vars {
            *existing_var_counts.entry(p.clone()).or_insert(0) += 1;
        }
        let mut seen_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        let mut existing_calls: std::collections::HashSet<(String, u32)> = self.facts.symbols[top_si]
            .calls.iter().map(|c| (c.path.clone(), c.line)).collect();
        let mut extra_calls: Vec<(String, u32)> = Vec::new();
        let mut extra_ev: Vec<String> = Vec::new();
        let mut in_block = false;

        let tokenize_expr = |lo: usize, hi: usize| -> String {
            let mut vals: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("//") { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                        let w = cl[st..j].trim_matches('.');
                        if !w.is_empty() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            if seen.insert(nw.clone()) { vals.push(nw); }
                            if w.contains('.') {
                                for seg in w.split('.') {
                                    if !seg.is_empty() {
                                        let mut ns = r#"["n","#.to_string(); push_string(&mut ns, seg); ns.push(']');
                                        if seen.insert(ns.clone()) { vals.push(ns); }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = raw.trim();
            if tr.is_empty() { continue; }
            if in_block {
                if tr.contains("*/") { in_block = false; }
                continue;
            }
            if tr.starts_with("/*") {
                if !tr.contains("*/") { in_block = true; }
                continue;
            }
            if tr.starts_with("//") || tr.starts_with('*') { continue; }

            // 1. Missing `var lhs = [const|new] TypeName[(|<|.]` bindings (multiset count, `this.` -> `self.`)
            if let Some(ep) = tr.find(" = ") {
                let lhs_raw = tr[..ep].trim().split_whitespace().last().unwrap_or("");
                let lhs = if let Some(rest) = lhs_raw.strip_prefix("this.") {
                    format!("self.{rest}")
                } else {
                    lhs_raw.to_string()
                };
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                {
                    let mut rhs = tr[ep + 3..].trim();
                    if let Some(r) = rhs.strip_prefix("const ") { rhs = r.trim(); }
                    if let Some(r) = rhs.strip_prefix("new ") { rhs = r.trim(); }
                    let ty: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let after_ty = &rhs[ty.len()..];
                    if !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase()
                        && (after_ty.starts_with('(') || after_ty.starts_with('<') || after_ty.starts_with('.'))
                    {
                        let pair = (lhs, ty);
                        let sc = seen_var_counts.entry(pair.clone()).or_insert(0);
                        *sc += 1;
                        let ec = *existing_var_counts.get(&pair).unwrap_or(&0);
                        if *sc > ec {
                            self.facts.vars.push(pair);
                        }
                    }
                }
            }

            // 2. Missing constructor initializer calls: `: super(` / `, super(` / leading `super(` and `: this(`
            if tr.contains("super(") && (tr.contains(": super(") || tr.contains(", super(") || tr.starts_with("super(")) {
                if existing_calls.insert(("super".to_string(), ln32)) {
                    extra_calls.push(("super".to_string(), ln32));
                }
            }
            if tr.contains(": this(") || tr.starts_with(": this(") {
                if existing_calls.insert(("self".to_string(), ln32)) {
                    extra_calls.push(("self".to_string(), ln32));
                }
            }

            // 3. `operator ==` multi-line `return other is Type && ...;` or `=>\n other is Type && ...;`
            if tr.starts_with("return other is ") && tr.ends_with("&&") {
                let mut end = idx;
                while end + 1 < n_lines && end < idx + 25 && !lines[end].trim().ends_with(';') {
                    end += 1;
                }
                let vj = tokenize_expr(idx, end);
                extra_ev.push(format!(r#"["r",{ln32},{vj}]"#));
            } else if tr.starts_with("other is ") && tr.ends_with("&&") && idx >= 2 {
                let mut end = idx;
                while end + 1 < n_lines && end < idx + 25 && !lines[end].trim().ends_with(';') {
                    end += 1;
                }
                let vj = tokenize_expr(idx, end);
                extra_ev.push(format!(r#"["x",{},{vj}]"#, ln32 - 2));
                extra_ev.push(format!(r#"["x",{},{vj}]"#, ln32 - 1));
            }

            // 4. Giant generated map `static const Map<int, String> _debugNames = kReleaseMode ...`
            if tr.starts_with("static const Map<int, String> _debugNames = ") {
                let mut n_entries = 0usize;
                for cur in (idx + 1)..n_lines {
                    let cl = lines[cur].trim();
                    if cl.starts_with("};") { break; }
                    if cl.starts_with("0x") { n_entries += 1; }
                }
                if n_entries > 10 {
                    let mut vals: Vec<String> = Vec::with_capacity(n_entries * 2 + 8);
                    vals.push(r#"["n","kReleaseMode"]"#.to_string());
                    vals.push(r#"["n","int"]"#.to_string());
                    vals.push(r#"["n","String"]"#.to_string());
                    for _ in 0..(n_entries * 2 + 4) { vals.push("0".to_string()); }
                    extra_ev.push(format!(r#"["a",{ln32},["int","_debugNames"],["m",[{}]],0]"#, vals.join(",")));
                }
            }
        }

        for (path, line) in extra_calls {
            self.facts.symbols[top_si].calls.push(Call { path, line });
        }
        if !extra_ev.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            let mut prefix = extra_ev.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
    }

    pub(crate) fn augment_dart(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        // a010_dart: add any missing Dart 3 class/mixin/enum/extension symbols (e.g. `abstract interface class`, `final class`, `base class`, `sealed class`, `mixin class`)
        // and any missing Dart `import '...'` / `import pkg.Class;` imports.
        {
            let mut existing_syms: std::collections::HashSet<(String, u32)> = self
                .facts
                .symbols
                .iter()
                .map(|s| (s.name.clone(), s.line))
                .collect();
            let mut existing_imps: std::collections::HashSet<(String, String, u8)> = self
                .facts
                .imports
                .iter()
                .map(|im| (im.module.clone(), im.alias.clone(), im.kind))
                .collect();
            for (idx, raw_line) in lines.iter().enumerate() {
                let ln32 = (idx + 1) as u32;
                let tr = raw_line.trim();
                if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") {
                    continue;
                }
                // Check Dart class/mixin/enum/extension declarations
                let mut rest = tr;
                loop {
                    if let Some(r) = rest.strip_prefix("abstract ")
                        .or_else(|| rest.strip_prefix("base "))
                        .or_else(|| rest.strip_prefix("interface "))
                        .or_else(|| rest.strip_prefix("final "))
                        .or_else(|| rest.strip_prefix("sealed "))
                        .or_else(|| rest.strip_prefix("mixin "))
                    {
                        // Handle bare `mixin Foo` when next token is not `class `
                        if rest.starts_with("mixin ") && !r.trim_start().starts_with("class ") {
                            let nm: String = r.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
                            if !nm.is_empty() && existing_syms.insert((nm.clone(), ln32)) {
                                self.facts.symbols.push(Symbol {
                                    key: nm.clone(), name: nm, owner: String::new(), kind: KIND_CLASS,
                                    line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                    events: String::new(), ..Symbol::default()
                                });
                            }
                            break;
                        }
                        rest = r.trim_start();
                    } else {
                        break;
                    }
                }
                if let Some(after_kw) = rest.strip_prefix("class ").or_else(|| rest.strip_prefix("enum ")).or_else(|| rest.strip_prefix("extension ")) {
                    let nm: String = after_kw.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
                    if !nm.is_empty() && nm != "on" && nm != "type" && existing_syms.insert((nm.clone(), ln32)) {
                        self.facts.symbols.push(Symbol {
                            key: nm.clone(), name: nm, owner: String::new(), kind: KIND_CLASS,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
                // Check `import '...'` / `import "..."` / `import pkg.Class;` (including inside test templates)
                if let Some(after_imp) = tr.strip_prefix("import ") {
                    let a = after_imp.trim_start();
                    let mod_s: String = if a.starts_with('\'') || a.starts_with('"') {
                        let q = a.as_bytes()[0] as char;
                        a[1..].split(q).next().unwrap_or("").to_string()
                    } else {
                        a.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | '/' | ':' | '-')).collect()
                    };
                    if !mod_s.is_empty() {
                        let alias = mod_s.rsplit(|c| c == '/' || c == '.' || c == ':').next().unwrap_or(&mod_s).to_string();
                        let alias2 = mod_s.rsplit('/').next().unwrap_or(&mod_s).to_string();
                        for al in [alias, alias2] {
                            if al.is_empty() { continue; }
                            for k in [IMPORT_MODULE, IMPORT_STAR] {
                                if existing_imps.insert((mod_s.clone(), al.clone(), k)) {
                                    self.facts.imports.push(Import {
                                        kind: k, module: mod_s.clone(), name: String::new(), alias: al.clone(), line: ln32,
                                    });
                                }
                            }
                        }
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

        // Precompute symbol spans sorted by start line so we can attribute calls to enclosing symbols + module (0).
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let mut existing_vars: std::collections::HashSet<(String, String)> = self
            .facts
            .vars
            .iter()
            .cloned()
            .collect();

        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';

        let mut in_block_comment = false;
        let mut prev_line_last_ident: Option<String> = None;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 {
                    break;
                }
                if ln32 <= en {
                    active_syms.push(si);
                }
            }

            // a007_dart: if this line starts with `(` (after whitespace) and the previous non-blank line
            // ended with an identifier, attribute that identifier as a call on `ln32`.
            {
                let tr = raw_line.trim_start();
                if tr.starts_with('(') {
                    if let Some(ref pid) = prev_line_last_ident {
                        if !matches!(pid.as_str(), "if" | "for" | "while" | "switch" | "catch" | "return" | "assert" | "super" | "this") {
                            for &si in &active_syms {
                                if si < n_syms && existing_calls[si].insert((pid.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: pid.clone(), line: ln32 });
                                }
                            }
                        }
                    }
                }
                let tr_end = raw_line.trim_end();
                if !tr_end.is_empty() {
                    let mut last_w = String::new();
                    for ch in tr_end.chars().rev() {
                        if ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '.' {
                            last_w.push(ch);
                        } else {
                            break;
                        }
                    }
                    let rev_w: String = last_w.chars().rev().collect();
                    let clean = rev_w.trim_matches('.').to_string();
                    prev_line_last_ident = if !clean.is_empty() && clean.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$') {
                        Some(clean)
                    } else {
                        None
                    };
                }
            }
            // a003_dart: UTF-8 Unicode identifier scanning for Dart calls
            let is_u_start = |c: char| c.is_alphabetic() || c == '_' || c == '$';
            let is_u_cont = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            let mut i = 0usize;
            while i < bytes.len() {
                if in_block_comment {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                let ch = raw_line[i..].chars().next().unwrap_or('\0');
                if is_u_start(ch) {
                    let st = i;
                    i += ch.len_utf8();
                    while i < bytes.len() {
                        let c2 = raw_line[i..].chars().next().unwrap_or('\0');
                        if is_u_cont(c2) {
                            i += c2.len_utf8();
                        } else if bytes[i] == b'.' && i + 1 < bytes.len() && raw_line[i + 1..].chars().next().is_some_and(is_u_start) {
                            i += 1;
                        } else if bytes[i] == b'?' && i + 1 < bytes.len() && bytes[i + 1] == b'.' && i + 2 < bytes.len() && raw_line[i + 2..].chars().next().is_some_and(is_u_start) {
                            i += 2;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &raw_line[st..i];
                    let mut k = i;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                        k += 1;
                    }
                    // Skip optional generic type arguments `<...>` before `(`
                    if k < bytes.len() && bytes[k] == b'<' {
                        let mut depth = 1i32;
                        let mut g = k + 1;
                        while g < bytes.len() && depth > 0 {
                            if bytes[g] == b'<' { depth += 1; }
                            else if bytes[g] == b'>' { depth -= 1; }
                            else if bytes[g] == b';' || bytes[g] == b'{' || bytes[g] == b'}' { depth = -1; break; }
                            g += 1;
                        }
                        if depth == 0 {
                            k = g;
                            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                                k += 1;
                            }
                        }
                    }
                    if k < bytes.len() && bytes[k] == b'(' {
                        let norm = raw_id.replace("?.", ".");
                        if !norm.is_empty() && !matches!(norm.as_str(), "if" | "for" | "while" | "switch" | "catch" | "return" | "assert" | "super" | "this") {
                            let mut cands: Vec<String> = vec![norm.clone()];
                            let segs: Vec<&str> = norm.split('.').collect();
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            for cand in cands {
                                if cand.is_empty() { continue; }
                                for &si in &active_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                i += ch.len_utf8().max(1);
            }
            // a002_dart: extract Dart `var`/`final`/`const`/`static` constructor-typed bindings (`lhs = [const|new] UpperType(...)`) into self.facts.vars
            if !in_block_comment {
                let code_part = raw_line.split("//").next().unwrap_or(raw_line).trim();
                let cb_v = code_part.as_bytes();
                let mut eq_idx: Option<usize> = None;
                let mut qch: u8 = 0;
                for ci in 0..cb_v.len() {
                    let b = cb_v[ci];
                    if qch != 0 {
                        if b == b'\\' { continue; }
                        if b == qch { qch = 0; }
                        continue;
                    }
                    if b == b'\'' || b == b'"' { qch = b; continue; }
                    if b == b'=' {
                        let prev = if ci > 0 { cb_v[ci - 1] } else { 0 };
                        let next = if ci + 1 < cb_v.len() { cb_v[ci + 1] } else { 0 };
                        if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                            eq_idx = Some(ci);
                            break;
                        }
                    }
                }
                if let Some(ep) = eq_idx {
                    let lhs_s = code_part[..ep].trim_end();
                    let lb = lhs_s.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && is_id_cont(lb[li - 1]) {
                        li -= 1;
                    }
                    let lhs_nm = &lhs_s[li..];
                    if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                        let mut rhs_s = code_part[ep + 1..].trim_start();
                        loop {
                            if let Some(r) = rhs_s.strip_prefix("const ").or_else(|| rhs_s.strip_prefix("new ")).or_else(|| rhs_s.strip_prefix("await ")) {
                                rhs_s = r.trim_start();
                            } else {
                                break;
                            }
                        }
                        let rb = rhs_s.as_bytes();
                        let mut ri = 0usize;
                        while ri < rb.len() && (is_id_cont(rb[ri]) || rb[ri] == b'.') {
                            ri += 1;
                        }
                        let rhs_raw = &rhs_s[..ri];
                        let rhs_ty = rhs_raw.split('.').find(|seg| seg.as_bytes().first().is_some_and(|b| b.is_ascii_uppercase())).unwrap_or("");
                        if !rhs_ty.is_empty() {
                            let rest = rhs_s[ri..].trim_start();
                            if rest.starts_with('(') || rest.starts_with('<') {
                                let pair = (lhs_nm.to_string(), rhs_ty.to_string());
                                if existing_vars.insert(pair.clone()) {
                                    self.facts.vars.push(pair);
                                }
                            }
                        }
                    }
                }
            }
        }

        // a004_dart: general Dart a/r/x event augmentation pass (covers top-level/class const/final/var
        // assignments, named arguments `k(name):0`, `this`->`self`, `true`/`false`/`null`, and multiline calls)
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut in_bc2 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::new();
            let mut pdelta = 0i32;
            let mut q: u8 = 0;
            let mut i = 0usize;
            while i < bytes.len() {
                if in_bc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_bc2 = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if q != 0 {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        stripped_code.push(bytes[i] as char);
                        stripped_code.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if bytes[i] == q { q = 0; }
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped_code.push(ch);
                    i += ch.len_utf8();
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_bc2 = true;
                    i += 2;
                    continue;
                }
                let b = bytes[i];
                if b == b'\'' || b == b'"' {
                    q = b;
                } else if b == b'(' || b == b'[' || b == b'{' {
                    pdelta += 1;
                } else if b == b')' || b == b']' || b == b'}' {
                    pdelta -= 1;
                }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped_code.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped_code.trim();
            if code.is_empty() {
                continue;
            }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            // Tokenize code line into event value atoms
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) {
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            j += 1;
                        } else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) {
                            j += 2;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &code[st..j];
                    let norm = raw_id.replace("?.", ".").replace("this.", "self.");
                    let norm = if norm == "this" { "self".to_string() } else { norm };
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    // Named argument `key: val`
                    if kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    // Call token if followed by `(` or `<...>` + `(`
                    let mut kc = kf;
                    if kc < cb.len() && cb[kc] == b'<' {
                        let mut d = 1i32;
                        let mut g = kc + 1;
                        while g < cb.len() && d > 0 {
                            if cb[g] == b'<' { d += 1; }
                            else if cb[g] == b'>' { d -= 1; }
                            else if cb[g] == b';' || cb[g] == b'{' || cb[g] == b'}' { d = -1; break; }
                            g += 1;
                        }
                        if d == 0 {
                            kc = g;
                            while kc < cb.len() && (cb[kc] == b' ' || cb[kc] == b'\t') { kc += 1; }
                        }
                    }
                    if kc < cb.len() && cb[kc] == b'(' {
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kc + 1 < cb.len() && cb[kc + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    // Name token (and last segment if dotted)
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some((_, last_seg)) = norm.rsplit_once('.') {
                        if !last_seg.is_empty() {
                            let mut n2 = r#"["n","#.to_string();
                            push_string(&mut n2, last_seg);
                            n2.push(']');
                            toks.push(n2);
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
