//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_js(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b == b'#' || b == b'@';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';

        // 1. Missing CommonJS `require('mod')` imports (plain, alias, destructured)
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
            .collect();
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
        // Each line's owning spans, read once for both passes (see span_owners).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        let mut in_bc = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms: Vec<usize> = vec![0];
            if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) { target_syms.push(orig_inner_sym); }
            if inner_sym != 0 && !target_syms.contains(&inner_sym) { target_syms.push(inner_sym); }
            if let Some(last_si) = last_open {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }

            // Scan line for block comments, calls, require(), and var bindings
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut code_buf = String::with_capacity(raw_line.len());
            while i < bytes.len() {
                if in_bc {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' { in_bc = false; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if q != 0 {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    code_buf.push(ch);
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch2 = raw_line[i..].chars().next().unwrap_or(' ');
                        code_buf.push(ch2);
                        i += ch2.len_utf8();
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' { in_bc = true; i += 2; continue; }
                let b = bytes[i];
                if b == b'"' || b == b'\'' || b == b'`' { q = b; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                code_buf.push(ch);
                i += ch.len_utf8();
            }
            let code = code_buf.trim();
            if code.is_empty() { continue; }

            // `require('mod')` / `require("mod")`
            let mut rpos = 0usize;
            while let Some(rel) = code[rpos..].find("require(") {
                let p_req = rpos + rel;
                rpos = p_req + 8;
                let after = code[rpos..].trim_start();
                let qch = after.as_bytes().first().copied().unwrap_or(0);
                if qch == b'\'' || qch == b'"' {
                    if let Some(endq) = after[1..].find(qch as char) {
                        let mod_name = &after[1..1 + endq];
                        if !mod_name.is_empty() {
                            let mut emitted = false;
                            let before = code[..p_req].trim_end();
                            if let Some(eq_p) = before.rfind('=') {
                                let lhs = before[..eq_p].trim();
                                if let (Some(lb), Some(rb)) = (lhs.find('{'), lhs.rfind('}')) {
                                    if lb < rb {
                                        for seg in lhs[lb + 1..rb].split(',') {
                                            let st = seg.trim();
                                            if st.is_empty() { continue; }
                                            let (nm, al) = if let Some((k, v)) = st.split_once(':') {
                                                (k.trim(), v.trim())
                                            } else {
                                                (st, st)
                                            };
                                            if !nm.is_empty() && !al.is_empty() {
                                                if existing_imports.insert((mod_name.to_string(), nm.to_string(), al.to_string())) {
                                                    self.facts.imports.push(Import {
                                                        module: mod_name.to_string(), name: nm.to_string(), alias: al.to_string(),
                                                        kind: 0, line: ln32,
                                                    });
                                                }
                                                emitted = true;
                                            }
                                        }
                                    }
                                } else {
                                    let al = lhs.split_whitespace().last().unwrap_or("").trim_end_matches(';');
                                    // Minified `return c?d:d.toString();na||(na=require("fs"))`
                                    // has no space before the name, so the last word was the
                                    // whole run `c?d:d.toString();na||(na`. An alias is a name
                                    // path (`fs`, `module.exports.p`) or nothing.
                                    let name_path = al.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.'));
                                    if !al.is_empty() && is_id_start(al.as_bytes()[0]) && name_path {
                                        if existing_imports.insert((mod_name.to_string(), String::new(), al.to_string())) {
                                            self.facts.imports.push(Import {
                                                module: mod_name.to_string(), name: String::new(), alias: al.to_string(),
                                                kind: 0, line: ln32,
                                            });
                                        }
                                        emitted = true;
                                    }
                                }
                            }
                            if existing_imports.insert((mod_name.to_string(), String::new(), String::new())) {
                                // `if (!require('internal/options').get(..))`: a
                                // require bound to no name is a star import, as
                                // the CST walk files `require('m')` in statement
                                // and return position and as the lexer files it
                                // everywhere. Filed as a module import here, the
                                // two readers disagreed on every require the walk
                                // left to this scan (6 of corpus45/javascript's
                                // 12 fallback files, all node/lib).
                                let kind = if emitted { 0 } else { crate::facts::IMPORT_STAR };
                                self.facts.imports.push(Import {
                                    module: mod_name.to_string(), name: String::new(), alias: String::new(),
                                    kind, line: ln32,
                                });
                            }
                        }
                    }
                }
            }

            // General JS call scanner (`ident(`, `a.b(`, `a?.b(`)
            let cb = code.as_bytes();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'"' || cb[j] == b'\'' || cb[j] == b'`' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) { j += 1; }
                        else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) { j += 1; }
                        else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) { j += 2; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let mut k = j;
                    while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') { k += 1; }
                    if k < cb.len() && cb[k] == b'<' {
                        let mut d = 1i32;
                        let mut g = k + 1;
                        while g < cb.len() && d > 0 {
                            if cb[g] == b'<' { d += 1; }
                            else if cb[g] == b'>' { d -= 1; }
                            else if matches!(cb[g], b';' | b'{' | b'}') { d = -1; break; }
                            g += 1;
                        }
                        if d == 0 {
                            k = g;
                            while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') { k += 1; }
                        }
                    }
                    let pre = code[..st].trim_end();
                    if k < cb.len() && cb[k] == b'(' && !pre.ends_with("function") && !pre.ends_with("function*") && !(pre.contains('<') && (code.contains("</") || code.contains("/>"))) {
                        let norm = raw_id.replace("?.", ".").trim_start_matches('@').to_string();
                        // `async (req, res) => {}` and `keys as (keyof T)[]` are a parameter
                        // list and a cast: neither names a call, and reading them as one put
                        // `async` and `as` into the call table of every handler and cast.
                        let arrow_params = norm == "async" && {
                            let mut depth = 0i32;
                            let mut j = k;
                            let mut arrow = false;
                            while j < cb.len() {
                                match cb[j] {
                                    b'(' => depth += 1,
                                    b')' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            // `async (a) => {}` and `async (): Promise<T> => {}`
                                            // are the two arrow heads: a return-type
                                            // annotation may sit between the parameter list
                                            // and the arrow.
                                            let mut m = j + 1;
                                            while m < cb.len() && matches!(cb[m], b' ' | b'\t' | b'\r' | b'\n') { m += 1; }
                                            if m < cb.len() && cb[m] == b':' {
                                                m += 1;
                                                while m + 1 < cb.len() {
                                                    if cb[m] == b'=' && cb[m + 1] == b'>' { break; }
                                                    if matches!(cb[m], b'{' | b';' | b'\n' | b',' | b')') { break; }
                                                    m += 1;
                                                }
                                            }
                                            arrow = m + 1 < cb.len() && cb[m] == b'=' && cb[m + 1] == b'>';
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                                j += 1;
                            }
                            arrow
                        };
                        if !arrow_params && !matches!(norm.as_str(), "if"|"for"|"while"|"switch"|"catch"|"return"|"function"|"typeof"|"delete"|"void"|"new"|"await"|"yield"|"as") {
                            // The source names one call: `req.nextUrl.searchParams.get`.
                            // The shorter suffixes (`searchParams.get`, `get`) used to be
                            // pushed here as extra candidates to help binding, and each one
                            // was then a call in its own right: `store.get(k)` bound to an
                            // unrelated imported `get` (a fabricated EXTRACTED edge) and
                            // `redis.eval(...)` reached the sink table as a bare `eval`, which
                            // is a CODE sink in every language. A call the source never writes
                            // is worse than an unbound one.
                            if let Some(&si) = target_syms.last() {
                                if !norm.is_empty() && si < n_syms && existing_calls[si].insert((norm.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: norm, line: ln32 });
                                }
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }

            // General JS multiset `var` bindings (`x = [new] [mod.]UpperIdent(` or `{ a, b } = UpperIdent(`)
            if let Some(ep) = code.find('=') {
                let prev_b = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                let next_b = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                if next_b != b'=' && next_b != b'>' && !matches!(prev_b, b'=' | b'!' | b'<' | b'>') {
                    let lhs = code[..ep].trim();
                    let rhs = code[ep + 1..].trim_start();
                    let rhs = rhs.strip_prefix("await ").unwrap_or(rhs).trim_start();
                    let rhs = rhs.strip_prefix("new ").unwrap_or(rhs).trim_start();
                    let rhs_id: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$' || *c == '.').collect();
                    let rhs_ty = rhs_id.rsplit('.').next().unwrap_or("");
                    if !rhs_ty.is_empty() && rhs_ty.as_bytes()[0].is_ascii_uppercase() {
                        if let (Some(lb), Some(rb)) = (lhs.find('{'), lhs.rfind('}')) {
                            if lb < rb {
                                for seg in lhs[lb + 1..rb].split(',') {
                                    let v = seg.split(':').last().unwrap_or("").split('=').next().unwrap_or("").trim();
                                    if !v.is_empty() && is_id_start(v.as_bytes()[0]) {
                                        self.facts.vars.push((v.to_string(), rhs_ty.to_string()));
                                    }
                                }
                            }
                        } else {
                            let v = lhs.split_whitespace().last().unwrap_or("");
                            if !v.is_empty() && is_id_start(v.as_bytes()[0]) {
                                self.facts.vars.push((v.to_string(), rhs_ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        // 2. General JS a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut in_bc2 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_bc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' { in_bc2 = false; i += 2; }
                    else { i += 1; }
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
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' { in_bc2 = true; i += 2; continue; }
                let b = bytes[i];
                if b == b'"' || b == b'\'' || b == b'`' { q = b; }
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

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' || cb[j] == b'`' {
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
                        else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) { j += 2; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let norm = raw_id.replace("?.", ".").replace("this.", "self.");
                    let norm = if norm == "this" { "self".to_string() } else { norm };
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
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
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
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
                    | "new" | "sizeof" | "typeof" | "void" | "if" | "elif" | "else" | "for"
                    | "while" | "switch" | "try" | "catch" | "finally" | "with" | "do" | "function"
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
            let max_cur = (ln + 40).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                if pdepth <= 0 && (prev_c.ends_with(';') || prev_c.ends_with('}')) { break; }
                if pdepth <= 0 && cur > ln + 4 { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 512 { vals.push(t.clone()); cc += 1; } }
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
                if b == b'"' || b == b'\'' || b == b'`' { qch = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_full = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                let mut cand_targets: Vec<Vec<String>> = Vec::new();
                if let Some((lb, rb)) = lhs_full.find('{').zip(lhs_full.rfind('}')).or_else(|| lhs_full.find('[').zip(lhs_full.rfind(']'))) {
                    if lb < rb {
                        let mut dlist: Vec<String> = Vec::new();
                        for seg in lhs_full[lb + 1..rb].split(',') {
                            let w = seg.split(':').last().unwrap_or("").split('=').next().unwrap_or("").trim().trim_start_matches("...");
                            if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                dlist.push(w.to_string());
                            }
                        }
                        if !dlist.is_empty() {
                            cand_targets.push(dlist);
                        }
                    }
                }
                let lb = lhs_full.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let nm = lhs_full[li..].trim_matches('.').replace("this.", "self.");
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    cand_targets.push(vec![nm]);
                }
                // `static create = <O extends Readonly<[X, Y]>>(\n  ): Z<O> => {`: the
                // initialiser is a generic-headed arrow, which the CST reads as a
                // definition and writes no assignment for. A target list here is a
                // fact in neither the source nor the tree, so skip only the `a`
                // event; the `r` and `x` events below still describe the body.
                let rhs_head = code.get(ep + 1..).unwrap_or("").trim_start();
                let generic_arrow = rhs_head.starts_with('<')
                    && (ln..=cur.min(n_lines)).any(|line| lines[line - 1].contains("=>"));
                if !generic_arrow {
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
                }
            }
            if code.starts_with("return ") || code.starts_with("return;") || code.contains(" return ") || code.contains("=>") {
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

    pub(crate) fn augment_javascript_r48(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = vec![999_999; n_syms];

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

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

