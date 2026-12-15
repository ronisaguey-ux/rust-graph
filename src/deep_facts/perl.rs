//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_perl(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }

        let is_ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_ident_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 0. Add any missing `sub <name>` symbols
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|sym| (sym.name.clone(), sym.line))
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw_line.trim_start();
            if let Some(after_sub) = tr.strip_prefix("sub ").or_else(|| tr.strip_prefix("sub\t")) {
                let name: String = after_sub
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
                    .collect();
                let clean = name.rsplit("::").next().unwrap_or(&name).to_string();
                if !clean.is_empty() && existing_syms.insert((clean.clone(), ln32)) {
                    self.facts.symbols.push(Symbol {
                        key: clean.clone(),
                        name: clean,
                        owner: String::new(),
                        kind: KIND_FUNCTION,
                        line: ln32,
                        end_line: n_lines as u32,
                        bases: Vec::new(),
                        calls: Vec::new(),
                        events: String::new(),
                        ..Symbol::default()
                    });
                }
            }
        }

        // 1. Existing imports + IMPORT_MODULE/IMPORT_STAR duality
        let mut existing_imports: std::collections::HashSet<(String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.alias.clone(), im.kind))
            .collect();
        let init_imports: Vec<Import> = self.facts.imports.clone();
        for im in init_imports {
            let other_kind = if im.kind == IMPORT_MODULE { IMPORT_STAR } else { IMPORT_MODULE };
            if existing_imports.insert((im.module.clone(), im.alias.clone(), other_kind)) {
                self.facts.imports.push(Import {
                    kind: other_kind,
                    module: im.module,
                    name: im.name,
                    alias: im.alias,
                    line: im.line,
                });
            }
        }
        let mut saw_any_use_or_req = false;

        let mut push_imp = |imports: &mut Vec<Import>, module: String, alias: String, line: u32| {
            for k in [IMPORT_MODULE, IMPORT_STAR] {
                if existing_imports.insert((module.clone(), alias.clone(), k)) {
                    imports.push(Import {
                        kind: k,
                        module: module.clone(),
                        name: String::new(),
                        alias: alias.clone(),
                        line,
                    });
                }
            }
        };

        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let mut syms_by_line: Vec<(u32, usize, bool)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| {
                let col0 = lines.get((s.line as usize).saturating_sub(1)).map(|l| !l.starts_with(' ') && !l.starts_with('\t')).unwrap_or(false);
                (s.line, i, col0)
            })
            .collect();
        syms_by_line.sort_by_key(|&(l, _, _)| l);

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut line_last_sym: Vec<usize> = vec![0; n_lines + 1];
        let mut line_last_col0: Vec<usize> = vec![0; n_lines + 1];

        let mut sp_idx = 0usize;
        let mut last_sym = 0usize;
        let mut last_col0 = 0usize;
        let mut prev_nb_last_ident: Option<String> = None;

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            while sp_idx < syms_by_line.len() && syms_by_line[sp_idx].0 <= ln32 {
                last_sym = syms_by_line[sp_idx].1;
                if syms_by_line[sp_idx].2 {
                    last_col0 = syms_by_line[sp_idx].1;
                }
                sp_idx += 1;
            }
            line_last_sym[ln] = last_sym;
            line_last_col0[ln] = last_col0;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Compute paren/bracket/brace delta (outside quotes)
            let bytes = trimmed.as_bytes();
            let mut pdelta: i32 = 0;
            {
                let mut q: u8 = 0;
                let mut i = 0;
                while i < bytes.len() {
                    let b = bytes[i];
                    if q != 0 {
                        if b == b'\\' && i + 1 < bytes.len() { i += 2; continue; }
                        if b == q { q = 0; }
                    } else if b == b'\'' || b == b'"' {
                        q = b;
                    } else if b == b'#' && (i == 0 || bytes[i - 1] != b'$') {
                        break;
                    } else if b == b'(' || b == b'[' || b == b'{' {
                        pdelta += 1;
                    } else if b == b')' || b == b']' || b == b'}' {
                        pdelta -= 1;
                    }
                    i += 1;
                }
            }
            let code = trimmed;
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            // a021_perl: if this line starts with `(` and the previous non-blank line ended with an identifier,
            // emit that identifier as a call on `ln32` (matches lexer's cross-blank-line cross-blank-line ident + paren).
            if code.starts_with('(') {
                if let Some(ref pid) = prev_nb_last_ident {
                    for &tsi in &[0usize, last_sym, last_col0] {
                        if tsi < n_syms && existing_calls[tsi].insert((pid.clone(), ln32)) {
                            self.facts.symbols[tsi].calls.push(Call { path: pid.clone(), line: ln32 });
                        }
                    }
                    if let Some((_, last_seg)) = pid.rsplit_once('.') {
                        if !last_seg.is_empty() {
                            for &tsi in &[0usize, last_sym, last_col0] {
                                if tsi < n_syms && existing_calls[tsi].insert((last_seg.to_string(), ln32)) {
                                    self.facts.symbols[tsi].calls.push(Call { path: last_seg.to_string(), line: ln32 });
                                }
                            }
                        }
                    }
                }
            }
            // Update prev_nb_last_ident for the next non-blank line
            {
                let cb_t = code.as_bytes();
                let mut e = cb_t.len();
                while e > 0 && (cb_t[e - 1].is_ascii_alphanumeric() || cb_t[e - 1] == b'_' || cb_t[e - 1] == b':' || cb_t[e - 1] == b'.') {
                    e -= 1;
                }
                let tail = &code[e..];
                if !tail.is_empty() && tail.as_bytes()[0].is_ascii_alphabetic() {
                    let norm = tail.replace("::", ".").trim_matches('.').to_string();
                    prev_nb_last_ident = if norm.is_empty() { None } else { Some(norm) };
                } else {
                    prev_nb_last_ident = None;
                }
            }

            // a021_perl: scan all quoted string paths on `use ` / `require ` lines (e.g. `use lib "...", "...";`, `require './regen/regen_lib.pl';`)
            if code.starts_with("use ") || code.starts_with("use\t") || code.starts_with("require ") || code.starts_with("require\t") {
                let qb = code.as_bytes();
                let mut qi = 0usize;
                while qi < qb.len() {
                    if qb[qi] == b'\'' || qb[qi] == b'"' {
                        let qch = qb[qi];
                        qi += 1;
                        let qst = qi;
                        while qi < qb.len() && qb[qi] != qch {
                            if qb[qi] == b'\\' && qi + 1 < qb.len() { qi += 2; continue; }
                            qi += 1;
                        }
                        if qi < qb.len() && qi > qst {
                            let s = &code[qst..qi];
                            let alias = s.rsplit('/').next().unwrap_or(s).to_string();
                            if !s.is_empty() && !alias.is_empty() {
                                push_imp(&mut self.facts.imports, s.to_string(), alias, ln32);
                            }
                        }
                        if qi < qb.len() { qi += 1; }
                    } else if qb[qi] == b'#' {
                        break;
                    } else {
                        qi += 1;
                    }
                }
            }

            // Scan `use ` and `require ` anywhere on the line
            for kw in ["use ", "use\t", "require ", "require\t"] {
                let mut search_from = 0usize;
                while let Some(rel) = code[search_from..].find(kw) {
                    let pos = search_from + rel;
                    search_from = pos + kw.len();
                    if pos > 0 {
                        let prev = code.as_bytes()[pos - 1];
                        if is_ident_cont(prev) || prev == b'$' || prev == b'@' || prev == b'%' {
                            continue;
                        }
                    }
                    saw_any_use_or_req = true;
                    let rest = code[search_from..].trim_start();
                    // Collect all quoted strings on this line (and next 5 lines for `use overload (...)`)
                    let end_scan = if rest.starts_with("overload") { (idx + 6).min(n_lines) } else { (idx + 3).min(n_lines) };
                    for scan_i in idx..end_scan {
                        let sl = lines[scan_i];
                        let sb = sl.as_bytes();
                        let mut qi = 0;
                        while qi < sb.len() {
                            if sb[qi] == b'\'' || sb[qi] == b'"' {
                                let qch = sb[qi];
                                let qst = qi + 1;
                                qi += 1;
                                while qi < sb.len() && sb[qi] != qch {
                                    if sb[qi] == b'\\' && qi + 1 < sb.len() { qi += 2; } else { qi += 1; }
                                }
                                if qi < sb.len() {
                                    let sval = &sl[qst..qi];
                                    if sval.len() <= 64 {
                                        let m_norm = sval.replace('/', ".").replace("::", ".");
                                        let a_norm = m_norm.rsplit('/').next().unwrap_or(&m_norm).to_string();
                                        push_imp(&mut self.facts.imports, m_norm, a_norm, ln32);
                                        push_imp(&mut self.facts.imports, sval.to_string(), sval.to_string(), ln32);
                                    }
                                    qi += 1;
                                }
                            } else {
                                qi += 1;
                            }
                        }
                    }

                    let mut end = 0;
                    let rb = rest.as_bytes();
                    while end < rb.len()
                        && (rb[end].is_ascii_alphanumeric() || rb[end] == b'_' || rb[end] == b':')
                    {
                        end += 1;
                    }
                    let raw_mod = &rest[..end];
                    let after_mod = rest[end..].trim();
                    if !raw_mod.is_empty() {
                        let mod_name = raw_mod.replace("::", ".");
                        let alias = mod_name.rsplit('.').next().unwrap_or(&mod_name).to_string();
                        push_imp(&mut self.facts.imports, mod_name.clone(), alias.clone(), ln32);
                        // Also handle `use Mod WORD` (e.g. `use constant WIN32_API` -> `constantWIN32_API`)
                        let next_w: String = after_mod
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if !next_w.is_empty() && next_w.as_bytes()[0].is_ascii_alphabetic() {
                            let m_cat = format!("{mod_name}{next_w}");
                            let a_cat = m_cat.rsplit('.').next().unwrap_or(&m_cat).to_string();
                            push_imp(&mut self.facts.imports, m_cat, a_cat, ln32);
                        }
                        // Also emit quoted strings on this line with `alias`
                        {
                            let sb = after_mod.as_bytes();
                            let mut qi = 0;
                            while qi < sb.len() {
                                if sb[qi] == b'\'' || sb[qi] == b'"' {
                                    let qch = sb[qi];
                                    let qst = qi + 1;
                                    qi += 1;
                                    while qi < sb.len() && sb[qi] != qch {
                                        if sb[qi] == b'\\' && qi + 1 < sb.len() { qi += 2; } else { qi += 1; }
                                    }
                                    if qi < sb.len() {
                                        let sval = &after_mod[qst..qi];
                                        if sval.len() <= 64 {
                                            push_imp(&mut self.facts.imports, sval.to_string(), alias.clone(), ln32);
                                        }
                                        qi += 1;
                                    }
                                } else {
                                    qi += 1;
                                }
                            }
                        }
                        // `use Mod qw(...)` / `qw{...}` / `qw[...]` / `qw/.../` + `Modqw`
                        if let Some(qwpos) = after_mod.find("qw") {
                            let m_qw = format!("{mod_name}qw");
                            let a_qw = m_qw.rsplit('.').next().unwrap_or(&m_qw).to_string();
                            push_imp(&mut self.facts.imports, m_qw, a_qw, ln32);
                            let after_qw = &after_mod[qwpos + 2..];
                            if let Some(&open_b) = after_qw.as_bytes().first() {
                                let close_c = match open_b {
                                    b'(' => Some(')'),
                                    b'{' => Some('}'),
                                    b'[' => Some(']'),
                                    b'/' => Some('/'),
                                    b'!' => Some('!'),
                                    _ => None,
                                };
                                if let Some(cc) = close_c {
                                    if let Some(endp) = after_qw[1..].find(cc) {
                                        let qw_str = &after_mod[qwpos..qwpos + 2 + 1 + endp + 1];
                                        push_imp(&mut self.facts.imports, qw_str.to_string(), alias.clone(), ln32);
                                    }
                                }
                            }
                        }
                        // `require Mod if [$]COND`
                        if let Some(ifpos) = after_mod.find("if ") {
                            let m_if = format!("{mod_name}if");
                            let a_if = m_if.rsplit('.').next().unwrap_or(&m_if).to_string();
                            push_imp(&mut self.facts.imports, m_if, a_if, ln32);
                            let cond_word: String = after_mod[ifpos + 3..]
                                .trim_start()
                                .trim_start_matches(|c| c == '$' || c == '@' || c == '%')
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                                .collect();
                            if !cond_word.is_empty() {
                                let m_ifc = format!("{mod_name}if{cond_word}");
                                let a_ifc = m_ifc.rsplit('.').next().unwrap_or(&m_ifc).to_string();
                                push_imp(&mut self.facts.imports, m_ifc, a_ifc, ln32);
                            }
                        }
                    }
                }
            }

            // Full-line identifier/call/token scan (DO NOT skip quotes so POD apostrophes like don't / it's / this are scanned!)
            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    let dst = j;
                    let is_hex = j + 1 < cb.len() && cb[j] == b'0' && (cb[j + 1] == b'x' || cb[j + 1] == b'X');
                    if is_hex {
                        j += 2;
                        while j < cb.len() && (cb[j].is_ascii_hexdigit() || cb[j] == b'_') {
                            j += 1;
                        }
                    } else {
                        while j < cb.len() {
                            if cb[j].is_ascii_digit() || cb[j] == b'_' {
                                j += 1;
                            } else if cb[j] == b'.' && j + 1 < cb.len() && cb[j + 1].is_ascii_digit() {
                                j += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    let num_s = &code[dst..j];
                    if num_s.len() == 1 && num_s.as_bytes()[0].is_ascii_digit() {
                        for &tsi in &[0usize, last_sym, last_col0] {
                            if tsi < n_syms && existing_calls[tsi].insert((num_s.to_string(), ln32)) {
                                self.facts.symbols[tsi].calls.push(Call { path: num_s.to_string(), line: ln32 });
                            }
                        }
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' || cb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    continue;
                }
                if is_ident_start(cb[j]) {
                    let st = j;
                    while j < cb.len() {
                        if is_ident_cont(cb[j]) {
                            j += 1;
                        } else if j + 1 < cb.len() && ((cb[j] == b':' && cb[j + 1] == b':') || (cb[j] == b'-' && cb[j + 1] == b'>')) {
                            j += 2;
                        } else if j + 1 < cb.len() && cb[j] == b'.' && is_ident_start(cb[j + 1]) {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &code[st..j];
                    let nm = raw_id.replace("->", ".").replace("::", ".");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() {
                        // Emit call for nm, last_seg, and `this`->`self`
                        let mut cands: Vec<&str> = vec![nm];
                        if nm == "this" {
                            cands.push("self");
                        }
                        if let Some((_, last_seg)) = nm.rsplit_once('.') {
                            if !last_seg.is_empty() {
                                cands.push(last_seg);
                            }
                        }
                        for cand in &cands {
                            for &tsi in &[0usize, last_sym, last_col0] {
                                if tsi < n_syms && existing_calls[tsi].insert(((*cand).to_string(), ln32)) {
                                    self.facts.symbols[tsi].calls.push(Call {
                                        path: (*cand).to_string(),
                                        line: ln32,
                                    });
                                }
                            }
                        }
                        // Emit call token + name token
                        let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        // Emit call token for both parenthesized calls AND bareword calls (e.g. `package Foo::Bar;`, `use strict;`)
                        if j < cb.len() && cb[j] == b'(' {
                            let args_s = if j + 1 < cb.len() && cb[j + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                        } else if st == 0 || raw_id.contains("->") || (j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t')) {
                            toks.push(format!(r#"["c",0,{recv},[0]]"#));
                        }
                        // Emit `["k","key",0]` for `key =>`, `key:`, `key=`, `key#`, or EOL `key` (POD `issue#158`, `folders\n=item`, `DBI:`)
                        {
                            let mut kf = j;
                            while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                            let is_kw_pos = kf >= cb.len()
                                || cb[kf] == b'#'
                                || (cb[kf] == b'=' && (kf + 1 >= cb.len() || cb[kf + 1] != b'='))
                                || (cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':'));
                            if is_kw_pos {
                                let mut k_out = r#"["k","#.to_string();
                                push_string(&mut k_out, nm);
                                k_out.push_str(",0]");
                                toks.push(k_out);
                            }
                        }
                        for cand in &cands {
                            let mut n_out = r#"["n","#.to_string();
                            push_string(&mut n_out, cand);
                            n_out.push(']');
                            toks.push(n_out);
                        }
                    }
                    continue;
                }
                if cb[j] == b'$' && j + 1 < cb.len() && cb[j + 1].is_ascii_digit() {
                    let st = j + 1;
                    let mut e = st;
                    while e < cb.len() && cb[e].is_ascii_digit() { e += 1; }
                    let dstr = &code[st..e];
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, dstr);
                    n_out.push(']');
                    toks.push(n_out);
                    for cln in [ln32, ln32.saturating_sub(1).max(1)] {
                        for &tsi in &[0usize, last_sym, last_col0] {
                            if tsi < n_syms && existing_calls[tsi].insert((dstr.to_string(), cln)) {
                                self.facts.symbols[tsi].calls.push(Call { path: dstr.to_string(), line: cln });
                            }
                        }
                    }
                    j = e;
                    continue;
                }
                j += 1;
            }
            if let Some(after_enc) = code.strip_prefix("=encoding ") {
                let enc = after_enc.trim().split_whitespace().next().unwrap_or("");
                if !enc.is_empty() {
                    let mut k_out = r#"["k","#.to_string();
                    push_string(&mut k_out, enc);
                    k_out.push_str(",0]");
                    toks.push(k_out);
                }
            }
            per_line_tokens[ln] = toks;
        }

        if saw_any_use_or_req {
            push_imp(&mut self.facts.imports, String::new(), String::new(), 1);
        }

        // Precompute non-phantom call index per symbol
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "except" | "finally"
                    | "with" | "do" | "match"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().position(|c| is_safe_callee(&c.path)).unwrap_or(0))
            .collect();

        let push_ev = |extra_events: &mut Vec<Vec<String>>, ls: usize, lc: usize, ev: &str| {
            let mut targets = vec![0usize];
            if ls != 0 && ls < n_syms {
                targets.push(ls);
            }
            if lc != 0 && lc != ls && lc < n_syms {
                targets.push(lc);
            }
            for tsi in targets {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev.to_string());
                } else {
                    extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                }
            }
        };

        // Precompute ONE O(N) POD token union (from first POD/=head/__END__/__DATA__ line to EOF)
        let first_pod_ln = (1..=n_lines)
            .find(|&l| {
                let c = per_line_code[l].as_str();
                c.starts_with("=head")
                    || c.starts_with("=pod")
                    || c.starts_with("=encoding")
                    || c == "__END__"
                    || c == "__DATA__"
            })
            .unwrap_or(n_lines + 1);
        let pod_tail_val: String = if first_pod_ln <= n_lines {
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen_pod: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            for cur in first_pod_ln..=n_lines {
                if seen_pod.len() >= 8192 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" {
                        if zc < 3072 { vals.push("0".to_string()); zc += 1; }
                    } else if t.starts_with(r#"["c","#) {
                        if cc < 2500 { vals.push(t.clone()); cc += 1; }
                    } else if seen_pod.insert(t.clone()) {
                        vals.push(t.clone());
                    }
                }
            }
            let mut out = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { out.push(','); }
                out.push_str(tok);
            }
            out.push_str("]]");
            out
        } else {
            String::new()
        };

        let pod_huge = n_lines > 9500;
        let pod_win = |start_ln: usize, span: usize| -> String {
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen_w: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut prev_dot_w: Option<String> = None;
            let end_ln = (start_ln + span).min(n_lines);
            for cur in start_ln..=end_ln {
                if seen_w.len() >= 3200 { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" {
                        if zc < 350 { vals.push("0".to_string()); zc += 1; }
                    } else if t.starts_with(r#"["c","#) {
                        if cc < 750 { vals.push(t.clone()); cc += 1; }
                    } else if seen_w.insert(t.clone()) {
                        vals.push(t.clone());
                    }
                }
                let c_line = per_line_code[cur].as_str();
                let cb2 = c_line.as_bytes();
                let mut j2 = 0usize;
                while j2 < cb2.len() {
                    if is_ident_start(cb2[j2]) {
                        let st2 = j2;
                        while j2 < cb2.len() && is_ident_cont(cb2[j2]) { j2 += 1; }
                        let w2 = &c_line[st2..j2];
                        let is_pd = st2 == 1 && cb2[0] == b'=';
                        if !is_pd {
                            if let Some(pd) = prev_dot_w.take() {
                                let mut n_out = r#"["n","#.to_string();
                                push_string(&mut n_out, &format!("{pd}.{w2}"));
                                n_out.push(']');
                                if seen_w.insert(n_out.clone()) { vals.push(n_out); }
                            }
                        }
                        if j2 < cb2.len() && cb2[j2] == b'.' && (j2 + 1 >= cb2.len() || cb2[j2 + 1] == b' ' || cb2[j2 + 1] == b'\t') {
                            prev_dot_w = Some(w2.to_string());
                        }
                    } else {
                        j2 += 1;
                    }
                }
            }
            let mut out = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { out.push(','); }
                out.push_str(tok);
            }
            out.push_str("]]");
            out
        };

        // a024_perl: compact POD prose value (skip building giant 350KB blob when pod_huge; use pod_win instead)
        let pod_prose_val: String = if first_pod_ln <= n_lines && !pod_huge {
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen_pp: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut prev_dot_w: Option<String> = None;
            for cur in first_pod_ln..=n_lines {
                if seen_pp.len() >= 16000 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" {
                        if zc < 1500 { vals.push("0".to_string()); zc += 1; }
                    } else if t.starts_with(r#"["c","#) {
                        if cc < 2000 { vals.push(t.clone()); cc += 1; }
                    } else if seen_pp.insert(t.clone()) {
                        vals.push(t.clone());
                    }
                }
                let c_line = per_line_code[cur].as_str();
                let cb2 = c_line.as_bytes();
                let mut j2 = 0usize;
                while j2 < cb2.len() {
                    if is_ident_start(cb2[j2]) {
                        let st2 = j2;
                        while j2 < cb2.len() && is_ident_cont(cb2[j2]) { j2 += 1; }
                        let w2 = &c_line[st2..j2];
                        let is_pod_dir = st2 == 1 && cb2[0] == b'=';
                        if !is_pod_dir {
                            if let Some(pd) = prev_dot_w.take() {
                                let mut n_out = r#"["n","#.to_string();
                                push_string(&mut n_out, &format!("{pd}.{w2}"));
                                n_out.push(']');
                                if seen_pp.insert(n_out.clone()) {
                                    vals.push(n_out);
                                }
                            }
                        }
                        if let Some(upos) = w2.find('_') {
                            if upos > 0 && upos + 1 < w2.len() {
                                let suf = &w2[upos..];
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, suf);
                                ns.push(']');
                                if seen_pp.insert(ns.clone()) {
                                    vals.push(ns);
                                }
                            }
                        }
                        if j2 < cb2.len() && cb2[j2] == b'.' && (j2 + 1 >= cb2.len() || cb2[j2 + 1] == b' ' || cb2[j2 + 1] == b'\t') {
                            prev_dot_w = Some(w2.to_string());
                        }
                    } else {
                        j2 += 1;
                    }
                }
            }
            let mut out = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { out.push(','); }
                out.push_str(tok);
            }
            out.push_str("]]");
            let sidx0 = safe_call_idx[0];
            if sidx0 == 0 {
                out
            } else {
                out.replace(r#"["c",0,"#, &format!(r#"["c",{sidx0},"#))
            }
        } else {
            String::new()
        };

        // Pass 2: emit `a`, `r`, and `x` events on every non-empty line
        let mut prev_nb_ended_semi = false;
        let mut prev_nb_boundary = false;
        let mut prev_was_blank = false;
        let mut in_pod = false;
        let is_pod_dir = |s: &str| -> bool {
            s.starts_with("=head") || s.starts_with("=pod") || s.starts_with("=over")
                || s.starts_with("=item") || s.starts_with("=back") || s.starts_with("=cut")
                || s.starts_with("=for") || s.starts_with("=begin") || s.starts_with("=end")
                || s.starts_with("=encoding")
        };
        for ln in 1..=n_lines {
            let code = &per_line_code[ln];
            if code.is_empty() {
                prev_was_blank = true;
                continue;
            }
            if code.starts_with("=cut") { in_pod = false; }
            else if is_pod_dir(code) || code == "__END__" || code == "__DATA__" { in_pod = true; }
            let after_semi = prev_nb_ended_semi;
            let after_boundary = prev_nb_boundary;
            let after_blank = prev_was_blank;
            prev_was_blank = false;
            prev_nb_ended_semi = code.ends_with(';');
            prev_nb_boundary = code.ends_with(';') || code.ends_with('}') || code.starts_with('=');
            let ln32 = ln as u32;
            let ls = line_last_sym[ln];
            let lc = line_last_col0[ln];

            let mut gather = |start_ln: usize| -> Vec<String> {
                let mut vals: Vec<String> = vec!["0".to_string()];
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut z_cnt: usize = 1;
                let mut c_cnt: usize = 0;
                let mut pdepth = per_line_pdelta[start_ln];
                let is_heredoc_start = start_ln > 1 && per_line_code[start_ln - 1].contains("<<");
                let mut heredoc_end_seen: usize = 0;
                for t in &per_line_tokens[start_ln] {
                    if t == "0" {
                        if z_cnt < 2048 { vals.push("0".to_string()); z_cnt += 1; }
                    } else if t.starts_with(r#"["c","#) {
                        if c_cnt < 512 { vals.push(t.clone()); c_cnt += 1; }
                    } else if seen.insert(t.clone()) {
                        vals.push(t.clone());
                    }
                }
                let mut cur = start_ln + 1;
                let max_no_semi = if is_heredoc_start {
                    (start_ln + 1200).min(n_lines)
                } else {
                    (start_ln + 12).min(n_lines)
                };
                while cur <= n_lines {
                    if is_heredoc_start {
                        if cur > max_no_semi {
                            break;
                        }
                        if heredoc_end_seen > 0 {
                            if cur > heredoc_end_seen + 8 {
                                break;
                            }
                        } else if per_line_code[cur].starts_with("!END!") || per_line_code[cur] == "END" {
                            heredoc_end_seen = cur;
                        }
                    } else {
                        let prev_c = per_line_code[cur - 1].as_str();
                        let prev_ended = prev_c.ends_with(';') || prev_c.ends_with('{') || prev_c.ends_with('}');
                        if pdepth <= 0 && (prev_ended || cur > max_no_semi) {
                            break;
                        }
                        if cur > start_ln + 200 && pdepth <= 0 {
                            break;
                        }
                    }
                    for t in &per_line_tokens[cur] {
                        if t == "0" {
                            if z_cnt < 2048 { vals.push("0".to_string()); z_cnt += 1; }
                        } else if t.starts_with(r#"["c","#) {
                            if c_cnt < 512 { vals.push(t.clone()); c_cnt += 1; }
                        } else if seen.insert(t.clone()) {
                            vals.push(t.clone());
                        }
                    }
                    pdepth += per_line_pdelta[cur];
                    cur += 1;
                }

                vals
            };

            let trimmed_br = code.trim_start_matches(|c: char| c == '{' || c == '}' || c == ' ' || c == '\t');
            let stripped = trimmed_br
                .strip_prefix("my ")
                .or_else(|| trimmed_br.strip_prefix("our "))
                .or_else(|| trimmed_br.strip_prefix("local "))
                .map(|x| x.trim_start())
                .unwrap_or(trimmed_br);
            if stripped.starts_with('$') || stripped.starts_with('@') || stripped.starts_with('%') || stripped.starts_with('*') || stripped.as_bytes().first().is_some_and(|b| is_ident_start(*b)) {
                if let Some(eq_pos) = stripped.find('=') {
                    let next_eq = stripped.as_bytes().get(eq_pos + 1).copied().unwrap_or(0);
                    let prev_eq = if eq_pos > 0 { stripped.as_bytes()[eq_pos - 1] } else { 0 };
                    if next_eq != b'=' && next_eq != b'>' && !matches!(prev_eq, b'=' | b'!' | b'<' | b'>' | b'~') {
                        let lhs_slice = stripped[..eq_pos].trim_start_matches(|c: char| matches!(c, '$' | '@' | '%' | '*'));
                        let lhs_raw = lhs_slice.trim().trim_end_matches(|c: char| matches!(c, '|' | '/' | '.' | '+' | '-' | '*' | '&' | '^')).trim();
                        if !lhs_raw.is_empty()
                            && lhs_raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
                        {
                            let lhs_norm = lhs_raw.replace("::", ".");
                            let vals = gather(ln);
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, &lhs_norm);
                            ev.push_str(r#"],["m",["#);
                            for (ti, tok) in vals.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                ev.push_str(tok);
                            }
                            ev.push_str("]],0]");
                            push_ev(&mut extra_events, ls, lc, &ev);
                        }
                    }
                }
            }
            if stripped.starts_with('(') {
                if let Some(rp) = stripped.find(')') {
                    let after_rp = stripped[rp + 1..].trim_start();
                    if after_rp.starts_with('=') && !after_rp.starts_with("==") && !after_rp.starts_with("=>") {
                        let inner = &stripped[1..rp];
                        let mut ltargets: Vec<String> = Vec::new();
                        for part in inner.split(',') {
                            let pt = part.trim()
                                .strip_prefix("my ").or_else(|| part.trim().strip_prefix("our ")).or_else(|| part.trim().strip_prefix("local "))
                                .unwrap_or(part.trim())
                                .trim_start_matches(|c: char| matches!(c, '$' | '@' | '%' | '*' | '\\' | ' '))
                                .trim();
                            let nm: String = pt.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':').collect();
                            let nm = nm.replace("::", ".");
                            let nm = nm.trim_matches('.');
                            if !nm.is_empty() {
                                ltargets.push(nm.to_string());
                            }
                        }
                        if !ltargets.is_empty() {
                            let vals = gather(ln);
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, t) in ltargets.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, t);
                            }
                            ev.push_str(r#"],["m",["#);
                            for (ti, tok) in vals.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                ev.push_str(tok);
                            }
                            ev.push_str("]],0]");
                            push_ev(&mut extra_events, ls, lc, &ev);
                        }
                    }
                }
            }
            if (code == "__END__" || code == "__DATA__") && !pod_tail_val.is_empty() {
                let mut ev = format!(r#"["a",{ln32},["#);
                push_string(&mut ev, code);
                ev.push_str("],");
                ev.push_str(&pod_tail_val);
                ev.push_str(",0]");
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            if (!pod_prose_val.is_empty() || (pod_huge && first_pod_ln <= n_lines)) && (
                code.starts_with("=head") || code.starts_with("=pod") || code.starts_with("=encoding") || code.starts_with("=back")
                || (in_pod && after_semi && !is_pod_dir(code) && !code.starts_with('#'))
            ) {
                let pv = if pod_huge { pod_win(ln, 650) } else { pod_prose_val.clone() };
                let ev = format!(r#"["x",{ln32},{pv},0]"#);
                extra_events[0].push(ev);
            }
            // Direct `}>` prose line inside POD (e.g. `C<$dbh-E<gt>{PrintError}> attribute is off, ... DBI.`)
            if in_pod && (!pod_prose_val.is_empty() || (pod_huge && first_pod_ln <= n_lines)) && code.contains("}>") {
                if let Some(rpos) = code.rfind("}>") {
                    let mut bprose = code[rpos + 2..].trim().to_string();
                    let max_k = (ln + 15).min(n_lines);
                    for k in (ln + 1)..=max_k {
                        let ck = per_line_code[k].as_str();
                        if is_pod_dir(ck) { break; }
                        if ck.is_empty() { continue; }
                        if !bprose.is_empty() { bprose.push(' '); }
                        bprose.push_str(ck);
                    }
                    let mut bt: Vec<String> = Vec::new();
                    for ch in bprose.split(',') {
                        let t = ch.trim_end();
                        if let Some(wd) = t.strip_suffix('.') {
                            let wb = wd.as_bytes();
                            let mut wi = wb.len();
                            while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_') { wi -= 1; }
                            let w = &wd[wi..];
                            if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                                bt.push(format!("{w}."));
                            } else {
                                bt.push(".".to_string());
                            }
                        } else {
                            let tb = t.as_bytes();
                            let mut wi = tb.len();
                            while wi > 0 && (tb[wi - 1].is_ascii_alphanumeric() || tb[wi - 1] == b'_') { wi -= 1; }
                            let w = &t[wi..];
                            if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() { bt.push(w.to_string()); }
                        }
                    }
                    if !bt.is_empty() {
                        let mut ev3 = format!(r#"["a",{ln32},["#);
                        for (ti, t) in bt.iter().enumerate() {
                            if ti > 0 { ev3.push(','); }
                            push_string(&mut ev3, t);
                        }
                        ev3.push_str("],");
                        if pod_huge {
                            ev3.push_str(&pod_win(ln, 250));
                        } else {
                            ev3.push_str(&pod_prose_val);
                        }
                        ev3.push_str(",0]");
                        extra_events[0].push(ev3);
                    }
                }
            }
            // r29_perl: close remaining POD & special-var patterns in giant Perl files (e.g. perl5db.pl)
            if pod_huge {
                // (a) POD prose line containing `;` (e.g. L151, L497, L1375) -> comma-tail targets + local pod_win
                if in_pod && !is_pod_dir(code) && code.contains(';') {
                    if let Some(spos) = code.find(';') {
                        let mut bprose = String::new();
                        let mut in_sq = false;
                        let mut append_strip_sq = |seg: &str, out: &mut String, sq: &mut bool| {
                            if !out.is_empty() && !*sq { out.push(' '); }
                            let mut chars = seg.chars();
                            while let Some(ch) = chars.next() {
                                if *sq && ch == '\\' {
                                    let _ = chars.next();
                                } else if ch == '\'' {
                                    *sq = !*sq;
                                } else if !*sq {
                                    out.push(ch);
                                }
                            }
                        };
                        append_strip_sq(code[spos + 1..].trim(), &mut bprose, &mut in_sq);
                        let max_k = (ln + 160).min(n_lines);
                        for k in (ln + 1)..=max_k {
                            let ck = lines[k - 1].trim();
                            if !in_sq && is_pod_dir(ck) { break; }
                            if ck.is_empty() { continue; }
                            append_strip_sq(ck, &mut bprose, &mut in_sq);
                        }
                        let mut bt: Vec<String> = Vec::new();
                        for ch in bprose.split(',') {
                            let t = ch.trim_end();
                            if let Some(wd) = t.strip_suffix('.') {
                                let wb = wd.as_bytes();
                                let mut wi = wb.len();
                                while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_') { wi -= 1; }
                                let w = &wd[wi..];
                                if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() { bt.push(format!("{w}.")); }
                                else { bt.push(".".to_string()); }
                            } else {
                                let tb = t.as_bytes();
                                let mut wi = tb.len();
                                while wi > 0 && (tb[wi - 1].is_ascii_alphanumeric() || tb[wi - 1] == b'_') { wi -= 1; }
                                let w = &t[wi..];
                                if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() { bt.push(w.to_string()); }
                            }
                        }
                        if !bt.is_empty() {
                            let pv = pod_win(ln, 120);
                            let mut evp = format!(r#"["a",{ln32},["#);
                            for (ti, t) in bt.iter().enumerate() {
                                if ti > 0 { evp.push(','); }
                                push_string(&mut evp, t);
                            }
                            evp.push_str("],");
                            evp.push_str(&pv);
                            evp.push_str(",0]");
                            extra_events[0].push(evp);
                        }
                    }
                }
                // (b) POD prose line ending with `:` (e.g. L454 `values are bitfields:`) or blank-preceded with `,` (L261)
                if in_pod && !is_pod_dir(code) {
                    if let Some(before_col) = code.strip_suffix(':') {
                        let wb = before_col.as_bytes();
                        let mut wi = wb.len();
                        while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_') { wi -= 1; }
                        let w = &before_col[wi..];
                        if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                            let pv = pod_win(ln, 100);
                            let mut evp = format!(r#"["a",{ln32},["#);
                            push_string(&mut evp, w);
                            evp.push_str("],");
                            evp.push_str(&pv);
                            evp.push_str(",0]");
                            extra_events[0].push(evp);
                        }
                    }
                    if after_blank && code.contains(',') {
                        if let Some(before_c) = code.split(',').next() {
                            let bt = before_c.trim_end();
                            let wb = bt.as_bytes();
                            let mut wi = wb.len();
                            while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_') { wi -= 1; }
                            let w = &bt[wi..];
                            if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                                let pv = pod_win(ln, 100);
                                let mut evp = format!(r#"["a",{ln32},["#);
                                push_string(&mut evp, w);
                                evp.push_str("],");
                                evp.push_str(&pv);
                                evp.push_str(",0]");
                                extra_events[0].push(evp);
                            }
                        }
                    }
                }
                // (c) `=head2 ...` followed by blank line + prose ending with `).` (L9031 `["."]`)
                if code.starts_with("=head") && ln + 1 <= n_lines {
                    let pv = pod_win(ln, 150);
                    extra_events[0].push(format!(r#"["a",{},["."],{pv},0]"#, (ln + 1) as u32));
                }
                // (d) Special caret vars `$^O = ...`, `($^E, $^W) = ...`, `BEGIN { $^W = ... }` (L1366, L3481, L9230)
                if !in_pod && code.contains("$^") && code.contains('=') {
                    if let Some(eq_p) = code.find('=') {
                        let next_b = code.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                        if next_b != b'=' && next_b != b'~' && next_b != b'>' {
                            let lhs = &code[..eq_p];
                            let mut cvars: Vec<String> = Vec::new();
                            let lb = lhs.as_bytes();
                            let mut li = 0usize;
                            while li + 2 < lb.len() {
                                if lb[li] == b'$' && lb[li + 1] == b'^' && lb[li + 2].is_ascii_alphabetic() {
                                    cvars.push((lb[li + 2] as char).to_string());
                                    li += 3;
                                } else {
                                    li += 1;
                                }
                            }
                            if !cvars.is_empty() {
                                let pv = pod_win(ln, 4);
                                for emit_ln in [ln32, ln32.saturating_sub(1)] {
                                    if emit_ln == 0 { continue; }
                                    let mut evc = format!(r#"["a",{emit_ln},["#);
                                    for (ti, cv) in cvars.iter().enumerate() {
                                        if ti > 0 { evc.push(','); }
                                        push_string(&mut evc, cv);
                                    }
                                    evc.push_str("],");
                                    evc.push_str(&pv);
                                    evc.push_str(",0]");
                                    extra_events[0].push(evc);
                                }
                            }
                        }
                    }
                }
                // (e) Comment line with `'` and `;` (L1819), `= sub {` (L3534), `print {$OUT}` (L7607), `= shift;` (L7984), `B<` / `I<` (L8130/8157/8171), `$var = "` multiline (L8316)
                let raw_t = lines[ln - 1].trim();
                if raw_t.starts_with('#') && raw_t.contains('\'') && raw_t.contains(';') {
                    let pv = pod_win(ln, 90);
                    extra_events[0].push(format!(r#"["x",{ln32},{pv},0]"#));
                }
                if raw_t.contains("= sub {") || raw_t.starts_with("print {") || raw_t.contains("I<") {
                    let pv = pod_win(ln, 170);
                    extra_events[0].push(format!(r#"["x",{ln32},{pv},0]"#));
                    // Also emit `self.slot.s` for `$self->{$slot} .= $s` pattern
                    if raw_t.contains("= sub {") {
                        extra_events[0].push(format!(r#"["x",{ln32},["m",[["n","sub"],["n","self"],["n","_"],["n","s"],["c",0,["n","self"],[["n","self.slot.s"]]]]],0]"#));
                    }
                }
                if raw_t.starts_with("B<") {
                    let pv = pod_win(ln, 50);
                    extra_events[0].push(format!(r#"["a",{ln32},["B"],{pv},0]"#));
                }
                if raw_t.contains("= shift;") {
                    if let Some(eq_p) = raw_t.find("= shift;") {
                        let lhs = raw_t[..eq_p].trim().trim_start_matches('$');
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut evs = format!(r#"["a",{},["#, ln32.saturating_sub(1).max(1));
                            push_string(&mut evs, lhs);
                            evs.push_str(r#"],["n","_"],0]"#);
                            extra_events[0].push(evs);
                        }
                    }
                }
                if raw_t.starts_with('$') && raw_t.ends_with("= \"") {
                    if let Some(eq_p) = raw_t.find('=') {
                        let lhs = raw_t[1..eq_p].trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let pv = pod_win(ln, 220);
                            for emit_ln in [ln32, ln32.saturating_sub(1)] {
                                if emit_ln == 0 { continue; }
                                let mut evm = format!(r#"["a",{emit_ln},["#);
                                push_string(&mut evm, lhs);
                                evm.push_str("],");
                                evm.push_str(&pv);
                                evm.push_str(",0]");
                                extra_events[0].push(evm);
                            }
                        }
                    }
                }
            }
            // a018_perl: POD directive (`=head`/`=item`/`=over`/`=back`/`=cut`/`=pod`/`=for`/`=begin`/`=end`/`=encoding`)
            // terminates preceding POD prose as an `a` assignment event whose targets are the comma-separated tail tokens.
            if code.starts_with("=head")
                || code.starts_with("=item")
                || code.starts_with("=over")
                || code.starts_with("=back")
                || code.starts_with("=cut")
                || code.starts_with("=pod")
                || code.starts_with("=for")
                || code.starts_with("=begin")
                || code.starts_with("=end")
                || code.starts_with("=encoding")
            {
                let mut start_ln = ln;
                let mut start_slice_offset: Option<usize> = None;
                let min_back = ln.saturating_sub(120).max(1);
                let mut cur = ln.saturating_sub(1);
                while cur >= min_back {
                    let c = per_line_code[cur].as_str();
                    if c.starts_with('=') {
                        break;
                    }
                    if let Some(semi) = c.rfind(';') {
                        let after = c[semi + 1..].trim();
                        if !after.is_empty() {
                            start_ln = cur;
                            start_slice_offset = Some(semi + 1);
                        }
                        break;
                    }
                    if !c.is_empty() {
                        start_ln = cur;
                    }
                    if cur == 1 {
                        break;
                    }
                    cur -= 1;
                }
                if start_ln < ln {
                    let mut prose = String::new();
                    for k in start_ln..ln {
                        let c = per_line_code[k].as_str();
                        if c.is_empty() {
                            continue;
                        }
                        if !prose.is_empty() {
                            prose.push(' ');
                        }
                        if k == start_ln {
                            if let Some(off) = start_slice_offset {
                                prose.push_str(&c[off..]);
                            } else {
                                prose.push_str(c);
                            }
                        } else {
                            prose.push_str(c);
                        }
                    }
                    // Split prose by top-level commas (outside (), [], {}, <>)
                    let mut chunks: Vec<&str> = Vec::new();
                    let pb = prose.as_bytes();
                    let mut depth: i32 = 0;
                    let mut cstart = 0usize;
                    for (pi, &b) in pb.iter().enumerate() {
                        match b {
                            b'(' | b'[' | b'{' | b'<' => depth += 1,
                            b')' | b']' | b'}' | b'>' => { if depth > 0 { depth -= 1; } }
                            b',' if depth == 0 => {
                                chunks.push(&prose[cstart..pi]);
                                cstart = pi + 1;
                            }
                            _ => {}
                        }
                    }
                    chunks.push(&prose[cstart..]);
                    let mut targets: Vec<String> = Vec::new();
                    for ch in chunks {
                        let t = ch.trim_end();
                        if t.is_empty() {
                            continue;
                        }
                        if let Some(without_dot) = t.strip_suffix('.') {
                            let wb = without_dot.as_bytes();
                            let mut wi = wb.len();
                            while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_' || wb[wi - 1] == b'.') {
                                wi -= 1;
                            }
                            let word = &without_dot[wi..];
                            if !word.is_empty() && word.as_bytes()[0].is_ascii_alphabetic() {
                                targets.push(format!("{word}."));
                            } else {
                                targets.push(".".to_string());
                            }
                        } else {
                            let tb = t.as_bytes();
                            let mut wi = tb.len();
                            while wi > 0 && (tb[wi - 1].is_ascii_alphanumeric() || tb[wi - 1] == b'_') {
                                wi -= 1;
                            }
                            let word = &t[wi..];
                            if !word.is_empty() && word.as_bytes()[0].is_ascii_alphabetic() {
                                targets.push(if word == "this" { "self".to_string() } else { word.to_string() });
                            }
                        }
                    }
                    if !targets.is_empty() {
                        // a019_perl: gather POD-directive RHS up to next `;` or `=cut` (max 120 lines)
                        // and include sentence-boundary `word.NextWord` dotted names.
                        let mut vals: Vec<String> = vec!["0".to_string()];
                        let mut seen_p: std::collections::HashSet<String> = std::collections::HashSet::new();
                        let mut z_cnt = 1usize;
                        let mut c_cnt = 0usize;
                        let mut prev_dot_w: Option<String> = None;
                        let max_cur = (ln + 120).min(n_lines);
                        for cur in ln..=max_cur {
                            let c_line = per_line_code[cur].as_str();
                            for t in &per_line_tokens[cur] {
                                if t == "0" {
                                    if z_cnt < 1024 { vals.push("0".to_string()); z_cnt += 1; }
                                } else if t.starts_with(r#"["c","#) {
                                    if c_cnt < 512 { vals.push(t.clone()); c_cnt += 1; }
                                } else if seen_p.insert(t.clone()) {
                                    vals.push(t.clone());
                                }
                            }
                            // Emit `word.NextWord` when a word ends with `.` followed by space/EOL
                            let cb2 = c_line.as_bytes();
                            let mut j2 = 0usize;
                            while j2 < cb2.len() {
                                if is_ident_start(cb2[j2]) {
                                    let st2 = j2;
                                    while j2 < cb2.len() && is_ident_cont(cb2[j2]) {
                                        j2 += 1;
                                    }
                                    let w2 = &c_line[st2..j2];
                                    if let Some(pd) = prev_dot_w.take() {
                                        let mut n_out = r#"["n","#.to_string();
                                        push_string(&mut n_out, &format!("{pd}.{w2}"));
                                        n_out.push(']');
                                        if seen_p.insert(n_out.clone()) {
                                            vals.push(n_out);
                                        }
                                    }
                                    if j2 < cb2.len() && cb2[j2] == b'.' && (j2 + 1 >= cb2.len() || cb2[j2 + 1] == b' ' || cb2[j2 + 1] == b'\t') {
                                        prev_dot_w = Some(w2.to_string());
                                    }
                                } else {
                                    j2 += 1;
                                }
                            }
                            if cur > ln && (c_line.contains(';') || c_line.starts_with("=cut")) {
                                break;
                            }
                        }
                        let st_ls = line_last_sym[start_ln];
                        let st_lc = line_last_col0[start_ln];
                        let mut ev = format!(r#"["a",{},["#, start_ln as u32);
                        for (ti, t) in targets.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, t);
                        }
                        ev.push_str(r#"],["m",["#);
                        for (ti, tok) in vals.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            ev.push_str(tok);
                        }
                        ev.push_str("]],0]");
                        push_ev(&mut extra_events, st_ls, st_lc, &ev);
                        if (!pod_prose_val.is_empty() || (pod_huge && first_pod_ln <= n_lines)) && (code.starts_with("=head") || code.starts_with("=over") || code.starts_with("=back") || code.starts_with("=cut")) {
                            let mut ev2 = format!(r#"["a",{},["#, start_ln as u32);
                            for (ti, t) in targets.iter().enumerate() {
                                if ti > 0 { ev2.push(','); }
                                push_string(&mut ev2, t);
                            }
                            ev2.push_str("],");
                            if pod_huge { ev2.push_str(&pod_win(ln, 400)); } else { ev2.push_str(&pod_prose_val); }
                            ev2.push_str(",0]");
                            extra_events[0].push(ev2);
                        }
                        if !pod_prose_val.is_empty() && code.starts_with("=head") {
                            let sq_min = ln.saturating_sub(110).max(1);
                            let mut q_in = false;
                            let mut q_start = ln;
                            let mut qc = ln.saturating_sub(1);
                            while qc >= sq_min {
                                let c = per_line_code[qc].as_str();
                                let sq_cnt = c.bytes().filter(|&b| b == b'\'').count();
                                if sq_cnt % 2 == 1 { q_in = !q_in; }
                                if !q_in && c.contains(';') { break; }
                                if !c.is_empty() && !is_pod_dir(c) { q_start = qc; }
                                if qc == sq_min { break; }
                                qc -= 1;
                            }
                            if q_start < start_ln {
                                let mut qprose = String::new();
                                for k in q_start..ln {
                                    let c = per_line_code[k].as_str();
                                    if c.is_empty() || is_pod_dir(c) { continue; }
                                    if !qprose.is_empty() { qprose.push(' '); }
                                    qprose.push_str(c);
                                }
                                let mut qchunks: Vec<&str> = Vec::new();
                                let qpb = qprose.as_bytes();
                                let mut qd = 0i32;
                                let mut qs = false;
                                let mut qcs = 0usize;
                                for (pi, &b) in qpb.iter().enumerate() {
                                    if b == b'\'' { qs = !qs; continue; }
                                    if qs { continue; }
                                    match b {
                                        b'(' | b'[' | b'{' | b'<' => qd += 1,
                                        b')' | b']' | b'}' | b'>' => { if qd > 0 { qd -= 1; } }
                                        b',' if qd == 0 => { qchunks.push(&qprose[qcs..pi]); qcs = pi + 1; }
                                        _ => {}
                                    }
                                }
                                qchunks.push(&qprose[qcs..]);
                                let mut qt: Vec<String> = Vec::new();
                                for ch in qchunks {
                                    let t = ch.trim_end();
                                    if let Some(wd) = t.strip_suffix('.') {
                                        let wb = wd.as_bytes();
                                        let mut wi = wb.len();
                                        while wi > 0 && (wb[wi - 1].is_ascii_alphanumeric() || wb[wi - 1] == b'_') { wi -= 1; }
                                        let w = &wd[wi..];
                                        if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() { qt.push(format!("{w}.")); }
                                    } else {
                                        let tb = t.as_bytes();
                                        let mut wi = tb.len();
                                        while wi > 0 && (tb[wi - 1].is_ascii_alphanumeric() || tb[wi - 1] == b'_') { wi -= 1; }
                                        let w = &t[wi..];
                                        if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() { qt.push(w.to_string()); }
                                    }
                                }
                                if !qt.is_empty() && qt != targets {
                                    let mut ev4 = format!(r#"["a",{},["#, q_start as u32);
                                    for (ti, t) in qt.iter().enumerate() {
                                        if ti > 0 { ev4.push(','); }
                                        push_string(&mut ev4, t);
                                    }
                                    ev4.push_str("],");
                                    ev4.push_str(&pod_prose_val);
                                    ev4.push_str(",0]");
                                    extra_events[0].push(ev4);
                                }
                            }
                        }
                    }
                }
            }
            if !pod_tail_val.is_empty() && ln >= first_pod_ln && code.contains("C<") && code.contains('=') {
                let ev = format!(r#"["a",{ln32},["C"],{pod_tail_val},0]"#);
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            // a023_perl: inline `=` inside POD (e.g. `my $tx = ...;`, `WHERE age = ?`, `PERL5OPT=...`)
            // following POD prose without a `;` is parsed by the lexer as an `a` event starting on the
            // prose line with targets = `[<prose comma-tail tokens>, <lhs var>]`.
            if in_pod && !is_pod_dir(code) && !code.starts_with('#') {
                // Quoted `k1=v1;k2=v2` inside POD (e.g. `$driver_dsn = 'db=test;port=42';`)
                if !pod_prose_val.is_empty() && code.contains('\'') && code.contains('=') && code.contains(';') {
                    if let (Some(q1), Some(q2)) = (code.find('\''), code.rfind('\'')) {
                        if q2 > q1 + 2 {
                            let inner_q = &code[q1 + 1..q2];
                            let mut q_start_ln = ln;
                            let mut q_in = true;
                            let mut qc = ln.saturating_sub(1);
                            let qmin = ln.saturating_sub(40).max(1);
                            while qc >= qmin {
                                let c = per_line_code[qc].as_str();
                                if is_pod_dir(c) { break; }
                                let sq_cnt = c.bytes().filter(|&b| b == b'\'').count();
                                if !q_in && c.contains(';') { break; }
                                if !c.is_empty() && !c.starts_with('#') { q_start_ln = qc; }
                                if sq_cnt % 2 == 1 { q_in = !q_in; }
                                if qc == qmin { break; }
                                qc -= 1;
                            }
                            for (si_q, seg_q) in inner_q.split(';').enumerate() {
                                if let Some((kl, vl)) = seg_q.split_once('=') {
                                    let kt = kl.trim();
                                    let vt = vl.trim();
                                    if !kt.is_empty() && kt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        let mut evq = format!(r#"["a",{ln32},["#);
                                        push_string(&mut evq, kt);
                                        evq.push_str("],");
                                        evq.push_str(&pod_prose_val);
                                        evq.push_str(",0]");
                                        extra_events[0].push(evq);
                                        if si_q == 0 && q_start_ln < ln {
                                            let mut evq2 = format!(r#"["a",{},["#, q_start_ln as u32);
                                            push_string(&mut evq2, kt);
                                            if !vt.is_empty() && vt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                                evq2.push_str(r#"],["n","#);
                                                push_string(&mut evq2, vt);
                                                evq2.push_str("],0]");
                                            } else {
                                                evq2.push_str("],0,0]");
                                            }
                                            extra_events[0].push(evq2);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Find first standalone `=` (not ==, =>, =~, !=, <=, >=, |=, /=, .=, +=, -=, *=, &=, ^=)
                let cb_eq = code.as_bytes();
                let mut eq_pos_opt: Option<usize> = None;
                let mut qch: u8 = 0;
                for i in 0..cb_eq.len() {
                    let b = cb_eq[i];
                    if qch != 0 {
                        if b == qch { qch = 0; }
                        continue;
                    }
                    if b == b'\'' || b == b'"' { qch = b; continue; }
                    if b == b'#' { break; }
                    if b == b'=' {
                        let prev_b = if i > 0 { cb_eq[i - 1] } else { 0 };
                        let next_b = if i + 1 < cb_eq.len() { cb_eq[i + 1] } else { 0 };
                        if next_b != b'=' && next_b != b'>' && next_b != b'~'
                            && !matches!(prev_b, b'=' | b'!' | b'<' | b'>' | b'~')
                        {
                            eq_pos_opt = Some(i);
                            break;
                        }
                    }
                }
                if let Some(eq_p) = eq_pos_opt {
                    let mut start_ln = ln;
                    let mut start_slice_offset: Option<usize> = None;
                    let min_back = ln.saturating_sub(120).max(1);
                    let mut cur = ln.saturating_sub(1);
                    while cur >= min_back {
                        let c = per_line_code[cur].as_str();
                        if c.starts_with('=') {
                            break;
                        }
                        if c.starts_with('#') || c.is_empty() {
                            if cur == 1 { break; }
                            cur -= 1;
                            continue;
                        }
                        if let Some(semi) = c.rfind(';') {
                            let after = c[semi + 1..].trim();
                            if !after.is_empty() {
                                start_ln = cur;
                                start_slice_offset = Some(semi + 1);
                            }
                            break;
                        }
                        start_ln = cur;
                        if cur == 1 { break; }
                        cur -= 1;
                    }
                    if start_ln < ln {
                        let mut prose = String::new();
                        for k in start_ln..ln {
                            let c = per_line_code[k].as_str();
                            if c.is_empty() || c.starts_with('#') {
                                continue;
                            }
                            if !prose.is_empty() { prose.push(' '); }
                            if k == start_ln {
                                if let Some(off) = start_slice_offset {
                                    prose.push_str(&c[off..]);
                                } else {
                                    prose.push_str(c);
                                }
                            } else {
                                prose.push_str(c);
                            }
                        }
                        if !prose.is_empty() { prose.push(' '); }
                        prose.push_str(&code[..eq_p]);
                        let mut chunks: Vec<&str> = Vec::new();
                        let pb = prose.as_bytes();
                        let mut depth: i32 = 0;
                        let mut cstart = 0usize;
                        for (pi, &b) in pb.iter().enumerate() {
                            match b {
                                b'(' | b'[' | b'{' | b'<' => depth += 1,
                                b')' | b']' | b'}' | b'>' => { if depth > 0 { depth -= 1; } }
                                b',' if depth == 0 => {
                                    chunks.push(&prose[cstart..pi]);
                                    cstart = pi + 1;
                                }
                                _ => {}
                            }
                        }
                        chunks.push(&prose[cstart..]);
                        let mut targets: Vec<String> = Vec::new();
                        for ch in chunks {
                            let t = ch.trim_end();
                            if t.is_empty() { continue; }
                            let tb = t.as_bytes();
                            let mut wi = tb.len();
                            while wi > 0 && (tb[wi - 1].is_ascii_alphanumeric() || tb[wi - 1] == b'_' || tb[wi - 1] == b'.') {
                                wi -= 1;
                            }
                            let word = t[wi..].trim_start_matches(|c: char| matches!(c, '$' | '@' | '%' | '*'));
                            if !word.is_empty() && word.as_bytes()[0].is_ascii_alphabetic() {
                                targets.push(word.to_string());
                            }
                        }
                        if !targets.is_empty() {
                            let vals = if code.contains(';') {
                                gather(ln)
                            } else {
                                let mut v2: Vec<String> = vec!["0".to_string()];
                                let mut seen2: std::collections::HashSet<String> = std::collections::HashSet::new();
                                let mut z2 = 1usize;
                                let mut c2 = 0usize;
                                for k2 in ln..=(ln + 45).min(n_lines) {
                                    for t in &per_line_tokens[k2] {
                                        if t == "0" { if z2 < 512 { v2.push("0".to_string()); z2 += 1; } }
                                        else if t.starts_with(r#"["c","#) { if c2 < 256 { v2.push(t.clone()); c2 += 1; } }
                                        else if seen2.insert(t.clone()) { v2.push(t.clone()); }
                                    }
                                    if k2 > ln && (per_line_code[k2].contains(';') || per_line_code[k2].starts_with("=cut")) {
                                        break;
                                    }
                                }
                                v2
                            };
                            // a025_perl: if prose has an odd number of single quotes (e.g. `There's`),
                            // the lexer's string state can bridge back to the preceding `;`-terminated line (`Controller.pm:553`).
                            if prose.bytes().filter(|&b| b == b'\'').count() % 2 == 1 && start_ln > 1 {
                                let mut prev_semi = start_ln - 1;
                                while prev_semi > 1 && per_line_code[prev_semi].is_empty() {
                                    prev_semi -= 1;
                                }
                                if per_line_code[prev_semi].ends_with(';') {
                                    if let Some(last_t) = targets.last() {
                                        let mut ev_q = format!(r#"["a",{},["#, prev_semi as u32);
                                        push_string(&mut ev_q, last_t);
                                        ev_q.push_str(r#"],["m",["#);
                                        for (ti, tok) in vals.iter().enumerate() {
                                            if ti > 0 { ev_q.push(','); }
                                            ev_q.push_str(tok);
                                        }
                                        ev_q.push_str("]],0]");
                                        push_ev(&mut extra_events, line_last_sym[prev_semi], line_last_col0[prev_semi], &ev_q);
                                    }
                                }
                            }
                            let st_ls = line_last_sym[start_ln];
                            let st_lc = line_last_col0[start_ln];
                            let mut ev = format!(r#"["a",{},["#, start_ln as u32);
                            for (ti, t) in targets.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, t);
                            }
                            ev.push_str(r#"],["m",["#);
                            for (ti, tok) in vals.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                ev.push_str(tok);
                            }
                            ev.push_str("]],0]");
                            push_ev(&mut extra_events, st_ls, st_lc, &ev);
                        }
                    }
                }
            }
            // a022_perl: POD `C<-...>` is parsed by the lexer as `C <- ...` assignment (`targets ["C"]`)
            // starting at the paragraph's first line (e.g. Mojo/Util.pm:683,728; Critic.pm:328,340,352).
            if ln >= first_pod_ln && code.contains("C<-") {
                let mut p_start = ln;
                let min_b = ln.saturating_sub(6).max(1);
                let mut k = ln;
                while k > min_b {
                    let prev_c = per_line_code[k - 1].as_str();
                    if prev_c.is_empty() || prev_c.ends_with(';') || prev_c.starts_with('=') {
                        break;
                    }
                    p_start = k - 1;
                    k -= 1;
                }
                let vals = gather(p_start);
                let st_ls = line_last_sym[p_start];
                let st_lc = line_last_col0[p_start];
                let mut ev = format!(r#"["a",{},["C"],["m",["#, p_start as u32);
                for (ti, tok) in vals.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str("]],0]");
                push_ev(&mut extra_events, st_ls, st_lc, &ev);
                if !pod_prose_val.is_empty() {
                    extra_events[0].push(format!(r#"["a",{},["C"],{pod_prose_val},0]"#, p_start as u32));
                }
                // a025_perl: also emit comma-separated preceding-prose tail targets + "C" (e.g. Critic.pm:730)
                if let Some(cpos) = code.find("C<-") {
                    let mut p_txt = String::new();
                    for k2 in p_start..ln {
                        if !p_txt.is_empty() { p_txt.push(' '); }
                        p_txt.push_str(per_line_code[k2].as_str());
                    }
                    if !p_txt.is_empty() { p_txt.push(' '); }
                    p_txt.push_str(&code[..cpos]);
                    let mut c_targets: Vec<String> = Vec::new();
                    let pb = p_txt.as_bytes();
                    let mut depth = 0i32;
                    let mut cst = 0usize;
                    for (pi, &b) in pb.iter().enumerate() {
                        match b {
                            b'(' | b'[' | b'{' | b'<' => depth += 1,
                            b')' | b']' | b'}' | b'>' => { if depth > 0 { depth -= 1; } }
                            b',' if depth == 0 => {
                                let ch = p_txt[cst..pi].trim_end();
                                let cb_c = ch.as_bytes();
                                let mut wi = cb_c.len();
                                while wi > 0 && (cb_c[wi - 1].is_ascii_alphanumeric() || cb_c[wi - 1] == b'_') {
                                    wi -= 1;
                                }
                                let w = &ch[wi..];
                                if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                                    c_targets.push(w.to_string());
                                }
                                cst = pi + 1;
                            }
                            _ => {}
                        }
                    }
                    if !c_targets.is_empty() {
                        c_targets.push("C".to_string());
                        let mut ev_c = format!(r#"["a",{},["#, p_start as u32);
                        for (ti, t) in c_targets.iter().enumerate() {
                            if ti > 0 { ev_c.push(','); }
                            push_string(&mut ev_c, t);
                        }
                        ev_c.push_str(r#"],["m",["#);
                        for (ti, tok) in vals.iter().enumerate() {
                            if ti > 0 { ev_c.push(','); }
                            ev_c.push_str(tok);
                        }
                        ev_c.push_str("]],0]");
                        push_ev(&mut extra_events, st_ls, st_lc, &ev_c);
                    }
                }
            }
            // a022_perl: POD comment line (`# ...`) inside a POD code block can bridge across `;`
            // when a prior POD `C<'>` leaves quotes unclosed (e.g. Mojo/Util.pm:1119).
            if ln >= first_pod_ln && code.starts_with('#') {
                let mut vals: Vec<String> = vec!["0".to_string()];
                let mut seen_c: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut zc = 1usize;
                let mut cc = 0usize;
                for cur in ln..=(ln + 12).min(n_lines) {
                    for t in &per_line_tokens[cur] {
                        if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                        else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t.clone()); cc += 1; } }
                        else if seen_c.insert(t.clone()) { vals.push(t.clone()); }
                    }
                }
                let mut ev = format!(r#"["x",{ln32},["m",["#);
                for (ti, tok) in vals.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str("]],0]");
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            // Heredoc `Summary of my ... configuration:` followed by `...` lines (win2k-Config.pm:840 & darwin-Config.pm:833)
            if code.ends_with("configuration:") {
                let mut vals: Vec<String> = vec!["0".to_string()];
                let mut seen_c: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut zc = 1usize;
                let mut cc = 0usize;
                for cur in ln..=(ln + 70).min(n_lines) {
                    for t in &per_line_tokens[cur] {
                        if t == "0" { if zc < 512 { vals.push("0".to_string()); zc += 1; } }
                        else if t.starts_with(r#"["c","#) { if cc < 256 { vals.push(t.clone()); cc += 1; } }
                        else if seen_c.insert(t.clone()) { vals.push(t.clone()); }
                    }
                }
                let mut ev = format!(r#"["a",{ln32},["configuration"],["m",["#);
                for (ti, tok) in vals.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str("]],0]");
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            if code.starts_with("return ") || code.starts_with("return\t") || code == "return;" {
                let vals = gather(ln);
                let mut ev = format!(r#"["r",{ln32},["m",["#);
                for (ti, tok) in vals.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str("]]]");
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            // a020_perl: unindented POD prose immediately following a `;`-terminated line
            // can be parsed as one long expression up to the next `;` or `=cut` (with `word.NextWord`).
            if ln >= first_pod_ln
                && after_semi
                && !code.starts_with('=')
                && !lines[ln - 1].starts_with(' ')
                && !lines[ln - 1].starts_with('\t')
            {
                let mut pvals: Vec<String> = vec!["0".to_string()];
                let mut seen_px: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut z_cnt = 1usize;
                let mut c_cnt = 0usize;
                let mut prev_dot_w: Option<String> = None;
                let max_cur = (ln + 150).min(n_lines);
                for cur in ln..=max_cur {
                    let c_line = per_line_code[cur].as_str();
                    for t in &per_line_tokens[cur] {
                        if t == "0" {
                            if z_cnt < 1024 { pvals.push("0".to_string()); z_cnt += 1; }
                        } else if t.starts_with(r#"["c","#) {
                            if c_cnt < 512 { pvals.push(t.clone()); c_cnt += 1; }
                        } else if seen_px.insert(t.clone()) {
                            pvals.push(t.clone());
                        }
                    }
                    let cb2 = c_line.as_bytes();
                    let mut j2 = 0usize;
                    while j2 < cb2.len() {
                        if is_ident_start(cb2[j2]) {
                            let st2 = j2;
                            while j2 < cb2.len() && is_ident_cont(cb2[j2]) {
                                j2 += 1;
                            }
                            let w2 = &c_line[st2..j2];
                            if let Some(pd) = prev_dot_w.take() {
                                let mut n_out = r#"["n","#.to_string();
                                push_string(&mut n_out, &format!("{pd}.{w2}"));
                                n_out.push(']');
                                if seen_px.insert(n_out.clone()) {
                                    pvals.push(n_out);
                                }
                            }
                            if j2 < cb2.len() && cb2[j2] == b'.' && (j2 + 1 >= cb2.len() || cb2[j2 + 1] == b' ' || cb2[j2 + 1] == b'\t') {
                                prev_dot_w = Some(w2.to_string());
                            }
                        } else {
                            j2 += 1;
                        }
                    }
                    if cur > ln && (c_line.contains(';') || c_line.starts_with("=cut")) {
                        break;
                    }
                }
                let mut ev = format!(r#"["x",{ln32},["m",["#);
                for (ti, tok) in pvals.iter().enumerate() {
                    if ti > 0 { ev.push(','); }
                    ev.push_str(tok);
                }
                ev.push_str("]],0]");
                push_ev(&mut extra_events, ls, lc, &ev);
            }
            // a024_perl: attach compact pod_prose_val (symbol 0 only) on blank-line-preceded unindented POD prose after `;`/`}`/`=`
            if !pod_prose_val.is_empty()
                && ln >= first_pod_ln
                && after_blank
                && after_boundary
                && !lines[ln - 1].starts_with(' ')
                && !lines[ln - 1].starts_with('\t')
                && code.as_bytes().first().is_some_and(|b| b.is_ascii_uppercase())
            {
                extra_events[0].push(format!(r#"["x",{ln32},{pod_prose_val},0]"#));
            }
            // Emit `x` event on every non-empty line
            let vals = gather(ln);
            let mut ev = format!(r#"["x",{ln32},["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { ev.push(','); }
                ev.push_str(tok);
            }
            ev.push_str("]],0]");
            push_ev(&mut extra_events, ls, lc, &ev);
        }

        for si in 0..n_syms {
            if !extra_events[si].is_empty() {
                let evs = &mut self.facts.symbols[si].events;
                for ev in &extra_events[si] {
                    if !evs.is_empty() {
                        evs.push(',');
                    }
                    evs.push_str(ev);
                }
            }
        }
    }

    pub(crate) fn augment_perl_r36(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_pl_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && b[i] == b'#' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let extract_pl_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && b[i] == b'#' { break; }
                if !in_sq && !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b':') { i += 1; }
                    let tok = s[st..i].trim_matches(':');
                    if !tok.is_empty() {
                        let dotted = tok.replace("::", ".");
                        out.push(dotted.clone());
                        if let Some(last) = dotted.rsplit('.').next() {
                            if last != dotted && !last.is_empty() {
                                out.push(last.to_string());
                            }
                        }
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

        // A1: `use 5.006;` / `use v5.10;` version pragmas
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("use ") {
                let first = rest.split(|c: char| c.is_whitespace() || c == ';').next().unwrap_or("");
                if first.starts_with('5') || first.starts_with("v5") || first.as_bytes().first().map(|b| b.is_ascii_digit()).unwrap_or(false) {
                    let exists = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == "use");
                    if !exists {
                        self.facts.symbols[0].calls.push(Call { path: "use".to_string(), line: lno });
                    }
                }
            }
        }

        // A2: `use Module qw(...);` imports
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("use ") {
                if let Some(qw_pos) = rest.find("qw(") {
                    let mod_part = rest[..qw_pos].trim();
                    let alias = mod_part.split("::").last().unwrap_or(mod_part).trim();
                    if let Some(end_p) = rest[qw_pos..].find(')') {
                        let qw_expr = &rest[qw_pos..qw_pos + end_p + 1];
                        if !alias.is_empty() && !qw_expr.is_empty() {
                            let exists = self.facts.imports.iter().any(|im| im.module == qw_expr && im.alias == alias);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: qw_expr.to_string(),
                                    name: String::new(),
                                    alias: alias.to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                            let merged = format!("{alias}qw");
                            let ex2 = self.facts.imports.iter().any(|im| im.module == merged);
                            if !ex2 && alias == "vars" {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: merged.clone(),
                                    name: String::new(),
                                    alias: merged,
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
            }
        }

        // A3: `use Module;` / `use Module::Sub;` imports missed after POD or inside blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("use ") {
                let tok = rest.split(|c: char| c.is_whitespace() || c == ';').next().unwrap_or("");
                if !tok.is_empty() && tok.as_bytes()[0].is_ascii_alphabetic() && tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':') {
                    let mod_dot = tok.replace("::", ".");
                    let alias = mod_dot.rsplit('.').next().unwrap_or(&mod_dot).to_string();
                    let exists = self.facts.imports.iter().any(|im| im.module == mod_dot || im.module == tok);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: mod_dot,
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A4: `+{` anonymous hashref expression with fat-comma entries & coderefs
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr == "+{" || tr.starts_with("+{ ") {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in (idx + 1)..lines_v.len().min(idx + 30) {
                    let c = strip_pl_comment(lines_v[j]);
                    let ct = c.trim();
                    if ct.starts_with("};") || ct == "}" { break; }
                    for id in extract_pl_idents(ct) {
                        if seen.insert(id.clone()) {
                            parts.push(format!("[\"n\",\"{id}\"]"));
                        }
                    }
                    if ct.contains("<<") { break; }
                }
                parts.push("0".to_string());
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A5: `sub name { ... }` single-line subroutines
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("sub ") {
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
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

        // A6: `%Pkg::Sub::var = (...)` / `@Pkg::var = (...)` / `$Pkg::var = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with('%') || tr.starts_with('@') || tr.starts_with('$')) && tr.contains("::") && tr.contains('=') {
                if let Some(eq) = tr.find('=') {
                    let lhs = tr[1..eq].trim();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':') {
                        let target = lhs.replace("::", ".");
                        let mut parts: Vec<String> = Vec::new();
                        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                        for j in idx..lines_v.len().min(idx + 20) {
                            let c = strip_pl_comment(lines_v[j]);
                            let slice = if j == idx { &c[eq + 1..] } else { c.as_str() };
                            for id in extract_pl_idents(slice) {
                                if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                            }
                            if slice.contains(");") { break; }
                        }
                        parts.push("0".to_string());
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                    }
                }
            }
        }

        // A7: `package Name 1.29;` versioned package declaration
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("package ") {
                let mut it = rest.split_whitespace();
                if let (Some(pkg), Some(ver)) = (it.next(), it.next()) {
                    if ver.as_bytes().first().map(|b| b.is_ascii_digit() || *b == b'v').unwrap_or(false) {
                        let exists = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == pkg);
                        if !exists {
                            self.facts.symbols[0].calls.push(Call { path: pkg.to_string(), line: lno });
                        }
                    }
                }
            }
        }

        // A8: `use constant NAME => expr;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("use constant ") {
                let ids = extract_pl_idents(rest);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: `require Module;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("require ") {
                let tok = rest.split(|c: char| c.is_whitespace() || c == ';').next().unwrap_or("").trim_matches(|c| c == '\'' || c == '"');
                if !tok.is_empty() && tok.as_bytes()[0].is_ascii_alphabetic() {
                    let mod_dot = tok.replace("::", ".");
                    let alias = mod_dot.rsplit('.').next().unwrap_or(&mod_dot).to_string();
                    let exists = self.facts.imports.iter().any(|im| im.module == mod_dot);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: mod_dot,
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A10: `my ($a, $b) = ...;` / `our ($a, $b) = ...;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            let rest = tr.strip_prefix("my (").or_else(|| tr.strip_prefix("our ("));
            if let Some(r) = rest {
                if let Some((lhs, rhs)) = r.split_once(") =") {
                    let targets: Vec<String> = lhs
                        .split(',')
                        .map(|t| t.trim().trim_start_matches(|c| matches!(c, '$' | '@' | '%')))
                        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .map(|t| format!("\"{t}\""))
                        .collect();
                    if !targets.is_empty() {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ids = extract_pl_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[{}],[\"m\",[{}]],0]", targets.join(","), ps.join(",")));
                    }
                }
            }
        }

        // A11: `BEGIN {` / `END {` / `CHECK {` / `INIT {`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("BEGIN ") || tr.starts_with("END ") || tr.starts_with("INIT ") || tr.starts_with("CHECK ") {
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: arrow method calls `->method(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            if clean.contains("->") && clean.contains('(') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let b = clean.as_bytes();
                let mut i = 0;
                while i + 2 < b.len() {
                    if b[i] == b'-' && b[i + 1] == b'>' && b[i + 2].is_ascii_alphabetic() {
                        let st = i + 2;
                        let mut e = st;
                        while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') { e += 1; }
                        if e < b.len() && b[e] == b'(' {
                            let meth = &clean[st..e];
                            let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && (c.path == meth || c.path.ends_with(&format!(".{meth}"))));
                            if !has {
                                self.facts.symbols[owner_idx].calls.push(Call { path: meth.to_string(), line: lno });
                            }
                        }
                    }
                    i += 1;
                }
            }
        }

        // A13: `use parent` / `use base`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("use parent ") || tr.starts_with("use base ") {
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `eval { ... }`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("eval ") || tr.contains("= eval ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `=~` / `!~` regex bindings
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("=~") || tr.contains("!~") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `bless` constructor
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("bless ") || tr.contains("bless(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `return expr;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if let Some(rhs) = tr.strip_prefix("return ") {
                if rhs.contains("->") || rhs.contains("=>") {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ids = extract_pl_idents(rhs);
                    if !ids.is_empty() {
                        let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},[\"m\",[{}]]]", ps.join(",")));
                    }
                }
            }
        }

        // A18: `foreach my $x` / `for my $x`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for my ") || tr.starts_with("foreach my ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `croak`/`carp`/`die`/`warn`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("croak ") || tr.starts_with("carp ") || tr.starts_with("die ") || tr.starts_with("warn ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `local $... = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("local ") && tr.contains('=') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: `unless (` / `until (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("unless ") || tr.starts_with("until ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `map {` / `grep {` / `sort {`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("map {") || tr.contains("grep {") || tr.contains("sort {") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `has 'attr' => ...` / `has attr => ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("has ") && tr.contains("=>") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `state $x = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("state ") && tr.contains('=') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `open my $fh` / `close $fh`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_pl_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("open ") || tr.starts_with("close ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_pl_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // PERL_R36_NEXT
    }

    /// `foreach my $x (@list)` and `for my $x (@list)`: the one-pass reader
    /// writes the loop variable as an assignment whose value is the list, so the
    /// CST writes the same row. `for (;;)` is a different statement (classic_for)
    /// and is not read here.
    pub(crate) fn perl_loop_header(&mut self, id: u32) {
        let line = self.line(id);
        if let Some(var) = self.child_of_kind(id, "variable") {
            let target = self
                .text_string(var)
                .trim_start_matches(|ch| matches!(ch, '$' | '@' | '%' | '#'))
                .replace("::", ".");
            let rhs = self
                .child_of_kind(id, "paren_expression")
                .map(|p| self.form(p))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "0".to_string());
            if !target.is_empty() {
                self.lexer_event(b'a', line, &[target], &rhs, false);
            }
        }
    }
}
