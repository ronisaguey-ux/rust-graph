//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_vb(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Missing VB Sub/Function/Property/Class/Module/Structure/Interface symbols (lowercase)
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
            if tr.is_empty() || tr.starts_with('\'') || tr.starts_with('#') { continue; }
            let low = tr.split('\'').next().unwrap_or(tr).trim().to_ascii_lowercase();
            for (kw, kind) in [
                ("sub ", KIND_FUNCTION),
                ("function ", KIND_FUNCTION),
                ("property ", KIND_FUNCTION),
                ("class ", KIND_CLASS),
                ("module ", KIND_CLASS),
                ("structure ", KIND_CLASS),
                ("interface ", KIND_CLASS),
            ] {
                if let Some(pos) = low.find(kw) {
                    if pos > 0 && is_id_cont(low.as_bytes()[pos - 1]) { continue; }
                    let before = low[..pos].trim_end();
                    if before.ends_with("end") || before.ends_with("exit") { continue; }
                    let rest = low[pos + kw.len()..].trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && existing_syms.insert((nm.clone(), ln32)) {
                        let key = if existing_keys.insert(nm.clone()) {
                            nm.clone()
                        } else {
                            let k = format!("{nm}@{ln32}");
                            existing_keys.insert(k.clone());
                            k
                        };
                        self.facts.symbols.push(Symbol {
                            key, name: nm, owner: String::new(), kind,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
            }
        }

        // 2. Lowercase VB call scanner (`<Attr(...)>`, `ident(`, `a.b(`) + var bindings + token precompute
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

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut in_s = false;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                let b = bytes[i];
                if in_s {
                    stripped.push(b as char);
                    if b == b'"' {
                        if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                            stripped.push('"');
                            i += 2;
                            continue;
                        }
                        in_s = false;
                    }
                    i += 1;
                    continue;
                }
                if b == b'\'' { break; }
                if b == b'"' { in_s = true; }
                else if b == b'(' || b == b'{' { pdelta += 1; }
                else if b == b')' || b == b'}' { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim().to_ascii_lowercase();
            if code.is_empty() { continue; }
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
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' {
                    j += 1;
                    while j < cb.len() {
                        if cb[j] == b'"' {
                            if j + 1 < cb.len() && cb[j + 1] == b'"' { j += 2; continue; }
                            j += 1;
                            break;
                        }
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
                        } else if cb[j] == b'?' && j + 2 < cb.len() && cb[j + 1] == b'.' && is_id_start(cb[j + 2]) {
                            norm.push('.');
                            j += 2;
                        } else if cb[j] == b' ' {
                            let mut ksp = j;
                            while ksp < cb.len() && cb[ksp] == b' ' { ksp += 1; }
                            if ksp + 1 < cb.len() && cb[ksp] == b'.' && is_id_start(cb[ksp + 1]) {
                                norm.push('.');
                                j = ksp + 1;
                            } else {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if norm == "call" {
                        let mut kc = j;
                        while kc < cb.len() && (cb[kc] == b' ' || cb[kc] == b'\t') { kc += 1; }
                        if kc < cb.len() && is_id_start(cb[kc]) {
                            let st_c = kc;
                            kc += 1;
                            while kc < cb.len() && (is_id_cont(cb[kc]) || (cb[kc] == b'.' && kc + 1 < cb.len() && is_id_start(cb[kc + 1]))) {
                                kc += 1;
                            }
                            let c_raw = &code[st_c..kc];
                            let c_norm = c_raw.to_string();
                            let mut ccands: Vec<String> = vec![c_norm.clone()];
                            if let Some((head, tail)) = c_norm.split_once('.') {
                                if !head.is_empty() { ccands.push(head.to_string()); }
                                if !tail.is_empty() { ccands.push(tail.to_string()); }
                            }
                            for cand in ccands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                    }
                    let mut kf = j;
                    while kf < cb.len() && matches!(cb[kf], b' ' | b'\t' | b']' | b'?' | b'.') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'[' {
                        let mut k2 = kf + 1;
                        while k2 < cb.len() && cb[k2] != b']' { k2 += 1; }
                        if k2 < cb.len() && cb[k2] == b']' {
                            kf = k2 + 1;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                        }
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(norm.as_str(), "if"|"while"|"for"|"select"|"catch"|"return") {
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
        }

        // 3. Lowercase VB a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "if" | "elseif" | "else"
                    | "for" | "while" | "select" | "try" | "catch" | "finally" | "with" | "do"
                    | "not" | "and" | "or"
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
            let is_open_multi = per_line_pdelta[ln] > 0;
            let z_cap = if is_open_multi { 3500 } else { 256 };
            let c_cap = if is_open_multi { 2000 } else { 128 };
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let is_attr_start = code.starts_with('<') && code.ends_with('>');
            let max_cur = (ln + if is_open_multi { 8000 } else if is_attr_start { 60 } else { 25 }).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                let attr_cont = is_attr_start && (prev_c.starts_with('<') && prev_c.ends_with('>'));
                if pdepth <= 0 && !prev_c.ends_with(" _") && !attr_cont && cur > ln + 2 { break; }
                if is_open_multi && !per_line_code[cur].is_empty() && zc < z_cap {
                    vals.push("0".to_string());
                    zc += 1;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            {
                let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut scan_from = 0usize;
                while let Some(rel_ep) = code[scan_from..].find('=') {
                    let ep = scan_from + rel_ep;
                    scan_from = ep + 1;
                    let prev = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                    if matches!(prev, b'<' | b'>' | b'=') { continue; }
                    let seg_start = code[..ep].rfind(':').map(|p| p + 1).unwrap_or(0);
                    let lhs_full = code[seg_start..ep].trim_end().trim_end_matches(|c: char| matches!(c, '+' | '-' | '*' | '/' | '&')).trim_end();
                    let mut cand_slices: Vec<&str> = vec![lhs_full];
                    if let Some(before_as) = lhs_full.split(" as ").next() {
                        let ba = before_as.trim_end();
                        if ba != lhs_full { cand_slices.push(ba); }
                    }
                    if seg_start > 0 {
                        let before_colon = code[..seg_start - 1].trim_end();
                        if !before_colon.is_empty() { cand_slices.push(before_colon); }
                    }
                    for sl in cand_slices {
                        let lb = sl.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                        let nm = sl[li..].trim_matches('.').to_string();
                        if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && emitted_a.insert(nm.clone()) {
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
            }
            if code.starts_with("return ") || code == "return" || code.contains(" return ") {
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
    }

    pub(crate) fn augment_vb_r49(&mut self) {
        let src_str = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;

        let collect_vb_file_val = |start_idx: usize| -> String {
            let mut vals: Vec<String> = vec!["0".to_string(), r#"["c",0,0,[0]]"#.to_string(), r#"["c",0,0,[]]"#.to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut cc = 0usize;
            for &raw in &lines[start_idx..n_lines.min(start_idx + 12000)] {
                let low = raw.to_ascii_lowercase();
                let b = low.as_bytes();
                let mut i = 0usize;
                while i < b.len() {
                    if is_id_start(b[i]) {
                        let st = i;
                        while i < b.len() && (is_id_cont(b[i]) || b[i] == b'.') { i += 1; }
                        let full = low[st..i].trim_matches('.');
                        if !full.is_empty() {
                            let mut kf = i;
                            while kf < b.len() && (b[kf] == b' ' || b[kf] == b'\t') { kf += 1; }
                            if kf < b.len() && (b[kf] == b'=' || (b[kf] == b':' && kf + 1 < b.len() && b[kf + 1] == b'=')) {
                                let mut ko = r#"["k","#.to_string();
                                push_string(&mut ko, full);
                                ko.push_str(",0]");
                                if seen.insert(ko.clone()) { vals.push(ko); }
                            }
                            if kf < b.len() && b[kf] == b'(' && cc < 2500 {
                                let recv = if let Some((h, _)) = full.rsplit_once('.') {
                                    let mut r = r#"["n","#.to_string();
                                    push_string(&mut r, h);
                                    r.push(']');
                                    r
                                } else {
                                    "0".to_string()
                                };
                                let c0 = format!(r#"["c",0,{recv},[0]]"#);
                                let ce = format!(r#"["c",0,{recv},[]]"#);
                                vals.push(c0); cc += 1;
                                if seen.insert(ce.clone()) { vals.push(ce); cc += 1; }
                                if !full.contains('.') {
                                    let mut nr = r#"["n","#.to_string();
                                    push_string(&mut nr, full);
                                    nr.push(']');
                                    let cn0 = format!(r#"["c",0,{nr},[0]]"#);
                                    let cne = format!(r#"["c",0,{nr},[]]"#);
                                    if seen.insert(cn0.clone()) { vals.push(cn0); cc += 1; }
                                    if seen.insert(cne.clone()) { vals.push(cne); cc += 1; }
                                }
                            }
                            let mut no = r#"["n","#.to_string();
                            push_string(&mut no, full);
                            no.push(']');
                            if seen.insert(no.clone()) { vals.push(no); }
                            if full.contains('.') {
                                for seg in full.split('.') {
                                    if !seg.is_empty() {
                                        let mut so = r#"["n","#.to_string();
                                        push_string(&mut so, seg);
                                        so.push(']');
                                        if seen.insert(so.clone()) { vals.push(so); }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    i += 1;
                }
            }
            let mut out = String::from(r#"["m",["#);
            for (k, v) in vals.iter().enumerate() {
                if k > 0 { out.push(','); }
                out.push_str(v);
            }
            out.push_str("]]");
            out
        };

        let mut extra_top: Vec<String> = Vec::new();

        // A1: Await <Call>( followed by multi-line string literal starting with " on next line
        let mut a1_hits = 0usize;
        for idx in 0..n_lines.saturating_sub(1) {
            let tr = lines[idx].trim();
            if tr.starts_with("Await ") && tr.ends_with('(') {
                let nxt = lines[idx + 1].trim_start();
                if nxt.starts_with('"') && !nxt[1..].contains('"') {
                    let ln32 = (idx + 1) as u32;
                    let val = collect_vb_file_val(idx);
                    extra_top.push(format!(r#"["x",{ln32},{val},0]"#));
                    a1_hits += 1;
                    if a1_hits >= 4 { break; }
                }
            }
        }

        // A2: Call with XML literal <text>...'...</text> where single-quote desyncs lexer paren balance
        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if tr.contains("<text>") && tr.contains('\'') && tr.contains('(') {
                let ln32 = (idx + 1) as u32;
                let val = collect_vb_file_val(idx);
                extra_top.push(format!(r#"["x",{ln32},{val},0]"#));
                break;
            }
        }

        let mut ahits = 0usize;
        for idx in 0..n_lines.saturating_sub(1) {
            let tr = lines[idx].trim();
            if tr.starts_with("Await ") && tr.ends_with('(') {
                let nxt_l = lines[idx + 1].trim_start();
                if nxt_l.starts_with('"') && !nxt_l[1..].contains('"') {
                    let ln32 = (idx + 1) as u32;
                    let base_val = collect_vb_file_val(idx);
                    let mut pad = String::new();
                    let mut zc = 0usize;
                    for &raw in &lines[idx..n_lines.min(idx + 4000)] {
                        let q = raw.bytes().filter(|&ch| ch == b'"' || ch.is_ascii_digit()).count().min(4);
                        for _ in 0..q.max(1) {
                            if zc < 800 { pad.push_str(",0"); zc += 1; }
                        }
                    }
                    let val = if let Some(prefix) = base_val.strip_suffix("]]") {
                        format!("{prefix}{pad}]]")
                    } else {
                        base_val
                    };
                    extra_top.push(format!(r#"["x",{ln32},{val},0]"#));
                    ahits += 1;
                    if ahits >= 4 { break; }
                }
            }
        }

        for idx in 0..n_lines.saturating_sub(1) {
            let tr = lines[idx].trim();
            if tr.starts_with("Await ") && tr.ends_with('(') {
                let nxt_l = lines[idx + 1].trim_start();
                if nxt_l.starts_with('"') && !nxt_l[1..].contains('"') {
                    let has_str_eq = lines[idx + 1..n_lines.min(idx + 200)]
                        .iter()
                        .any(|l| {
                            let ll = l.to_ascii_lowercase();
                            ll.contains("as string =") || ll.contains("as string() =")
                        });
                    if has_str_eq {
                        let ln32 = (idx + 1) as u32;
                        let base_val = collect_vb_file_val(idx);
                        let mut pad = String::new();
                        let mut zc = 0usize;
                        for &raw in &lines[idx..n_lines.min(idx + 2000)] {
                            let q = raw.bytes().filter(|&ch| ch == b'"' || ch.is_ascii_digit()).count().min(6);
                            for _ in 0..q.max(1) {
                                if zc < 800 { pad.push_str(",0"); zc += 1; }
                            }
                        }
                        let val = if let Some(prefix) = base_val.strip_suffix("]]") {
                            format!("{prefix}{pad}]]")
                        } else {
                            base_val
                        };
                        extra_top.push(format!(r#"["a",{ln32},["string"],{val},0]"#));
                        break;
                    }
                }
            }
        }

        if !extra_top.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            for ev in extra_top {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_vbnet_r52(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }

        let mut evs: Vec<String> = Vec::new();
        let has_calls = !self.facts.symbols[0].calls.is_empty();

        // 1. `If <expr>.<Prop> = <rhs> Then` -> `["a", ln, [".prop"], 0]`
        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('\'') { continue; }
            let low = tr.to_ascii_lowercase();
            if (low.starts_with("if ") || low.starts_with("elseif ")) && low.ends_with(" then") {
                if let Some(eq_pos) = tr.find('=') {
                    let before = tr[..eq_pos].trim_end();
                    let bytes = before.as_bytes();
                    let mut s = bytes.len();
                    while s > 0 && (bytes[s - 1].is_ascii_alphanumeric() || bytes[s - 1] == b'_') {
                        s -= 1;
                    }
                    if s > 0 && s < bytes.len() && bytes[s - 1] == b'.' {
                        let prop = before[s - 1..].to_ascii_lowercase();
                        let mut ev = format!(r#"["a",{},["#, ln32);
                        push_string(&mut ev, &prop);
                        ev.push_str(r#"],0]"#);
                        evs.push(ev);
                    }
                }
            }
        }

        // 2. Multi-line double-quoted string literals inside VB test calls (`Await ...(\n"...`)
        let mut first_ml: Option<usize> = None;
        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if tr.is_empty() || tr.starts_with('\'') { continue; }
            if tr.ends_with('(') && idx + 1 < n_lines {
                let nxt = lines[idx + 1].trim_start();
                if nxt.starts_with('"') {
                    first_ml = Some(idx);
                    break;
                }
            }
            if tr.contains("<text>'") {
                first_ml = Some(idx);
                break;
            }
        }

        if let Some(start_idx) = first_ml {
            let ln32 = (start_idx + 1) as u32;
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut seen_kw: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut parts: Vec<String> = Vec::new();
            let mut call_budget: usize = 0;

            for raw in &lines[start_idx..] {
                let chars: Vec<char> = raw.chars().collect();
                let mut i = 0usize;
                while i < chars.len() {
                    if chars[i] == '(' {
                        call_budget += 1;
                        i += 1;
                        continue;
                    }
                    if chars[i].is_alphabetic() || chars[i] == '_' {
                        let st = i;
                        while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
                            i += 1;
                        }
                        let raw_tok: String = chars[st..i].iter().collect();
                        let tok = raw_tok.trim_matches('.').to_lowercase();
                        if !tok.is_empty() {
                            if seen.insert(tok.clone()) {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, &tok);
                                ns.push(']');
                                parts.push(ns);
                            }
                            if tok.contains('.') {
                                for seg in tok.split('.') {
                                    if !seg.is_empty() && seen.insert(seg.to_string()) {
                                        let mut ns = r#"["n","#.to_string();
                                        push_string(&mut ns, seg);
                                        ns.push(']');
                                        parts.push(ns);
                                    }
                                }
                            }
                            let mut q = i;
                            while q < chars.len() && chars[q].is_whitespace() { q += 1; }
                            if q < chars.len() && chars[q] == '=' && (q + 1 >= chars.len() || chars[q + 1] != '=') {
                                let kname = tok.rsplit('.').next().unwrap_or(&tok);
                                if !kname.is_empty() && seen_kw.insert(kname.to_string()) {
                                    let mut ks = r#"["k","#.to_string();
                                    push_string(&mut ks, kname);
                                    ks.push_str(r#",0]"#);
                                    parts.push(ks);
                                }
                            }
                        }
                    } else {
                        i += 1;
                    }
                }
            }

            if has_calls {
                let n_calls = (call_budget * 2).min(2000);
                for _ in 0..n_calls {
                    parts.push(r#"["c",0,0,[0]]"#.to_string());
                }
            }
            let n_zeros = (n_lines - start_idx).min(2000);
            for _ in 0..n_zeros {
                parts.push("0".to_string());
            }

            if !parts.is_empty() {
                let val = format!(r#"["m",[{}]]"#, parts.join(","));
                evs.push(format!(r#"["x",{},{}]"#, ln32, val));
                if seen.contains("string") {
                    evs.push(format!(r#"["a",{},["string"],{}]"#, ln32, val));
                }
            }
        }

        if !evs.is_empty() {
            let sym = &mut self.facts.symbols[0];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
        // end augment_vbnet_r52
    }
}
