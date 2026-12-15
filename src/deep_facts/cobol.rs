//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_cobol(&mut self) {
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
                if cb[j] == b'"' || cb[j] == b'\'' {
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
                    while j < cb.len() && (is_id_cont(cb[j]) || cb[j] == b'-') { j += 1; }
                    let raw_id = code[st..j].trim_end_matches('-');
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'(' {
                        for &si in &target_syms {
                            if si < n_syms && existing_calls[si].insert((raw_id.to_string(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: raw_id.to_string(), line: ln32 });
                            }
                        }
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,0,{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if raw_id == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    }
                    if raw_id.contains('-') {
                        for seg in raw_id.split('-') {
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

        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "else" | "return" | "perform")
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
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 128 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 64 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if pdepth > 0 { 25 } else { 3 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && per_line_code[cur - 1].ends_with('.') { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 128 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 64 { vals.push(t.clone()); cc += 1; } }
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
}
