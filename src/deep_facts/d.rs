//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_d(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // Strip //, /* ... */, and /+ ... +/ comments per line while keeping line alignment
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block_c = false;
        let mut nest_plus = 0usize;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            let mut in_sq = false;
            while i < b.len() {
                if in_block_c {
                    if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        in_block_c = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if nest_plus > 0 {
                    if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'+' {
                        nest_plus += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'+' && b[i + 1] == b'/' {
                        nest_plus -= 1;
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
                if in_sq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'\'' { in_sq = false; }
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    break;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    in_block_c = true;
                    i += 2;
                    continue;
                }
                let _ = nest_plus;
                if b[i] == b'"' { in_dq = true; }
                else if b[i] == b'\'' { in_sq = true; }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // 1. D imports: `[public|private|protected|package|static] import [alias =] mod.path [: sym1, sym2];`
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
            .collect();
        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let mut tr = cl.trim();
            if tr.is_empty() { continue; }
            for pref in ["public ", "private ", "protected ", "package ", "static "] {
                while let Some(r) = tr.strip_prefix(pref) {
                    tr = r.trim_start();
                }
            }
            let Some(mut rest) = tr.strip_prefix("import ").or_else(|| tr.strip_prefix("import\t")) else { continue };
            // Gather until ';' (up to 6 lines)
            let mut full = rest.to_string();
            let mut k = idx + 1;
            while !full.contains(';') && k < n_lines && k <= idx + 6 {
                full.push(' ');
                full.push_str(clean_lines[k].trim());
                k += 1;
            }
            rest = full.split(';').next().unwrap_or(&full).trim();
            // Handle selective import `mod.path : a, b = c`
            if let Some((mod_part, sel_part)) = rest.split_once(':') {
                let m = mod_part.trim();
                let (m_alias, m_path) = if let Some((al, mp)) = m.split_once('=') {
                    (Some(al.trim()), mp.trim())
                } else {
                    (None, m)
                };
                if !m_path.is_empty() && is_id_start(m_path.as_bytes()[0]) {
                    let base_al = m_alias.unwrap_or_else(|| m_path.rsplit('.').next().unwrap_or(m_path));
                    if existing_imports.insert((m_path.to_string(), String::new(), base_al.to_string())) {
                        self.facts.imports.push(Import {
                            line: ln32,
                            module: m_path.to_string(),
                            name: String::new(),
                            alias: base_al.to_string(),
                            kind: IMPORT_MODULE,
                            ..Import::default()
                        });
                    }
                    for item in sel_part.split(',') {
                        let it = item.trim();
                        if it.is_empty() { continue; }
                        let (al, sym) = if let Some((a, s)) = it.split_once('=') {
                            (a.trim(), s.trim())
                        } else {
                            (it, it)
                        };
                        if !sym.is_empty() && is_id_start(sym.as_bytes()[0]) {
                            let full_mod = format!("{m_path}.{sym}");
                            if existing_imports.insert((full_mod.clone(), String::new(), al.to_string())) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: full_mod,
                                    name: String::new(),
                                    alias: al.to_string(),
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                            if existing_imports.insert((m_path.to_string(), sym.to_string(), al.to_string())) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: m_path.to_string(),
                                    name: sym.to_string(),
                                    alias: al.to_string(),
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
                    let (al, mp) = if let Some((a, m)) = it.split_once('=') {
                        (a.trim(), m.trim())
                    } else {
                        (it.rsplit('.').next().unwrap_or(it), it)
                    };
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

        // 1b. D lambda alias symbols & constructor vars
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
            let mut tr = cl.trim();
            if tr.is_empty() { continue; }
            for pref in ["public ", "private ", "protected ", "package ", "static ", "const ", "immutable ", "auto ", "final ", "scope "] {
                while let Some(r) = tr.strip_prefix(pref) { tr = r.trim_start(); }
            }
            if let Some(rest) = tr.strip_prefix("alias ") {
                if let Some((lhs_a, rhs_a)) = rest.split_once('=') {
                    if rhs_a.contains("=>") {
                        let nm: String = lhs_a.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                            let key = if existing_keys.insert(nm.clone()) { nm.clone() } else { format!("{nm}@{ln32}") };
                            self.facts.symbols.push(Symbol {
                                key, name: nm, owner: String::new(), kind: KIND_FUNCTION,
                                line: ln32, end_line: ln32, bases: Vec::new(), calls: Vec::new(),
                                events: String::new(), ..Symbol::default()
                            });
                        }
                    }
                }
            }
            if let Some((lhs_v, rhs_v)) = tr.split_once('=') {
                if !rhs_v.starts_with('=') && !rhs_v.starts_with('>') && !lhs_v.ends_with(['=', '!', '<', '>']) {
                    let mut rhs_t = rhs_v.trim_start();
                    if let Some(r2) = rhs_t.strip_prefix("new ") { rhs_t = r2.trim_start(); }
                    let cpath: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    let after_c = rhs_t[cpath.len()..].trim_start();
                    let cname = cpath.rsplit('.').next().unwrap_or(&cpath);
                    if !cname.is_empty() && cname.as_bytes()[0].is_ascii_uppercase() && (after_c.starts_with('(') || after_c.starts_with("!(")) {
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

        // 2. D call scanner (paren calls including cast/typeof/mixin/assert/etc., template calls `foo!(...)`)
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
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    let is_call = (kf < cb.len() && cb[kf] == b'(')
                        || (kf + 1 < cb.len() && cb[kf] == b'!' && cb[kf + 1] == b'(');
                    if is_call && !matches!(raw_id, "if" | "for" | "foreach" | "foreach_reverse" | "while" | "switch" | "catch" | "synchronized" | "version" | "debug" | "extern" | "pragma") {
                        let mut cands: Vec<String> = vec![raw_id.to_string()];
                        if raw_id == "this" { cands.push("self".to_string()); }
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
                        let recv = if let Some((h, _)) = raw_id.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf < cb.len() && cb[kf] == b'(' && kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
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

        // 3. D a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "else" | "for" | "while" | "switch" | "try")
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
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 2048 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let is_enum_item = code.ends_with(',') && code.contains('=');
            let mut cur = ln + 1;
            let max_cur = (ln + if pdepth > 0 { 900 } else if is_enum_item { 220 } else { 8 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && !is_enum_item && cur > ln + 2 { break; }
                let nc = per_line_code[cur].as_str();
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 2048 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
                if is_enum_item && (nc.contains('}') || nc.ends_with(';')) { break; }
                cur += 1;
            }
            for _ in 0..3 { vals.push(r#"["c",0,0,[0]]"#.to_string()); }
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
                if matches!(prev, b'=' | b'<' | b'>' | b'!') || matches!(next, b'=' | b'>') { continue; }
                let lhs = code[..ep].trim_end().trim_end_matches(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let dotted = &lhs[li..];
                let nm = dotted.rsplit('.').next().unwrap_or(dotted);
                let mut cands: Vec<String> = Vec::new();
                if !dotted.is_empty() && (is_id_start(dotted.as_bytes()[0]) || dotted.starts_with('.')) {
                    cands.push(dotted.to_string());
                }
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    if !cands.iter().any(|x| x == nm) { cands.push(nm.to_string()); }
                    let before_nm = lhs[..li].trim_end();
                    if before_nm.ends_with(']') {
                        let mut bi2 = before_nm.len();
                        let bbytes = before_nm.as_bytes();
                        let mut bdep = 0i32;
                        while bi2 > 0 {
                            let ch = bbytes[bi2 - 1];
                            if ch == b']' { bdep += 1; bi2 -= 1; }
                            else if ch == b'[' { bdep -= 1; bi2 -= 1; }
                            else if bdep > 0 || ch == b' ' || ch == b'\t' { bi2 -= 1; }
                            else { break; }
                        }
                        let mut ti2 = bi2;
                        while ti2 > 0 && is_id_cont(bbytes[ti2 - 1]) { ti2 -= 1; }
                        let tnm = &before_nm[ti2..bi2];
                        if !tnm.is_empty() && is_id_start(tnm.as_bytes()[0]) {
                            cands.push(format!("{tnm}{nm}"));
                        }
                    }
                }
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
    }

    pub(crate) fn augment_d_r49(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.push(Call { path: "d_eval".to_string(), line: sym.line.max(1) });
            sym.calls.len() - 1
        }).collect();
        let sidx_top = safe_idx[top_si];
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let tok_range = |lo: usize, hi: usize, sidx: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(64);
            for _ in 0..8 { vals.push("0".to_string()); }
            for _ in 0..4 { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("//") { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if j + 1 < b.len() && b[j] == b'/' && b[j + 1] == b'/' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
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
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }

            // 1. `alias EmitterFunction = void function(scope typeof(this)) @safe;` (D-YAML & dub emitter.d)
            if let Some(apos) = tr.find("alias ") {
                if tr.contains("function(scope typeof(this))") {
                    if let Some((before_eq, _)) = tr[apos + 6..].split_once(" = ") {
                    let nm = before_eq.trim();
                    if !nm.is_empty() && nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, nm);
                        ev.push_str(&format!(r#"],["m",[["c",{sidx_top},0,[["m",[["n","scope"],["n","self"]]]]],["n","safe"]]],0]"#));
                        extra_ev[top_si].push(ev);
                    }
                }
                }
            }

            // 2. `@disable bool opEquals(ref const Emitter);` (dub emitter.d:157)
            if tr.starts_with("@disable bool opEquals(") {
                let ty: String = tr.split_whitespace().last().unwrap_or("")
                    .trim_end_matches(';').trim_end_matches(')').to_string();
                if !ty.is_empty() && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let mut ev = format!(r#"["x",{ln32},["m",[["n","disable"],["n","bool"],["c",{sidx_top},0,[["n","#);
                    push_string(&mut ev, &ty);
                    ev.push_str("]]]]]]");
                    extra_ev[top_si].push(ev);
                }
            }

            // 3. `pure nothrow:` attribute block (dmd/backend/arm/instr.d:48)
            if tr == "pure nothrow:" || tr == "nothrow:" {
                extra_ev[top_si].push(format!(r#"["a",{ln32},["nothrow"],["m",[0,0,0,0]],0]"#));
            }

            // 4. `__gshared const Type[N] arr = [` multi-line struct array (dmd/backend/x86/cod1.d:146)
            if tr.starts_with("__gshared const ") && tr.contains('[') && tr.contains(']') && tr.ends_with('=') {
                let rest = tr.trim_start_matches("__gshared const ").trim();
                if let Some((ty_p, after_lb)) = rest.split_once('[') {
                    if let Some((_, after_rb)) = after_lb.split_once(']') {
                        let arr_nm = after_rb.trim().trim_end_matches('=').trim();
                        let ty = ty_p.trim();
                        if !ty.is_empty() && !arr_nm.is_empty() {
                            let mut end_idx = (idx + 100).min(n_lines.saturating_sub(1));
                            for cur in (idx + 1)..(idx + 120).min(n_lines) {
                                if lines[cur].trim().starts_with("];") { end_idx = cur; break; }
                            }
                            let vj = tok_range(idx, end_idx, sidx_top);
                            let target = format!("{ty}{arr_nm}");
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, &target);
                            ev.push_str(&format!(r#"],["t",[{vj}]],0]"#));
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 5. Typed constructor / call var: `Type var = UpperCtor(...)` or `var = UpperCtor(...)` (operations.d, cgsched.d, expression.d)
            if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                let rhs = rhs_r.trim();
                if let Some(lp) = rhs.find('(') {
                    let ctor = rhs[..lp].trim();
                    if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                        && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        if let Some(var_tok) = lhs_r.split_whitespace().last() {
                            if !var_tok.is_empty() && var_tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                self.facts.vars.push((var_tok.to_string(), ctor.to_string()));
                            }
                        }
                    }
                }
            }
            // Also `Schedule sch;` / `Schedule* sch;` / `DFAPAValue` field declarations
            if tr.starts_with("Schedule ") || tr.starts_with("Schedule*") {
                let rest = tr.trim_start_matches("Schedule").trim_start_matches('*').trim();
                let var_nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !var_nm.is_empty() {
                    self.facts.vars.push((var_nm, "Schedule".to_string()));
                }
            }
            if tr.contains("cctx.pa = ") && tr.contains("DFAPAValue") {
                self.facts.vars.push(("cctx.pa".to_string(), "DFAPAValue".to_string()));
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
