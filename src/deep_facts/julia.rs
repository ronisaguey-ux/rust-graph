//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_julia(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'!';

        // Strip `#` comments and `#= ... =#` block comments outside double quotes
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut block_depth = 0usize;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            while i < b.len() {
                if block_depth > 0 {
                    if i + 1 < b.len() && b[i] == b'#' && b[i + 1] == b'=' {
                        block_depth += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'=' && b[i + 1] == b'#' {
                        block_depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'"' { in_dq = false; }
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'#' && b[i + 1] == b'=' {
                    block_depth += 1;
                    i += 2;
                    continue;
                }
                if b[i] == b'#' { break; }
                if b[i] == b'"' { in_dq = true; }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // 1. Julia imports: `using`, `import` (including `Mod: sym` -> `Mod.sym`), `include(... "path.jl" ...)`
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
            .collect();
        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            if let Some(rest_raw) = tr.strip_prefix("using ").or_else(|| tr.strip_prefix("import ")) {
                let mut full = rest_raw.to_string();
                let mut k = idx + 1;
                while full.trim_end().ends_with(',') && k < n_lines && k <= idx + 12 {
                    full.push(' ');
                    full.push_str(clean_lines[k].trim());
                    k += 1;
                }
                let rest = full.split(';').next().unwrap_or(&full).trim();
                if let Some((mod_part, sel_part)) = rest.split_once(':') {
                    let mp = mod_part.trim().trim_start_matches('.');
                    let al = mp.rsplit('.').next().unwrap_or(mp);
                    if !mp.is_empty() && is_id_start(mp.as_bytes()[0]) {
                        if existing_imports.insert((mp.to_string(), String::new(), al.to_string())) {
                            self.facts.imports.push(Import {
                                line: ln32,
                                module: mp.to_string(),
                                name: String::new(),
                                alias: al.to_string(),
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                        for item in sel_part.split(',') {
                            let it = item.trim();
                            if it.is_empty() { continue; }
                            let (sym, ial) = if let Some((s, a)) = it.split_once(" as ") {
                                (s.trim(), a.trim())
                            } else {
                                (it, it)
                            };
                            if !sym.is_empty() && is_id_start(sym.as_bytes()[0]) {
                                let full_mod = format!("{mp}.{sym}");
                                if existing_imports.insert((full_mod.clone(), String::new(), ial.to_string())) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: full_mod,
                                        name: String::new(),
                                        alias: ial.to_string(),
                                        kind: IMPORT_MODULE,
                                        ..Import::default()
                                    });
                                }
                                if existing_imports.insert((mp.to_string(), sym.to_string(), ial.to_string())) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: mp.to_string(),
                                        name: sym.to_string(),
                                        alias: ial.to_string(),
                                        kind: 0u8,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                    }
                } else {
                    for item in rest.split(',') {
                        let it = item.trim();
                        if it.is_empty() { continue; }
                        let (mp_raw, al_opt) = if let Some((m, a)) = it.split_once(" as ") {
                            (m.trim(), Some(a.trim()))
                        } else {
                            (it, None)
                        };
                        let mp = mp_raw.trim_start_matches('.');
                        let al = al_opt.unwrap_or_else(|| mp.rsplit('.').next().unwrap_or(mp));
                        if !mp.is_empty() && is_id_start(mp.as_bytes()[0]) {
                            if existing_imports.insert((mp.to_string(), String::new(), al.to_string())) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: mp.to_string(),
                                    name: String::new(),
                                    alias: al.to_string(),
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                        }
                    }
                }
            }
            // Handle `include(...)` including `include(joinpath(..., "foo.jl"))`
            if let Some(pos) = tr.find("include(") {
                let mut rem = &tr[pos + 8..];
                while let Some(q1) = rem.find('"') {
                    let rest_q = &rem[q1 + 1..];
                    let Some(q2) = rest_q.find('"') else { break };
                    let inc = &rest_q[..q2];
                    rem = &rest_q[q2 + 1..];
                    if inc.ends_with(".jl") || !inc.is_empty() {
                        let base = inc.rsplit('/').next().unwrap_or(inc);
                        for (m, a) in [(inc, base), (base, base)] {
                            if !m.is_empty() && existing_imports.insert((m.to_string(), String::new(), a.to_string())) {
                                for knd in [IMPORT_MODULE, IMPORT_STAR] {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: m.to_string(),
                                        name: String::new(),
                                        alias: a.to_string(),
                                        kind: knd,
                                        ..Import::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Julia missing symbols + constructor vars (`lhs = UpperCase(`)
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
        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            for (kw, kind) in [
                ("mutable struct ", KIND_CLASS),
                ("struct ", KIND_CLASS),
                ("abstract type ", KIND_CLASS),
                ("primitive type ", KIND_CLASS),
                ("module ", KIND_CLASS),
                ("baremodule ", KIND_CLASS),
                ("function ", KIND_FUNCTION),
                ("macro ", KIND_FUNCTION),
            ] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let raw_nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '!' || *c == '.').collect();
                    let nm = raw_nm.rsplit('.').next().unwrap_or(&raw_nm);
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.to_string(), ln32)) {
                        let key = if existing_keys.insert(nm.to_string()) { nm.to_string() } else { format!("{nm}@{ln32}") };
                        self.facts.symbols.push(Symbol {
                            key, name: nm.to_string(), owner: String::new(), kind,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                    break;
                }
            }
            if let Some((lhs_v, rhs_v)) = tr.split_once('=') {
                if !rhs_v.starts_with('=') && !rhs_v.starts_with('>') && !lhs_v.ends_with(['=', '!', '<', '>', ':']) {
                    let rhs_t = rhs_v.trim_start();
                    let cpath: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    let after_c = rhs_t[cpath.len()..].trim_start();
                    let cname = cpath.rsplit('.').next().unwrap_or(&cpath);
                    if !cname.is_empty() && cname.as_bytes()[0].is_ascii_uppercase() && (after_c.starts_with('(') || after_c.starts_with('{')) {
                        let lhs_t = lhs_v.trim_end();
                        let lb = lhs_t.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                        let vname = lhs_t[li..].trim_matches('.');
                        if !vname.is_empty() && is_id_start(vname.as_bytes()[0]) {
                            if !self.facts.vars.iter().any(|(k, v)| k == vname && v == cname) {
                                self.facts.vars.push((vname.to_string(), cname.to_string()));
                            }
                        }
                    }
                }
            }
        }

        // 3. Julia call scanner (`ident(`, `ident.(`, dotted `A.b(`) + k-arg tokens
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

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let code = cl.trim().to_string();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();

            let mut pdelta = 0i32;
            let cb = code.as_bytes();
            let mut in_dq = false;
            let mut bi = 0usize;
            while bi < cb.len() {
                if in_dq {
                    if cb[bi] == b'\\' && bi + 1 < cb.len() { bi += 2; continue; }
                    if cb[bi] == b'"' { in_dq = false; }
                    bi += 1;
                    continue;
                }
                if cb[bi] == b'"' { in_dq = true; bi += 1; continue; }
                if matches!(cb[bi], b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(cb[bi], b')' | b']' | b'}') { pdelta -= 1; }
                bi += 1;
            }
            per_line_pdelta[ln] = pdelta;

            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    while j < cb.len() && cb[j] != b'"' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
