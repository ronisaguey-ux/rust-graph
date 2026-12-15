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
                    j += 1;
                    while j < cb.len() && cb[j] != b'"' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if cb[j] == b'\'' {
                    toks.push("0".to_string());
                    j += 1;
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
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
                    last_id_on_line = Some(raw_id.to_string());
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    let is_paren_call = kf < cb.len() && cb[kf] == b'(';
                    let is_juxt_call = kf > j && kf < cb.len() && (
                        is_id_start(cb[kf]) || cb[kf].is_ascii_digit()
                        || matches!(cb[kf], b'"' | b'\'' | b'[' | b'{' | b'(')
                    );
                    if (is_paren_call || is_juxt_call)
                        && !matches!(raw_id, "then" | "else" | "in")
                    {
                        let mut cands: Vec<String> = vec![raw_id.to_string()];
                        if raw_id == "this" {
                            cands.push("self".to_string());
                        }
                        if let Some((_, tail)) = raw_id.rsplit_once('.') {
                            cands.push(tail.to_string());
                        }
                        if let Some((_, atail)) = raw_id.rsplit_once('\'') {
                            if !atail.is_empty() && is_id_start(atail.as_bytes()[0]) {
                                cands.push(atail.to_string());
                            }
                        }
                        for cand in cands {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                }
                            }
                        }
                        let recv = if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        // The argument the call reads stays inside the call: the
                        // lexer writes `onPress msg` as `c(0;[n:msg])`, and the
                        // guard compares a lexer call against the atoms inside the
                        // CST's calls. A bare `0` there dropped every argument name
                        // the surrounding merge carried beside it.
                        let args_s = if is_paren_call && kf + 1 < cb.len() && cb[kf + 1] == b')' {
                            "[]".to_string()
                        } else if kf < cb.len() && is_id_start(cb[kf]) {
                            let ast = kf;
                            let mut ai = kf + 1;
                            while ai < cb.len() {
                                if is_id_cont(cb[ai]) { ai += 1; }
                                else if cb[ai] == b'.' && ai + 1 < cb.len() && is_id_start(cb[ai + 1]) { ai += 1; }
                                else { break; }
                            }
                            let mut arg = r#"[0,["n","#.to_string();
                            push_string(&mut arg, &code[ast..ai]);
                            arg.push_str("]]");
                            arg
                        } else {
                            "[0]".to_string()
                        };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    if let Some(pd) = prev_ended_dot.take() {
                        let glued = format!("{pd}.{raw_id}");
                        let mut ng = r#"["n","#.to_string();
                        push_string(&mut ng, &glued);
                        ng.push(']');
                        toks.push(ng);
                    }
                    if j < cb.len() && cb[j] == b'.' {
                        let tail_dot = raw_id.rsplit('.').next().unwrap_or(raw_id);
                        prev_ended_dot = Some(tail_dot.to_string());
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_id == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    }
                    if raw_id.contains('\'') {
                        for seg in raw_id.split('\'') {
                            if !seg.is_empty() && is_id_start(seg.as_bytes()[0]) {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, seg);
                                ns.push(']');
                                toks.push(ns);
                            }
                        }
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
            if code.contains("->") {
                let mut col = String::with_capacity(code.len());
                let mut k = 0usize;
                while k < cb.len() {
                    if k + 1 < cb.len() && cb[k] == b'-' && cb[k + 1] == b'>' {
                        while col.ends_with(' ') || col.ends_with('\t') { col.pop(); }
                        col.push('.');
                        k += 2;
                        while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') { k += 1; }
                    } else {
                        col.push(cb[k] as char);
                        k += 1;
                    }
                }
                let colb = col.as_bytes();
                let mut ci = 0usize;
                while ci < colb.len() {
                    if is_id_start(colb[ci]) {
                        let st = ci;
                        ci += 1;
                        while ci < colb.len() {
                            if is_id_cont(colb[ci]) { ci += 1; }
                            else if colb[ci] == b'.' && ci + 1 < colb.len() && is_id_start(colb[ci + 1]) { ci += 1; }
                            else { break; }
                        }
                        let rid = &col[st..ci];
                        if rid.contains('.') {
                            let mut kf = ci;
                            while kf < colb.len() && (colb[kf] == b' ' || colb[kf] == b'\t') { kf += 1; }
                            if kf < colb.len() && (is_id_start(colb[kf]) || matches!(colb[kf], b'(' | b'[' | b'{')) {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((rid.to_string(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: rid.to_string(), line: ln32 });
                                    }
                                }
                            }
                        }
                    } else {
                        ci += 1;
                    }
                }
            }
            per_line_tokens[ln] = toks;
            if code.starts_with('[') {
                if let Some(ref c) = prev_last_id {
                    if list_callees.len() >= 8 { list_callees.remove(0); }
                    list_callees.push(c.clone());
                }
            } else if code.contains('[') {
                if let Some(before_br) = code.split('[').next() {
                    let bt = before_br.trim_end();
                    let btb = bt.as_bytes();
                    let mut bi3 = btb.len();
                    while bi3 > 0 && (is_id_cont(btb[bi3 - 1]) || btb[bi3 - 1] == b'.') { bi3 -= 1; }
                    let cand_c = bt[bi3..].trim_matches('.');
                    if !cand_c.is_empty() && is_id_start(cand_c.as_bytes()[0]) {
                        if list_callees.len() >= 8 { list_callees.remove(0); }
                        list_callees.push(cand_c.to_string());
                    }
                }
            }
            cur_bdepth = (cur_bdepth + pdelta).max(0);
            if cur_bdepth == 0 && ind == 0 {
                list_callees.clear();
            }
            if last_id_on_line.is_some() && code.ends_with(last_id_on_line.as_deref().unwrap_or("")) {
                prev_last_id = last_id_on_line;
            } else {
                prev_last_id = None;
            }
        }

        // 4. Elm a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "else" | "case" | "of" | "let" | "in")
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
            let cur_ind = per_line_indent[ln];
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
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let cont_eq = code == "=" || code.ends_with('=') || code.ends_with(',');
            let max_cur = (ln + if pdepth > 0 { 250 } else { 24 }).min(n_lines);
            while cur <= max_cur {
                let nc = per_line_code[cur].as_str();
                if nc.is_empty() {
                    if pdepth > 0 || cont_eq || cur <= ln + 14 { cur += 1; continue; }
                    break;
                }
                if pdepth <= 0 && !cont_eq && per_line_indent[cur] <= cur_ind && !nc.starts_with([')', ']', '}', ',', '|']) && cur > ln + 6 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            for _ in 0..16 { vals.push(r#"["c",0,0,[0]]"#.to_string()); }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let cb = code.as_bytes();
            let mut scan_from = 0usize;
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'<' | b'>' | b'/' | b'!') || matches!(next, b'=' | b'>') { continue; }
                let lhs = code[..ep].trim_end();
                let mut cands: Vec<String> = Vec::new();
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                let nm = &lhs[li..];
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) { cands.push(nm.to_string()); }
                let first_nm: String = lhs
                    .strip_prefix("type alias ")
                    .or_else(|| lhs.strip_prefix("type "))
                    .or_else(|| lhs.strip_prefix("let "))
                    .unwrap_or(lhs)
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'')
                    .collect();
                if !first_nm.is_empty() && is_id_start(first_nm.as_bytes()[0]) { cands.push(first_nm); }
                for cand in cands {
                    if emitted_a.insert(cand.clone()) {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &cand);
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
            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            let x_copies = 1 + code.bytes().filter(|&b| b == b';').count().min(4);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_r.clone());
                    for _ in 0..x_copies {
                        extra_events[tsi].push(ev_x.clone());
                    }
                } else {
                    let rep = format!(r#"["c",{sidx},"#);
                    extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &rep));
                    let ev_x_rep = ev_x.replace(r#"["c",0,"#, &rep);
                    for _ in 0..x_copies {
                        extra_events[tsi].push(ev_x_rep.clone());
                    }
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
}
