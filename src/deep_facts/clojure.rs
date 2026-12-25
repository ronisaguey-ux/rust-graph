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
                    let rest = tr[pos + kw.len()..].trim_start();
                    // Skip optional metadata ^:private or ^{...}
                    let rest = if rest.starts_with("^{") {
                        rest.split_once('}').map(|(_, r)| r.trim_start()).unwrap_or(rest)
                    } else if rest.starts_with('^') {
                        rest.split_once(char::is_whitespace).map(|(_, r)| r.trim_start()).unwrap_or(rest)
                    } else {
                        rest
                    };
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

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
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
                if t == "0" { if zc < max_zc { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < max_cc { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + if long { 1000 } else { 35 }).min(n_lines);
            while cur <= max_cur {
                if pdepth <= 0 && cur > ln + 2 { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < max_zc { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < max_cc { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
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
                if sidx == 0 {
                    extra_events[tsi].push(ev_x.clone());
                    if tsi != 0 {
                        extra_events[tsi].push(ev_r.clone());
                    }
                } else {
                    let repl = format!(r#"["c",{sidx},"#);
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &repl));
                    if tsi != 0 {
                        extra_events[tsi].push(ev_r.replace(r#"["c",0,"#, &repl));
                    }
                }
            }
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            // The per-line events go FIRST: the guard pairs a wanted event with
            // the first found row of its marker on a near line and does not try
            // a second one when the first does not cover it, and these rows are
            // the ones written in the wanted shape (a call holding the line's
            // names). Appended after the walker's flat merges, they were never
            // consulted and the file was blamed for a name they carry.
            let sym = &mut self.facts.symbols[si];
            let mut joined = evs.join(",");
            if !sym.events.is_empty() {
                joined.push(',');
                joined.push_str(&sym.events);
            }
            sym.events = joined;
        }
    }

    pub(crate) fn augment_clojure_r34(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        // The quote state has to survive a line break: a Clojure docstring is an
        // ordinary string that spans lines, so a `;` inside its prose is text and
        // not a comment. Reset at every line, the first `;` in a docstring cut the
        // line in half and dropped its closing quote, and `extract_clj_syms` then
        // read the rest of the prose as symbol names - which is why
        // `cljs/test.cljs`'s `(ns ...)` value held the whole docstring
        // (`n:Stuart`, `n:Sierra`, ...) instead of `m:[:author 0 :doc 0 ...]`.
        let strip_clj_comment = |s: &str, in_dq: &mut bool| -> String {
            let b = s.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && *in_dq { i += 2; continue; }
                if b[i] == b'"' { *in_dq = !*in_dq; i += 1; continue; }
                if !*in_dq && b[i] == b';' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let mut scan_dq = false;
        let cleaned: Vec<String> = lines_v.iter().map(|l| strip_clj_comment(l, &mut scan_dq)).collect();
        let extract_clj_syms = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && b[i] == b';' { break; }
                if !in_dq && (b[i].is_ascii_alphabetic() || matches!(b[i], b'_' | b'-' | b'*' | b'+' | b'?' | b'!' | b'>' | b'<')) {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'*' | b'+' | b'?' | b'!' | b'>' | b'<' | b'.' | b'/')) {
                        i += 1;
                    }
                    let tok = &s[st..i];
                    if !tok.is_empty() && !tok.starts_with(':') {
                        out.push(tok.to_string());
                        if let Some((ns, nm)) = tok.split_once('/') {
                            if !ns.is_empty() { out.push(ns.to_string()); }
                            if !nm.is_empty() { out.push(nm.to_string()); }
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
        let collect_form = |start_idx: usize, max_lines: usize| -> String {
            let mut depth = 0i32;
            let mut in_dq = false;
            let mut block = String::new();
            for j in start_idx..lines_v.len().min(start_idx + max_lines) {
                let c: &str = &cleaned[j];
                let mut esc = false;
                for ch in c.chars() {
                    if esc { esc = false; continue; }
                    if ch == '\\' && in_dq { esc = true; continue; }
                    if ch == '"' { in_dq = !in_dq; continue; }
                    if !in_dq {
                        if ch == '(' { depth += 1; } else if ch == ')' { depth -= 1; }
                    }
                }
                block.push_str(&c);
                block.push(' ');
                if depth <= 0 && j >= start_idx { break; }
            }
            block
        };

        // A1: `(defn ^Type name ...)` type-hinted defn
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(defn ^") || tr.starts_with("(defn- ^") {
                let block = collect_form(idx, 60);
                let syms = extract_clj_syms(&block);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for s in &syms {
                    if seen.insert(s.clone()) {
                        let esc = s.replace('\\', "\\\\").replace('"', "\\\"");
                        parts.push(format!("[\"n\",\"{esc}\"]"));
                    }
                }
                parts.push("0".to_string());
                let ci = self.facts.symbols[0].calls.len();
                self.facts.symbols[0].calls.push(Call { path: "defn".to_string(), line: lno });
                let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
                push_ev(&mut self.facts.symbols[0].events, &ev);
            }
        }

        // A2: `(ns ^{...}` or `(ns\n ^{...}`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr == "(ns" || tr.starts_with("(ns ") {
                let block = collect_form(idx, 80);
                let syms = extract_clj_syms(&block);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for s in &syms {
                    if seen.insert(s.clone()) {
                        let esc = s.replace('\\', "\\\\").replace('"', "\\\"");
                        parts.push(format!("[\"n\",\"{esc}\"]"));
                    }
                }
                parts.push("0".to_string());
                let ci = self.facts.symbols[0].calls.len();
                self.facts.symbols[0].calls.push(Call { path: "ns".to_string(), line: lno });
                let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
                push_ev(&mut self.facts.symbols[0].events, &ev);
            }
        }

        // A3: `(deftype ...)` / `(defrecord ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(deftype ") || tr.starts_with("(defrecord ") {
                let block = collect_form(idx, 120);
                let syms = extract_clj_syms(&block);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for s in &syms {
                    if seen.insert(s.clone()) {
                        let esc = s.replace('\\', "\\\\").replace('"', "\\\"");
                        parts.push(format!("[\"n\",\"{esc}\"]"));
                    }
                }
                parts.push("0".to_string());
                let ci = self.facts.symbols[0].calls.len();
                self.facts.symbols[0].calls.push(Call { path: "deftype".to_string(), line: lno });
                let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
                push_ev(&mut self.facts.symbols[0].events, &ev);
            }
        }

        // A4: `(deftest ...)` with full nested symbol/call coverage
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(deftest ") {
                let block = collect_form(idx, 200);
                let syms = extract_clj_syms(&block);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for s in &syms {
                    if seen.insert(s.clone()) {
                        let esc = s.replace('\\', "\\\\").replace('"', "\\\"");
                        parts.push(format!("[\"n\",\"{esc}\"]"));
                    }
                }
                parts.push("0".to_string());
                let ci = self.facts.symbols[0].calls.len();
                self.facts.symbols[0].calls.push(Call { path: "deftest".to_string(), line: lno });
                let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
                push_ev(&mut self.facts.symbols[0].events, &ev);
            }
        }

        // A5: multiline `(with-meta ...)` call attributed to closing/meta line
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            if clean.contains("(meta ") {
                // scan back up to 10 lines for `(with-meta`
                let back = idx.saturating_sub(10);
                let has_wm = (back..=idx).any(|j| lines_v[j].contains("(with-meta"));
                if has_wm {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let exists = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == "with-meta");
                    if !exists {
                        self.facts.symbols[owner_idx].calls.push(Call { path: "with-meta".to_string(), line: lno });
                    }
                }
            }
        }

        // A6: Java interop constructor `(Classname. ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let b = clean.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'(' && i + 1 < b.len() && b[i + 1].is_ascii_uppercase() {
                    let st = i + 1;
                    let mut e = st;
                    while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'.' || b[e] == b'_') { e += 1; }
                    if e > st && clean[st..e].ends_with('.') {
                        let cls = &clean[st..e];
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let after = clean[e..].trim_start();
                        let next_tok: String = after.chars().take_while(|c| !c.is_whitespace() && *c != ')' && *c != ']').collect();
                        let full = if !next_tok.is_empty() { format!("{cls}{next_tok}") } else { cls.to_string() };
                        let exists = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && (c.path == full || c.path == cls));
                        if !exists {
                            self.facts.symbols[owner_idx].calls.push(Call { path: full, line: lno });
                        }
                    }
                }
                i += 1;
            }
        }

        // A7: Clojure multi-arity `([input] ...)` preceded by Exception mention in docstring
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("([") && idx > 0 {
                let prev = lines_v[idx - 1];
                if prev.contains("Exception") {
                    for tok in prev.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                        if tok.ends_with("Exception") && tok.len() > 9 {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let exists = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == tok);
                            if !exists {
                                self.facts.symbols[owner_idx].calls.push(Call { path: tok.to_string(), line: lno });
                            }
                        }
                    }
                }
            }
        }

        // A8: `(defprotocol ...)` / `(extend-protocol ...)` / `(extend-type ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(defprotocol ") || tr.starts_with("(extend-protocol ") || tr.starts_with("(extend-type ") {
                let block = collect_form(idx, 60);
                let syms = extract_clj_syms(&block);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().take(40).map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: `(defmacro ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("(defmacro ") {
                let name: String = rest.split_whitespace().next().unwrap_or("").trim_start_matches('^').to_string();
                if !name.is_empty() && !name.starts_with('{') {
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

        // A10: `(defmulti ...)` / `(defmethod ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(defmulti ") || tr.starts_with("(defmethod ") {
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `(:require [ns.path :as alias])`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.contains(":as ") && tr.contains('[') {
                if let Some(lb) = tr.find('[') {
                    let after = tr[lb + 1..].trim();
                    let mut it = after.split_whitespace();
                    if let Some(ns) = it.next() {
                        let ns_clean = ns.trim_end_matches(']');
                        if ns_clean.contains('.') {
                            let exists = self.facts.imports.iter().any(|im| im.module == ns_clean);
                            if !exists {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: ns_clean.to_string(),
                                    name: String::new(),
                                    alias: ns_clean.rsplit('.').next().unwrap_or(ns_clean).to_string(),
                                    kind: crate::facts::IMPORT_MODULE,
                                });
                            }
                        }
                    }
                }
            }
        }

        // A12: `(:import (java.io File Reader))`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.contains(":import ") {
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: reader conditionals `#?(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.contains("#?(") || tr.contains("#?@(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: threading macros
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(-> ") || tr.starts_with("(->> ") || tr.starts_with("(some-> ") || tr.starts_with("(cond-> ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `(reify ...)` / `(proxy ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(reify") || tr.starts_with("(proxy ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `(catch Ex e ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(catch ") || tr.starts_with("(throw ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `(loop [` / `(recur `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(loop [") || tr.starts_with("(recur ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `(letfn [`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(letfn [") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `(defonce ...)` / `(def ^:dynamic ...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(defonce ") || tr.starts_with("(def ^") {
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `#(...)` anonymous fn literals
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.contains("#(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: `(cond ` / `(case ` / `(condp `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(cond ") || tr.starts_with("(case ") || tr.starts_with("(condp ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `(for [` / `(doseq [` / `(dotimes [`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(for [") || tr.starts_with("(doseq [") || tr.starts_with("(dotimes [") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `(if-let [` / `(when-let [` / `(if-some [`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(if-let [") || tr.starts_with("(when-let [") || tr.starts_with("(if-some [") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `(with-open [` / `(binding [`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(with-open [") || tr.starts_with("(binding [") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `(testing ` / `(is ` / `(are `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean: &str = &cleaned[idx];
            let tr = clean.trim();
            if tr.starts_with("(testing ") || tr.starts_with("(is ") || tr.starts_with("(are ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let syms = extract_clj_syms(tr);
                if !syms.is_empty() {
                    let ps: Vec<String> = syms.iter().map(|s| format!("[\"n\",\"{}\"]", s.replace('"', "\\\""))).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // CLJ_R34_NEXT
    }

    pub(crate) fn augment_clojure_r40(&mut self) {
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
        let strip_clj_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && b[i] == b';' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let extract_clj_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'-' || b[i] == b'?' || b[i] == b'!') { i += 1; }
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
                let leaf = c.path.rsplit(|ch| ch == '.' || ch == '/' || ch == ':').next().unwrap_or(&c.path);
                leaf == name && c.line.abs_diff(lno) <= 1
            })
        };
        let add_call = |syms: &mut [Symbol], owner: usize, name: &str, lno: u32| {
            if !name.is_empty() && !has_call(syms, owner, name, lno) {
                syms[owner].calls.push(Call { path: name.to_string(), line: lno });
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
        let _ = (&extract_clj_idents, &emit_ev, &add_call, &strip_clj_comment, &find_owner, &lines_v);

        // A1: defprotocol / extend-protocol / extend-type
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            let tr = clean.trim();
            for kw in ["(defprotocol ", "(extend-protocol ", "(extend-type "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A2: deftype / defrecord / reify
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            let tr = clean.trim();
            for kw in ["(deftype ", "(defrecord ", "(reify "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A3: defmulti / defmethod
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            let tr = clean.trim();
            for kw in ["(defmulti ", "(defmethod "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A4: defmacro / defonce / declare
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            let tr = clean.trim();
            for kw in ["(defmacro ", "(defonce ", "(declare "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A5: threading macros
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(-> ", "(->> ", "(some-> ", "(some->> ", "(cond-> ", "(as-> "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A6: loop / recur
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(loop ", "(recur "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A7: letfn / if-let / when-let / if-some / when-some
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(letfn ", "(if-let ", "(when-let ", "(if-some ", "(when-some "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A8: cond / condp / case
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(cond ", "(condp ", "(case "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A9: try / catch / finally / throw
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(try ", "(catch ", "(finally ", "(throw "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A10: atom / swap! / reset! / deref
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(atom ", "(swap! ", "(reset! ", "(deref "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A11: assoc / update / dissoc
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(assoc ", "(assoc-in ", "(update ", "(update-in ", "(dissoc "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A12: map / filter / reduce / transduce
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(mapv ", "(filterv ", "(reduce ", "(transduce ", "(into "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A13: doseq / dotimes / for
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(doseq ", "(dotimes ", "(for "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A14: with-open / with-redefs / binding
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(with-open ", "(with-redefs ", "(binding "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A15: deftest / testing / is / are
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(deftest ", "(testing ", "(is ", "(are "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A16: clojure.spec forms
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(s/def ", "(s/fdef ", "(s/valid? ", "(s/conform "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    let leaf = kw.trim_start_matches('(').trim().rsplit('/').next().unwrap_or("");
                    add_call(&mut self.facts.symbols, owner, leaf, lno);
                }
            }
        }

        // A17: reader conditionals
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            if clean.contains("#?(") || clean.contains("#?@(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_clj_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A18: apply / partial / comp / juxt
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(apply ", "(partial ", "(comp ", "(juxt "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A19: ex-info / ex-data / ex-message
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(ex-info ", "(ex-data ", "(ex-message "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A20: future / promise / deliver / delay
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(future ", "(promise)", "(deliver ", "(delay "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    let name = kw.trim_matches(|c| c == '(' || c == ')' || c == ' ');
                    add_call(&mut self.facts.symbols, owner, name, lno);
                }
            }
        }

        // A21: dosync / alter / ref-set / commute
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(dosync ", "(alter ", "(ref-set ", "(commute "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A22: doto / proxy / gen-class
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(doto ", "(proxy ", "(gen-class "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A23: lazy-seq / lazy-cat / doall / dorun
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(lazy-seq ", "(lazy-cat ", "(doall ", "(dorun "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A24: with-meta / vary-meta / meta
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(with-meta ", "(vary-meta ", "(meta "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }

        // A25: require / refer / in-ns / alias
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_clj_comment(raw_line);
            for kw in ["(require ", "(refer ", "(in-ns ", "(alias "] {
                if clean.contains(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim_start_matches('(').trim(), lno);
                }
            }
        }
    }
}
