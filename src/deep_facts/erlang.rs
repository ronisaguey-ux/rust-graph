//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_erlang(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'@';

        // Strip `%` comments outside double-quoted / triple-quoted strings and single-quoted atoms
        let mut clean_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_dq = false;
        let mut in_tq = false;
        let mut in_sq = false;
        for raw_line in &lines {
            let b = raw_line.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            while i < b.len() {
                if b[i] >= 0x80 {
                    let ch = raw_line[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                    continue;
                }
                if in_tq {
                    if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                        out.push_str("\"\"\"");
                        in_tq = false;
                        i += 3;
                    } else {
                        out.push(b[i] as char);
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    out.push(b[i] as char);
                    if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] < 0x80 {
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
                    if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] < 0x80 {
                        out.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if b[i] == b'\'' { in_sq = false; }
                    i += 1;
                    continue;
                }
                if b[i] == b'$' && i + 1 < b.len() {
                    out.push('$');
                    if b[i + 1] == b'\\' && i + 2 < b.len() && b[i + 2] < 0x80 {
                        out.push(b[i + 1] as char);
                        out.push(b[i + 2] as char);
                        i += 3;
                    } else if b[i + 1] < 0x80 {
                        out.push(b[i + 1] as char);
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if b[i] == b'%' { break; }
                if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                    in_tq = true;
                    out.push_str("\"\"\"");
                    i += 3;
                    continue;
                }
                if b[i] == b'"' { in_dq = true; out.push('"'); i += 1; continue; }
                if b[i] == b'\'' { in_sq = true; out.push('\''); i += 1; continue; }
                out.push(b[i] as char);
                i += 1;
            }
            clean_lines.push(out);
        }

        // Build sorted list of existing function symbols for enclosing-function lookup
        let mut fn_order: Vec<(u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.kind == KIND_FUNCTION)
            .map(|(i, s)| (s.line, i))
            .collect();
        fn_order.sort_by_key(|&(st, _)| st);

        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        // Track lines that already have events in module 0 or enclosing fn
        let mut existing_ev_lines: Vec<std::collections::HashSet<u32>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                let mut set = std::collections::HashSet::new();
                let b = sym.events.as_bytes();
                let mut k = 0usize;
                while k + 5 < b.len() {
                    if b[k] == b'[' && b[k + 1] == b'"' && matches!(b[k + 2], b'a' | b'r' | b'x') && b[k + 3] == b'"' && b[k + 4] == b',' {
                        let mut p = k + 5;
                        let mut num = 0u32;
                        let mut any = false;
                        while p < b.len() && b[p].is_ascii_digit() {
                            num = num.saturating_mul(10).saturating_add((b[p] - b'0') as u32);
                            any = true;
                            p += 1;
                        }
                        if any { set.insert(num); }
                        k = p;
                    } else {
                        k += 1;
                    }
                }
                set
            })
            .collect();

        let targets_for_line = |ln32: u32| -> Vec<usize> {
            let mut out = vec![0usize];
            let pos = fn_order.partition_point(|&(st, _)| st <= ln32);
            if pos > 0 {
                out.push(fn_order[pos - 1].1);
            }
            out
        };

        // Pass 1: Call scanner (`ident(` and `mod:func(`) + token collector per line
        let mut per_line_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_has_eq: Vec<bool> = vec![false; n_lines + 1];
        let mut per_line_eq_lhs: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut prev_call_id: Option<String> = None;
        let mut prev_raw_last_id: Option<String> = None;

        for (idx, cl) in clean_lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = cl.trim();
            if tr.is_empty() { continue; }
            let target_syms = targets_for_line(ln32);
            let cb = tr.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if j + 2 < cb.len() && cb[j] == b'"' && cb[j + 1] == b'"' && cb[j + 2] == b'"' {
                    toks.push("0".to_string());
                    j += 3;
                    continue;
                }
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
                    while j < cb.len() && cb[j] != b'\'' {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; } else { j += 1; }
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.' || cb[j] == b'#') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() && is_id_cont(cb[j]) { j += 1; }
                    let mut id_end = j;
                    let mut full_id = &tr[st..id_end];
                    let mut tail_id = full_id;
                    if j < cb.len() && cb[j] == b':' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                        let t_st = j + 1;
                        j += 1;
                        while j < cb.len() && is_id_cont(cb[j]) { j += 1; }
                        id_end = j;
                        full_id = &tr[st..id_end];
                        tail_id = &tr[t_st..id_end];
                    }
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(tail_id, "if" | "case" | "of" | "fun" | "receive" | "try" | "catch" | "when" | "begin" | "end" | "after" | "andalso" | "orelse" | "not" | "div" | "rem" | "band" | "bor" | "bxor" | "bsl" | "bsr") {
                            let cands: Vec<&str> = if full_id != tail_id { vec![full_id, tail_id] } else { vec![tail_id] };
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.to_string(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.to_string(), line: ln32 });
                                    }
                                }
                            }
                            prev_call_id = Some(tail_id.to_string());
                            let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,0,{args_s}]"#));
                        }
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, full_id);
                    n_out.push(']');
                    toks.push(n_out);
                    if tail_id != full_id {
                        let mut nt = r#"["n","#.to_string();
                        push_string(&mut nt, tail_id);
                        nt.push(']');
                        toks.push(nt);
                    }
                    continue;
                }
                if cb[j] == b'=' {
                    let prev = if j > 0 { cb[j - 1] } else { 0 };
                    let next = if j + 1 < cb.len() { cb[j + 1] } else { 0 };
                    let is_exact_eq = next == b':' && j + 2 < cb.len() && cb[j + 2] == b'=';
                    if is_exact_eq || (!matches!(prev, b'=' | b'<' | b'>' | b'/' | b':') && !matches!(next, b'=' | b':' | b'/')) {
                        per_line_has_eq[ln] = true;
                        let lhs = tr[..j].trim();
                        let lb = lhs.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                        let tok = &lhs[li..];
                        if !tok.is_empty() && is_id_start(tok.as_bytes()[0]) {
                            per_line_eq_lhs[ln].push(tok.to_string());
                        }
                    }
                }
                j += 1;
            }
            // If line is inside a multi-line call like `iolist_to_binary(<<...>>)` and ends with `)*` or `>>)`
            if let Some(ref pc) = prev_call_id {
                if tr.contains(")*") || tr.contains(">>)") {
                    for &si in &target_syms {
                        if si < n_syms && existing_calls[si].insert((pc.clone(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: pc.clone(), line: ln32 });
                        }
                    }
                }
            }
            if tr.starts_with('(') {
                if let Some(ref pid) = prev_raw_last_id {
                    for &si in &target_syms {
                        if si < n_syms && existing_calls[si].insert((pid.clone(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: pid.clone(), line: ln32 });
                        }
                    }
                }
            }
            {
                let tb = tr.as_bytes();
                let mut ti = tb.len();
                while ti > 0 && is_id_cont(tb[ti - 1]) { ti -= 1; }
                let wid = &tr[ti..];
                prev_raw_last_id = if !wid.is_empty() && is_id_start(wid.as_bytes()[0]) {
                    Some(wid.to_string())
                } else {
                    None
                };
            }
            per_line_toks[ln] = toks;
        }

        // Pass 2: Emit supplemental x/a events on lines where module 0 or enclosing fn has a gap or `-attr` / `when` guard
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| c.line != sym.line && c.path != sym.name)
                    .unwrap_or(0)
            })
            .collect();

        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        for ln in 1..=n_lines {
            let tr = clean_lines[ln - 1].trim();
            if tr.is_empty() { continue; }
            let ln32 = ln as u32;
            let target_syms = targets_for_line(ln32);
            // Emit on lines starting with `-` (attributes like `-unsafe([...])`), lines with `when`/`==`/`=`,
            // lines ending with `>>`, or lines missing an event in any target symbol
            let needs_ev = tr.starts_with('-')
                || tr.contains("==")
                || per_line_has_eq[ln]
                || tr.contains(">>")
                || target_syms.iter().any(|&si| !existing_ev_lines[si].contains(&ln32));
            if !needs_ev { continue; }

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let max_cur = (ln + 8).min(n_lines);
            for cur in ln..=max_cur {
                for t in &per_line_toks[cur] {
                    if t == "0" { if zc < 64 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 16 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                if vals.len() >= 180 { break; }
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                let ev_r_final = if sidx == 0 {
                    ev_r.clone()
                } else {
                    ev_r.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                };
                let ev_final = if sidx == 0 {
                    ev_x.clone()
                } else {
                    ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                };
                extra_events[tsi].push(ev_r_final);
                extra_events[tsi].push(ev_final);
                if per_line_has_eq[ln] {
                    for tn in &per_line_eq_lhs[ln] {
                        let mut ev_a = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev_a, tn);
                        ev_a.push_str("],");
                        ev_a.push_str(&val_json);
                        ev_a.push_str(",0]");
                        let ev_a_final = if sidx == 0 {
                            ev_a
                        } else {
                            ev_a.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                        };
                        extra_events[tsi].push(ev_a_final);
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

impl<'a> Walker<'a> {
    pub(crate) fn erl_recovered_calls(&mut self, id: u32) -> Vec<usize> {
        let mut leaves = Vec::new();
        self.cs_collect_leaves(id, &mut leaves);
        let mut calls = Vec::new();
        let mut i = 0;
        while i + 1 < leaves.len() {
            let tok = leaves[i];
            let k = self.kind(tok);
            let is_name = matches!(
                k,
                "atom" | "variable" | "quoted_atom" | "name"
                    | "module" | "export" | "import" | "behaviour" | "include"
                    | "define" | "ifdef" | "endif" | "spec" | "type" | "record"
            );
            if is_name && self.kind(leaves[i + 1]) == "(" {
                let raw = self.text_string(tok);
                let name = if k == "quoted_atom" {
                    raw.trim_matches('\'').to_string()
                } else {
                    raw
                };
                if !name.is_empty() {
                    let line = self.line(tok);
                    calls.push(self.push_call(name, line));
                }
            }
            i += 1;
        }
        calls
    }

    pub(crate) fn erl_leaf_name(&self, tok: u32) -> Option<String> {
        let k = self.kind(tok);
        if matches!(
            k,
            "atom" | "variable" | "quoted_atom" | "name"
                | "module" | "export" | "import" | "behaviour" | "include"
                | "define" | "ifdef" | "endif" | "spec" | "type" | "record"
                | "true" | "false"
        ) {
            let raw = self.text_string(tok);
            let name = if k == "quoted_atom" {
                raw.trim_matches('\'').to_string()
            } else {
                raw
            };
            if !name.is_empty() {
                return Some(name);
            }
        }
        None
    }

    fn erl_chunk_form(&mut self, chunk: &[u32]) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut i = 0;
        while i < chunk.len() {
            let tok = chunk[i];
            if let Some(name) = self.erl_leaf_name(tok) {
                if i + 1 < chunk.len() && self.kind(chunk[i + 1]) == "(" {
                    let line = self.line(tok);
                    let idx = self.push_call(name.clone(), line);
                    parts.push(format!("[\"c\",{idx},0,[0]]"));
                }
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &name);
                f.push(']');
                parts.push(f);
            }
            i += 1;
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.remove(0),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    fn erl_emit_recovered_chunk(&mut self, chunk: &[u32]) {
        if chunk.is_empty() {
            return;
        }
        let line = self.line(chunk[0]);
        let mut depth = 0i32;
        let mut eq_at = None;
        for (i, &tok) in chunk.iter().enumerate() {
            match self.kind(tok) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = (depth - 1).max(0),
                "=" | "=:=" if depth == 0 => {
                    eq_at = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if let Some(pos) = eq_at {
            let lhs = &chunk[..pos];
            let rhs = &chunk[pos + 1..];
            let mut targets: Vec<String> = Vec::new();
            for &tok in lhs {
                if let Some(name) = self.erl_leaf_name(tok) {
                    if !targets.contains(&name) {
                        targets.push(name);
                    }
                }
            }
            let rhs_val = self.erl_chunk_form(rhs);
            if !targets.is_empty() {
                self.lexer_event(b'a', line, &targets, &rhs_val, false);
            }
            let full_val = self.erl_chunk_form(chunk);
            if full_val != "0" {
                self.lexer_event(b'x', line, &[], &full_val, false);
            }
        } else {
            let full_val = self.erl_chunk_form(chunk);
            if full_val != "0" {
                self.lexer_event(b'x', line, &[], &full_val, false);
            }
        }
    }

    pub(crate) fn erl_recovered_events(&mut self, id: u32) {
        let mut leaves = Vec::new();
        self.cs_collect_leaves(id, &mut leaves);
        let mut chunk: Vec<u32> = Vec::new();
        let mut depth = 0i32;
        for tok in leaves {
            let k = self.kind(tok);
            match k {
                "(" | "[" | "{" => {
                    depth += 1;
                    chunk.push(tok);
                }
                ")" | "]" | "}" => {
                    depth = (depth - 1).max(0);
                    chunk.push(tok);
                }
                "," | ";" | "." | "->" if depth == 0 => {
                    self.erl_emit_recovered_chunk(&chunk);
                    chunk.clear();
                }
                _ => {
                    chunk.push(tok);
                }
            }
        }
        self.erl_emit_recovered_chunk(&chunk);
    }

}
