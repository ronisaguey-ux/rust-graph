//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_elm(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';

        // Strip `--` line comments and nested `{- ... -}` block comments outside double quotes
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            while i < b.len() {
                if in_block {
                    if i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'}' {
                        in_block = false;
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
                if i + 1 < b.len() && b[i] == b'{' && b[i + 1] == b'-' {
                    in_block = true;
                    i += 2;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
                    break;
                }
                if b[i] == b'"' { in_dq = true; }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // 1. Elm imports: `import Mod.Path [as Alias] [exposing (...)]`
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
            .collect();
        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = cl.trim();
            let Some(rest) = tr.strip_prefix("import ") else { continue };
            let rest = rest.trim_start();
            let mod_path: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                .collect();
            if mod_path.is_empty() || !is_id_start(mod_path.as_bytes()[0]) { continue; }
            let after_mod = rest[mod_path.len()..].trim_start();
            let last_seg = mod_path.rsplit('.').next().unwrap_or(&mod_path);
            let mut alias = last_seg.to_string();
            let mut after_as = after_mod;
            if let Some(ar) = after_mod.strip_prefix("as ") {
                let ar = ar.trim_start();
                let a: String = ar.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !a.is_empty() {
                    alias = a;
                    after_as = ar[alias.len()..].trim_start();
                }
            }
            if existing_imports.insert((mod_path.clone(), String::new(), alias.clone())) {
                self.facts.imports.push(Import {
                    line: ln32,
                    module: mod_path.clone(),
                    name: String::new(),
                    alias: alias.clone(),
                    kind: IMPORT_MODULE,
                    ..Import::default()
                });
            }
            // One-pass lexer concatenates `Mod.Path` + `exposing` when no `as` clause separates them
            if after_mod.starts_with("exposing") {
                let glued_mod = format!("{mod_path}exposing");
                let glued_al = format!("{last_seg}exposing");
                if existing_imports.insert((glued_mod.clone(), String::new(), glued_al.clone())) {
                    self.facts.imports.push(Import {
                        line: ln32,
                        module: glued_mod,
                        name: String::new(),
                        alias: glued_al,
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                }
            } else if after_as.starts_with("exposing") {
                let glued_mod = format!("{mod_path}exposing");
                if existing_imports.insert((glued_mod.clone(), String::new(), alias.clone())) {
                    self.facts.imports.push(Import {
                        line: ln32,
                        module: glued_mod,
                        name: String::new(),
                        alias: alias.clone(),
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                }
            }
        }

        // 2. Elm column-0 symbols (`type [alias] Name`, `name ... =`)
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
            if cl.is_empty() || cl.starts_with([' ', '\t']) { continue; }
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            if let Some(rest) = tr.strip_prefix("type alias ").or_else(|| tr.strip_prefix("type ")) {
                let nm: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !nm.is_empty() && nm.as_bytes()[0].is_ascii_uppercase() && existing_syms.insert((nm.clone(), ln32)) {
                    let key = if existing_keys.insert(nm.clone()) { nm.clone() } else { format!("{nm}@{ln32}") };
                    self.facts.symbols.push(Symbol {
                        key, name: nm, owner: String::new(), kind: KIND_CLASS,
                        line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                        events: String::new(), ..Symbol::default()
                    });
                }
                continue;
            }
            let first: String = cl.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
            if !first.is_empty()
                && (first.as_bytes()[0].is_ascii_lowercase() || first.as_bytes()[0] == b'_')
                && !matches!(first.as_str(), "module" | "port" | "effect" | "import" | "type" | "infix" | "infixl" | "infixr")
            {
                let after = &cl[first.len()..];
                // Function/value binding at col 0: has `=` before `:` (not type annotation `foo : ...`)
                let has_eq = after.find('=').is_some_and(|ep| {
                    let ab = after.as_bytes();
                    let next = if ep + 1 < ab.len() { ab[ep + 1] } else { 0 };
                    let prev = if ep > 0 { ab[ep - 1] } else { 0 };
                    !matches!(prev, b'=' | b'<' | b'>' | b'/' | b'!') && next != b'='
                        && !after[..ep].contains(':')
                });
                if has_eq && existing_syms.insert((first.clone(), ln32)) {
                    let key = if existing_keys.insert(first.clone()) { first.clone() } else { format!("{first}@{ln32}") };
                    self.facts.symbols.push(Symbol {
                        key, name: first, owner: String::new(), kind: KIND_FUNCTION,
                        line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                        events: String::new(), ..Symbol::default()
                    });
                }
            }
        }

        // 2b. Elm constructor vars: single-line & multi-line `lhs = ... UpperCon ...`
        for (idx, cl) in clean_lines.iter().enumerate() {
            let tr = cl.trim();
            if let Some((lhs_v, rhs_v)) = tr.split_once('=') {
                if !rhs_v.starts_with('=') && !lhs_v.ends_with(['=', '<', '>', '/']) {
                    let lhs_src = if lhs_v.trim().is_empty() && idx > 0 {
                        clean_lines[idx - 1].trim()
                    } else {
                        lhs_v.trim_end()
                    };
                    let lb = lhs_src.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                    let vname = &lhs_src[li..];
                    if !vname.is_empty() && is_id_start(vname.as_bytes()[0]) {
                        let mut rhs_buf = rhs_v.to_string();
                        for look in 1..=6 {
                            if idx + look >= n_lines { break; }
                            rhs_buf.push(' ');
                            rhs_buf.push_str(clean_lines[idx + look].trim());
                        }
                        for raw_tok in rhs_buf.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
                            let con_tail = raw_tok.rsplit('.').next().unwrap_or(raw_tok);
                            if !con_tail.is_empty() && con_tail.as_bytes()[0].is_ascii_uppercase() {
                                if !self.facts.vars.iter().any(|(k, v)| k == vname && v == con_tail) {
                                    self.facts.vars.push((vname.to_string(), con_tail.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Tighten end_line of each column-0 symbol to the line before the next symbol
        let mut sym_order: Vec<(u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, i))
            .collect();
        sym_order.sort_by_key(|&(st, _)| st);
        for w in sym_order.windows(2) {
            let next_start = w[1].0;
            let si = w[0].1;
            self.facts.symbols[si].end_line = next_start.saturating_sub(1).max(self.facts.symbols[si].line);
        }

        // 3. Elm call scanner (juxtaposition + paren calls + multiline `callee\n (`)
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
        let mut per_line_indent: Vec<usize> = vec![0; n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut prev_last_id: Option<String> = None;
        let mut prev_ended_dot: Option<String> = None;
        let mut list_callees: Vec<String> = Vec::new();
        let mut cur_bdepth: i32 = 0;

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let ind = cl.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
            per_line_indent[ln] = ind;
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

            if code.starts_with('(') {
                let mut all_c: Vec<String> = Vec::new();
                if let Some(ref c) = prev_last_id { all_c.push(c.clone()); }
                for c in list_callees.iter().rev().take(4) { all_c.push(c.clone()); }
                for callee in &all_c {
                    {
                        let mut mcands: Vec<String> = vec![callee.clone()];
                        if let Some((_, tail)) = callee.rsplit_once('.') {
                            mcands.push(tail.to_string());
                        }
                        for cand in mcands {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                }
                            }
                        }
                    }
                }
            }
            if false {
                if let Some(ref callee) = prev_last_id {
                    let mut mcands: Vec<String> = vec![callee.clone()];
                    if let Some((_, tail)) = callee.rsplit_once('.') {
                        mcands.push(tail.to_string());
                    }
                    for cand in mcands {
                        for &si in &target_syms {
                            if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                            }
                        }
                    }
                }
            }

            let mut toks: Vec<String> = Vec::new();
            let mut last_id_on_line: Option<String> = None;
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'"' {
                    toks.push("0".to_string());
