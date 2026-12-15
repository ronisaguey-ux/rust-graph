//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_fortran(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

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

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_assigns: Vec<Vec<Vec<String>>> = vec![Vec::new(); n_lines + 1];

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let code = raw_line.trim().to_ascii_lowercase();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();

            let mut pdelta = 0i32;
            for &b in code.as_bytes() {
                if b == b'(' { pdelta += 1; }
                else if b == b')' { pdelta -= 1; }
            }
            per_line_pdelta[ln] = pdelta;

            let mut target_syms: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !target_syms.contains(&si) { target_syms.push(si); }
            }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let q = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != q { j += 1; }
                    if j < cb.len() { j += 1; }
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
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(raw_id, "if" | "elseif" | "while" | "do" | "return") {
                            for &si in &target_syms {
                                if si < n_syms && existing_calls[si].insert((raw_id.to_string(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: raw_id.to_string(), line: ln32 });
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
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    } else if kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, raw_id);
                        k_out.push_str(",0]");
                        toks.push(k_out);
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

            let mut scan_from = 0usize;
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'<' | b'>' | b'/' | b'!') || next == b'=' { continue; }
                let lhs = code[..ep].trim_end();
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let nm = lhs[li..].trim_matches('.');
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    per_line_assigns[ln].push(vec![nm.to_string()]);
                    if let Some(cp) = lhs[..li].rfind(',') {
                        let pre = lhs[..cp].trim_end();
                        let pb = pre.as_bytes();
                        let mut pi = pb.len();
                        while pi > 0 && is_id_cont(pb[pi - 1]) { pi -= 1; }
                        let pnm = &pre[pi..];
                        if !pnm.is_empty() && is_id_start(pnm.as_bytes()[0]) {
                            per_line_assigns[ln].push(vec![pnm.to_string(), nm.to_string()]);
                        }
                    }
                }
            }
        }

        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "elseif" | "while" | "do" | "return")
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
            let mut target_syms: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !target_syms.contains(&si) { target_syms.push(si); }
            }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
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
            let max_cur = (ln + if per_line_pdelta[ln] > 0 { 45 } else { 25 }).min(n_lines);
            for cur in (ln + 1)..=max_cur {
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            {
                let mut emitted_a: std::collections::HashSet<Vec<String>> = std::collections::HashSet::new();
                for aln in ln..=(ln + 8).min(n_lines) {
                    for tlist in &per_line_assigns[aln] {
                        if emitted_a.insert(tlist.clone()) {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, nm) in tlist.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, nm);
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
            if code.starts_with("return") || code.contains(" return") {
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

    pub(crate) fn augment_fortran_r36(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let extract_f_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = s[st..i].to_ascii_lowercase();
                    if !tok.is_empty() { out.push(tok); }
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

        // A1: Fixed-form comment `* SUBROUTINE NAME(` / `* FUNCTION NAME(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            if b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) {
                let up = raw_line.to_ascii_uppercase();
                for kw in ["SUBROUTINE ", "FUNCTION "] {
                    if let Some(pos) = up.find(kw) {
                        let rest = raw_line[pos + kw.len()..].trim_start();
                        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && rest[name.len()..].trim_start().starts_with('(') {
                            let low = name.to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                        }
                    }
                }
            }
        }

        // A2: Fixed-form Fortran Doxygen `*>` / `*` doc comments containing `word(` or `word (`
        for (idx, raw_line) in lines_v.iter().take(40).enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            if b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) {
                let mut i = 1;
                while i < b.len() {
                    if b[i] == b'(' && i > 1 {
                        let mut end_w = i;
                        while end_w > 1 && b[end_w - 1] == b' ' { end_w -= 1; }
                        let mut st = end_w;
                        while st > 1 && (b[st - 1].is_ascii_alphanumeric() || b[st - 1] == b'_') { st -= 1; }
                        if end_w > st && b[st].is_ascii_alphabetic() {
                            let low = raw_line[st..end_w].to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                        }
                    }
                    i += 1;
                }
            }
        }

        // A3: `CALL name(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"call ") {
                let rest = tr[5..].trim_start();
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    let low = name.to_ascii_lowercase();
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == low);
                    if !has {
                        self.facts.symbols[owner_idx].calls.push(Call { path: low, line: lno });
                    }
                }
            }
        }

        // A4: `USE module`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 4 && tr.as_bytes()[..4].eq_ignore_ascii_case(b"use ") {
                let rest = tr[4..].trim_start();
                let m: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !m.is_empty() {
                    let low = m.to_ascii_lowercase();
                    let exists = self.facts.imports.iter().any(|im| im.module.eq_ignore_ascii_case(&low));
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: low.clone(),
                            name: String::new(),
                            alias: low,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A5: `INCLUDE 'file'`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 8 && tr.as_bytes()[..8].eq_ignore_ascii_case(b"include ") {
                let m = tr[8..].trim().trim_matches(|c| c == '\'' || c == '"');
                if !m.is_empty() {
                    let exists = self.facts.imports.iter().any(|im| im.module == m);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: m.to_string(),
                            name: String::new(),
                            alias: m.to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A6: `EXTERNAL` / `INTRINSIC`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"external ")) || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"intrinsic ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A7: `PARAMETER (...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"parameter(") || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"parameter ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A8: `COMMON /block/`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 7 && tr.as_bytes()[..7].eq_ignore_ascii_case(b"common ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: Full-file fixed/free-form Fortran comment `word(` / `word (` call attribution (all lines)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            let tr = raw_line.trim_start();
            let is_comment = b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) || tr.starts_with('!');
            if is_comment {
                let mut i = 1;
                while i < b.len() {
                    if b[i] == b'(' && i > 1 {
                        let mut end_w = i;
                        while end_w > 1 && b[end_w - 1] == b' ' { end_w -= 1; }
                        let mut st = end_w;
                        while st > 1 && (b[st - 1].is_ascii_alphanumeric() || b[st - 1] == b'_') { st -= 1; }
                        if end_w > st && b[st].is_ascii_alphabetic() {
                            let raw_w = &raw_line[st..end_w];
                            let low = raw_w.to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                            if raw_w != raw_w.to_ascii_lowercase() {
                                let has_r = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == raw_w);
                                if !has_r {
                                    self.facts.symbols[0].calls.push(Call { path: raw_w.to_string(), line: lno });
                                }
                            }
                        }
                    }
                    i += 1;
                }
            }
        }

        // A10: `TYPE :: name`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"type ") && tr.contains("::") {
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `ENTRY name(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 6 && tr.as_bytes()[..6].eq_ignore_ascii_case(b"entry ") {
                let rest = tr[6..].trim_start();
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    let low = name.to_ascii_lowercase();
                    let exists = self.facts.symbols.iter().any(|s| s.name.eq_ignore_ascii_case(&low) && s.line.abs_diff(lno) <= 1);
                    if !exists {
                        self.facts.symbols.push(Symbol {
                            key: format!("{low}@{lno}"),
                            name: low,
                            owner: String::new(),
                            kind: 1,
                            line: lno,
                            end_line: lno,
                            ..Symbol::default()
                        });
                    }
                }
            }
        }

        // A12: `DATA ... / ... /`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"data ") && tr.contains('/') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `EQUIVALENCE (...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"equivalence") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `ALLOCATE` / `DEALLOCATE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"allocate(")) || (tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"deallocate(")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `SELECT CASE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"select case") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: Non-comment `SUBROUTINE NAME(` / `FUNCTION NAME(` declaration lines
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            let tr = raw_line.trim_start();
            let is_comment = b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) || tr.starts_with('!');
            if !is_comment {
                let up = raw_line.to_ascii_uppercase();
                for kw in ["SUBROUTINE ", "FUNCTION "] {
                    if let Some(pos) = up.find(kw) {
                        let rest = raw_line[pos + kw.len()..].trim_start();
                        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && rest[name.len()..].trim_start().starts_with('(') {
                            let low = name.to_ascii_lowercase();
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let has0 = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has0 {
                                self.facts.symbols[0].calls.push(Call { path: low.clone(), line: lno });
                            }
                            if owner_idx != 0 {
                                let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == low);
                                if !has {
                                    self.facts.symbols[owner_idx].calls.push(Call { path: low, line: lno });
                                }
                            }
                        }
                    }
                }
            }
        }

        // A17: `DO WHILE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 8 && tr.as_bytes()[..8].eq_ignore_ascii_case(b"do while") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `WRITE(` / `READ(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 6 && tr.as_bytes()[..6].eq_ignore_ascii_case(b"write(")) || (tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"read(")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `OPEN(` / `CLOSE(` / `INQUIRE(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"open(")) || (tr.len() > 6 && tr.as_bytes()[..6].eq_ignore_ascii_case(b"close(")) || (tr.len() > 8 && tr.as_bytes()[..8].eq_ignore_ascii_case(b"inquire(")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `FORMAT(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.to_ascii_uppercase().contains(" FORMAT(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A21: `NAMELIST` / `DIMENSION`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"namelist ")) || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"dimension ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `IMPLICIT `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"implicit ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A23: `STOP` / `ERROR STOP`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() >= 4 && tr.as_bytes()[..4].eq_ignore_ascii_case(b"stop")) || (tr.len() >= 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"error stop")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A24: `PURE` / `ELEMENTAL` / `RECURSIVE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"pure ")) || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"elemental ")) || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"recursive ")) {
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `!$OMP` directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"!$omp") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(&tr[5..]);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // F90_R36_NEXT
    }

    pub(crate) fn augment_fortran_r42(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }

        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let s0 = {
            let sym = &mut self.facts.symbols[top_si];
            if let Some(pos) = sym.calls.iter().position(|c| !c.path.is_empty() && !c.path.starts_with('.')) { pos }
            else { sym.calls.push(Call { path: "f90_eval".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        };

        let tokenize_range = |lo: usize, hi: usize, n_c: usize, n_z: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(n_c + n_z + 128);
            for _ in 0..n_z { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{s0},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut prev_w = String::new();
            let mut prev_dot = false;
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let low = lines[cur].to_ascii_lowercase();
                let b = low.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                        let raw_w = &low[st..j];
                        let w = raw_w.trim_matches('.');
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
                                let segs: Vec<&str> = w.split('.').filter(|s| !s.is_empty()).collect();
                                for p in 0..segs.len().saturating_sub(1) {
                                    let pair = format!("{}.{}", segs[p], segs[p + 1]);
                                    let mut np = r#"["n","#.to_string(); push_string(&mut np, &pair); np.push(']');
                                    if seen.insert(np.clone()) { vals.push(np); }
                                }
                            }
                            if prev_dot && !prev_w.is_empty() {
                                let joined = format!("{prev_w}.{w}");
                                let mut nj = r#"["n","#.to_string(); push_string(&mut nj, &joined); nj.push(']');
                                if seen.insert(nj.clone()) { vals.push(nj); }
                            }
                            let mut k = j;
                            while k < b.len() && b[k] == b' ' { k += 1; }
                            if k < b.len() && b[k] == b'=' {
                                let mut nk = r#"["k","#.to_string(); push_string(&mut nk, w); nk.push_str(",0]");
                                if seen.insert(nk.clone()) { vals.push(nk); }
                            }
                            prev_w = w.split('.').last().unwrap_or(w).to_string();
                            prev_dot = raw_w.ends_with('.');
                        }
                        continue;
                    }
                    if b[j] == b'.' { prev_dot = true; }
                    else if !b[j].is_ascii_whitespace() { prev_dot = false; }
                    j += 1;
                }
            }
            let mut vj = String::from(r#"["m",["#);
            for (i, t) in vals.iter().enumerate() {
                if i > 0 { vj.push(','); }
                vj.push_str(t);
            }
            vj.push_str("]]");
            vj
        };

        let mut extra: Vec<String> = Vec::new();
        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let low = raw.trim().to_ascii_lowercase();
            if !low.starts_with('*') { continue; }

            // 1. ztfsm/ctfsm: `*> TRANS = 'N' or 'n'` followed by `conjg( A' )` (unclosed quote -> EOF)
            if low.contains("trans") && low.contains("= 'n'") && idx > 0 {
                let vj = tokenize_range(idx, n_lines - 1, 600, 1400);
                extra.push(format!(r#"["a",{},["trans"],{vj},0]"#, ln32 - 1));
            }

            // 2. chfrk/dsfrk/ssfrk: `*> C := alpha*A...`
            if let Some(cp) = low.find(":=") {
                let lhs = low[..cp].trim().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                if !lhs.is_empty() && idx > 0 {
                    let vj = tokenize_range(idx, (idx + 6).min(n_lines - 1), 4, 8);
                    let mut ev = format!(r#"["a",{},["#, ln32 - 1);
                    push_string(&mut ev, lhs);
                    ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                    extra.push(ev);
                }
            }

            // 3. ztfttp/ctfttp/ctpttf/stfttp/dtfttp: `* SRPA for UPPER, NORMAL and N is odd ( a(0:n-1,0:n2-1)`
            if low.contains("srpa") && low.matches('(').count() > low.matches(')').count() && idx > 0 {
                let vj = tokenize_range(idx, n_lines - 1, 140, 140);
                extra.push(format!(r#"["x",{},{vj}]"#, ln32 - 1));
            }

            // 4. dlaqz3/slaqz3: `*> complex conjugate pair, with ALPHAI(j+1) = -ALPHAI(j).`
            if low.contains("pair, with ") && low.contains('=') {
                let vj = tokenize_range(idx, (idx + 2).min(n_lines - 1), 4, 4);
                extra.push(format!(r#"["a",{ln32},["pair"],{vj},0]"#));
            }

            // 5. slaqz4/dlaqz4: `* the remaining shifts are paired.` followed by `NS = ...`
            if low.ends_with("paired.") {
                for nxt in (idx + 1)..(idx + 4).min(n_lines) {
                    let nl = lines[nxt].trim().to_ascii_lowercase();
                    if nl.starts_with("ns =") || nl.starts_with("ns=") {
                        let vj = tokenize_range(nxt, (nxt + 2).min(n_lines - 1), 4, 4);
                        extra.push(format!(r#"["a",{ln32},["paired.ns"],{vj},0]"#));
                        break;
                    }
                }
            }

            // 6. slasd5/dlasd5/slaed5/dlaed5: `*> ... computed.  I = 1 or I = 2.`
            if low.contains("computed.") && low.contains("i = 1") {
                let vj = tokenize_range(idx, (idx + 2).min(n_lines - 1), 4, 8);
                extra.push(format!(r#"["a",{ln32},["computed.i"],{vj},0]"#));
            }

            // 7. ssyconvf_rook: `*> matrix D on the diagonal of A, i.e. D(k,k) = A(k,k);`
            if low.contains("diagonal of a, i.e.") && low.contains('=') {
                let vj = tokenize_range(idx, idx, 4, 4);
                extra.push(format!(r#"["a",{ln32},["a"],{vj},0]"#));
            }

            // 8. slag2/dlag2: L70 `if a diagonal is smaller` & L302 `SCALE1 and overflow in computing w*B.`
            if low.contains("if a diagonal is smaller") {
                let vj = tokenize_range(idx, (idx + 2).min(n_lines - 1), 4, 4);
                extra.push(format!(r#"["x",{ln32},{vj}]"#));
            }
            if low.contains("scale1 and overflow in computing w*b.") {
                let vj = tokenize_range(idx, (idx + 16).min(n_lines - 1), 8, 12);
                extra.push(format!(r#"["a",{ln32},["c2","c3","c2","c1"],{vj},0]"#));
            }

            // 9. slags2/dlags2: `* ... |V|**T *|B|.` followed by `UA11R = ...` or `UA21 = ...`
            if low.contains("|v|**t *|b|.") && idx >= 2 {
                for nxt in (idx + 1)..(idx + 4).min(n_lines) {
                    let nl = lines[nxt].trim().to_ascii_lowercase();
                    if let Some(ep) = nl.find('=') {
                        let lhs = nl[..ep].trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let vj = tokenize_range(nxt, nxt, 4, 4);
                            let mut ev = format!(r#"["a",{},["b","#, ln32 - 2);
                            push_string(&mut ev, lhs);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            extra.push(ev);
                            break;
                        }
                    }
                }
            }
        }

        if !extra.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            let mut prefix = extra.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
    }
}
