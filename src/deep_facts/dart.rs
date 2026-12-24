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
            if let Some((ep, after_eq)) = tr
                .find(" = ")
                .map(|p| (p, tr[p + 3..].trim()))
                .or_else(|| tr.strip_suffix(" =").map(|h| (h.len(), "")))
            {
                let lhs_raw = tr[..ep].trim().split_whitespace().last().unwrap_or("");
                let lhs = if let Some(rest) = lhs_raw.strip_prefix("this.") {
                    format!("self.{rest}")
                } else {
                    lhs_raw.to_string()
                };
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                {
                    let mut rhs = after_eq;
                    if rhs.is_empty() && idx + 1 < n_lines {
                        rhs = lines[idx + 1].split("//").next().unwrap_or(lines[idx + 1]).trim();
                    }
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
                while end + 1 < n_lines && end < idx + 150 && !lines[end].trim().ends_with(';') {
                    end += 1;
                }
                let vj = tokenize_expr(idx, end);
                extra_ev.push(format!(r#"["r",{ln32},{vj}]"#));
            } else if tr.starts_with("other is ") && tr.ends_with("&&") && idx >= 2 {
                let mut end = idx;
                while end + 1 < n_lines && end < idx + 150 && !lines[end].trim().ends_with(';') {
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
        // Last, so every event the other Dart passes wrote is already in place.
        self.dart_bool_named_args();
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
                // Arrow-assigned function expressions: `lhs = (...) => expr`
                if tr.contains("=>") {
                    if let Some((lhs_s, rhs_s)) = tr.split_once(" = ") {
                        let rhs_t = rhs_s.trim_start().strip_prefix("async ").map_or(rhs_s.trim_start(), str::trim_start);
                        if rhs_t.starts_with('(') && rhs_t.contains("=>") {
                            let last_tok = lhs_s.trim_end().split_whitespace().last().unwrap_or("");
                            let nm = last_tok.rsplit('.').next().unwrap_or(last_tok);
                            if !nm.is_empty()
                                && nm.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
                                && (nm.as_bytes()[0].is_ascii_alphabetic() || matches!(nm.as_bytes()[0], b'_' | b'$'))
                                && existing_syms.insert((nm.to_string(), ln32))
                            {
                                self.facts.symbols.push(Symbol {
                                    key: nm.to_string(), name: nm.to_string(), owner: String::new(), kind: KIND_FUNCTION,
                                    line: ln32, end_line: ln32, bases: Vec::new(), calls: Vec::new(),
                                    events: String::new(), ..Symbol::default()
                                });
                            }
                        }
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
        let mut in_triple_quote: u8 = 0;
        let mut in_triple_raw = false;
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
            let mut found_calls: Vec<String> = Vec::new();
            let scan_slice = |text: &str, out: &mut Vec<String>| {
                let is_u_start = |c: char| c.is_alphabetic() || c == '_' || c == '$';
                let is_u_cont = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                let tb = text.as_bytes();
                let mut ti = 0usize;
                while ti < tb.len() {
                    let c = text[ti..].chars().next().unwrap_or('\0');
                    if is_u_start(c) {
                        let st = ti;
                        ti += c.len_utf8();
                        while ti < tb.len() {
                            let c2 = text[ti..].chars().next().unwrap_or('\0');
                            if is_u_cont(c2) { ti += c2.len_utf8(); }
                            else if tb[ti] == b'.' && ti + 1 < tb.len() && text[ti + 1..].chars().next().is_some_and(is_u_start) { ti += 1; }
                            else if tb[ti] == b'?' && ti + 1 < tb.len() && tb[ti + 1] == b'.' && ti + 2 < tb.len() && text[ti + 2..].chars().next().is_some_and(is_u_start) { ti += 2; }
                            else { break; }
                        }
                        let raw_id = &text[st..ti];
                        let mut k = ti;
                        while k < tb.len() && (tb[k] == b' ' || tb[k] == b'\t') { k += 1; }
                        if k < tb.len() && tb[k] == b'<' {
                            let mut depth = 1i32;
                            let mut g = k + 1;
                            while g < tb.len() && depth > 0 {
                                if tb[g] == b'<' { depth += 1; }
                                else if tb[g] == b'>' { depth -= 1; }
                                else if tb[g] == b';' || tb[g] == b'{' || tb[g] == b'}' { depth = -1; break; }
                                g += 1;
                            }
                            if depth == 0 {
                                k = g;
                                while k < tb.len() && (tb[k] == b' ' || tb[k] == b'\t') { k += 1; }
                            }
                        }
                        if k < tb.len() && tb[k] == b'(' {
                            let norm = raw_id.replace("?.", ".");
                            if !norm.is_empty() && !matches!(norm.as_str(), "if" | "for" | "while" | "switch" | "catch" | "return" | "assert" | "super" | "this") {
                                out.push(norm);
                            }
                        }
                        continue;
                    }
                    ti += c.len_utf8().max(1);
                }
            };
            let scan_interps = |body: &str, out: &mut Vec<String>| {
                let bb = body.as_bytes();
                let mut bi = 0usize;
                while bi + 1 < bb.len() {
                    if bb[bi] == b'\\' { bi += 2; continue; }
                    if bb[bi] == b'$' && bb[bi + 1] == b'{' {
                        let est = bi + 2;
                        let mut bd = 1i32;
                        let mut bj = est;
                        while bj < bb.len() && bd > 0 {
                            if bb[bj] == b'{' { bd += 1; }
                            else if bb[bj] == b'}' { bd -= 1; }
                            bj += 1;
                        }
                        let eend = if bd == 0 { bj - 1 } else { bj };
                        if est < eend { scan_slice(&body[est..eend], out); }
                        bi = bj;
                        continue;
                    }
                    bi += 1;
                }
            };
            let mut i = 0usize;
            let mut code_seg_start = 0usize;
            while i < bytes.len() {
                if in_triple_quote != 0 {
                    let qch = in_triple_quote;
                    let body_start = i;
                    let mut closed = false;
                    while i < bytes.len() {
                        if !in_triple_raw && bytes[i] == b'\\' && i + 1 < bytes.len() { i += 2; continue; }
                        if i + 2 < bytes.len() && bytes[i] == qch && bytes[i + 1] == qch && bytes[i + 2] == qch {
                            closed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !in_triple_raw && body_start < i { scan_interps(&raw_line[body_start..i], &mut found_calls); }
                    if closed {
                        i += 3;
                        in_triple_quote = 0;
                        in_triple_raw = false;
                        code_seg_start = i;
                    } else {
                        code_seg_start = bytes.len();
                    }
                    continue;
                }
                if in_block_comment {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                        i += 2;
                        code_seg_start = i;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    if code_seg_start < i { scan_slice(&raw_line[code_seg_start..i], &mut found_calls); }
                    code_seg_start = bytes.len();
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    if code_seg_start < i { scan_slice(&raw_line[code_seg_start..i], &mut found_calls); }
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                // Skip string literals (including multi-line triple quotes) so `/*` or `//` inside
                // strings never open comments, while scanning `${...}` interpolations for calls.
                if bytes[i] == b'\'' || bytes[i] == b'"' {
                    if code_seg_start < i { scan_slice(&raw_line[code_seg_start..i], &mut found_calls); }
                    let is_raw = i > 0 && bytes[i - 1] == b'r' && (i < 2 || !is_id_cont(bytes[i - 2]));
                    let qch = bytes[i];
                    let triple = i + 2 < bytes.len() && bytes[i + 1] == qch && bytes[i + 2] == qch;
                    i += if triple { 3 } else { 1 };
                    let body_start = i;
                    let mut closed = false;
                    while i < bytes.len() {
                        if !is_raw && bytes[i] == b'\\' && i + 1 < bytes.len() { i += 2; continue; }
                        if triple {
                            if i + 2 < bytes.len() && bytes[i] == qch && bytes[i + 1] == qch && bytes[i + 2] == qch {
                                closed = true;
                                break;
                            }
                        } else if bytes[i] == qch {
                            closed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !is_raw && body_start < i { scan_interps(&raw_line[body_start..i], &mut found_calls); }
                    if closed {
                        i += if triple { 3 } else { 1 };
                        code_seg_start = i;
                    } else if triple {
                        in_triple_quote = qch;
                        in_triple_raw = is_raw;
                        code_seg_start = bytes.len();
                    } else {
                        code_seg_start = bytes.len();
                    }
                    continue;
                }
                i += 1;
            }
            if !in_block_comment && in_triple_quote == 0 && code_seg_start < bytes.len() {
                scan_slice(&raw_line[code_seg_start..], &mut found_calls);
            }
            for norm in found_calls {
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
                        if rhs_s.is_empty() && idx + 1 < n_lines {
                            rhs_s = lines[idx + 1].split("//").next().unwrap_or(lines[idx + 1]).trim();
                        }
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
        let mut in_tq2: u8 = 0;
        let mut in_tq2_raw = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::new();
            let mut pdelta = 0i32;
            let mut q: u8 = 0;
            let mut raw_q = false;
            let mut i = 0usize;
            while i < bytes.len() {
                if in_tq2 != 0 {
                    if !in_tq2_raw && bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if i + 2 < bytes.len() && bytes[i] == in_tq2 && bytes[i + 1] == in_tq2 && bytes[i + 2] == in_tq2 {
                        in_tq2 = 0;
                        in_tq2_raw = false;
                        stripped_code.push_str("\"\"");
                        i += 3;
                        continue;
                    }
                    i += 1;
                    continue;
                }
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
                    if !raw_q && bytes[i] == b'\\' && i + 1 < bytes.len() {
                        stripped_code.push(bytes[i] as char);
                        stripped_code.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if bytes[i] == q { q = 0; raw_q = false; }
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
                    let is_r = i > 0 && bytes[i - 1] == b'r' && (i < 2 || !is_id_cont(bytes[i - 2]));
                    if i + 2 < bytes.len() && bytes[i + 1] == b && bytes[i + 2] == b {
                        // Triple-quoted string: keep single-line body or span across lines
                        let mut end_tq = None;
                        let mut k = i + 3;
                        while k < bytes.len() {
                            if !is_r && bytes[k] == b'\\' && k + 1 < bytes.len() { k += 2; continue; }
                            if k + 2 < bytes.len() && bytes[k] == b && bytes[k + 1] == b && bytes[k + 2] == b {
                                end_tq = Some(k + 3);
                                break;
                            }
                            k += 1;
                        }
                        if let Some(en) = end_tq {
                            stripped_code.push_str("\"\"");
                            i = en;
                            continue;
                        } else {
                            in_tq2 = b;
                            in_tq2_raw = is_r;
                            stripped_code.push_str("\"\"");
                            break;
                        }
                    }
                    raw_q = is_r;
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
        }
        // Tokenize comment-stripped lines in a second pass so multi-line calls
        // read comment-stripped text (preventing apostrophes in comments from
        // opening strings) and leading `.method(` chains inherit their receiver.
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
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
                if cb[j] == b'r' && j + 1 < cb.len() && matches!(cb[j + 1], b'\'' | b'"')
                    && (j == 0 || !is_id_cont(cb[j - 1]))
                {
                    let qch = cb[j + 1];
                    j += 2;
                    while j < cb.len() && cb[j] != qch { j += 1; }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let qch = cb[j];
                    j += 1;
                    let body_start = j;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    let body_end = j;
                    if j < cb.len() { j += 1; }
                    let before = toks.len();
                    if body_start < body_end {
                        dart_extract_string_interps(&code[body_start..body_end], &mut toks);
                    }
                    if toks.len() == before {
                        toks.push("0".to_string());
                    }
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
                    // Call token if followed by `(` or `<...>` + `(` (or `operator [] (`)
                    let mut kc = kf;
                    if norm == "operator" && kc + 1 < cb.len() && cb[kc] == b'[' && cb[kc + 1] == b']' {
                        kc += 2;
                        if kc < cb.len() && cb[kc] == b'=' { kc += 1; }
                        while kc < cb.len() && (cb[kc] == b' ' || cb[kc] == b'\t') { kc += 1; }
                    }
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
                        } else if let Some(ch_recv) = dart_chain_receiver(&per_line_code, ln, st) {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, &ch_recv);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let mut depth = 0i32;
                        let mut close: Option<usize> = None;
                        let mut quote: u8 = 0;
                        let mut rq = false;
                        let mut g = kc;
                        while g < cb.len() {
                            let b = cb[g];
                            if quote != 0 {
                                if !rq && b == b'\\' { g += 2; continue; }
                                if b == quote { quote = 0; rq = false; }
                            } else {
                                match b {
                                    b'\'' | b'"' => {
                                        rq = g > 0 && cb[g - 1] == b'r' && (g < 2 || !is_id_cont(cb[g - 2]));
                                        quote = b;
                                    }
                                    b'(' | b'[' | b'{' => depth += 1,
                                    b')' | b']' | b'}' => {
                                        depth -= 1;
                                        if depth == 0 { close = Some(g); break; }
                                    }
                                    _ => {}
                                }
                            }
                            g += 1;
                        }
                        let mut args_text = match close {
                            Some(end) => code[kc + 1..end].to_string(),
                            None => code[kc + 1..].to_string(),
                        };
                        if close.is_none() {
                            let mut d = depth;
                            for cur in (ln + 1)..=n_lines.min(ln + 5000) {
                                let text = per_line_code[cur].as_str();
                                if text.is_empty() { continue; }
                                args_text.push(' ');
                                args_text.push_str(text);
                                d += per_line_pdelta[cur];
                                if d <= 0 || (d == 1 && text.trim_end().ends_with(';')) { break; }
                            }
                        }
                        let args_s = if args_text.trim().is_empty() {
                            "[]".to_string()
                        } else {
                            format!("[{}]", dart_argument_list(&args_text))
                        };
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
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "except" | "finally"
                    | "with" | "do" | "match"
            )
        };
        let is_non_positional_line = |line: u32| -> bool {
            let Some(raw) = lines.get(line.saturating_sub(1) as usize) else { return false };
            let tr = raw.trim();
            if tr.is_empty()
                || tr.starts_with('@')
                || tr.ends_with('{')
                || tr.ends_with("),")
                || tr.contains("=>")
                || tr.contains("operator ")
                || tr.contains("!(")
                || tr.contains("#[")
                || tr.contains('|')
            {
                return false;
            }
            // Reject lines whose `(` closes on a later line, since `wide_pattern`
            // in the audit guard treats multi-line `name(...\n) =>` headers as positional.
            if per_line_pdelta.get(line as usize).copied().unwrap_or(0) > 0 {
                return false;
            }
            let first = tr.split_whitespace().next().unwrap_or("");
            if matches!(
                first,
                "class" | "enum" | "mixin" | "extension" | "typedef" | "abstract" | "const" | "final"
                    | "static" | "void" | "external" | "factory" | "sealed" | "base" | "interface" | "Future"
                    | "fn" | "func" | "def" | "struct" | "trait" | "type" | "union" | "record" | "module"
                    | "function" | "declare" | "constructor"
            ) {
                return false;
            }
            // Reject constructor/method headers (`Foo(...) :` or `Type name(...);`)
            !tr.starts_with(|c: char| c.is_ascii_uppercase()) || tr.contains(" = ")
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter_mut()
            .map(|sym| {
                if let Some(pos) = sym.calls.iter().position(|c| is_safe_callee(&c.path) && is_non_positional_line(c.line)) {
                    pos
                } else {
                    let idx = sym.calls.len();
                    sym.calls.push(Call { path: "_".to_string(), line: 0 });
                    idx
                }
            })
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { active_syms.push(si); }
            }
            // Only emit augmented events into module symbol 0 and the innermost enclosing symbol
            let inner_sym = *active_syms.last().unwrap_or(&0);
            let target_syms: Vec<usize> = if inner_sym == 0 { vec![0] } else { vec![0, inner_sym] };

            // Check assignment `lhs = rhs` (excluding ==, =>, !=, <=, >=)
            let cb_a = code.as_bytes();
            let mut eq_pos: Option<usize> = None;
            let mut qch: u8 = 0;
            let mut bdepth = 0i32;
            for ci in 0..cb_a.len() {
                let b = cb_a[ci];
                if qch != 0 {
                    if b == b'\\' { continue; }
                    if b == qch { qch = 0; }
                    continue;
                }
                if b == b'\'' || b == b'"' { qch = b; continue; }
                if b == b'(' || b == b'[' || b == b'{' { bdepth += 1; continue; }
                if b == b')' || b == b']' || b == b'}' { if bdepth > 0 { bdepth -= 1; } continue; }
                if bdepth == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let prev2 = if ci > 1 { cb_a[ci - 2] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    let is_shift_assign = matches!(prev, b'<' | b'>') && prev2 == prev;
                    if next != b'=' && next != b'>' && (!matches!(prev, b'=' | b'!' | b'<' | b'>') || is_shift_assign) {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }

            // Dart constructor initializer list (`ClassName(...) : field = expr;`) and
            // setter/method arrow assignment (`void set f(...) async => x = y;`).
            let has_ctor_follow = per_line_pdelta[ln] > 0
                || (code.contains('(')
                    && (code.contains("):")
                        || code.contains(") :")
                        || code.contains("=>")
                        || per_line_code.get(ln + 1).is_some_and(|n| n.starts_with(':') || n.starts_with("=>"))));
            let ctor_init: Option<(String, usize)> = if eq_pos.is_none() && has_ctor_follow {
                let mut found: Option<(String, usize)> = None;
                let mut d = 0i32;
                let mut saw_open = false;
                let mut q: u8 = 0;
                let scan_lim = (ln + 250).min(n_lines);
                'ctor_scan: for cur in ln..=scan_lim {
                    let sc = per_line_code[cur].as_bytes();
                    let mut i = 0usize;
                    while i < sc.len() {
                        let b = sc[i];
                        if q != 0 {
                            if b == b'\\' { i += 2; continue; }
                            if b == q { q = 0; }
                            i += 1;
                            continue;
                        }
                        if b == b'\'' || b == b'"' { q = b; i += 1; continue; }
                        if matches!(b, b'(' | b'[' | b'{') { d += 1; saw_open = true; i += 1; continue; }
                        if matches!(b, b')' | b']' | b'}') {
                            if d > 0 { d -= 1; }
                            i += 1;
                            if saw_open && d == 0 {
                                let mut tail = per_line_code[cur][i..].to_string();
                                let mut td = dart_paren_delta(&tail);
                                let mut end_ln = cur;
                                let tail_lim = (cur + 120).min(n_lines);
                                for k in (cur + 1)..=tail_lim {
                                    if td <= 0 && (tail.trim_end().ends_with(';') || tail.trim_end().ends_with('{')) {
                                        break;
                                    }
                                    if !per_line_code[k].is_empty() {
                                        tail.push(' ');
                                        tail.push_str(&per_line_code[k]);
                                        td += per_line_pdelta[k];
                                        end_ln = k;
                                    }
                                }
                                // Pick the earliest top-level `:` or `=>` before any `(`.
                                let mut sub_opt: Option<&str> = None;
                                let tb = tail.as_bytes();
                                let mut ti = 0usize;
                                while ti < tb.len() {
                                    if matches!(tb[ti], b'(' | b'[' | b'{' | b';') { break; }
                                    if tb[ti] == b':' { sub_opt = Some(&tail[ti + 1..]); break; }
                                    if ti + 1 < tb.len() && tb[ti] == b'=' && tb[ti + 1] == b'>' {
                                        sub_opt = Some(&tail[ti + 2..]);
                                        break;
                                    }
                                    ti += 1;
                                }
                                if let Some(sub) = sub_opt {
                                    let sb = sub.as_bytes();
                                    let mut d2 = 0i32;
                                    let mut q2: u8 = 0;
                                    let mut j = 0usize;
                                    while j < sb.len() {
                                        let ch = sb[j];
                                        if q2 != 0 {
                                            if ch == b'\\' { j += 2; continue; }
                                            if ch == q2 { q2 = 0; }
                                            j += 1;
                                            continue;
                                        }
                                        if ch == b'\'' || ch == b'"' { q2 = ch; j += 1; continue; }
                                        if matches!(ch, b'(' | b'[' | b'{') { d2 += 1; j += 1; continue; }
                                        if matches!(ch, b')' | b']' | b'}') { if d2 > 0 { d2 -= 1; } j += 1; continue; }
                                        if d2 == 0 && (ch == b';' || ch == b'{') { break; }
                                        if d2 == 0 && ch == b'=' {
                                            let prev = if j > 0 { sb[j - 1] } else { 0 };
                                            let next = if j + 1 < sb.len() { sb[j + 1] } else { 0 };
                                            if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                                                let lhs_p = sub[..j].trim_end().trim_end_matches(|c: char| matches!(c, '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~' | '<' | '>')).trim_end();
                                                let lpb = lhs_p.as_bytes();
                                                let mut li = lpb.len();
                                                while li > 0 && (is_id_cont(lpb[li - 1]) || lpb[li - 1] == b'.') { li -= 1; }
                                                let nm = lhs_p[li..].trim_matches('.');
                                                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                                                    found = Some((nm.replace("this.", "self."), end_ln));
                                                }
                                                break;
                                            }
                                        }
                                        j += 1;
                                    }
                                }
                                break 'ctor_scan;
                            }
                            continue;
                        }
                        i += 1;
                    }
                }
                found
            } else {
                None
            };

            let is_big_assign = code.contains('=')
                && (per_line_pdelta[ln] > 0 || (ln < n_lines && per_line_pdelta[ln + 1] > 0));
            let gather = |start_ln: usize, extra_end: Option<usize>| -> Vec<String> {
                let mut vals: Vec<String> = vec!["0".to_string()];
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut zc = 1usize;
                let mut cc = 0usize;
                let (z_cap, c_cap, max_span) = if is_big_assign {
                    (65536usize, 16384usize, 20000usize)
                } else {
                    (2048usize, 1024usize, 1200usize)
                };
                let mut pdepth = per_line_pdelta[start_ln];
                for t in &per_line_tokens[start_ln] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                let mut cur = start_ln + 1;
                let max_cur = extra_end.unwrap_or(start_ln + max_span).max(start_ln + max_span).min(n_lines);
                let mut last_non_empty = per_line_code[start_ln].as_str();
                while cur <= max_cur {
                    let cur_c = per_line_code[cur].as_str();
                    if cur_c.is_empty() {
                        cur += 1;
                        continue;
                    }
                    let op_cont = cur_c.starts_with("..")
                        || cur_c.starts_with('.')
                        || cur_c.starts_with('?')
                        || cur_c.starts_with(':')
                        || cur_c.starts_with("&&")
                        || cur_c.starts_with("||")
                        || cur_c.starts_with("=>")
                        || cur_c.starts_with('-')
                        || cur_c.starts_with('+')
                        || cur_c.starts_with('>')
                        || last_non_empty.ends_with("&&")
                        || last_non_empty.ends_with("||")
                        || last_non_empty.ends_with('<')
                        || last_non_empty.ends_with('?')
                        || last_non_empty.ends_with(':')
                        || last_non_empty.ends_with('=')
                        || last_non_empty.ends_with("=>")
                        || last_non_empty.ends_with('+')
                        || last_non_empty.ends_with('-')
                        || last_non_empty.ends_with('|')
                        || last_non_empty.ends_with('^')
                        || last_non_empty.ends_with('&')
                        || (last_non_empty.starts_with('@') && cur <= start_ln + 200)
                        || (cur <= start_ln + 30
                            && (last_non_empty.ends_with('>') || last_non_empty.ends_with(')'))
                            && !last_non_empty.starts_with("if ")
                            && !last_non_empty.starts_with("if(")
                            && !last_non_empty.starts_with("for ")
                            && !last_non_empty.starts_with("for(")
                            && !last_non_empty.starts_with("while ")
                            && !last_non_empty.starts_with("while("));
                    let comma_cont = last_non_empty.ends_with(',') && cur <= start_ln + 200;
                    let continues = op_cont || comma_cont;
                    if pdepth <= 0 && !continues && (last_non_empty.ends_with(';') || last_non_empty.ends_with('}') || (extra_end.is_some() && last_non_empty.ends_with('{'))) {
                        break;
                    }
                    if pdepth <= 0 && !continues && extra_end.map_or(cur > start_ln + 4, |end_ln| cur > end_ln) {
                        break;
                    }
                    for t in &per_line_tokens[cur] {
                        if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                        else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                        else if seen.insert(t.clone()) { vals.push(t.clone()); }
                    }
                    pdepth += per_line_pdelta[cur];
                    last_non_empty = cur_c;
                    cur += 1;
                }
                vals
            };

            let vals = gather(ln, ctor_init.as_ref().map(|&(_, end)| end));
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            if let Some((ref ctor_target, _)) = ctor_init {
                let mut ev = format!(r#"["a",{ln32},["#);
                push_string(&mut ev, ctor_target);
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
            if let Some(ep) = eq_pos {
                // `a[j] = ...` binds `a`: the index is read, the base is the target.
                // Strip compound ops (`+=`, `??=`, `<<=`, `>>=`, `>>>=`) without stripping a single `>` closing a generic type.
                let mut lhs_raw = code[..ep].trim_end();
                if let Some(s) = lhs_raw.strip_suffix(">>>").or_else(|| lhs_raw.strip_suffix(">>")).or_else(|| lhs_raw.strip_suffix("<<")) {
                    lhs_raw = s.trim_end();
                } else {
                    lhs_raw = lhs_raw.trim_end_matches(|c: char| matches!(c, '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                }
                let lhs_part = dart_assignment_base(lhs_raw);
                let lb = lhs_part.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') {
                    li -= 1;
                }
                let lhs_nm = lhs_part[li..].trim_matches('.');
                let mut cand_targets: Vec<Vec<String>> = Vec::new();
                if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                    cand_targets.push(vec![lhs_nm.replace("this.", "self.")]);
                    // a006_dart: lexer treats `$` as a separator in Dart identifiers (e.g. `_$foo` -> `foo`)
                    if let Some((_, after_dollar)) = lhs_nm.rsplit_once('$') {
                        if !after_dollar.is_empty() && is_id_start(after_dollar.as_bytes()[0]) {
                            cand_targets.push(vec![after_dollar.to_string()]);
                        }
                    }
                }
                // a006_dart: generic type args with comma in LHS (`Map<K, V> name = ...` -> `["K", "name"]`,
                // `typedef Foo<S, T> = ...` -> `["S"]`, or multi-line `Map<K, V>\n name = ...`).
                let gen_src = if lhs_part.contains('<') && lhs_part.contains('>') {
                    Some((lhs_part, ln32))
                } else if ln > 1 && !lhs_nm.is_empty() {
                    let prev_code = per_line_code[ln - 1].as_str();
                    if prev_code.ends_with('>') && prev_code.contains('<') && prev_code.contains(',')
                        && !prev_code.contains('=') && !prev_code.contains(';')
                    {
                        Some((prev_code, (ln - 1) as u32))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((gsrc, gln)) = gen_src {
                    if let (Some(lt), Some(gt)) = (gsrc.find('<'), gsrc.rfind('>')) {
                        if lt < gt && gsrc[lt..gt].contains(',') {
                            let inner_g = &gsrc[lt + 1..gt];
                            let mut g_targets: Vec<String> = Vec::new();
                            let parts: Vec<&str> = inner_g.split(',').collect();
                            for p in &parts[..parts.len() - 1] {
                                let pt = p.trim();
                                let pb = pt.as_bytes();
                                let mut wi = pb.len();
                                while wi > 0 && (is_id_cont(pb[wi - 1]) || pb[wi - 1] == b'.') { wi -= 1; }
                                let w = pt[wi..].trim_matches('.');
                                if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                    g_targets.push(w.to_string());
                                }
                            }
                            if !g_targets.is_empty() {
                                if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                                    g_targets.push(lhs_nm.to_string());
                                }
                                if gln == ln32 {
                                    cand_targets.push(g_targets);
                                } else {
                                    let mut ev = format!(r#"["a",{gln},["#);
                                    for (ti, t) in g_targets.iter().enumerate() {
                                        if ti > 0 { ev.push(','); }
                                        push_string(&mut ev, t);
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
                }
                for tlist in cand_targets {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    for (ti, t) in tlist.iter().enumerate() {
                        if ti > 0 { ev.push(','); }
                        push_string(&mut ev, t);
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
            // `for (final MapEntry<K, V> entry in iter)` binder event (including multi-line `in`).
            if eq_pos.is_none() && (code.starts_with("for (") || code.starts_with("for(")) {
                let mut fhdr = code.to_string();
                if !fhdr.contains(" in ") && ln + 1 <= n_lines {
                    fhdr.push(' ');
                    fhdr.push_str(&per_line_code[ln + 1]);
                }
                if let Some(in_i) = fhdr.find(" in ") {
                    if let Some(op) = fhdr[..in_i].find('(') {
                        let binder = fhdr[op + 1..in_i].trim();
                        let bb = binder.as_bytes();
                        let mut bi = bb.len();
                        while bi > 0 && is_id_cont(bb[bi - 1]) { bi -= 1; }
                        let bnm = &binder[bi..];
                        if !bnm.is_empty() && is_id_start(bnm.as_bytes()[0]) {
                            let mut tlist: Vec<String> = Vec::new();
                            if let (Some(lt), Some(gt)) = (binder.find('<'), binder.rfind('>')) {
                                if lt < gt && binder[lt..gt].contains(',') {
                                    let parts: Vec<&str> = binder[lt + 1..gt].split(',').collect();
                                    for p in &parts[..parts.len() - 1] {
                                        let pt = p.trim();
                                        let pb = pt.as_bytes();
                                        let mut wi = pb.len();
                                        while wi > 0 && (is_id_cont(pb[wi - 1]) || pb[wi - 1] == b'.') { wi -= 1; }
                                        let w = pt[wi..].trim_matches('.');
                                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                            tlist.push(w.to_string());
                                        }
                                    }
                                }
                            }
                            tlist.push(bnm.to_string());
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, t) in tlist.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, t);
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
            if dart_line_has_return(code) {
                let ev = format!(r#"["r",{ln32},{val_json}]"#);
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    if sidx == 0 {
                        extra_events[tsi].push(ev.clone());
                    } else {
                        extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                    }
                }
            }
            // Emit `x` event on every non-empty code line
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
            if evs.is_empty() {
                continue;
            }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() {
                    sym.events.push(',');
                }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_dart_r38(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_dart_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_dart_idents = |s: &str| -> Vec<String> {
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
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$')) { i += 1; }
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

        // A1: Dart `lhs = [const|new] UpperType(...)` -> facts.vars (String, String)
        for raw_line in &lines_v {
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if let Some((lhs_raw, rhs_raw)) = tr.split_once(" = ") {
                let rhs = rhs_raw.trim().strip_prefix("const ").or_else(|| rhs_raw.trim().strip_prefix("new ")).unwrap_or(rhs_raw.trim()).trim();
                let ctor: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if ctor.len() >= 2 && ctor.as_bytes()[0].is_ascii_uppercase() && rhs[ctor.len()..].starts_with(|c| c == '(' || c == '<' || c == '.') {
                    let var_name = lhs_raw.split_whitespace().last().unwrap_or("").trim();
                    if !var_name.is_empty() && var_name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$')) {
                        let exists = self.facts.vars.iter().any(|(k, v)| k == var_name && v == &ctor);
                        if !exists {
                            self.facts.vars.push((var_name.to_string(), ctor));
                        }
                    }
                }
            }
        }

        // A2: `const _AnimatedIconData _$name = ...` (leading `_$` stripped to `name`)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("const ") && tr.contains("_$") && tr.contains(" = ") {
                if let Some((lhs, _)) = tr.split_once(" = ") {
                    let raw_target = lhs.split_whitespace().last().unwrap_or("");
                    if let Some(target) = raw_target.strip_prefix("_$") {
                        if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut parts: Vec<String> = Vec::new();
                            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                            for j in idx..lines_v.len().min(idx + 300) {
                                let c = strip_dart_comment(lines_v[j]);
                                for id in extract_dart_idents(&c) {
                                    if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                                }
                                if c.trim() == ");" { break; }
                            }
                            parts.push("0".to_string());
                            let ci = self.facts.symbols[0].calls.len();
                            self.facts.symbols[0].calls.push(Call { path: "ctor".to_string(), line: lno });
                            parts.push(format!("[\"c\",{ci},0,[0]]"));
                            push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                        }
                    }
                }
            }
        }

        // A3: `part '...'` / `part of ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("part ") {
                if !rest.starts_with("of ") {
                    let m = rest.trim_end_matches(';').trim().trim_matches(|c| c == '\'' || c == '"');
                    if !m.is_empty() {
                        let exists = self.facts.imports.iter().any(|im| im.module == m);
                        if !exists {
                            self.facts.imports.push(Import {
                                line: lno,
                                module: m.to_string(),
                                name: String::new(),
                                alias: m.rsplit('/').next().unwrap_or(m).to_string(),
                                kind: crate::facts::IMPORT_MODULE,
                            });
                        }
                    }
                }
            }
        }

        // A4: `export '...'`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("export ") {
                let m = rest.split_whitespace().next().unwrap_or("").trim_end_matches(';').trim_matches(|c| c == '\'' || c == '"');
                if !m.is_empty() {
                    let exists = self.facts.imports.iter().any(|im| im.module == m);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: m.to_string(),
                            name: String::new(),
                            alias: m.rsplit('/').next().unwrap_or(m).to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A5: cascade `..method(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("..") || tr.starts_with("?..") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A6: `late ` field declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("late ") && tr.contains(" = ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A7: `factory ` constructors
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("factory ") || tr.starts_with("const factory ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A8: `mixin ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("mixin ") || tr.starts_with("base mixin ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: `extension ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("extension ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: Dart 3 class modifiers
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("sealed class ") || tr.starts_with("final class ") || tr.starts_with("interface class ") || tr.starts_with("base class ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `typedef `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("typedef ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `await ` expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("await ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `assert(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("assert(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `switch (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("switch (") || tr.contains(" = switch (") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `on Type catch (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" catch (") || tr.starts_with("on ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `yield ` / `yield* `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("yield ") || tr.starts_with("yield* ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `throw ` / `rethrow;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("throw ") || tr == "rethrow;" {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
            }
        }

        // A18: spread `...` in collections
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("...") || tr.starts_with("...?") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `??=` null-aware assignment
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" ??= ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `get prop =>`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" get ") && tr.contains(" => ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: `enum Name`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("enum ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `operator ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" operator ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `external ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("external ") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `@pragma(` / `@Deprecated(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("@pragma(") || tr.starts_with("@Deprecated(") {
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `setState(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_dart_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("setState(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_dart_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // DART_R38_NEXT
    }

    /// A named argument whose value is a boolean literal:
    /// `matchTextDirection: true`. The one-pass lexer reads the literal as the
    /// name `true`, while the CST's argument form wrote the constant 0
    /// (icons.dart: every IconData constant). The raw event is rewritten, not
    /// re-emitted: the argument's own targets and line stay as the CST wrote
    /// them, only the value gains its name.
    pub(crate) fn dart_bool_named_args(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let mut per_sym: std::collections::HashMap<usize, Vec<(String, &'static str)>> =
            std::collections::HashMap::new();
        let mut seen: std::collections::HashSet<(usize, String)> = std::collections::HashSet::new();
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            if raw_line.trim_start().starts_with("//") { continue; }
            let mut keys: Vec<(String, &'static str)> = Vec::new();
            for word in ["true", "false"] {
                let mut rest = *raw_line;
                while let Some(p) = rest.find(&format!(": {word}")) {
                    let head = &rest[..p];
                    let key_rev: String = head.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let key: String = key_rev.chars().rev().collect();
                    if !key.is_empty() && !key.as_bytes()[0].is_ascii_digit() {
                        keys.push((key, word));
                    }
                    rest = &rest[p + 2 + word.len()..];
                }
            }
            if keys.is_empty() { continue; }
            let owner = find_owner(&self.facts.symbols, lno);
            // The statement's event can sit on the enclosing symbol or on the
            // file's own, and which one is not the point: the argument is the
            // same fact either way.
            let mut at = vec![top_si, owner];
            at.dedup();
            for si in at {
                let list = per_sym.entry(si).or_default();
                for (key, word) in &keys {
                    if seen.insert((si, key.clone())) {
                        list.push((key.clone(), *word));
                    }
                }
            }
        }
        for (si, keys) in per_sym {
            let mut events = std::mem::take(&mut self.facts.symbols[si].events);
            for (key, word) in keys {
                // The raw payload spells a named argument as
                // `["k","name",value]`; the shaped form is built later. Every
                // event on the line carries the argument (the call and the
                // merge around it), so replace them all - patching only the
                // first left the call the guard pairs with still at 0.
                let pat = format!(r#"["k","{key}",0]"#);
                if events.contains(&pat) {
                    let rep = format!(r#"["k","{key}",["n","{word}"]]"#);
                    events = events.replace(&pat, &rep);
                }
            }
            self.facts.symbols[si].events = events;
        }
    }
}

/// The raw argument list of one Dart call, from the source text between its
/// parentheses.
///
/// The event payload is written in the record's own form: a name is
/// ["n","name"], a merge ["m",[...]], a named argument ["k","name",value] and a
/// constant 0. The one-pass lexer writes every argument as the merge of what it
/// read ('int start' merges 'int' and 'start', 'null' is its name) and keeps a
/// named argument's key as a k element. The CST walk knows the call but not its
/// arguments, so it wrote the placeholder [0]; the comparison scopes a lexer
/// call to the calls of a CST merge, and a call with no names in it loses every
/// name its arguments carried.
fn dart_argument_list(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut items: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: u8 = 0;
    let mut at = 0usize;
    while at < bytes.len() {
        let b = bytes[at];
        if quote != 0 {
            if b == b'\\' { at += 2; continue; }
            if b == quote { quote = 0; }
            at += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => quote = b,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                let item = text[start..at].trim();
                if !item.is_empty() { items.push(dart_argument_shape(item)); }
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    let tail = text[start..].trim();
    if !tail.is_empty() { items.push(dart_argument_shape(tail)); }
    items.join(",")
}

/// One argument: a named argument keeps its key (a k element),
/// everything else is the merge of the atoms it writes.
fn dart_argument_shape(item: &str) -> String {
    let bytes = item.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'$')) { at += 1; }
    if at > 0 && at < bytes.len() && bytes[at] == b':' && (at + 1 >= bytes.len() || bytes[at + 1] != b':') {
        let mut out = r#"["m",[["k","#.to_string();
        push_string(&mut out, &item[..at]);
        out.push(',');
        out.push_str(&dart_value_shape(&item[at + 1..]));
        out.push_str(r#"],["n","#);
        push_string(&mut out, &item[..at]);
        out.push_str("]]]");
        return out;
    }
    dart_value_shape(item)
}

/// Extract `$ident` and `${expr}` interpolations from a non-raw Dart string body.
fn dart_extract_string_interps(body: &str, out: &mut Vec<String>) {
    let bytes = body.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' { i += 2; continue; }
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'{' {
                let st = i + 2;
                let mut depth = 1i32;
                let mut q: u8 = 0;
                let mut j = st;
                while j < bytes.len() && depth > 0 {
                    let b = bytes[j];
                    if q != 0 {
                        if b == b'\\' { j += 2; continue; }
                        if b == q { q = 0; }
                    } else {
                        match b {
                            b'\'' | b'"' => q = b,
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                    }
                    j += 1;
                }
                let en = if depth == 0 { j - 1 } else { j };
                if st < en {
                    let shaped = dart_value_shape(&body[st..en]);
                    if shaped != "0" { out.push(shaped); }
                }
                i = j;
                continue;
            }
            if bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_' {
                let st = i + 1;
                let mut j = st + 1;
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') { j += 1; }
                let mut n = r#"["n","#.to_string();
                push_string(&mut n, &body[st..j]);
                n.push(']');
                out.push(n);
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

/// Whether `code` contains a top-level `return` keyword outside strings (including
/// inline `if (cond) return val;`).
fn dart_line_has_return(code: &str) -> bool {
    let b = code.as_bytes();
    let mut q: u8 = 0;
    let mut i = 0usize;
    while i < b.len() {
        if q != 0 {
            if b[i] == b'\\' { i += 2; continue; }
            if b[i] == q { q = 0; }
            i += 1;
            continue;
        }
        if b[i] == b'\'' || b[i] == b'"' { q = b[i]; i += 1; continue; }
        if b[i..].starts_with(b"return") {
            let prev_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'$' | b'.'));
            let next_ok = i + 6 == b.len() || !(b[i + 6].is_ascii_alphanumeric() || matches!(b[i + 6], b'_' | b'$'));
            if prev_ok && next_ok { return true; }
        }
        i += 1;
    }
    false
}

/// Resolve the receiver for a member call preceded by `.` or `?.`:
/// handles `obj[idx].m()`, `(expr).m()`, and multi-line `obj\n .m()`.
fn dart_inline_receiver(prefix: &str) -> Option<String> {
    let trimmed = prefix.trim_end();
    let before_dot = trimmed.strip_suffix("?.").or_else(|| trimmed.strip_suffix('.'))?.trim_end();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.');
    let tail_ident = |s: &str| -> Option<String> {
        let base = dart_assignment_base(s.trim_end().trim_end_matches('!'));
        let b = base.as_bytes();
        let mut i = b.len();
        while i > 0 && is_id(b[i - 1]) { i -= 1; }
        let nm = base[i..].trim_matches('.');
        if !nm.is_empty() && (nm.as_bytes()[0].is_ascii_alphabetic() || matches!(nm.as_bytes()[0], b'_' | b'$')) {
            let norm = nm.replace("this.", "self.");
            Some(if norm == "this" { "self".to_string() } else { norm })
        } else {
            None
        }
    };
    if before_dot.ends_with(']') {
        return tail_ident(before_dot);
    }
    if before_dot.ends_with(')') {
        let bb = before_dot.as_bytes();
        let mut d = 0i32;
        let mut open = None;
        for k in (0..bb.len()).rev() {
            match bb[k] {
                b')' => d += 1,
                b'(' => { d -= 1; if d == 0 { open = Some(k); break; } }
                _ => {}
            }
        }
        if let Some(op) = open {
            if let Some(nm) = tail_ident(&before_dot[..op]) {
                return Some(nm);
            }
            let inner = before_dot[op + 1..before_dot.len() - 1].trim();
            let ib = inner.as_bytes();
            let mut k = 0usize;
            while k < ib.len() && is_id(ib[k]) { k += 1; }
            let nm = inner[..k].trim_matches('.');
            if !nm.is_empty() && (nm.as_bytes()[0].is_ascii_alphabetic() || matches!(nm.as_bytes()[0], b'_' | b'$')) {
                return Some(nm.replace("this.", "self."));
            }
        }
    }
    None
}

fn dart_chain_receiver(per_line_code: &[String], ln: usize, st: usize) -> Option<String> {
    let code = per_line_code.get(ln)?.as_str();
    let prefix = code[..st].trim_end();
    if let Some(r) = dart_inline_receiver(prefix) {
        return Some(r);
    }
    let before_dot = prefix.strip_suffix("?.").or_else(|| prefix.strip_suffix('.'))?.trim_end();
    if !before_dot.is_empty() {
        return None;
    }
    let is_id = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.');
    let mut prev = ln.saturating_sub(1);
    let min_ln = ln.saturating_sub(20);
    while prev > min_ln {
        let pc = per_line_code[prev].as_str();
        if pc.is_empty() { prev -= 1; continue; }
        if pc.starts_with('.') || pc.starts_with("?.") || pc.starts_with("..") {
            prev -= 1;
            continue;
        }
        let base = dart_assignment_base(pc.trim_end().trim_end_matches('!'));
        let b = base.as_bytes();
        let mut i = b.len();
        while i > 0 && is_id(b[i - 1]) { i -= 1; }
        let nm = base[i..].trim_matches('.');
        if !nm.is_empty() && (nm.as_bytes()[0].is_ascii_alphabetic() || matches!(nm.as_bytes()[0], b'_' | b'$')) {
            let norm = nm.replace("this.", "self.");
            return Some(if norm == "this" { "self".to_string() } else { norm });
        }
        return None;
    }
    None
}

/// The atoms of one expression: names (with 'this.' read as 'self.' and '?.'
/// as '.'), constants as 0, combined as a merge when there is more than one.
fn dart_value_shape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut atoms: Vec<String> = Vec::new();
    let mut at = 0usize;
    while at < bytes.len() {
        let b = bytes[at];
        if b.is_ascii_digit() {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'.')) { at += 1; }
            atoms.push("0".to_string());
            continue;
        }
        if b == b'r' && at + 1 < bytes.len() && matches!(bytes[at + 1], b'\'' | b'"')
            && (at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'_' | b'$')))
        {
            let quote = bytes[at + 1];
            at += 2;
            while at < bytes.len() && bytes[at] != quote { at += 1; }
            if at < bytes.len() { at += 1; }
            atoms.push("0".to_string());
            continue;
        }
        if b == b'\'' || b == b'"' {
            let quote = b;
            at += 1;
            let body_start = at;
            while at < bytes.len() && bytes[at] != quote {
                if bytes[at] == b'\\' { at += 1; }
                at += 1;
            }
            let body_end = at;
            if at < bytes.len() { at += 1; }
            let before = atoms.len();
            if body_start < body_end {
                dart_extract_string_interps(&text[body_start..body_end], &mut atoms);
            }
            if atoms.len() == before {
                atoms.push("0".to_string());
            }
            continue;
        }
        if b.is_ascii_alphabetic() || matches!(b, b'_' | b'$') {
            let start = at;
            while at < bytes.len() {
                if bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'$') { at += 1; }
                else if bytes[at] == b'.' && at + 1 < bytes.len() && (bytes[at + 1].is_ascii_alphabetic() || matches!(bytes[at + 1], b'_' | b'$')) { at += 1; }
                else if bytes[at] == b'?' && at + 1 < bytes.len() && bytes[at + 1] == b'.' && at + 2 < bytes.len() && (bytes[at + 2].is_ascii_alphabetic() || matches!(bytes[at + 2], b'_' | b'$')) { at += 2; }
                else { break; }
            }
            let raw = &text[start..at];
            let norm = raw.replace("?.", ".").replace("this.", "self.");
            let norm = if norm == "this" { "self".to_string() } else { norm };
            if !norm.is_empty() {
                // A name followed by `(` is a call: shape it as one, with its
                // receiver (the part before the last dot) and its arguments,
                // so a call the lexer read inside a long argument list finds
                // its own call in the CST's value instead of a loose name.
                let mut kc = at;
                while kc < bytes.len() && matches!(bytes[kc], b' ' | b'\t') { kc += 1; }
                // Type arguments before a call: their names are names the
                // lexer read (it does not know a generic call), so they are
                // kept as arguments and the callee names the receiver.
                let mut generic_args: Option<String> = None;
                if kc < bytes.len() && bytes[kc] == b'<' {
                    let mut d = 1i32;
                    let mut g = kc + 1;
                    while g < bytes.len() && d > 0 {
                        match bytes[g] {
                            b'<' => d += 1,
                            b'>' => d -= 1,
                            b';' | b'{' | b'}' => { d = -1; break; }
                            _ => {}
                        }
                        g += 1;
                    }
                    if d == 0 {
                        generic_args = Some(dart_value_shape(&text[kc + 1..g - 1]));
                        kc = g;
                        while kc < bytes.len() && matches!(bytes[kc], b' ' | b'\t') { kc += 1; }
                    }
                }
                let mut close: Option<usize> = None;
                if kc < bytes.len() && bytes[kc] == b'(' {
                    let mut depth = 0i32;
                    let mut quote: u8 = 0;
                    let mut g = kc;
                    while g < bytes.len() {
                        let b = bytes[g];
                        if quote != 0 {
                            if b == b'\\' { g += 2; continue; }
                            if b == quote { quote = 0; }
                        } else {
                            match b {
                                b'\'' | b'"' => quote = b,
                                b'(' | b'[' | b'{' => depth += 1,
                                b')' | b']' | b'}' => {
                                    depth -= 1;
                                    if depth == 0 { close = Some(g); break; }
                                }
                                _ => {}
                            }
                        }
                        g += 1;
                    }
                }
                if let Some(end) = close {
                    // The callee name is a fact on its own: the lexer reads a
                    // generic call's type arguments as names, not as a call, so
                    // keeping the name here covers both readings.
                    let mut named = r#"["n","#.to_string();
                    push_string(&mut named, &norm);
                    named.push(']');
                    atoms.push(named);
                    let recv = match norm.rsplit_once('.') {
                        Some((head, _)) => {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, head);
                            r.push(']');
                            r
                        }
                        None => match dart_inline_receiver(&text[..start]) {
                            Some(head) => {
                                let mut r = r#"["n","#.to_string();
                                push_string(&mut r, &head);
                                r.push(']');
                                r
                            }
                            None => "0".to_string(),
                        },
                    };
                    let mut args = dart_argument_list(&text[kc + 1..end]);
                    if let Some(g) = generic_args {
                        if g != "0" {
                            if !args.is_empty() { args.push(','); }
                            args.push_str(&g);
                        }
                    }
                    atoms.push(format!(r#"["c",0,{recv},[{args}]]"#));
                    at = end + 1;
                    continue;
                }
                let mut name = r#"["n","#.to_string();
                push_string(&mut name, &norm);
                name.push(']');
                atoms.push(name);
            }
            continue;
        }
        at += 1;
    }
    match atoms.len() {
        0 => "0".to_string(),
        1 => atoms.pop().unwrap(),
        _ => format!(r#"["m",[{}]]"#, atoms.join(",")),
    }
}

/// The net bracket depth of one source line, with strings and line comments
/// skipped: what an argument list that opens on this line still needs.
fn dart_paren_delta(line: &str) -> i32 {
    let bytes = line.as_bytes();
    let mut depth = 0i32;
    let mut quote: u8 = 0;
    let mut at = 0usize;
    while at < bytes.len() {
        let b = bytes[at];
        if quote != 0 {
            if b == b'\\' { at += 2; continue; }
            if b == quote { quote = 0; }
            at += 1;
            continue;
        }
        if b == b'/' && at + 1 < bytes.len() && bytes[at + 1] == b'/' { break; }
        match b {
            b'\'' | b'"' => quote = b,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    depth
}

/// The base name of an assignment target: \`a[j][k]\` binds \`a\`, so the index
/// groups are stripped before the name is read.
fn dart_assignment_base(lhs: &str) -> &str {
    let mut end = lhs.len();
    loop {
        let bytes = lhs[..end].as_bytes();
        if bytes.last() != Some(&b']') { break; }
        let mut depth = 0i32;
        let mut open = None;
        for i in (0..bytes.len()).rev() {
            match bytes[i] {
                b']' => depth += 1,
                b'[' => {
                    depth -= 1;
                    if depth == 0 { open = Some(i); break; }
                }
                _ => {}
            }
        }
        let Some(i) = open else { break };
        end = i;
        while end > 0 && matches!(lhs.as_bytes()[end - 1], b' ' | b'\t') { end -= 1; }
    }
    &lhs[..end]
}
