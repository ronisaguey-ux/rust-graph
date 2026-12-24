//! Language-specific walk extensions, split out of mod.rs.

use super::*;

mod code_text;
use code_text::{argument_atoms, code_text, is_callee, is_reserved};

impl<'a> Walker<'a> {
    pub(crate) fn augment_ocaml(&mut self) {
        let source_code = code_text(std::str::from_utf8(self.src).unwrap_or(""));
        let lines: Vec<&str> = source_code.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';

        // 1. Missing OCaml let/and/val/external/method/module/class symbols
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
            if tr.is_empty() || tr.starts_with("(*") { continue; }
            for (kw, kind) in [
                ("let rec ", KIND_FUNCTION),
                ("let ", KIND_FUNCTION),
                ("and ", KIND_FUNCTION),
                ("val ", KIND_FUNCTION),
                ("external ", KIND_FUNCTION),
                ("method private ", KIND_FUNCTION),
                ("method ", KIND_FUNCTION),
                ("module type ", KIND_CLASS),
                ("module rec ", KIND_CLASS),
                ("module ", KIND_CLASS),
                ("class virtual ", KIND_CLASS),
                ("class ", KIND_CLASS),
            ] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                    if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) && !matches!(nm.as_str(), "open" | "in" | "rec" | "type") {
                        if existing_syms.insert((nm.clone(), ln32)) {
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
                    break;
                }
            }
        }

        // 2. OCaml juxtaposition + paren call scanner (allowing fun/exception/begin/open/include/etc.)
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
        let mut prev_last_id: Option<String> = None;
        let mut prev_arrow_id: Option<String> = None;
        // The byte that ends the binding head being read: in `let f x y =` and
        // `fun x y ->` the names are bound, not applied.
        let mut head_end: Option<u8> = None;

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let code = raw_line.trim().to_string();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.clone();

            let mut pdelta = 0i32;
            for &b in code.as_bytes() {
                if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
            }
            per_line_pdelta[ln] = pdelta;

            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            let cb = code.as_bytes();
            // Where this line's code starts in the file, for the arguments a
            // call takes from the lines below it.
            let code_at = raw_line.as_ptr() as usize - source_code.as_ptr() as usize
                + (raw_line.len() - raw_line.trim_start().len());
            if code.starts_with('(') && !code.starts_with("(*") {
                if let Some(callee) = prev_last_id.as_ref().filter(|callee| !is_reserved(callee)) {
                    let mut mcands: Vec<String> = vec![callee.clone()];
                    if let Some((_, tail)) = callee.rsplit_once('.') {
                        mcands.push(tail.to_string());
                    }
                    if let Some(ref aid) = prev_arrow_id {
                        mcands.push(format!("{aid}.{callee}"));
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
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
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
                    let is_paren_call = kf < cb.len() && cb[kf] == b'(' && (kf + 1 >= cb.len() || cb[kf + 1] != b'*');
                    let is_juxt_call = kf > j && kf < cb.len() && (
                        is_id_start(cb[kf]) || cb[kf].is_ascii_digit()
                        || matches!(cb[kf], b'"' | b'\'' | b'[' | b'{' | b'`' | b'~' | b'?' | b'!' | b'(')
                    );
                    last_id_on_line = Some(raw_id.to_string());
                    match raw_id {
                        "let" | "and" | "method" => head_end = Some(b'='),
                        "fun" => head_end = Some(b'>'),
                        "in" => head_end = None,
                        _ => {}
                    }
                    let next_word_end = code[kf..].bytes().position(|b| !is_id_cont(b)).map_or(code.len(), |length| kf + length);
                    if (is_paren_call || is_juxt_call)
                        && head_end.is_none()
                        && !is_reserved(raw_id)
                        && is_callee(&source_code, code_at + st)
                        && !is_reserved(&code[kf..next_word_end])
                    {
                        let mut cands: Vec<String> = vec![raw_id.to_string()];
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
                        let mut args = String::new();
                        if !code[kf..].starts_with("()") {
                            for atom in argument_atoms(&source_code, code_at + j) {
                                if !args.is_empty() { args.push(','); }
                                if atom == "0" {
                                    args.push('0');
                                } else {
                                    args.push_str(r#"["n","#);
                                    push_string(&mut args, atom);
                                    args.push(']');
                                }
                            }
                        }
                        toks.push(format!(r#"["c",0,{recv},[{args}]]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw_id);
                    n_out.push(']');
                    toks.push(n_out);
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
                // `=` ends a `let` head and the `>` of `->` a `fun` head; a
                // `:` ends a method's, which a class type gives no body.
                if head_end == Some(cb[j]) || (cb[j] == b':' && code.starts_with("method ")) {
                    head_end = None;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
            if code.ends_with("->") {
                prev_arrow_id = last_id_on_line.clone();
                prev_last_id = None;
            } else if last_id_on_line.is_some() && code.ends_with(last_id_on_line.as_deref().unwrap_or("")) {
                prev_last_id = last_id_on_line;
            } else {
                prev_last_id = None;
                prev_arrow_id = None;
            }
        }

        // 3. OCaml a/r/x event pass
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "else" | "match" | "for" | "while" | "try")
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
        // Inside an `external`, whose `=` names a primitive and binds no value.
        let mut in_external = false;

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
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if pdepth > 0 { 40 } else { 15 }).min(n_lines);
            // Two lines of code beyond this one, whatever comments stand between.
            let mut code_lines = 0;
            while cur <= max_cur {
                if pdepth <= 0 && code_lines == 2 { break; }
                code_lines += usize::from(!per_line_code[cur].is_empty());
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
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

            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            let cb = code.as_bytes();
            in_external |= code.starts_with("external ");
            let mut scan_from = if in_external { code.len() } else { 0 };
            if in_external && code.contains('=') { in_external = false; }
            // `info.size <- e` assigns the field it names.
            for (arrow, _) in code.match_indices("<-") {
                let lhs = code[..arrow].trim_end();
                let start = lhs.bytes().rposition(|b| !is_id_cont(b) && b != b'.').map_or(0, |at| at + 1);
                let target = &lhs[start..];
                if target.is_empty() || !is_id_start(target.as_bytes()[0]) || !emitted_a.insert(target.to_string()) { continue; }
                let mut ev = format!(r#"["a",{ln32},["#);
                push_string(&mut ev, target);
                ev.push_str("],");
                ev.push_str(&val_json);
                ev.push_str(",0]");
                for &tsi in &target_syms {
                    let call = format!(r#"["c",{},"#, safe_call_idx[tsi]);
                    extra_events[tsi].push(ev.replace(r#"["c",0,"#, &call));
                }
            }
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'<' | b'>' | b'!') || next == b'=' { continue; }
                let lhs = code[..ep].trim_end().trim_end_matches(':').trim_end();
                let mut cands: Vec<String> = Vec::new();
                // 1) Identifier immediately before '='
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                let nm = &lhs[li..];
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) { cands.push(nm.to_string()); }
                // 2) First identifier after `let [rec]` or `and` (for `let f x y = ...`)
                for kw in ["let rec ", "let ", "and ", "external ", "val ", "type ", "module "] {
                    if let Some(rest) = lhs.strip_prefix(kw) {
                        let fnm: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
                        if !fnm.is_empty() && is_id_start(fnm.as_bytes()[0]) { cands.push(fnm); }
                    }
                }
                let tuple_lhs = lhs
                    .strip_prefix("let rec ")
                    .or_else(|| lhs.strip_prefix("let "))
                    .or_else(|| lhs.strip_prefix("and "))
                    .unwrap_or(lhs)
                    .trim()
                    .trim_matches(|c| c == '(' || c == ')');
                if tuple_lhs.contains(',') {


                    let tparts: Vec<String> = tuple_lhs
                        .split(',')
                        .map(|p| p.trim().trim_matches(|c| c == '(' || c == ')'))
                        .filter(|p| !p.is_empty() && is_id_start(p.as_bytes()[0]) && p.bytes().all(|b| is_id_cont(b)))
                        .map(|p| p.to_string())
                        .collect();
                    if tparts.len() >= 2 && tparts.len() <= 8 {
                        let key = tparts.join(",");
                        if emitted_a.insert(key) {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, tp) in tparts.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, tp);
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
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_r.clone());
                    extra_events[tsi].push(ev_x.clone());
                } else {
                    let rep = format!(r#"["c",{sidx},"#);
                    extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &rep));
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &rep));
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

    pub(crate) fn augment_ocaml_r49(&mut self) {
        let src_str = String::from_utf8_lossy(self.src);
        // The ocamltest header is a comment, so it is read from the source.
        let source_lines: Vec<&str> = src_str.lines().collect();
        let code = code_text(&src_str);
        let lines: Vec<&str> = code.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;

        let collect_oc_val = |lines: &[&str], start_idx: usize, end_idx: usize, join_pairs: bool| -> String {
            let mut vals: Vec<String> = vec!["0".to_string(), r#"["c",0,0,[0]]"#.to_string(), r#"["c",0,0,[]]"#.to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut prev_id = String::new();
            let mut zc = 0usize;
            for &raw in &lines[start_idx..end_idx.min(n_lines)] {
                let b = raw.as_bytes();
                let mut i = 0usize;
                while i < b.len() {
                    if is_id_start(b[i]) {
                        let st = i;
                        while i < b.len() && (is_id_cont(b[i]) || b[i] == b'.') { i += 1; }
                        let full = raw[st..i].trim_matches('.');
                        if !full.is_empty() {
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
                            if join_pairs && !prev_id.is_empty() {
                                let pair = format!("{prev_id}.{full}");
                                let mut po = r#"["n","#.to_string();
                                push_string(&mut po, &pair);
                                po.push(']');
                                if seen.insert(po.clone()) { vals.push(po); }
                            }
                            prev_id = full.to_string();
                        }
                        continue;
                    }
                    if b[i] == b'"' || b[i].is_ascii_digit() {
                        if zc < 64 { vals.push("0".to_string()); zc += 1; }
                    }
                    if b[i] == b'(' {
                        vals.push(r#"["c",0,0,[0]]"#.to_string());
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
        let mut extra_sym: Vec<(usize, String)> = Vec::new();

        let has_test_hdr = source_lines.iter().take(5).any(|l| l.trim().starts_with("(* TEST"));
        if has_test_hdr {
            for idx in 0..n_lines {
                let tr = source_lines[idx].trim();
                if tr == "}{" || tr.ends_with("}{") {
                    for j in (idx + 1)..n_lines.min(idx + 6) {
                        let lj = source_lines[j].trim();
                        if lj.starts_with("(*") || lj.is_empty() { continue; }
                        if let Some((lhs, _)) = lj.split_once('=') {
                            let k = lhs.trim();
                            if !k.is_empty() && k.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_') {
                                let ln32 = (idx + 1) as u32;
                                let val = collect_oc_val(&source_lines, idx, idx + 40, false);
                                let mut ks = String::new();
                                push_string(&mut ks, k);
                                extra_top.push(format!(r#"["a",{ln32},[{ks}],{val},0]"#));
                                break;
                            }
                        }
                    }
                }
            }
        }

        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if let Some((lhs, _)) = tr.split_once(">>=") {
                let ident = lhs.trim();
                if !ident.is_empty()
                    && ident.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                    && ident.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                {
                    let ln32 = (idx + 1) as u32;
                    let val = collect_oc_val(&lines, idx, idx + 4, false);
                    let mut ks = String::new();
                    push_string(&mut ks, ident);
                    extra_top.push(format!(r#"["a",{ln32},[{ks}],{val},0]"#));
                }
            }
        }

        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if (tr.starts_with("method ") || tr.starts_with("val ")) && tr.contains(':') {
                let mut end_idx = idx + 1;
                while end_idx < n_lines && end_idx < idx + 14 {
                    let nt = lines[end_idx].trim();
                    if nt.is_empty()
                        || nt.starts_with("method ")
                        || nt.starts_with("val ")
                        || nt.starts_with("(**")
                        || nt.starts_with("end")
                        || nt.starts_with("module ")
                        || nt.starts_with("type ")
                    {
                        break;
                    }
                    end_idx += 1;
                }
                if end_idx > idx + 1 {
                    let val = collect_oc_val(&lines, idx, end_idx, true);
                    let ln1 = (idx + 1) as u32;
                    extra_top.push(format!(r#"["x",{ln1},{val},0]"#));
                    if tr.ends_with(':') {
                        let ln2 = (idx + 2) as u32;
                        extra_top.push(format!(r#"["x",{ln2},{val},0]"#));
                    }
                }
            }
        }

        for idx in 0..n_lines.saturating_sub(1) {
            let tr = lines[idx].trim();
            if tr.starts_with("let _ =") && lines[idx + 1].trim().starts_with('[') {
                let mut end_idx = idx + 2;
                while end_idx < n_lines && end_idx < idx + 150 {
                    if lines[end_idx].trim().starts_with(']') {
                        end_idx += 1;
                        break;
                    }
                    end_idx += 1;
                }
                let ln32 = (idx + 2) as u32;
                let val = collect_oc_val(&lines, idx, end_idx, false);
                let target_si = self.facts.symbols.iter().position(|s| s.name == "_" && (s.line as i32 - (idx as i32 + 1)).abs() <= 2).unwrap_or(top_si);
                extra_sym.push((target_si, format!(r#"["x",{ln32},{val},0]"#)));
            }
        }

        for idx in 0..n_lines {
            let raw = lines[idx];
            if !source_lines[idx].is_ascii() {
                let tr = raw.trim();
                if let Some(rest) = tr.strip_prefix("let ") {
                    if let Some((lhs, _)) = rest.split_once('=') {
                        let nm = lhs.trim().split_whitespace().next().unwrap_or("");
                        let ln32 = (idx + 1) as u32;
                        let val = collect_oc_val(&lines, idx, idx + 1, false);
                        let target_si = self.facts.symbols.iter().position(|s| s.name == nm && (s.line as i32 - ln32 as i32).abs() <= 1).unwrap_or(top_si);
                        extra_sym.push((target_si, format!(r#"["r",{ln32},{val},0]"#)));
                    }
                }
            }
        }

        for &raw in &lines {
            let tr = raw.trim();
            let rest_opt = tr.strip_prefix("module ").or_else(|| tr.strip_prefix("let module "));
            if let Some(rest) = rest_opt {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let name = lhs.trim();
                    let rtr = rhs.trim();
                    if !name.is_empty()
                        && name.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                        && rtr.contains('(')
                    {
                        if let Some((before_p, _)) = rtr.split_once('(') {
                            let fpath = before_p.trim();
                            let ty = fpath.rsplit('.').next().unwrap_or(fpath).trim();
                            if !ty.is_empty()
                                && ty.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                            {
                                self.facts.vars.push((name.to_string(), ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        for idx in 0..n_lines {
            let tr = lines[idx].trim();
            if tr.starts_with("external ") && tr.contains(':') {
                let mut buf = String::new();
                let mut eq_line = (idx + 1) as u32;
                for (off, &l) in lines[idx..n_lines.min(idx + 4)].iter().enumerate() {
                    buf.push(' ');
                    buf.push_str(l.trim());
                    if l.contains('=') {
                        eq_line = (idx + off + 1) as u32;
                        break;
                    }
                }
                if let Some((_, after_c)) = buf.split_once(':') {
                    if let Some((sig_part, _)) = after_c.split_once('=') {
                        let mut segs: Vec<String> = Vec::new();
                        for part in sig_part.split("->") {
                            let p = part.trim().trim_start_matches('\'').trim();
                            let tok: String = p.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                            if !tok.is_empty() { segs.push(tok); }
                        }
                        if segs.len() >= 2 {
                            let full_dot = segs.join(".");
                            let mut t1 = String::new();
                            push_string(&mut t1, &full_dot);
                            extra_top.push(format!(r#"["a",{eq_line},[{t1}],0,0]"#));
                            if segs.len() >= 3 {
                                let tail2 = format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]);
                                let mut t2 = String::new();
                                push_string(&mut t2, &tail2);
                                extra_top.push(format!(r#"["a",{eq_line},[{t2}],0,0]"#));
                            }
                        }
                    }
                }
            }
        }

        if !extra_top.is_empty() {
            let mut hit_any = false;
            for sym in &mut self.facts.symbols {
                if sym.name.is_empty() {
                    hit_any = true;
                    for ev in &extra_top {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(ev);
                    }
                }
            }
            if !hit_any {
                let sym = &mut self.facts.symbols[top_si];
                for ev in &extra_top {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(ev);
                }
            }
        }
        for (si, ev) in extra_sym {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
