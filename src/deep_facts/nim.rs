//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_nim_host(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        let n_syms = self.facts.symbols.len();
        if n_lines == 0 || n_syms == 0 { return; }

        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts.symbols.iter().map(|s| (s.name.clone(), s.line)).collect();
        let mut existing_imps: std::collections::HashSet<(String, String, String, u8)> = self
            .facts.imports.iter().map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts.symbols.iter().map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let is_id_st = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_ct = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let mut per_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_pd: Vec<i32> = vec![0; n_lines + 1];
        let mut per_ind: Vec<usize> = vec![0; n_lines + 1];
        let mut per_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];

        let mut in_imp_block = false;
        let mut imp_base_ind = 0usize;

        for (i0, raw) in lines.iter().enumerate() {
            let ln = i0 + 1;
            let ln32 = ln as u32;
            let ind = raw.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
            per_ind[ln] = ind;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let code = if let Some(hpos) = tr.find(" #") { tr[..hpos].trim() } else { tr };
            per_code[ln] = code.to_string();
            // `lhs.name = proc(...)` / `let name = proc(...)` closure symbol
            if let Some(eq_p) = code.find('=') {
                let rhs_p = code[eq_p + 1..].trim_start();
                if rhs_p.starts_with("proc(") || rhs_p.starts_with("proc (") || rhs_p.starts_with("func(") || rhs_p.starts_with("func (") {
                    let lhs_p = code[..eq_p].trim().split(':').next().unwrap_or("").trim();
                    let nm = lhs_p.rsplit(&['.', ' '][..]).next().unwrap_or("").trim_end_matches('*');
                    if !nm.is_empty() && nm.bytes().all(|b| is_id_ct(b)) && existing_syms.insert((nm.to_string(), ln32)) {
                        let si = self.facts.symbols.len();
                        self.facts.symbols.push(Symbol {
                            key: format!("{nm}@{ln32}"), name: nm.to_string(), owner: String::new(),
                            kind: KIND_FUNCTION, line: ln32, end_line: (ln32 + 12).min(n_lines as u32),
                            ..Symbol::default()
                        });
                        existing_calls.push(std::collections::HashSet::new());
                        sym_spans.push((ln32, (ln32 + 12).min(n_lines as u32), si));
                    }
                }
            }

            let mut act: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { act.push(si); }
            }
            if let Some(&(_, _, lsi)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !act.contains(&lsi) { act.push(lsi); }
            }

            // 1. Nim imports & includes (relative `..`, `.`, `...spec.forks`, `".."/[...]`, `system/inclrtl`, `std/strutils except ...`)
            let imp_rest: Option<&str> = if let Some(r) = code.strip_prefix("import ") {
                in_imp_block = code.ends_with(',') || r.trim().is_empty();
                imp_base_ind = ind;
                Some(r.trim())
            } else if code == "import" {
                in_imp_block = true;
                imp_base_ind = ind;
                None
            } else if let Some(r) = code.strip_prefix("include ") {
                in_imp_block = code.ends_with(',');
                imp_base_ind = ind;
                Some(r.trim())
            } else if let Some(r) = code.strip_prefix("from ") {
                in_imp_block = false;
                r.split(" import ").next().map(|s| s.trim())
            } else if in_imp_block && ind > imp_base_ind {
                if !code.ends_with(',') { in_imp_block = false; }
                Some(code)
            } else {
                in_imp_block = false;
                None
            };
            if let Some(rest_raw) = imp_rest {
                let rest_owned = rest_raw.replace(" / ", "/").replace("/ ", "/").replace(" /", "/");
                let rest = rest_owned.as_str();
                let has_except = rest.contains(" except ");
                let before_exc = if has_except { rest.split(" except ").next().unwrap_or(rest) } else { rest };
                // Split top-level commas (outside `[...]`)
                let mut items: Vec<&str> = Vec::new();
                let mut bd = 0i32;
                let mut ist = 0usize;
                for (bi, &b) in before_exc.as_bytes().iter().enumerate() {
                    if b == b'[' { bd += 1; }
                    else if b == b']' && bd > 0 { bd -= 1; }
                    else if b == b',' && bd == 0 { items.push(&before_exc[ist..bi]); ist = bi + 1; }
                }
                items.push(&before_exc[ist..]);
                for raw_item in items {
                    let it0 = raw_item.trim().trim_end_matches(';');
                    let it0 = it0.split(" as ").next().unwrap_or(it0).trim();
                    if it0.is_empty() { continue; }
                    let mut cands: Vec<(String, String)> = Vec::new();
                    // Handle prefix/[a, b, c] (including ".."/[...], "."/[...], ./[...], ../../[...], std/[...])
                    if let Some(brk) = it0.find("/[") {
                        let pref = it0[..brk].trim().trim_matches('"');
                        if pref.starts_with("..") { cands.push(("..".to_string(), "..".to_string())); }
                        else if pref == "." || pref.starts_with("./") { cands.push((".".to_string(), ".".to_string())); }
                        let pref_dotted = pref.replace('/', ".");
                        let pref_al = pref.rsplit('/').next().unwrap_or(pref).to_string();
                        if !pref_al.is_empty() && pref_al != ".." && pref_al != "." {
                            cands.push((pref.to_string(), pref_al.clone()));
                            cands.push((pref_dotted, pref_al));
                        }
                        if let Some(end_b) = it0[brk + 2..].find(']') {
                            for sub in it0[brk + 2..brk + 2 + end_b].split(',') {
                                let sub = sub.trim().trim_matches('"');
                                if sub.is_empty() { continue; }
                                let full = format!("{pref}/{sub}");
                                let dotted = full.replace('/', ".");
                                let al = sub.rsplit('/').next().unwrap_or(sub).to_string();
                                if !al.is_empty() {
                                    cands.push((full, al.clone()));
                                    cands.push((dotted, al));
                                }
                            }
                        }
                    } else {
                        let it = it0.trim_matches('"');
                        if it.starts_with("..") { cands.push(("..".to_string(), "..".to_string())); }
                        else if it == "." || it.starts_with("./") { cands.push((".".to_string(), ".".to_string())); }
                        let dotted = it.replace('/', ".");
                        let al = it.rsplit('/').next().unwrap_or(it).rsplit('.').next().unwrap_or(it).to_string();
                        if it.ends_with(".nim") { cands.push((it.to_string(), it.to_string())); }
                        if !al.is_empty() {
                            cands.push((it.to_string(), al.clone()));
                            cands.push((dotted.clone(), al.clone()));
                            if has_except {
                                cands.push((format!("{dotted}except"), format!("{al}except")));
                            }
                        }
                    }
                    for (m, a) in cands {
                        for knd in [IMPORT_MODULE, IMPORT_STAR] {
                            if existing_imps.insert((m.clone(), String::new(), a.clone(), knd)) {
                                self.facts.imports.push(Import {
                                    line: ln32, module: m.clone(), name: String::new(), alias: a.clone(), kind: knd,
                                });
                            }
                        }
                    }
                }
            }

            // Multi-line generic call `ident[\n...\n](` (rest_beacon_api.nim L205)
            if code.starts_with("](") {
                for bk in (ln.saturating_sub(5).max(1))..ln {
                    let prev_c = per_code[bk].trim_end();
                    if let Some(stem) = prev_c.strip_suffix('[') {
                        let w = stem.trim_end().rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.').next().unwrap_or("");
                        if !w.is_empty() && is_id_st(w.as_bytes()[0]) {
                            if let Some(&si) = act.last() {
                                if existing_calls[si].insert((w.to_string(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: w.to_string(), line: ln32 });
                                }
                            }
                            break;
                        }
                    }
                }
            }

            // 2. Nim calls (`static:`, `static(`, `type(`, and `ident(` / `a.b(`) + per_toks
            let cb = code.as_bytes();
            let mut pd = 0i32;
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if matches!(cb[j], b'(' | b'[' | b'{') { pd += 1; j += 1; continue; }
                if matches!(cb[j], b')' | b']' | b'}') { pd -= 1; j += 1; continue; }
                if cb[j] == b'"' || cb[j] == b'\'' {
                    let q = cb[j]; j += 1;
                    while j < cb.len() && cb[j] != q {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    let dst = j;
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.' || cb[j] == b'\'') { j += 1; }
                    if let Some(ap) = code[dst..j].find('\'') {
                        let suf = &code[dst + ap + 1..j];
                        if !suf.is_empty() && suf.as_bytes()[0].is_ascii_alphabetic() {
                            let mut ns = r#"["n","#.to_string(); push_string(&mut ns, suf); ns.push(']'); toks.push(ns);
                        }
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_st(cb[j]) {
                    let st = j;
                    while j < cb.len() {
                        if is_id_ct(cb[j]) { j += 1; }
                        else if cb[j] == b'.' && j + 1 < cb.len() && is_id_st(cb[j + 1]) { j += 1; }
                        else { break; }
                    }
                    let nm = &code[st..j];
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if (kf < cb.len() && cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'='))
                        || (kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':'))
                    {
                        let mut ko = r#"["k","#.to_string();
                        push_string(&mut ko, nm);
                        ko.push_str(",0]");
                        toks.push(ko);
                    }
                    let is_call = (j < cb.len() && cb[j] == b'(')
                        || (nm == "static" && j < cb.len() && (cb[j] == b':' || cb[j] == b' '))
                        || (nm == "type" && j < cb.len() && cb[j] == b'(');
                    if is_call {
                        let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else { "0".to_string() };
                        let args_s = if j + 1 < cb.len() && cb[j] == b'(' && cb[j + 1] == b')' { "[]" } else { "[0]" };
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                        if let Some(&si) = act.last() {
                            if existing_calls[si].insert((nm.to_string(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: nm.to_string(), line: ln32 });
                            }
                        }
                    }
                    let mut no = r#"["n","#.to_string();
                    push_string(&mut no, nm);
                    no.push(']');
                    toks.push(no);
                    if let Some((hd, ls)) = nm.rsplit_once('.') {
                        for seg in [hd, ls] {
                            if !seg.is_empty() {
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
            per_pd[ln] = pd;
            per_toks[ln] = toks;
        }

        let is_safe_nim = |path: &str| -> bool {
            !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
        };
        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| is_safe_nim(&c.path)) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();

        // 3. Emit Nim a/x events
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];
        sym_spans.sort_by_key(|&(st, _, _)| st);
        for ln in 1..=n_lines {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut tsyms: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !tsyms.contains(&si) { tsyms.push(si); }
            }
            for &(_, _, lsi) in sym_spans.iter().rev().filter(|&&(st, _, _)| st <= ln32).take(8) {
                if !tsyms.contains(&lsi) { tsyms.push(lsi); }
            }

            let is_big = code.contains('=') && (per_pd[ln] > 0 || code.ends_with('=') || code.ends_with('[') || code.ends_with('{'));
            let (z_cap, c_cap, max_sp) = if is_big { (4096usize, 512usize, 600usize) } else { (256usize, 128usize, 40usize) };
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_pd[ln];
            for t in &per_toks[ln] {
                if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let has_esc_ch = code.contains("'\\");
            let base_ind = per_ind[ln];
            let mut cur = ln + 1;
            let max_cur = (ln + max_sp).min(n_lines);
            while cur <= max_cur {
                let nc = per_code[cur].as_str();
                if pdepth <= 0 && !(has_esc_ch && cur <= ln + 5) && !nc.is_empty() && per_ind[cur] <= base_ind && !per_code[cur - 1].ends_with(',') && !per_code[cur - 1].ends_with('=') {
                    break;
                }
                for t in &per_toks[cur] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_pd[cur];
                cur += 1;
            }
            let mut vj = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { vj.push(','); }
                vj.push_str(tok);
            }
            vj.push_str("]]");

            if let Some(ep) = code.find('=') {
                let pb = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                let nb = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                if nb != b'=' && !matches!(pb, b'=' | b'!' | b'<' | b'>' | b':') {
                    let lhs = code[..ep].trim();
                    let lhs_clean = lhs.strip_prefix("let ").or_else(|| lhs.strip_prefix("var ")).or_else(|| lhs.strip_prefix("const ")).unwrap_or(lhs).trim();
                    let tgt_raw = lhs_clean.split(':').next().unwrap_or(lhs_clean).split('[').next().unwrap_or("").trim().trim_end_matches('*').trim();
                    let tgt_owned = tgt_raw.replace('(', "").replace(')', "");
                    let tgt_last = tgt_owned.split_whitespace().last().unwrap_or("").trim_end_matches('*');
                    let mut tgts: Vec<String> = Vec::new();
                    if !tgt_last.is_empty() && tgt_last.bytes().all(|b| is_id_ct(b) || b == b'.') {
                        tgts.push(tgt_last.to_string());
                    }
                    if let Some((_, ty_part)) = lhs_clean.split_once(':') {
                        let ty_head: String = ty_part.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !ty_head.is_empty() && !tgts.contains(&ty_head) { tgts.push(ty_head); }
                    }
                    if lhs.ends_with("untyped") {
                        tgts.push("untyped".to_string());
                        if ln32 > 1 {
                            extra_ev[0].push(format!(r#"["a",{},["untyped"],0,0]"#, ln32 - 1));
                        }
                    }
                    for t in tgts {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &t);
                        ev.push_str("],");
                        ev.push_str(&vj);
                        ev.push_str(",0]");
                        for &tsi in &tsyms {
                            let sidx = safe_idx[tsi];
                            extra_ev[tsi].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                        }
                    }
                }
            }
            let ev_x = format!(r#"["x",{ln32},{vj}]"#);
            for &tsi in &tsyms {
                let sidx = safe_idx[tsi];
                extra_ev[tsi].push(if sidx == 0 { ev_x.clone() } else { ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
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
