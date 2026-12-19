//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_python(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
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
        // Which spans hold each line, read once for both passes below: scanning
        // every span that opened before the line, per line, was O(lines x
        // symbols) (16,000 functions: 8.7 s for --deep).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];

        let mut in_triple: u8 = 0;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_triple != 0 {
                    if i + 2 < bytes.len() && bytes[i] == in_triple && bytes[i + 1] == in_triple && bytes[i + 2] == in_triple {
                        in_triple = 0;
                        stripped_code.push('0');
                        i += 3;
                    } else if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if q != 0 {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped_code.push(ch);
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch2 = raw_line[i..].chars().next().unwrap_or(' ');
                        stripped_code.push(ch2);
                        i += ch2.len_utf8();
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if bytes[i] == b'#' { break; }
                if i + 2 < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') && bytes[i + 1] == bytes[i] && bytes[i + 2] == bytes[i] {
                    in_triple = bytes[i];
                    stripped_code.push('0');
                    i += 3;
                    continue;
                }
                let b = bytes[i];
                if b == b'"' || b == b'\'' { q = b; }
                else if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped_code.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped_code.trim();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            let (inner_sym, orig_inner_sym, last_open) = owners[ln];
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
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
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
                    let norm = &code[st..j];
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'=') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    if kf < cb.len() && cb[kf] == b'(' && !code[..st].trim_end().ends_with("def") {
                        if !matches!(norm, "if"|"elif"|"while"|"for"|"return"|"yield"|"assert"|"del"|"not"|"and"|"or"|"in"|"is"|"lambda"|"def"|"class"|"with"|"except"|"raise") {
                            let mut cands: Vec<String> = vec![norm.to_string()];
                            let segs: Vec<&str> = norm.split('.').collect();
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            if let Some(&si) = target_syms.last() {
                                for cand in cands {
                                    // The CST names a call as a path, never as a glued
                                    // receiver: `A().run` is the constructor `A` and the
                                    // method `.run` linked by the receiver slot.
                                    if cand.contains('(') {
                                        continue;
                                    }
                                    // The CST names a method call `.run` and a call on a
                                    // variable `made.run`; the flat scan only sees the
                                    // last segment. Adding `run` beside either would be a
                                    // second call the source never wrote, and it resolves
                                    // on its own to a method of some class.
                                    let covered = existing_calls[si]
                                        .iter()
                                        .any(|(path, line)| *line == ln32 && (path == &cand || path.ends_with(&format!(".{cand}"))));
                                    if si < n_syms && !covered && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand, line: ln32 });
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
                    push_string(&mut n_out, norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if norm == "None" {
                        toks.push(r#"["n","null"]"#.to_string());
                    }
                    if let Some((head, last_seg)) = norm.rsplit_once('.') {
                        if !head.is_empty() {
                            let mut nh = r#"["n","#.to_string();
                            push_string(&mut nh, head);
                            nh.push(']');
                            toks.push(nh);
                        }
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
                    | "new" | "sizeof" | "if" | "elif" | "else" | "for" | "while" | "try"
                    | "except" | "finally" | "with" | "def" | "class" | "lambda" | "not" | "and" | "or"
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
            let (inner_sym, orig_inner_sym, last_open) = owners[ln];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let is_big_assign = code.contains('=')
                && (per_line_pdelta[ln] > 0 || (ln < n_lines && per_line_pdelta[ln + 1] > 0));
            let (z_cap, c_cap, max_span) = if is_big_assign {
                (2048usize, 512usize, 300usize)
            } else {
                (128usize, 64usize, 40usize)
            };
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + max_span).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 { break; }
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

            let mut cand_targets: Vec<Vec<String>> = Vec::new();
            let cb_a = code.as_bytes();
            let mut eq_pos: Option<usize> = None;
            let mut qch: u8 = 0;
            let mut bd = 0i32;
            for ci in 0..cb_a.len() {
                let b = cb_a[ci];
                if qch != 0 {
                    if b == b'\\' { continue; }
                    if b == qch { qch = 0; }
                    continue;
                }
                if b == b'"' || b == b'\'' { qch = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_full = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | ':' | '@')).trim_end();
                let lhs_no_ann = lhs_full.split(':').next().unwrap_or(lhs_full).trim();
                if lhs_no_ann.contains(',') {
                    let mut tlist: Vec<String> = Vec::new();
                    for seg in lhs_no_ann.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']')).split(',') {
                        let w = seg.trim().trim_start_matches('*');
                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                            tlist.push(w.to_string());
                        }
                    }
                    if !tlist.is_empty() { cand_targets.push(tlist); }
                }
                let lb = lhs_no_ann.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let nm = lhs_no_ann[li..].trim_matches('.');
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    cand_targets.push(vec![nm.to_string()]);
                }
            }
            if let Some(as_pos) = code.rfind(" as ") {
                let after_as = code[as_pos + 4..].trim().trim_end_matches(':').trim();
                let inner = after_as.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
                let mut alist: Vec<String> = Vec::new();
                for seg in inner.split(',') {
                    let w = seg.trim();
                    if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                        alist.push(w.to_string());
                    }
                }
                if !alist.is_empty() { cand_targets.push(alist); }
            }
            if let Some(rest_for) = code.strip_prefix("for ").or_else(|| code.strip_prefix("async for ")) {
                if let Some(in_pos) = rest_for.find(" in ") {
                    let lhs_f = rest_for[..in_pos].trim().trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
                    let mut flist: Vec<String> = Vec::new();
                    for seg in lhs_f.split(',') {
                        let w = seg.trim();
                        if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                            flist.push(w.to_string());
                        }
                    }
                    if !flist.is_empty() { cand_targets.push(flist); }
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
            if code.starts_with("return ") || code == "return" || code.starts_with("yield ") || code.contains(" return ") {
                let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
                let head = format!(r#"["r",{ln32},"#);
                for &tsi in &target_syms {
                    // The CST already wrote this return as a call; the flat
                    // one is a merge of tokens, and `returns_of` reads every
                    // top-level return, so a second one that is not a call
                    // makes a decided return undecided.
                    if self.facts.symbols[tsi].events.contains(&head) || extra_events[tsi].iter().any(|ev| ev.starts_with(&head)) {
                        continue;
                    }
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

    pub(crate) fn augment_python_r45(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let find_all_enc = |ln32: u32| -> Vec<usize> {
            let mut out = Vec::new();
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en { out.push(si); }
            }
            if out.is_empty() { out.push(top_si); }
            out
        };

        let collect_dotted_names = |lo: usize, hi: usize| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let raw = lines[cur];
                let b = raw.as_bytes();
                let mut i = 0usize;
                let mut q: u8 = 0;
                while i < b.len() {
                    if q != 0 {
                        if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
                        if b[i] == q { q = 0; }
                        i += 1;
                        continue;
                    }
                    if b[i] == b'#' { break; }
                    if b[i] == b'"' || b[i] == b'\'' { q = b[i]; i += 1; continue; }
                    if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                        let st = i;
                        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                            i += 1;
                        }
                        let w = raw[st..i].trim_end_matches('.');
                        if !w.is_empty() && seen.insert(w.to_string()) {
                            out.push(w.to_string());
                        }
                        continue;
                    }
                    i += 1;
                }
            }
            out
        };

        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);

            // 1. Multi-line chained assignment with parenthesized target/RHS: `a[...] = b[...] = (\n ... \n) = rhs`
            if tr.ends_with("= (") && tr.matches(" = ").count() >= 2 {
                let lhs: String = tr.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                if !lhs.is_empty() {
                    let mut hi = idx;
                    let mut depth: i32 = 0;
                    for cur in idx..(idx + 12).min(n_lines) {
                        for &ch in lines[cur].as_bytes() {
                            if ch == b'(' { depth += 1; }
                            else if ch == b')' { depth -= 1; }
                        }
                        hi = cur;
                        if cur > idx && depth <= 0 { break; }
                    }
                    let names = collect_dotted_names(idx, hi);
                    let mut vals: Vec<String> = Vec::with_capacity(names.len() + 2);
                    vals.push("0".to_string());
                    for w in &names {
                        let mut nw = r#"["n","#.to_string();
                        push_string(&mut nw, w);
                        nw.push(']');
                        vals.push(nw);
                    }
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &lhs);
                    ev.push_str(r#"],["m",["#);
                    ev.push_str(&vals.join(","));
                    ev.push_str("]],0]");
                    extra_ev[enc_si].push(ev);
                }
            }

            // 2. Annotated lambda assignment: `bar: Callable[[int], int] = lambda arg: arg`
            if tr.contains(" = lambda ") && tr.contains(':') {
                if let Some((before_eq, after_eq)) = tr.split_once(" = lambda ") {
                    if let Some((_, ann)) = before_eq.split_once(':') {
                        let type_name: String = ann.trim().chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if !type_name.is_empty() && type_name.as_bytes()[0].is_ascii_alphabetic() {
                            let mut vals: Vec<String> = Vec::new();
                            for w in after_eq.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !w.is_empty() && (w.as_bytes()[0].is_ascii_alphabetic() || w.as_bytes()[0] == b'_') {
                                    let mut nw = r#"["n","#.to_string();
                                    push_string(&mut nw, w);
                                    nw.push(']');
                                    vals.push(nw);
                                }
                            }
                            if !vals.is_empty() {
                                let mut ev = format!(r#"["a",{ln32},["#);
                                push_string(&mut ev, &type_name);
                                ev.push_str(r#"],["m",["#);
                                ev.push_str(&vals.join(","));
                                ev.push_str("]],0]");
                                for si in find_all_enc(ln32) {
                                    extra_ev[si].push(ev.clone());
                                }
                            }
                        }
                    }
                }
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
