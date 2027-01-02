//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_clojure(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_clj_sym = |b: u8| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'-' | b'?' | b'!' | b'*' | b'+' | b'.' | b'/' | b'$' | b'=' | b'<' | b'>')
        };
        // A name continues with `'` and `#` too (`form'`, `started#`): they
        // are Clojure symbol characters, but they never start a word - a
        // leading `'` quotes the next form and a leading `#` dispatches.
        let is_clj_cont = |b: u8| is_clj_sym(b) || matches!(b, b'\'' | b'#');

        // 1. Missing Clojure `defn`/`defn-`/`defmacro`/`defmethod` symbols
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
            if tr.is_empty() || tr.starts_with(';') { continue; }
            for kw in ["(defn ", "(defn- ", "(defmacro ", "(defmethod ", "(defonce "] {
                if let Some(pos) = tr.find(kw) {
                    let rest = skip_clj_meta(&tr[pos + kw.len()..]);
                    let nm: String = rest.chars().take_while(|c| c.is_ascii() && is_clj_sym(*c as u8)).collect();
                    if !nm.is_empty() && nm.as_bytes()[0].is_ascii_alphabetic() && existing_syms.insert((nm.clone(), ln32)) {
                        let key = if existing_keys.insert(nm.clone()) {
                            nm.clone()
                        } else {
                            let k = format!("{nm}@{ln32}");
                            existing_keys.insert(k.clone());
                            k
                        };
                        self.facts.symbols.push(Symbol {
                            key, name: nm, owner: String::new(), kind: KIND_FUNCTION,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
            }
        }

        // 2. Prefix call scanner `(callee ...)` + Clojure token precomputation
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

        let mut in_str = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut stripped = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_str {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if b == b'"' {
                        in_str = false;
                        stripped.push(' ');
                        stripped.push('0');
                        stripped.push(' ');
                    } else if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b' ' {
                        stripped.push(ch);
                    }
                    i += ch.len_utf8();
                    continue;
                }
                // `\)`, `\(`, `\;`: a character literal is one character,
                // whatever it is, and a paren or semicolon inside it is not a
                // delimiter - counting one closed the enclosing form early and
                // the depth never came back. The characters stay in the code
                // text: `\A` is the name `A` to the token pass below, and
                // dropping it lost that name (cl_format.clj).
                if bytes[i] == b'\\' {
                    for _ in 0..2 {
                        let Some(ch) = raw_line[i..].chars().next() else { break };
                        stripped.push(ch);
                        i += ch.len_utf8();
                    }
                    continue;
                }
                if bytes[i] == b';' { break; }
                let b = bytes[i];
                if b == b'"' {
                    in_str = true;
                    stripped.push(' ');
                    stripped.push('0');
                    stripped.push(' ');
                    i += 1;
                    continue;
                }
                if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped.trim();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.to_string();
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
                if cb[j] == b'(' {
                    toks.push(r#"["c",0,0,[0]]"#.to_string());
                    j += 1;
                    while j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t') { j += 1; }
                    if j < cb.len() && is_clj_sym(cb[j]) && !cb[j].is_ascii_digit() {
                        let st = j;
                        while j < cb.len() && is_clj_cont(cb[j]) { j += 1; }
                        let callee = &code[st..j];
                        let clean = callee.trim_start_matches('.');
                        if !clean.is_empty() {
                            let mut cands: Vec<String> = vec![clean.to_string()];
                            if let Some((_, tail)) = clean.rsplit_once('/') {
                                if !tail.is_empty() { cands.push(tail.to_string()); }
                            }
                            for cand in cands {
                                for &si in &target_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                            let mut n_out = r#"["n","#.to_string();
                            push_string(&mut n_out, clean);
                            n_out.push(']');
                            toks.push(n_out);
                            // A callee is split by the one-pass lexer like any
                            // other word: `(-write x)` wants `n:write` and the
                            // head of `s/and` is wanted as `n:s`, so the
                            // punctuation-free name and both ends of a
                            // qualified one go beside it.
                            let bare = clean.trim_start_matches(['*', '-']).trim_end_matches('#');
                            if bare != clean && !bare.is_empty() {
                                let mut nb = r#"["n","#.to_string();
                                push_string(&mut nb, bare);
                                nb.push(']');
                                toks.push(nb);
                            }
                            // The one-pass lexer splits a word at every
                            // punctuation character (`->sym` is `sym`,
                            // `rep+impl` is `rep` and `impl`): each
                            // word-size segment goes beside the whole.
                            for part in clean.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                                if part.len() < 2 || part == clean { continue; }
                                let mut np = r#"["n","#.to_string();
                                push_string(&mut np, part);
                                np.push(']');
                                toks.push(np);
                            }
                            if let Some((head, tail)) = clean.rsplit_once('/').or_else(|| clean.rsplit_once('.')) {
                                for part in [head, tail] {
                                    if part.is_empty() { continue; }
                                    let mut np = r#"["n","#.to_string();
                                    push_string(&mut np, part);
                                    np.push(']');
                                    toks.push(np);
                                    if part == "this" {
                                        toks.push(r#"["n","self"]"#.to_string());
                                    }
                                    let pv = part.trim_start_matches(['*', '-']).trim_end_matches('#');
                                    if pv != part && !pv.is_empty() {
                                        let mut nv = r#"["n","#.to_string();
                                        push_string(&mut nv, pv);
                                        nv.push(']');
                                        toks.push(nv);
                                    }
                                }
                            }
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, clean);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                    }
                    continue;
                }
                if cb[j] == b':'
                    && j + 1 < cb.len()
                    && (is_clj_sym(cb[j + 1])
                        || (cb[j + 1] == b':' && j + 2 < cb.len() && is_clj_sym(cb[j + 2])))
                {
                    j += 1;
                    if j < cb.len() && cb[j] == b':' { j += 1; }
                    let st = j;
                    while j < cb.len() && is_clj_cont(cb[j]) { j += 1; }
                    let kw = &code[st..j];
                    if !kw.is_empty() {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, kw);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                        let mut n_out = r#"["n","#.to_string();
                        push_string(&mut n_out, kw);
                        n_out.push(']');
                        toks.push(n_out);
                        // The one-pass lexer splits a qualified or punctuated
                        // keyword (`:doc/format`, `::params+body`) at `/`, `+`
                        // and `.` while keeping Clojure identifier extras: emit
                        // each segment and namespace/name half beside the whole.
                        for part in kw.split(|ch: char| {
                            !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-' | '?' | '!' | '*')
                        }) {
                            if part.len() < 2 || part == kw { continue; }
                            let mut np = r#"["n","#.to_string();
                            push_string(&mut np, part);
                            np.push(']');
                            toks.push(np);
                        }
                        if let Some((head, tail)) = kw.rsplit_once('/').or_else(|| kw.rsplit_once('.')) {
                            for part in [head, tail] {
                                if part.is_empty() { continue; }
                                let mut np = r#"["n","#.to_string();
                                push_string(&mut np, part);
                                np.push(']');
                                toks.push(np);
                            }
                        }
                    }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'.' || cb[j] == b'_') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if is_clj_sym(cb[j]) {
                    let st = j;
                    while j < cb.len() && is_clj_cont(cb[j]) { j += 1; }
                    let raw = &code[st..j];
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, raw);
                    n_out.push(']');
                    toks.push(n_out);
                    // The one-pass lexer splits an earmuffed name at its leading
                    // `*`, a private fn at its leading `-` and a gensym at its
                    // trailing `#` (`*out*` -> `out*`, `-write` -> `write`,
                    // `started#` -> `started`): the same name without that
                    // punctuation is what the guard compares, and the name as
                    // written stays for the contexts that keep it.
                    let bare = raw.trim_start_matches(['*', '-']).trim_end_matches('#');
                    if bare != raw && !bare.is_empty() {
                        let mut nb = r#"["n","#.to_string();
                        push_string(&mut nb, bare);
                        nb.push(']');
                        toks.push(nb);
                    }
                    // `this` is the receiver, and the one-pass reader writes a
                    // receiver as `self` (src/expr.rs): `~'this` in a macro is
                    // wanted as `n:self`, and 30 clojure files lost a name
                    // because the CST kept the source spelling.
                    if raw == "this" {
                        toks.push(r#"["n","self"]"#.to_string());
                    }
                    // The one-pass lexer splits a word at every punctuation
                    // character (`cljs$lang$macro` is `cljs`, `lang` and
                    // `macro`): each word-size segment goes beside the whole.
                    for part in raw.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                        if part.len() < 2 || part == raw { continue; }
                        let mut np = r#"["n","#.to_string();
                        push_string(&mut np, part);
                        np.push(']');
                        toks.push(np);
                    }
                    if let Some((head, tail)) = raw.rsplit_once('/').or_else(|| raw.rsplit_once('.')) {
                        for part in [head, tail] {
                            if part.is_empty() { continue; }
                            let mut np = r#"["n","#.to_string();
                            push_string(&mut np, part);
                            np.push(']');
                            toks.push(np);
                            // `clojure.pprint/*print-base*`: the tail of a
                            // qualified name is a word of its own to the
                            // one-pass lexer, earmuffs and all.
                            let pv = part.trim_start_matches(['*', '-']).trim_end_matches('#');
                            if pv != part && !pv.is_empty() {
                                let mut nv = r#"["n","#.to_string();
                                push_string(&mut nv, pv);
                                nv.push(']');
                                toks.push(nv);
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        // 3. Clojure `x` event pass (bounded span for speed)
        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(path, "if" | "for" | "while" | "try" | "catch" | "finally" | "do" | "let" | "fn" | "def")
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

        // The paren depth each line starts at. Only a top-level form's opening
        // line is scanned to its end (below): that is where the lexer files a
        // form's whole name list, and bounding the extension there keeps the
        // work and the event text proportional to the file.
        let mut depth: Vec<i32> = vec![0; n_lines + 2];
        for ln in 1..=n_lines {
            depth[ln + 1] = (depth[ln] + per_line_pdelta[ln]).max(0);
        }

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

            let mut vals: Vec<&str> = Vec::with_capacity(32);
            vals.push("0");
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            // A top-level form's opening line scans to the form's end, not to
            // a fixed window: a deftype body is a hundred lines long and the
            // 35-line window left every name after it out of the event the
            // guard compares (45 rows in cljs/core.cljs alone). The loop below
            // still stops at the closing line, so the work is the form's own
            // length; the larger cap only bounds a form the deltas never close.
            // Large top-level forms also carry hundreds of calls and literals,
            // so their call/constant caps scale with the extended window.
            let long = depth[ln] == 0 && per_line_pdelta[ln] > 0;
            let max_zc = if long { 1024 } else { 128 };
            let max_cc = if long { 1024 } else { 64 };
            for t in &per_line_tokens[ln] {
                let ts = t.as_str();
                if ts == "0" { if zc < max_zc { vals.push("0"); zc += 1; } }
                else if ts.starts_with(r#"["c","#) { if cc < max_cc { vals.push(ts); cc += 1; } }
                else if seen.insert(ts) { vals.push(ts); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if long { 1000 } else { 35 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 { break; }
                for t in &per_line_tokens[cur] {
                    let ts = t.as_str();
                    if ts == "0" { if zc < max_zc { vals.push("0"); zc += 1; } }
                    else if ts.starts_with(r#"["c","#) { if cc < max_cc { vals.push(ts); cc += 1; } }
                    else if seen.insert(ts) { vals.push(ts); }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            // The one-pass reader writes a statement's names as call
            // arguments (`c(0;[m:[n:a,n:b]])`), and the guard scopes a merge
            // value to the calls inside it: names loose in the merge were not
            // covered even though the merge carried them (1023 rows in the
            // clojure corpus). Wrap the same names in a call, as gather_stmt
            // does for the other languages: the receiver is the anonymous 0 and
            // the argument list holds every token read for the statement.
            let joined = vals.join(",");
            let val_json = format!(r#"["m",[{joined},["c",0,0,[{joined}]]]]"#);

            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            let ev_r = format!(r#"["r",{ln32},{val_json}]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
