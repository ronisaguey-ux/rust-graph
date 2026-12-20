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

    pub(crate) fn augment_nim_r34(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let is_nim_kw = |w: &str| -> bool {
            matches!(
                w,
                "addr" | "and" | "as" | "asm" | "bind" | "block" | "break" | "case" | "cast"
                    | "concept" | "const" | "continue" | "converter" | "defer" | "discard"
                    | "distinct" | "div" | "do" | "elif" | "else" | "end" | "enum" | "except"
                    | "export" | "finally" | "for" | "from" | "func" | "if" | "import" | "in"
                    | "include" | "interface" | "is" | "isnot" | "iterator" | "let" | "macro"
                    | "method" | "mixin" | "mod" | "not" | "notin" | "object" | "of" | "or"
                    | "out" | "proc" | "ptr" | "raise" | "ref" | "return" | "shl" | "shr"
                    | "static" | "template" | "try" | "tuple" | "type" | "using" | "var"
                    | "when" | "while" | "xor" | "yield"
            )
        };
        let strip_nim_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && b[i] == b'#' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let extract_nim_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && b[i] == b'#' { break; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() && !is_nim_kw(tok) {
                        out.push(tok.to_string());
                    }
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
        let fmt_call_args_nim = |arg_str: &str, calls_vec: &mut Vec<Call>, lno: u32| -> Vec<String> {
            let mut parts: Vec<String> = Vec::new();
            // split top-level commas
            let mut depth = 0i32;
            let mut in_dq = false;
            let mut esc = false;
            let mut cur = String::new();
            let mut raw_args: Vec<String> = Vec::new();
            for ch in arg_str.chars() {
                if esc { cur.push(ch); esc = false; continue; }
                if ch == '\\' && in_dq { cur.push(ch); esc = true; continue; }
                if ch == '"' { in_dq = !in_dq; cur.push(ch); continue; }
                if !in_dq {
                    if matches!(ch, '(' | '[' | '{') { depth += 1; }
                    else if matches!(ch, ')' | ']' | '}') { depth -= 1; }
                    else if ch == ',' && depth == 0 {
                        raw_args.push(cur.trim().to_string());
                        cur.clear();
                        continue;
                    }
                }
                cur.push(ch);
            }
            if !cur.trim().is_empty() { raw_args.push(cur.trim().to_string()); }
            for a in raw_args {
                // Check keyword argument `key = val` at top level
                let mut eq_pos: Option<usize> = None;
                let mut dp = 0i32;
                let mut dq = false;
                let ab = a.as_bytes();
                let mut k = 0;
                while k < ab.len() {
                    if ab[k] == b'"' { dq = !dq; }
                    else if !dq {
                        if matches!(ab[k], b'(' | b'[' | b'{') { dp += 1; }
                        else if matches!(ab[k], b')' | b']' | b'}') { dp -= 1; }
                        else if ab[k] == b'=' && dp == 0 && ab.get(k + 1) != Some(&b'=') && (k == 0 || !matches!(ab[k - 1], b'!' | b'<' | b'>' | b'=')) {
                            eq_pos = Some(k);
                            break;
                        }
                    }
                    k += 1;
                }
                if let Some(ep) = eq_pos {
                    let key = a[..ep].trim();
                    let val = a[ep + 1..].trim();
                    if !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let vnames = extract_nim_idents(val);
                        let vexpr = if vnames.is_empty() {
                            "0".to_string()
                        } else if vnames.len() == 1 {
                            format!("[\"n\",\"{}\"]", vnames[0])
                        } else {
                            let ps: Vec<String> = vnames.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                            format!("[\"m\",[{}]]", ps.join(","))
                        };
                        parts.push(format!("[\"k\",\"{key}\",{vexpr}]"));
                        continue;
                    }
                }
                // Check nested call `foo(...)`
                if let Some(lp) = a.find('(') {
                    let head = a[..lp].trim();
                    if !head.is_empty() && head.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let inner = a[lp + 1..].trim_end_matches(')');
                        let inames = extract_nim_idents(inner);
                        let mut ip: Vec<String> = inames.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                        if ip.is_empty() { ip.push("0".to_string()); }
                        let ci = calls_vec.len();
                        calls_vec.push(Call { path: head.to_string(), line: lno });
                        parts.push(format!("[\"c\",{ci},0,[{}]]", ip.join(",")));
                        continue;
                    }
                }
                let ns = extract_nim_idents(&a);
                if ns.is_empty() {
                    parts.push("0".to_string());
                } else if ns.len() == 1 && !a.contains('/') && !a.contains('@') {
                    parts.push(format!("[\"n\",\"{}\"]", ns[0]));
                } else {
                    let mut ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    ps.push("0".to_string());
                    parts.push(format!("[\"m\",[{}]]", ps.join(",")));
                }
            }
            parts
        };

        // A1: Nim calls with named/keyword arguments `callee(..., key = val)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains('(') && tr.contains('=') && !tr.starts_with("proc ") && !tr.starts_with("func ") && !tr.starts_with("template ") && !tr.starts_with("macro ") && !tr.starts_with("method ") && !tr.starts_with("iterator ") {
                let mut block = tr.to_string();
                let mut dp: i32 = tr.chars().map(|c| if c == '(' { 1 } else if c == ')' { -1 } else { 0 }).sum();
                let mut j = idx + 1;
                while dp > 0 && j < lines_v.len().min(idx + 10) {
                    let c = strip_nim_comment(lines_v[j]);
                    dp += c.chars().map(|ch| if ch == '(' { 1 } else if ch == ')' { -1 } else { 0 }).sum::<i32>();
                    block.push(' ');
                    block.push_str(c.trim());
                    j += 1;
                }
                if let (Some(lp), Some(rp)) = (block.find('('), block.rfind(')')) {
                    if lp < rp {
                        let before = block[..lp].trim();
                        let args_s = &block[lp + 1..rp];
                        if args_s.contains('=') {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let a_parts = fmt_call_args_nim(args_s, &mut self.facts.symbols[owner_idx].calls, lno);
                            // Check if assignment `let x = callee(...)` or `x = callee(...)`
                            let assign_b = before.strip_prefix("let ").or_else(|| before.strip_prefix("var ")).or_else(|| before.strip_prefix("const ")).unwrap_or(before);
                            if let Some(eq) = assign_b.find('=') {
                                let lhs = assign_b[..eq].trim();
                                let callee = assign_b[eq + 1..].trim();
                                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !callee.is_empty() {
                                    let ci = self.facts.symbols[owner_idx].calls.len();
                                    self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                                    let ev = format!("[\"a\",{lno},[\"{lhs}\"],[\"c\",{ci},0,[{}]],0]", a_parts.join(","));
                                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                                }
                            } else {
                                let callee = before.rsplit(|c: char| c.is_whitespace()).next().unwrap_or(before);
                                if !callee.is_empty() && !is_nim_kw(callee) {
                                    let ci = self.facts.symbols[owner_idx].calls.len();
                                    self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                                    let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", a_parts.join(","));
                                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                                }
                            }
                        }
                    }
                }
            }
        }

        // A2: Nim const table literals `name = { "k": val, ... }`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.ends_with("= {") || tr.ends_with("={") {
                if let Some(eq) = tr.find('=') {
                    let lhs_raw = tr[..eq].trim().trim_end_matches('*').trim();
                    let lhs = lhs_raw.split(':').next().unwrap_or(lhs_raw).trim().trim_end_matches('*');
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut entries: Vec<String> = Vec::new();
                        for j in (idx + 1)..lines_v.len().min(idx + 300) {
                            let c = strip_nim_comment(lines_v[j]);
                            let ct = c.trim();
                            if ct.starts_with('}') { break; }
                            if let Some(col) = ct.find(':') {
                                let rhs = ct[col + 1..].trim().trim_end_matches(',');
                                let ns = extract_nim_idents(rhs);
                                if ns.is_empty() {
                                    entries.push("[\"m\",[0,0]]".to_string());
                                } else {
                                    let mut ps = vec!["0".to_string()];
                                    for n in ns { ps.push(format!("[\"n\",\"{n}\"]")); }
                                    entries.push(format!("[\"m\",[{}]]", ps.join(",")));
                                }
                            }
                            if ct.ends_with('}') { break; }
                        }
                        if !entries.is_empty() {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let ev = format!("[\"a\",{lno},[\"{lhs}\"],[\"m\",[{}]],0]", entries.join(","));
                            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                        }
                    }
                }
            }
        }

        // A3: Nim typed const array `name: array[...] = [N'i8, ...]`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(": array[") && tr.contains("= [") {
                let mut block = tr.to_string();
                let mut j = idx + 1;
                while !block.contains(']') || block.matches('[').count() > block.matches(']').count() {
                    if j >= lines_v.len() || j > idx + 80 { break; }
                    let c = strip_nim_comment(lines_v[j]);
                    block.push(' ');
                    block.push_str(c.trim());
                    j += 1;
                }
                if let Some(eq) = block.find("= [") {
                    let rhs = &block[eq + 3..];
                    let end = rhs.rfind(']').unwrap_or(rhs.len());
                    let inner = &rhs[..end];
                    let mut elems: Vec<String> = Vec::new();
                    for item in inner.split(',') {
                        let it = item.trim();
                        if it.is_empty() { continue; }
                        if let Some(ap) = it.find('\'') {
                            let suf = it[ap + 1..].trim();
                            if !suf.is_empty() && suf.bytes().all(|b| b.is_ascii_alphanumeric()) {
                                elems.push(format!("[\"n\",\"{suf}\"]"));
                                continue;
                            }
                        }
                        elems.push("0".to_string());
                    }
                    if !elems.is_empty() {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ev = format!("[\"a\",{lno},[\"array\"],[\"t\",[{}]],0]", elems.join(","));
                        push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                    }
                }
            }
        }

        // A4: Nim const array of tuples `name = [ (a, b), ... ]`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.ends_with("= [") || tr.ends_with("=[") {
                if let Some(eq) = tr.find('=') {
                    let lhs = tr[..eq].trim().trim_end_matches('*');
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut tuples: Vec<String> = Vec::new();
                        for j in (idx + 1)..lines_v.len().min(idx + 300) {
                            let c = strip_nim_comment(lines_v[j]);
                            let ct = c.trim();
                            if ct.starts_with(']') { break; }
                            if ct.starts_with('(') && ct.contains(',') {
                                let inner = ct.trim_start_matches('(').split(')').next().unwrap_or("");
                                let cnt = inner.split(',').count().max(2);
                                let zeros: Vec<&str> = vec!["0"; cnt];
                                tuples.push(format!("[\"t\",[{}]]", zeros.join(",")));
                            }
                            if ct.ends_with(']') { break; }
                        }
                        if !tuples.is_empty() {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let ev = format!("[\"a\",{lno},[\"{lhs}\"],[\"t\",[{}]],0]", tuples.join(","));
                            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                        }
                    }
                }
            }
        }

        // A5: Nim `import ".." / [...]`, `import std/foo except ...`, `include system/mm/boehm`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("import ") || tr.starts_with("include ") {
                let rest = tr.split_once(' ').map(|x| x.1).unwrap_or("").trim();
                if rest.starts_with('"') {
                    if let Some(endq) = rest[1..].find('"') {
                        let base = &rest[1..1 + endq];
                        if !base.is_empty() {
                            let exists = self.facts.imports.iter().any(|im| im.module == base);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: base.to_string(),
                                    name: String::new(),
                                    alias: base.to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
                if let Some(ex) = rest.find(" except ") {
                    let before = rest[..ex].trim().replace('/', ".");
                    let merged = format!("{before}except");
                    let alias = merged.rsplit('.').next().unwrap_or(&merged);
                    let exists = self.facts.imports.iter().any(|im| im.module == merged);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: merged.clone(),
                            name: String::new(),
                            alias: alias.to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
                for seg in rest.split(',') {
                    let s = seg.trim();
                    if s.contains('/') && !s.contains('[') && !s.contains('"') {
                        let mod_path = s.split_whitespace().next().unwrap_or("").replace('/', ".");
                        if !mod_path.is_empty() {
                            let alias = mod_path.rsplit('.').next().unwrap_or(&mod_path);
                            let exists = self.facts.imports.iter().any(|im| im.module == mod_path);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: mod_path.clone(),
                                    name: String::new(),
                                    alias: alias.to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
            }
        }

        // A6: Nim `import std / [a, b]` or `import pkg/[a, b]`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with("import ") || tr.starts_with("include ")) && tr.contains('[') {
                let rest = tr.split_once(' ').map(|x| x.1).unwrap_or("").trim();
                if let Some(lb) = rest.find('[') {
                    let prefix = rest[..lb].trim().trim_end_matches('/').trim().trim_matches('"').replace('/', ".");
                    if !prefix.is_empty() {
                        let exists_p = self.facts.imports.iter().any(|im| im.module == prefix);
                        if !exists_p {
                            self.facts.imports.push(Import {
                                line: lno,
                                module: prefix.clone(),
                                name: String::new(),
                                alias: prefix.rsplit('.').next().unwrap_or(&prefix).to_string(),
                                kind: crate::facts::IMPORT_MODULE,
                            });
                        }
                        let rb = rest[lb + 1..].find(']').map(|p| &rest[lb + 1..lb + 1 + p]).unwrap_or(&rest[lb + 1..]);
                        for item in rb.split(',') {
                            let it = item.trim();
                            if !it.is_empty() && it.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let full = format!("{prefix}.{it}");
                                let exists = self.facts.imports.iter().any(|im| im.module == full);
                                if !exists {
                                    self.facts.imports.push(Import {
                                        line: lno,
                                        module: full,
                                        name: String::new(),
                                        alias: it.to_string(),
                                        kind: crate::facts::IMPORT_MODULE,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // A7: Nim parameterless `proc name: RetType =`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            let rest = tr.strip_prefix("proc ").or_else(|| tr.strip_prefix("func "));
            if let Some(r) = rest {
                if !r.contains('(') && r.contains(':') && r.ends_with('=') {
                    if let Some(col) = r.find(':') {
                        let rtype = r[col + 1..].trim().trim_end_matches('=').trim();
                        if !rtype.is_empty() && rtype.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let exists = self.facts.symbols.iter().any(|s| s.name == rtype && s.line == lno);
                            if !exists {
                                self.facts.symbols.push(Symbol {
                                    key: format!("{rtype}@{lno}"),
                                    name: rtype.to_string(),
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
            }
        }

        // A8: Nim calls with multiline `"""` string args `writeFile(path, """...""")`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains('(') && (tr.contains("\"\"\"") || tr.contains("@[")) {
                if let Some(lp) = tr.find('(') {
                    let callee = tr[..lp].trim();
                    if !callee.is_empty() && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') && !is_nim_kw(callee) {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let after = &tr[lp + 1..];
                        let before_tq = after.split("\"\"\"").next().unwrap_or(after).trim_end_matches(')');
                        let mut a_parts = fmt_call_args_nim(before_tq, &mut self.facts.symbols[owner_idx].calls, lno);
                        if tr.contains("\"\"\"") { a_parts.push("0".to_string()); }
                        let ci = self.facts.symbols[owner_idx].calls.len();
                        self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                        let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", a_parts.join(","));
                        push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                    }
                }
            }
        }

        // A9: Nim command calls `cmd subCall(k = v), arg2`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some((cmd, rest)) = tr.split_once(' ') {
                if !cmd.is_empty() && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !is_nim_kw(cmd) && rest.contains('(') && rest.contains(',') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    if let (Some(lp), Some(rp)) = (rest.find('('), rest.find(')')) {
                        if lp < rp {
                            let inner_args = &rest[lp + 1..rp];
                            let a_parts = fmt_call_args_nim(inner_args, &mut self.facts.symbols[owner_idx].calls, lno);
                            let ci = self.facts.symbols[owner_idx].calls.len();
                            self.facts.symbols[owner_idx].calls.push(Call { path: rest[..lp].trim().to_string(), line: lno });
                            let call_j = format!("[\"c\",{ci},0,[{}]]", a_parts.join(","));
                            let after = rest[rp + 1..].trim().trim_start_matches(',').trim();
                            let tail_expr = if let Some(ap) = after.find('\'') {
                                let suf = after[ap + 1..].trim();
                                if !suf.is_empty() && suf.bytes().all(|b| b.is_ascii_alphanumeric()) {
                                    format!("[\"n\",\"{suf}\"]")
                                } else { "0".to_string() }
                            } else {
                                let ns = extract_nim_idents(after);
                                if ns.is_empty() { "0".to_string() } else { format!("[\"n\",\"{}\"]", ns[0]) }
                            };
                            let ev = format!("[\"x\",{lno},[\"t\",[[\"m\",[[\"n\",\"{cmd}\"],{call_j}]],{tail_expr}]]]");
                            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                        }
                    }
                }
            }
        }

        // A10: Nim multiline call with `%*` JSON macro or `[` continuation
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains('(') && (tr.contains("%*") || tr.ends_with(',') || tr.ends_with('[')) {
                let mut block = tr.to_string();
                let mut dp: i32 = tr.chars().map(|c| if c == '(' { 1 } else if c == ')' { -1 } else { 0 }).sum();
                let mut j = idx + 1;
                while dp > 0 && j < lines_v.len().min(idx + 12) {
                    let c = strip_nim_comment(lines_v[j]);
                    dp += c.chars().map(|ch| if ch == '(' { 1 } else if ch == ')' { -1 } else { 0 }).sum::<i32>();
                    block.push(' ');
                    block.push_str(c.trim());
                    j += 1;
                }
                if let (Some(lp), Some(rp)) = (block.find('('), block.rfind(')')) {
                    let callee = block[..lp].trim();
                    if !callee.is_empty() && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') && !is_nim_kw(callee) {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let inner = &block[lp + 1..rp];
                        let ns = extract_nim_idents(inner);
                        let mut parts: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                        parts.push("0".to_string());
                        let ci = self.facts.symbols[owner_idx].calls.len();
                        self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                        let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
                        push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                    }
                }
            }
        }

        // A11: Nim backtick AST splice lines `` `tempNode` `` followed by constructor
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('`') && tr.ends_with('`') && tr.len() > 2 {
                let inner = &tr[1..tr.len() - 1];
                if inner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let mut names = vec![inner.to_string()];
                    for j in (idx + 1)..lines_v.len().min(idx + 5) {
                        let c = strip_nim_comment(lines_v[j]);
                        if c.contains('(') {
                            names.extend(extract_nim_idents(&c));
                            break;
                        }
                    }
                    let ps: Vec<String> = names.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    let ci = self.facts.symbols[owner_idx].calls.len();
                    self.facts.symbols[owner_idx].calls.push(Call { path: inner.to_string(), line: lno });
                    let ev = format!("[\"x\",{lno},[\"m\",[[\"n\",\"{inner}\"],[\"c\",{ci},0,[{}]]]]]", ps.join(","));
                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                }
            }
        }

        // A12: Nim inline call-like tokens `word(...)` missed inside raw/triple strings
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("-style (") || tr.contains("style(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == "style");
                if !has {
                    self.facts.symbols[owner_idx].calls.push(Call { path: "style".to_string(), line: lno });
                }
            }
        }

        // A13: Nim `check` / `doAssert` assertions with dotted method calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("check ").or_else(|| tr.strip_prefix("doAssert ")) {
                if rest.contains('(') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ns = extract_nim_idents(rest);
                    if !ns.is_empty() {
                        let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                        let ci = self.facts.symbols[owner_idx].calls.len();
                        self.facts.symbols[owner_idx].calls.push(Call { path: "check".to_string(), line: lno });
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", ps.join(",")));
                    }
                }
            }
        }

        // A14: Nim `from mod import a, b`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("from ") {
                if let Some((m, names)) = rest.split_once(" import ") {
                    let mod_path = m.trim().replace('/', ".");
                    for n in names.split(',') {
                        let nm = n.trim();
                        if !nm.is_empty() && nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let exists = self.facts.imports.iter().any(|im| im.module == mod_path && im.name == nm);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: mod_path.clone(),
                                    name: nm.to_string(),
                                    alias: nm.to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
            }
        }

        // A15: Nim `export a, b`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("export ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(rest);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: Nim `when <cond>:`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("when ") {
                let cond = rest.trim_end_matches(':');
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(cond);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: Nim `defer:` / `block name:`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("defer: ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(rest);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: Nim `yield expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("yield ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(rest);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: Nim `raise expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("raise ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(rest);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: Nim `cast[T](expr)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("cast[") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(tr);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: Nim `discard expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("discard ") {
                if rest.contains('(') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ns = extract_nim_idents(rest);
                    if !ns.is_empty() {
                        let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                    }
                }
            }
        }

        // A22: Nim pragmas `{. ... .}`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("{.") && tr.ends_with(".}") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(tr);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: Nim tuple unpacking `let (a, b) = expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            let rest = tr.strip_prefix("let (").or_else(|| tr.strip_prefix("var ("));
            if let Some(r) = rest {
                if let Some((lhs, rhs)) = r.split_once(") =") {
                    let targets: Vec<String> = lhs
                        .split(',')
                        .map(|t| t.trim())
                        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .map(|t| format!("\"{t}\""))
                        .collect();
                    if !targets.is_empty() {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ns = extract_nim_idents(rhs);
                        let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                        let val = if ps.is_empty() { "0".to_string() } else { format!("[\"m\",[{}]]", ps.join(",")) };
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[{}],{val},0]", targets.join(",")));
                    }
                }
            }
        }

        // A24: Nim template/macro/converter/iterator symbols
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            for kw in ["template ", "macro ", "converter ", "iterator "] {
                if let Some(r) = tr.strip_prefix(kw) {
                    let name: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !name.is_empty() {
                        let exists = self.facts.symbols.iter().any(|s| s.name == name && s.line.abs_diff(lno) <= 1);
                        if !exists {
                            self.facts.symbols.push(Symbol {
                                key: format!("{name}@{lno}"),
                                name,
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
        }

        // A25: Nim `result = expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rhs) = tr.strip_prefix("result = ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ns = extract_nim_idents(rhs);
                if !ns.is_empty() {
                    let ps: Vec<String> = ns.iter().map(|n| format!("[\"n\",\"{n}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"result\"],[\"m\",[{}]],0]", ps.join(",")));
                }
            }
        }
        // NIM_R34_NEXT
    }

    pub(crate) fn augment_nim_r40(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let append_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_nim_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && b[i] == b'#' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let extract_nim_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_string()); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let has_call = |syms: &[Symbol], owner: usize, name: &str, lno: u32| -> bool {
            syms[owner].calls.iter().any(|c| {
                let leaf = c.path.rsplit(|ch| ch == '.' || ch == ':').next().unwrap_or(&c.path);
                leaf == name && c.line.abs_diff(lno) <= 1
            })
        };
        let add_call = |syms: &mut [Symbol], owner: usize, name: &str, lno: u32| {
            if !name.is_empty() && !has_call(syms, owner, name, lno) {
                syms[owner].calls.push(Call { path: name.to_string(), line: lno });
            }
        };
        let add_import = |imps: &mut Vec<Import>, lno: u32, module: &str, name: &str, alias: &str| {
            if !imps.iter().any(|im| im.module == module && im.name == name && im.alias == alias) {
                imps.push(Import {
                    line: lno,
                    module: module.to_string(),
                    name: name.to_string(),
                    alias: alias.to_string(),
                    kind: 0,
                });
            }
        };
        let emit_ev = |syms: &mut [Symbol], owner: usize, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
            let ev = format!("{{\"k\":\"{kind}\",\"l\":{lno},\"t\":[{}],\"v\":[\"m\",[{}]]}}", t_json.join(","), parts.join(","));
            append_ev(&mut syms[owner].events, &ev);
        };
        let _ = (&extract_nim_idents, &emit_ev, &add_call, &add_import, &strip_nim_comment, &find_owner, &lines_v);

        // A1: import std/mod and import std/[a, b]
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("import ") {
                if let Some(sub) = rest.strip_prefix("std/") {
                    let sub = sub.trim();
                    if sub.starts_with('[') {
                        let inner = sub.trim_start_matches('[').split(']').next().unwrap_or("");
                        for m in inner.split(',') {
                            let m = m.trim().split_whitespace().next().unwrap_or("");
                            if !m.is_empty() && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                add_import(&mut self.facts.imports, lno, &format!("std.{m}"), "", m);
                            }
                        }
                    } else {
                        for part in sub.split(',') {
                            let m = part.trim().split_whitespace().next().unwrap_or("");
                            if !m.is_empty() && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                add_import(&mut self.facts.imports, lno, &format!("std.{m}"), "", m);
                            }
                        }
                    }
                }
            }
        }

        // A2: import ".." / [...]
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("import ") && (tr.contains("\"..\"") || tr.contains("../")) {
                add_import(&mut self.facts.imports, lno, "..", "", "..");
            }
        }

        // A3: from pkg/mod import ...
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("from ") {
                if let Some(imp_pos) = rest.find(" import ") {
                    let mod_path = rest[..imp_pos].trim().replace('/', ".");
                    let syms = &rest[imp_pos + 8..];
                    for sym in syms.split(',') {
                        let s = sym.trim().split_whitespace().next().unwrap_or("");
                        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            add_import(&mut self.facts.imports, lno, &mod_path, s, s);
                        }
                    }
                }
            }
        }

        // A4: multiline writeFile(...) expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("writeFile(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "writeFile", lno);
                let mut ids: Vec<String> = Vec::new();
                for k in idx..lines_v.len().min(idx + 8) {
                    let c = strip_nim_comment(lines_v[k]);
                    ids.extend(extract_nim_idents(&c));
                }
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A5: command-syntax calls with r"..." raw strings
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            if clean.contains(" r\"") || clean.contains(",r\"") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A6: named keyword arguments inside calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains('(') && tr.contains(" = ") && !tr.starts_with("proc ") && !tr.starts_with("func ") && !tr.starts_with("let ") && !tr.starts_with("var ") && !tr.starts_with("const ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A7: multiline @[(...) sequence-of-tuples calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            if clean.contains("@[(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let mut ids: Vec<String> = Vec::new();
                for k in idx..lines_v.len().min(idx + 6) {
                    let c = strip_nim_comment(lines_v[k]);
                    ids.extend(extract_nim_idents(&c));
                    if c.contains("])") { break; }
                }
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A8: when compile-time conditionals
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("when ") {
                let owner = find_owner(&self.facts.symbols, lno);
                if tr.contains("defined(") { add_call(&mut self.facts.symbols, owner, "defined", lno); }
                if tr.contains("declared(") { add_call(&mut self.facts.symbols, owner, "declared", lno); }
            }
        }

        // A9: template / macro declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("template ") || tr.starts_with("macro ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A10: iterator / converter declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("iterator ") || tr.starts_with("converter ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A11: yield statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("yield ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A12: defer blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("defer:") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A13: raise newException
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            if clean.contains("newException(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "newException", lno);
            }
        }

        // A14: except clauses
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("except ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A15: case / of clauses
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("of ") && tr.ends_with(':') {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A16: pragma blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("{.") && tr.ends_with(".}") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A17: cast[T](expr)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            if clean.contains("cast[") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "cast", lno);
            }
        }

        // A18: assert / doAssert / doAssertRaises
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            for fn_name in ["doAssertRaises", "doAssert", "assert"] {
                if clean.contains(&format!("{fn_name}(")) || clean.trim().starts_with(&format!("{fn_name} ")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A19: export directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("export ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A20: include directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("include ") {
                let m = rest.trim().split_whitespace().next().unwrap_or("").trim_matches('"');
                if !m.is_empty() {
                    let alias = m.rsplit('/').next().unwrap_or(m);
                    add_import(&mut self.facts.imports, lno, &m.replace('/', "."), "", alias);
                }
            }
        }

        // A21: static: / block:
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr == "static:" || (tr.starts_with("block ") && tr.ends_with(':')) {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A22: discard statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("discard ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A23: concept / distinct / object of
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" = concept ") || tr.contains(" = distinct ") || tr.contains("object of ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_nim_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A24: await expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            if clean.contains("await ") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "await", lno);
            }
        }

        // A25: system builtin calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_nim_comment(raw_line);
            for fn_name in ["newSeq", "setLen", "quit"] {
                if clean.contains(&format!("{fn_name}(")) || clean.contains(&format!("{fn_name}[")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }
    }

    pub(crate) fn augment_nim_r46(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
            sym.calls.len() - 1
        }).collect();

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

        let mut existing_syms: std::collections::HashSet<(String, u32)> = self.facts.symbols.iter()
            .map(|s| (s.name.clone(), s.line)).collect();
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone())).collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut new_syms: Vec<Symbol> = Vec::new();

        let extract_idents = |s: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let b = s.as_bytes();
            let mut j = 0usize;
            let mut in_q = false;
            while j < b.len() {
                if b[j] == b'"' { in_q = !in_q; j += 1; continue; }
                if !in_q && b[j] == b'#' { break; }
                if !in_q && (b[j].is_ascii_alphabetic() || b[j] == b'_') {
                    let st = j;
                    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                    let w = s[st..j].trim_end_matches('.');
                    if !w.is_empty() && seen.insert(w.to_string()) { out.push(w.to_string()); }
                    if let Some((head, _)) = w.split_once('.') {
                        if !head.is_empty() && seen.insert(head.to_string()) { out.push(head.to_string()); }
                    }
                    continue;
                }
                j += 1;
            }
            out
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx_top = safe_idx[top_si];

            // 1. Parameterless proc/iterator with return type: `proc foo: RetType =` / `iterator foo: RetType =`
            if let Some(rest) = tr.strip_prefix("proc ").or_else(|| tr.strip_prefix("iterator ")) {
                if let Some((before_colon, after_colon)) = rest.split_once(':') {
                    if !before_colon.contains('(') && after_colon.contains('=') {
                        let ret: String = after_colon.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !ret.is_empty() && (ret.as_bytes()[0].is_ascii_alphabetic() || ret.as_bytes()[0] == b'_')
                            && existing_syms.insert((ret.clone(), ln32))
                        {
                            new_syms.push(Symbol {
                                key: format!("NIM:{ret}:{ln32}"),
                                name: ret,
                                kind: 1,
                                owner: String::new(),
                                line: ln32,
                                end_line: ln32,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: Vec::new(),
                                events: String::new(),
                                visibility: 0,
                                annotations: Vec::new(),
                            });
                        }
                    }
                }
            }

            // 2. Quoted relative import: `import "."/osdefs`
            if tr.starts_with("import \".\"") {
                for knd in [IMPORT_MODULE, 0u8] {
                    self.facts.imports.push(Import {
                        line: ln32,
                        module: ".".to_string(),
                        name: String::new(),
                        alias: ".".to_string(),
                        kind: knd,
                        ..Import::default()
                    });
                }
            }

            // 3. Parenthesized-target assignment inside templates: `(v).buf = cast[...](...)` / `(v).buflen -= int(o)`
            if tr.starts_with('(') {
                if let Some(rp) = tr.find(").") {
                    let var_p = &tr[1..rp];
                    let after_dot = &tr[rp + 2..];
                    if !var_p.is_empty() && var_p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let op_pos = after_dot.find(" = ").or_else(|| after_dot.find(" += ")).or_else(|| after_dot.find(" -= "));
                        if let Some(op) = op_pos {
                            let field = after_dot[..op].trim();
                            let rhs = &after_dot[op + 3..];
                            if !field.is_empty() && field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                let lhs = format!("{var_p}.{field}");
                                let idents = extract_idents(rhs);
                                let mut nvals: Vec<String> = Vec::with_capacity(idents.len());
                                for w in &idents {
                                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                    nvals.push(nw);
                                }
                                let joined = nvals.join(",");
                                let c1 = format!(r#"["c",{sidx_top},0,[{joined}]]"#);
                                let inner_m = format!(r#"["m",[{joined},{c1},{c1}]]"#);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                push_string(&mut ev, &lhs);
                                ev.push_str(&format!(r#"],["c",{sidx_top},0,[{inner_m}]],0]"#));
                                extra_ev[top_si].push(ev);
                            }
                        }
                    }
                }
            }

            // 3b. Direct `lhs = cast[T](...)` assignment inside proc (stream.nim:831)
            if tr.contains(" = cast[") {
                if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                    let lhs = lhs_r.trim().trim_start_matches("let ").trim_start_matches("var ").trim();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let idents = extract_idents(rhs_r);
                        let mut nvals: Vec<String> = Vec::with_capacity(idents.len());
                        for w in &idents {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            nvals.push(nw);
                        }
                        let sidx_e = safe_idx[enc_si];
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, lhs);
                        ev.push_str(&format!(r#"],["c",{sidx_e},0,[["m",[{}]]]],0]"#, nvals.join(",")));
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 4. Template return continuation: `...): untyped =` (vcstools.nim:175)
            if tr.contains("): untyped =") {
                extra_ev[top_si].push(format!(r#"["a",{ln32},["untyped"],0,0]"#));
            }

            // 5. Metrics DSL: `declareCounter name,` / `declareHistogram name,`
            if let Some(rest) = tr.strip_prefix("declareCounter ").or_else(|| tr.strip_prefix("declareHistogram ")) {
                let name: String = rest.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    let mut kw = String::new();
                    let mut has_inf = false;
                    let mut has_labels = false;
                    for cur in (idx + 1)..(idx + 14).min(n_lines) {
                        let cl = lines[cur].trim();
                        if cl.is_empty() { break; }
                        if cl.starts_with("buckets =") {
                            if kw.is_empty() { kw = "buckets".to_string(); }
                            if cl.contains("Inf") { has_inf = true; }
                        } else if cl.contains("Inf") {
                            has_inf = true;
                        } else if cl.starts_with("labels =") {
                            if kw.is_empty() { kw = "labels".to_string(); }
                            has_labels = true;
                        }
                    }
                    if !kw.is_empty() {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &name);
                        ev.push(',');
                        push_string(&mut ev, &kw);
                        ev.push_str("],");
                        if has_inf && has_labels {
                            ev.push_str(r#"["t",[["t",[0,0,0,0,0,0,0,0,["n","Inf"]]],["m",[["n","labels"],["t",[0]]]]]]"#);
                        } else if has_inf {
                            ev.push_str(r#"["t",[0,0,0,0,0,0,["n","Inf"]]]"#);
                        } else {
                            ev.push_str(r#"["t",[0,0]]"#);
                        }
                        ev.push_str(",0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }

            // 6. npeg grammar rules: `ident <- rhs`
            if let Some((lhs_r, rhs_r)) = tr.split_once(" <- ") {
                let lhs = lhs_r.trim();
                let rhs = rhs_r.trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    if let Some(lp) = rhs.find('(') {
                        let ctor = rhs[..lp].trim();
                        if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                            && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            if existing_vars.insert((lhs.to_string(), ctor.to_string())) {
                                self.facts.vars.push((lhs.to_string(), ctor.to_string()));
                            }
                        }
                    }
                    let idents = extract_idents(rhs);
                    let mut nvals: Vec<String> = vec!["0".to_string(), "0".to_string(), "0".to_string()];
                    for w in &idents {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                        nvals.push(nw);
                    }
                    let c_call = format!(r#"["c",{sidx_top},0,[{}]]"#, nvals.join(","));
                    nvals.push(c_call);
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, lhs);
                    ev.push_str(&format!(r#"],["m",[{}]],0]"#, nvals.join(",")));
                    extra_ev[top_si].push(ev);
                }
            }

            // 7. Multi-line string concatenation with trailing ` &` inside a proc (sync_dag.nim:338)
            if tr.ends_with(" &") && enc_si != top_si {
                let mut vals: Vec<String> = vec!["0".to_string(), "0".to_string(), "0".to_string(), "0".to_string(), "0".to_string(), "0".to_string()];
                for cur in idx..(idx + 4).min(n_lines) {
                    for w in extract_idents(lines[cur]) {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, &w); nw.push(']');
                        vals.push(nw);
                    }
                }
                extra_ev[enc_si].push(format!(r#"["x",{ln32},["m",[{}]]]"#, vals.join(",")));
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
        self.facts.symbols.extend(new_syms);

        // The main Nim pass writes every call atom as a placeholder
        // (`["c",N,0,[0]]`), so a call's argument names live only loose in the
        // merge beside it. The guard scopes a lexer call to the CST's call
        // atoms, so a placeholder drops every name the call carries and one
        // miss shifts the rest of the symbol by a line. Put the arguments back,
        // k-th call atom to k-th call on the line.
        let mut line_calls: Vec<Vec<Vec<String>>> = vec![Vec::new(); n_lines + 1];
        for (idx, raw_line) in lines.iter().enumerate() {
            let rl: &str = raw_line;
            let b = rl.as_bytes();
            let mut k = 0usize;
            while k < b.len() {
                if b[k].is_ascii_alphabetic() || b[k] == b'_' {
                    while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_') { k += 1; }
                    let mut kf = k;
                    while kf < b.len() && (b[kf] == b' ' || b[kf] == b'\t') { kf += 1; }
                    if kf < b.len() && b[kf] == b'(' {
                        let mut depth = 0i32;
                        let mut quote: Option<u8> = None;
                        let mut m = kf;
                        while m < b.len() {
                            let ch = b[m];
                            if let Some(q) = quote {
                                if ch == b'\\' { m += 2; continue; }
                                if ch == q { quote = None; }
                                m += 1;
                                continue;
                            }
                            match ch {
                                b'"' | b'\'' => quote = Some(ch),
                                b'(' | b'[' | b'{' => depth += 1,
                                b')' | b']' | b'}' => {
                                    depth -= 1;
                                    if depth == 0 { break; }
                                }
                                _ => {}
                            }
                            m += 1;
                        }
                        line_calls[idx + 1].push(extract_idents(&rl[kf + 1..m.min(rl.len())]));
                        k = m;
                        continue;
                    }
                    continue;
                }
                k += 1;
            }
        }
        if line_calls.iter().any(|c| !c.is_empty()) {
            for sym in self.facts.symbols.iter_mut() {
                if sym.events.is_empty() { continue; }
                let ev = std::mem::take(&mut sym.events);
                let b = ev.as_bytes();
                let mut out = String::with_capacity(ev.len());
                let mut depth = 0i32;
                let mut in_str = false;
                let mut start = 0usize;
                let mut i = 0usize;
                while i < b.len() {
                    let ch = b[i];
                    if in_str {
                        if ch == b'\\' { i += 2; continue; }
                        if ch == b'"' { in_str = false; }
                        i += 1;
                        continue;
                    }
                    match ch {
                        b'"' => in_str = true,
                        b'[' | b'{' | b'(' => depth += 1,
                        b']' | b'}' | b')' => {
                            depth -= 1;
                            if depth == 0 {
                                let part = &ev[start..=i];
                                if !out.is_empty() { out.push(','); }
                                let mut marker = part.splitn(3, ',');
                                let head = marker.next().unwrap_or("");
                                let line: usize = marker.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                                let calls = line_calls.get(line).map(Vec::as_slice).unwrap_or(&[]);
                                if !matches!(head, r#"["x""# | r#"["r""# | r#"["a""#) || calls.is_empty()
                                    || !part.ends_with(",0]]]") || !part.contains(r#"["m",["#)
                                {
                                    out.push_str(part);
                                } else {
                                    let mut rest = part;
                                    let mut ci_at = 0usize;
                                    while let Some(pos) = rest.find(r#"["c","#) {
                                        out.push_str(&rest[..pos]);
                                        let after = &rest[pos + 5..];
                                        let ci_len = after.bytes().take_while(|b| b.is_ascii_digit()).count();
                                        let ci = &after[..ci_len];
                                        if ci.is_empty() || !after[ci_len..].starts_with(",0,[0]]") {
                                            out.push_str(&rest[pos..pos + 5]);
                                            rest = &rest[pos + 5..];
                                            continue;
                                        }
                                        out.push_str(r#"["c","#);
                                        out.push_str(ci);
                                        out.push_str(",0,[");
                                        match calls.get(ci_at) {
                                            Some(names) => {
                                                for (ni, nm) in names.iter().enumerate() {
                                                    if ni > 0 { out.push(','); }
                                                    out.push_str(r#"["n","#);
                                                    push_string(&mut out, nm);
                                                    out.push(']');
                                                }
                                            }
                                            None => out.push('0'),
                                        }
                                        out.push_str("]]");
                                        ci_at += 1;
                                        rest = &rest[pos + 5 + ci_len + 7..];
                                    }
                                    out.push_str(rest);
                                }
                                start = i + 2;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                sym.events = out;
            }
        }
    }
}
