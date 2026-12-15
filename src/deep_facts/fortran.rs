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
