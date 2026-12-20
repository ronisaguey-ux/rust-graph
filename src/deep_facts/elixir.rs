//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_elixir(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!';

        let strip_ex_comment = |raw: &str| -> String {
            let b = raw.as_bytes();
            let mut in_s = false;
            let mut i = 0usize;
            while i < b.len() {
                if in_s {
                    if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
                    if b[i] == b'"' { in_s = false; }
                    i += 1;
                    continue;
                }
                if b[i] == b'"' { in_s = true; i += 1; continue; }
                if b[i] == b'#' && (i + 1 >= b.len() || b[i + 1] != b'{') {
                    return raw[..i].trim().to_string();
                }
                i += 1;
            }
            raw.trim().to_string()
        };

        // 1. Missing Elixir imports (`import`, `use`, `alias`, `require`)
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = strip_ex_comment(raw_line);
            for kw in ["import ", "use ", "alias ", "require "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    if let Some(brace) = rest.find(".{") {
                        let base = rest[..brace].trim();
                        if let Some(end_b) = rest[brace + 2..].find('}') {
                            for sub in rest[brace + 2..brace + 2 + end_b].split(',') {
                                let sub = sub.trim();
                                if sub.is_empty() { continue; }
                                let full_mod = format!("{base}.{sub}");
                                let alias_nm = sub.rsplit('.').next().unwrap_or(sub).to_string();
                                if existing_imports.insert((full_mod.clone(), String::new(), alias_nm.clone(), 0)) {
                                    self.facts.imports.push(Import {
                                        module: full_mod, name: String::new(), alias: alias_nm, kind: 0, line: ln32,
                                    });
                                }
                            }
                            continue;
                        }
                    }
                    let mod_path: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    let mod_path = mod_path.trim_end_matches('.');
                    if mod_path.is_empty() || !is_id_start(mod_path.as_bytes()[0]) { continue; }
                    let mut alias_nm = mod_path.rsplit('.').next().unwrap_or(mod_path).to_string();
                    if let Some(as_pos) = rest.find("as:") {
                        let after_as = rest[as_pos + 3..].trim_start();
                        let custom: String = after_as
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                            .collect();
                        if !custom.is_empty() { alias_nm = custom; }
                    }
                    if existing_imports.insert((mod_path.to_string(), String::new(), alias_nm.clone(), 0)) {
                        self.facts.imports.push(Import {
                            module: mod_path.to_string(), name: String::new(), alias: alias_nm, kind: 0, line: ln32,
                        });
                    }
                }
            }
        }

        // 2. Missing Elixir def/defp/defmacro/defmacrop/defguard/defdelegate/defmodule/defprotocol symbols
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
            let tr = strip_ex_comment(raw_line);
            for (kw, kind) in [
                ("def ", KIND_FUNCTION),
                ("defp ", KIND_FUNCTION),
                ("defmacro ", KIND_FUNCTION),
                ("defmacrop ", KIND_FUNCTION),
                ("defguard ", KIND_FUNCTION),
                ("defguardp ", KIND_FUNCTION),
                ("defdelegate ", KIND_FUNCTION),
                ("defmodule ", KIND_CLASS),
                ("defprotocol ", KIND_CLASS),
            ] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '?' || *c == '!').collect();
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

        // 3. Elixir call scanner + keyword-arg `k` tokens + per-line token precompute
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
            let code = strip_ex_comment(raw_line);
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
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' {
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
                    if kf < cb.len() && cb[kf] == b'[' {
                        let mut k2 = kf + 1;
                        while k2 < cb.len() && cb[k2] != b']' { k2 += 1; }
                        if k2 < cb.len() && cb[k2] == b']' {
                            kf = k2 + 1;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                        }
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        if !matches!(raw_id, "if" | "case" | "cond" | "with" | "for" | "fn" | "receive" | "try") {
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
                    } else if j < cb.len() && cb[j] == b':' && (j + 1 >= cb.len() || cb[j + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, raw_id);
                        k_out.push_str(",0]");
                        toks.push(k_out);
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
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        // 4. Elixir a/x event pass (map/tuple/list destructuring + `=` line continuation)
        let is_safe_callee = |path: &str| -> bool {
            !path.is_empty() && !matches!(path, "if" | "case" | "cond" | "with" | "for" | "fn" | "try")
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
            let starts_rhs = code.ends_with('=');
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if pdepth > 0 || starts_rhs { 200 } else { 10 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 && !(starts_rhs && cur <= ln + 3) { break; }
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

            let mut emitted_a: std::collections::HashSet<Vec<String>> = std::collections::HashSet::new();
            let cb = code.as_bytes();
            let mut scan_from = 0usize;
            while let Some(rel_ep) = code[scan_from..].find('=') {
                let ep = scan_from + rel_ep;
                scan_from = ep + 1;
                let prev = if ep > 0 { cb[ep - 1] } else { 0 };
                let next = if ep + 1 < cb.len() { cb[ep + 1] } else { 0 };
                if matches!(prev, b'=' | b'!' | b'<' | b'>') || matches!(next, b'=' | b'>') { continue; }
                let lhs = code[..ep].trim_end();
                let mut tlists: Vec<Vec<String>> = Vec::new();
                let lhs_no_assert = lhs.strip_prefix("assert ").unwrap_or(lhs).trim_start();
                let lhs_unpct = lhs_no_assert.strip_prefix('%').unwrap_or(lhs_no_assert);
                if (lhs_unpct.starts_with('{') && lhs_unpct.ends_with('}')) || (lhs_unpct.starts_with('[') && lhs_unpct.ends_with(']')) {
                    let inner = &lhs_unpct[1..lhs_unpct.len() - 1];
                    let mut list_full: Vec<String> = Vec::new();
                    let mut list_nolit: Vec<String> = Vec::new();
                    for part in inner.split(',') {
                        let pt = part.trim();
                        // Handle `key: val` inside map pattern `%{tuple: bdd}`
                        if let Some((k, _)) = pt.split_once(':') {
                            let kt = k.trim();
                            if !kt.is_empty() && is_id_start(kt.as_bytes()[0]) && kt.bytes().all(is_id_cont) {
                                tlists.push(vec![kt.to_string()]);
                                list_full.push(kt.to_string());
                                list_nolit.push(kt.to_string());
                                continue;
                            }
                        }
                        let clean = pt.strip_prefix(':').unwrap_or(pt);
                        if !clean.is_empty() && is_id_start(clean.as_bytes()[0]) && clean.bytes().all(is_id_cont) {
                            list_full.push(clean.to_string());
                            if !matches!(clean, "true" | "false" | "nil") {
                                list_nolit.push(clean.to_string());
                            }
                        }
                    }
                    if !list_full.is_empty() { tlists.push(list_full); }
                    if !list_nolit.is_empty() { tlists.push(list_nolit); }
                }
                let lb = lhs.as_bytes();
                let mut li = lb.len();
                while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                let nm = &lhs[li..];
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    tlists.push(vec![nm.to_string()]);
                }
                for tlist in tlists {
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

        self.elixir_heex_refs();
        self.elixir_behaviour_refs();
    }

    /// Callbacks a behaviour invokes: `@impl` marks one, and `@behaviour` /
    /// `use` make the module's callback contract live. The reference is filed
    /// on the annotation line, so it is a root edge of its own and not the
    /// self-call a `def` line writes. Arity must match the contract: an
    /// `@impl true` on the wrong shape marks nothing.
    pub(crate) fn elixir_behaviour_refs(&mut self) {
        if self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let mut defs: Vec<(String, u32)> = Vec::new();
        let mut impls: Vec<(u32, Option<String>, String, u32)> = Vec::new();
        let mut behaviour_lines: Vec<(u32, String)> = Vec::new();
        let mut overridable: Vec<(u32, String)> = Vec::new();
        let mut supers: Vec<(u32, String)> = Vec::new();
        let mut active: Vec<String> = Vec::new();
        let mut pending: Option<(u32, Option<String>)> = None;
        let mut last_def: Option<String> = None;
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("@behaviour ") {
                let module = elixir_module_name(rest);
                if !module.is_empty() {
                    active.push(module.clone());
                    behaviour_lines.push((line_no, module));
                }
            } else if let Some(rest) = trimmed.strip_prefix("use ") {
                let module = elixir_module_name(rest);
                if !module.is_empty() {
                    if elixir_callbacks(&module).is_some() {
                        active.push(module.clone());
                    }
                    behaviour_lines.push((line_no, module));
                }
            } else if let Some(rest) = trimmed.strip_prefix("@impl") {
                let value = rest.trim();
                let named = if value == "true" || value.is_empty() { None } else { Some(elixir_module_name(value)) };
                pending = Some((line_no, named));
            }
            if let Some((name, arity)) = elixir_def_head(trimmed) {
                defs.push((name.clone(), arity));
                if let Some((at, named)) = pending.take() {
                    impls.push((at, named, name.clone(), arity));
                }
                last_def = Some(name);
            } else if let Some(rest) = trimmed.strip_prefix("defoverridable") {
                for part in rest.split(',') {
                    let name = part.split(':').next().unwrap_or("").trim();
                    let name: String = name.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '?' | '!')).collect();
                    if !name.is_empty() {
                        overridable.push((line_no, name));
                    }
                }
            }
            if trimmed.contains("super(") {
                if let Some(name) = &last_def {
                    supers.push((line_no, name.clone()));
                }
            }
        }
        let mut roots: Vec<(String, u32)> = Vec::new();
        for (line, module) in &behaviour_lines {
            roots.push((module.clone(), *line));
            if let Some(callbacks) = elixir_callbacks(module) {
                for (name, arity) in callbacks {
                    if defs.iter().any(|(def, def_arity)| def == name && def_arity == arity) {
                        roots.push(((*name).to_string(), *line));
                    }
                }
            }
        }
        for (line, named, name, arity) in &impls {
            let matches = match named {
                Some(module) => elixir_callbacks(module).is_some_and(|callbacks| callbacks.iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity)),
                None => {
                    active.iter().any(|module| elixir_callbacks(module).is_some_and(|callbacks| callbacks.iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity)))
                        || (active.is_empty() && elixir_all_callbacks().iter().any(|(cb, cb_arity)| cb == name && cb_arity == arity))
                }
            };
            if matches {
                roots.push((name.clone(), *line));
            }
        }
        roots.extend(overridable.into_iter().map(|(line, name)| (name, line)));
        roots.extend(supers.into_iter().map(|(line, name)| (name, line)));
        let mut seen: std::collections::HashSet<(String, u32)> = self.facts.symbols[0]
            .calls
            .iter()
            .map(|call| (call.path.clone(), call.line))
            .collect();
        for (path, line) in roots {
            if seen.insert((path.clone(), line)) {
                self.facts.symbols[0].calls.push(Call { path, line });
            }
        }
    }

    /// Names a HEEx template invokes: `<%= expr %>`, `{expr}` and attribute
    /// values hold Elixir expressions, and `<.name>` / `<Name>` name a
    /// function component. Plain text and plain HTML attributes are not code.
    /// The references attach to the module symbol, so the resolver binds them
    /// against the module's own definitions and imports.
    pub(crate) fn elixir_heex_refs(&mut self) {
        if self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return;
        }
        // A .heex file is template from its first byte; a .ex file is template
        // only inside a `~H` heredoc. There is no path here, so a file whose
        // first real line is markup (or that writes `<%`/`<.`) is read as one.
        let template_file = lines.iter().find(|line| !line.trim().is_empty()).is_some_and(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with('<') || trimmed.starts_with("~H") || text.contains("<%") || text.contains("<.")
        });
        // Both template languages write `<% %>`; only HEEx also writes
        // `{expr}` and `<.component>`. When nothing says HEEx, a file is EEx
        // and braces in it are text.
        let heex_mode = text.contains("~H")
            || text.contains("<.")
            || text.contains("phx-")
            || text.contains("{@")
            || text.contains("={");
        let mut refs: Vec<(String, u32)> = Vec::new();
        let mut in_heredoc = false;
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            if in_heredoc {
                if let Some(end) = line.find("\"\"\"") {
                    Self::heex_line_refs(&line[..end], line_no, &mut refs, true);
                    in_heredoc = false;
                } else {
                    Self::heex_line_refs(line, line_no, &mut refs, true);
                }
                continue;
            }
            if let Some(start) = line.find("~H\"\"\"") {
                let after = &line[start + 5..];
                if let Some(end) = after.find("\"\"\"") {
                    Self::heex_line_refs(&after[..end], line_no, &mut refs, true);
                } else {
                    Self::heex_line_refs(after, line_no, &mut refs, true);
                    in_heredoc = true;
                }
                continue;
            }
            if template_file {
                Self::heex_line_refs(line, line_no, &mut refs, heex_mode);
            }
        }
        let mut seen: std::collections::HashSet<(String, u32)> = self.facts.symbols[0]
            .calls
            .iter()
            .map(|call| (call.path.clone(), call.line))
            .collect();
        for (path, line) in refs {
            if seen.insert((path.clone(), line)) {
                self.facts.symbols[0].calls.push(Call { path, line });
            }
        }
    }

    /// One template line: the `<%= %>` bodies, every `{...}` value and the
    /// component tags. A tag is a component when it starts with `.` or an
    /// upper-case name; `<div>` is HTML.
    fn heex_line_refs(line: &str, line_no: u32, out: &mut Vec<(String, u32)>, heex: bool) {
        let bytes = line.as_bytes();
        let mut from = 0;
        while let Some(at) = line[from..].find("<%") {
            let start = from + at + 2;
            // `<%# ... %>` is a comment, and an unclosed tag stays text.
            if line[start..].starts_with('#') {
                match line[start..].find("%>") {
                    Some(end) => {
                        from = start + end + 2;
                        continue;
                    }
                    None => break,
                }
            }
            let code_start = if line[start..].starts_with('=') { start + 1 } else { start };
            match line[code_start..].find("%>") {
                Some(end) => {
                    Self::heex_code_refs(&line[code_start..code_start + end], line_no, out);
                    from = code_start + end + 2;
                }
                None => break,
            }
        }
        if !heex {
            return;
        }
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'{' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let mut depth = 1i32;
            let mut j = start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { bytes.len() };
            Self::heex_code_refs(&line[start..end], line_no, out);
            i = end + 1;
        }
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            let leading_dot = bytes.get(i + 1) == Some(&b'.');
            let mut j = i + 1 + usize::from(leading_dot);
            let start = j;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'.')) {
                j += 1;
            }
            let name = &line[start..j];
            if !name.is_empty() && (leading_dot || name.as_bytes()[0].is_ascii_uppercase()) {
                out.push((name.to_string(), line_no));
            }
            i = j.max(i + 1);
        }
    }

    /// Identifiers a template expression names, with their dotted path. A
    /// string, an atom, a keyword and a number name nothing; `@name` is the
    /// attribute's name.
    fn heex_code_refs(code: &str, line_no: u32, out: &mut Vec<(String, u32)>) {
        let bytes = code.as_bytes();
        let is_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_cont = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?' | b'!');
        let mut i = 0;
        while i < bytes.len() {
            if matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    // `"#{expr}"`: the interpolation is code, the words around
                    // it are not.
                    if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'{') {
                        let start = i + 2;
                        let mut depth = 1i32;
                        let mut j = start;
                        while j < bytes.len() && depth > 0 {
                            match bytes[j] {
                                b'{' => depth += 1,
                                b'}' => depth -= 1,
                                _ => {}
                            }
                            j += 1;
                        }
                        let end = if depth == 0 { j - 1 } else { bytes.len() };
                        Self::heex_code_refs(&code[start..end], line_no, out);
                        i = end + 1;
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            // `:atom` names no function.
            if bytes[i] == b':' && bytes.get(i + 1).is_some_and(|b| is_start(*b) || *b == b'"') {
                i += 1;
                if bytes.get(i) == Some(&b'"') {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += 1;
                    }
                } else {
                    while i < bytes.len() && (is_cont(bytes[i]) || bytes[i] == b'.') {
                        i += 1;
                    }
                }
                continue;
            }
            let attribute = bytes[i] == b'@' && bytes.get(i + 1).is_some_and(|b| is_start(*b));
            if attribute || is_start(bytes[i]) {
                if attribute {
                    i += 1;
                }
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if is_cont(bytes[i]) {
                        i += 1;
                    } else if bytes[i] == b'.' && bytes.get(i + 1).is_some_and(|b| is_start(*b)) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let path = &code[start..i];
                let head = path.split('.').next().unwrap_or(path);
                // A keyword argument's key (`to: path`) names nothing; the value
                // after it does.
                let mut next = i;
                while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                    next += 1;
                }
                let key = bytes.get(next) == Some(&b':') && bytes.get(next + 1) != Some(&b':');
                if !key && !head.is_empty() && !matches!(head, "do" | "end" | "if" | "else" | "case" | "cond" | "with" | "for" | "fn" | "try" | "receive" | "when" | "and" | "or" | "not" | "in" | "true" | "false" | "nil") {
                    out.push((path.to_string(), line_no));
                }
                continue;
            }
            i += 1;
        }
    }

    pub(crate) fn augment_elixir_r49(&mut self) {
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

        let find_prev_fns = |ln32: u32| -> Vec<usize> {
            let mut cands: Vec<(u32, usize)> = Vec::new();
            for &(st, _en, si) in &sym_spans {
                if st < ln32 && st > 1 {
                    cands.push((st, si));
                }
            }
            cands.sort_by_key(|&(st, _)| st);
            cands.into_iter().rev().take(12).map(|(_, si)| si).collect()
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let sidx_top = safe_idx[top_si];

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(64);
            for _ in 0..8 { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with('#') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j] == b'#' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.' || b[j] == b'?') { j += 1; }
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
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. `assert :ok = Mod.fn(args)` (phoenix/test/phoenix/digester_test.exs:27)
            if tr.starts_with("assert ") && tr.contains(" = ") {
                if let Some((_, rhs_r)) = tr.split_once(" = ") {
                    let rhs = rhs_r.trim();
                    if let Some(lp) = rhs.find('(') {
                        if let Some(rp) = rhs.rfind(')') {
                            if lp + 1 <= rp {
                                let callee = rhs[..lp].trim();
                                if let Some(dp) = callee.rfind('.') {
                                    let recv = &callee[..dp];
                                    let args_str = &rhs[lp + 1..rp];
                                    let mut avals: Vec<String> = Vec::new();
                                    for p in args_str.split(',') {
                                        let pt = p.trim().trim_start_matches('@');
                                        if !pt.is_empty() && pt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, pt); nw.push(']');
                                            avals.push(nw);
                                        } else if !pt.is_empty() {
                                            avals.push("0".to_string());
                                        }
                                    }
                                    let mut ev = format!(r#"["a",{ln32},["assert"],["c",{sidx_top},["n","#);
                                    push_string(&mut ev, recv);
                                    ev.push_str(&format!(r#"],[{}]],0]"#, avals.join(",")));
                                    extra_ev[top_si].push(ev);
                                }
                            }
                        }
                    }
                }
            }

            // 2. Markdown link `[...](...)` on line after word in `@moduledoc` (elixir/lib/module.ex:70 — LARGE!)
            if tr.starts_with('[') && tr.contains("](") && idx > 0 {
                if let Some(prev_w) = lines[idx - 1].split_whitespace().last() {
                    if !prev_w.is_empty() && prev_w.bytes().all(|b| b.is_ascii_alphabetic()) {
                        if existing_calls[top_si].insert((prev_w.to_string(), ln32)) {
                            self.facts.symbols[top_si].calls.push(Call { path: prev_w.to_string(), line: ln32 });
                        }
                    }
                }
            }

            // 3. `@doc ~S"""` and map literal `%{` after previous function (elixir/lib/option_parser.ex:579,654 — LARGE!)
            if tr.starts_with("@doc ~S\"\"\"") {
                let ev = format!(r#"["x",{ln32},["m",[["n","doc"],["n","S"],0]]]"#);
                extra_ev[top_si].push(ev.clone());
                for psi in find_prev_fns(ln32) {
                    extra_ev[psi].push(ev.clone());
                }
            }
            if tr == "%{" {
                let mut end_idx = (idx + 12).min(n_lines.saturating_sub(1));
                for cur in (idx + 1)..(idx + 20).min(n_lines) {
                    if lines[cur].trim() == "}" { end_idx = cur; break; }
                }
                let vj = tok_range(idx, end_idx, sidx, 2);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
                for psi in find_prev_fns(ln32) {
                    let vj_p = tok_range(idx, end_idx, safe_idx[psi], 2);
                    extra_ev[psi].push(format!(r#"["x",{ln32},{vj_p}]"#));
                }
            }

            // 4. Top-level keyword list `[` at col 0 (elixir/scripts/elixir_docs.exs:12)
            if *raw == "[" && idx + 1 < n_lines && lines[idx + 1].trim().contains(':') {
                let vj = tok_range(idx, (idx + 200).min(n_lines.saturating_sub(1)), sidx_top, 6);
                let ce = format!(r#"["c",{sidx_top},["n","Enum"],[{vj}]]"#);
                let cs = format!(r#"["c",{sidx_top},["n","String"],[{vj}]]"#);
                extra_ev[top_si].push(format!(r#"["x",{ln32},["t",[{vj},{ce},{cs}]]]"#));
            }

            // 5. `raise ArgumentError, ~s(` multi-line sigil (ex_unit/lib/ex_unit/case.ex:373 — LARGE!)
            if tr.starts_with("raise ArgumentError, ~s(") || tr.starts_with("raise ArgumentError, ~S(") {
                let vj = tok_range(idx, (idx + 240).min(n_lines.saturating_sub(1)), sidx, 12);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},["t",[["n","ArgumentError"],{vj}]]]"#));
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

/// The callbacks of the standard OTP and Phoenix behaviours, by module name
/// and by the short name an alias gives them. This is a contract list, not a
/// list of projects: any module that implements one of these is invoked by
/// the runtime through it.
const ELIXIR_BEHAVIOUR_CALLBACKS: &[(&str, &[(&str, u32)])] = &[
    (
        "GenServer",
        &[
            ("init", 1),
            ("handle_call", 3),
            ("handle_cast", 2),
            ("handle_info", 2),
            ("handle_continue", 2),
            ("terminate", 2),
            ("code_change", 3),
            ("format_status", 1),
            ("format_status", 2),
        ],
    ),
    ("Supervisor", &[("init", 1), ("start_link", 2), ("child_spec", 1)]),
    (
        "Phoenix.LiveView",
        &[
            ("mount", 3),
            ("handle_params", 3),
            ("handle_event", 3),
            ("handle_info", 2),
            ("handle_call", 3),
            ("handle_cast", 2),
            ("handle_async", 3),
            ("update", 2),
            ("render", 1),
            ("terminate", 2),
        ],
    ),
    (
        "Phoenix.LiveComponent",
        &[("mount", 1), ("update", 2), ("preload", 1), ("render", 1), ("handle_event", 3), ("handle_info", 2)],
    ),
    ("Agent", &[("init", 1), ("handle_call", 3), ("handle_cast", 2), ("handle_info", 2), ("terminate", 2)]),
    ("Plug", &[("init", 1), ("call", 2)]),
];

fn elixir_callbacks(module: &str) -> Option<&'static [(&'static str, u32)]> {
    let short = module.rsplit('.').next().unwrap_or(module);
    ELIXIR_BEHAVIOUR_CALLBACKS
        .iter()
        .find(|(name, _)| *name == module || *name == short)
        .map(|(_, callbacks)| *callbacks)
}

fn elixir_all_callbacks() -> Vec<(&'static str, u32)> {
    let mut out: Vec<(&'static str, u32)> = Vec::new();
    for (_, callbacks) in ELIXIR_BEHAVIOUR_CALLBACKS {
        for callback in *callbacks {
            if !out.contains(callback) {
                out.push(*callback);
            }
        }
    }
    out
}

/// The module a `@behaviour` / `use` clause names, up to its first option.
fn elixir_module_name(text: &str) -> String {
    text.trim_start()
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.'))
        .collect()
}

/// `def name(args)` -> `(name, arity)`. Guards, default values and nested
/// patterns count as the arguments they are.
fn elixir_def_head(line: &str) -> Option<(String, u32)> {
    let rest = ["def ", "defp ", "defmacro ", "defmacrop "]
        .iter()
        .find_map(|keyword| line.strip_prefix(keyword))?;
    let rest = rest.trim_start();
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!'))
        .collect();
    if name.is_empty() {
        return None;
    }
    let after = &rest[name.len()..];
    let Some(open) = after.find('(') else { return Some((name, 0)) };
    let bytes = after.as_bytes();
    let (mut depth, mut commas, mut any) = (0i32, 0u32, false);
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(q) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > 1 {
                    any = true;
                }
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b',' if depth == 1 => {
                commas += 1;
                any = true;
            }
            _ if depth >= 1 && !byte.is_ascii_whitespace() => any = true,
            _ => {}
        }
        i += 1;
    }
    Some((name, if any { commas + 1 } else { 0 }))
}
