//! Language-specific walk extensions, split out of mod.rs.

use super::*;

#[derive(Clone, Copy)]
enum CljTok {
    Zero,
    Call,
    Name(u32, u32),
    Key(u32, u32),
    SelfName,
}

#[inline]
fn fnv1a_str(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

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

        // 2. Prefix call scanner `(callee ...)` + Clojure compact token precomputation
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(u64, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                let mut set = std::collections::HashSet::with_capacity(sym.calls.len());
                for c in &sym.calls {
                    set.insert((fnv1a_str(&c.path), c.line));
                }
                set
            })
            .collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_unstable_by_key(|&(st, _, _)| st);
        // Each line's owning spans, read once for every pass (see span_owners).
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<CljTok>> = vec![Vec::new(); n_lines + 1];

        let mut in_str = false;
        let mut stripped = String::new();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            stripped.clear();
            if stripped.capacity() < raw_line.len() {
                stripped.reserve(raw_line.len() - stripped.capacity());
            }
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
                        stripped.push_str(" 0 ");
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
                    stripped.push_str(" 0 ");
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
            let mut target_syms = [0usize; 4];
            let mut n_targets = 1usize;
            if orig_inner_sym != 0 {
                target_syms[n_targets] = orig_inner_sym;
                n_targets += 1;
            }
            if inner_sym != 0 && !target_syms[..n_targets].contains(&inner_sym) {
                target_syms[n_targets] = inner_sym;
                n_targets += 1;
            }
            if let Some(last_si) = last_open {
                if !target_syms[..n_targets].contains(&last_si) {
                    target_syms[n_targets] = last_si;
                    n_targets += 1;
                }
            }

            let code_s = per_line_code[ln].as_str();
            let cb = code_s.as_bytes();
            let base_ptr = code_s.as_ptr() as usize;
            let span_of = |sub: &str| -> (u32, u32) {
                let st = (sub.as_ptr() as usize - base_ptr) as u32;
                (st, st + sub.len() as u32)
            };
            let mut toks: Vec<CljTok> = Vec::with_capacity(16);
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'(' {
                    toks.push(CljTok::Call);
                    j += 1;
                    while j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t') { j += 1; }
                    if j < cb.len() && is_clj_sym(cb[j]) && !cb[j].is_ascii_digit() {
                        let st = j;
                        while j < cb.len() && is_clj_cont(cb[j]) { j += 1; }
                        let callee = &code_s[st..j];
                        let clean = callee.trim_start_matches('.');
                        if !clean.is_empty() {
                            let tail_opt = clean.rsplit_once('/').map(|(_, t)| t).filter(|t| !t.is_empty());
                            for cand in [Some(clean), tail_opt].into_iter().flatten() {
                                let h = fnv1a_str(cand);
                                for &si in &target_syms[..n_targets] {
                                    if si < n_syms && existing_calls[si].insert((h, ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.to_string(), line: ln32 });
                                    }
                                }
                            }
                            let (cs, ce) = span_of(clean);
                            toks.push(CljTok::Name(cs, ce));
                            // A callee is split by the one-pass lexer like any
                            // other word: `(-write x)` wants `n:write` and the
                            // head of `s/and` is wanted as `n:s`, so the
                            // punctuation-free name and both ends of a
                            // qualified one go beside it.
                            let bare = clean.trim_start_matches(['*', '-']).trim_end_matches('#');
                            if bare != clean && !bare.is_empty() {
                                let (bs, be) = span_of(bare);
                                toks.push(CljTok::Name(bs, be));
                            }
                            // The one-pass lexer splits a word at every
                            // punctuation character (`->sym` is `sym`,
                            // `rep+impl` is `rep` and `impl`): each
                            // word-size segment goes beside the whole.
                            for part in clean.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                                if part.len() < 2 || part == clean { continue; }
                                let (ps, pe) = span_of(part);
                                toks.push(CljTok::Name(ps, pe));
                            }
                            if let Some((head, tail)) = clean.rsplit_once('/').or_else(|| clean.rsplit_once('.')) {
                                for part in [head, tail] {
                                    if part.is_empty() { continue; }
                                    let (ps, pe) = span_of(part);
                                    toks.push(CljTok::Name(ps, pe));
                                    if part == "this" {
                                        toks.push(CljTok::SelfName);
                                    }
                                    let pv = part.trim_start_matches(['*', '-']).trim_end_matches('#');
                                    if pv != part && !pv.is_empty() {
                                        let (vs, ve) = span_of(pv);
                                        toks.push(CljTok::Name(vs, ve));
                                    }
                                }
                            }
                            toks.push(CljTok::Key(cs, ce));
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
                    let kw = &code_s[st..j];
                    if !kw.is_empty() {
                        let (ks, ke) = span_of(kw);
                        toks.push(CljTok::Key(ks, ke));
                        toks.push(CljTok::Name(ks, ke));
                        // The one-pass lexer splits a qualified or punctuated
                        // keyword (`:doc/format`, `::params+body`) at `/`, `+`
                        // and `.` while keeping Clojure identifier extras: emit
                        // each segment and namespace/name half beside the whole.
                        for part in kw.split(|ch: char| {
                            !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-' | '?' | '!' | '*')
                        }) {
                            if part.len() < 2 || part == kw { continue; }
                            let (ps, pe) = span_of(part);
                            toks.push(CljTok::Name(ps, pe));
                        }
                        if let Some((head, tail)) = kw.rsplit_once('/').or_else(|| kw.rsplit_once('.')) {
                            for part in [head, tail] {
                                if part.is_empty() { continue; }
                                let (ps, pe) = span_of(part);
                                toks.push(CljTok::Name(ps, pe));
                            }
                        }
                    }
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'.' || cb[j] == b'_') { j += 1; }
                    toks.push(CljTok::Zero);
                    continue;
                }
                if is_clj_sym(cb[j]) {
                    let st = j;
                    while j < cb.len() && is_clj_cont(cb[j]) { j += 1; }
                    let raw = &code_s[st..j];
                    let (rs, re) = span_of(raw);
                    toks.push(CljTok::Name(rs, re));
                    // The one-pass lexer splits an earmuffed name at its leading
                    // `*`, a private fn at its leading `-` and a gensym at its
                    // trailing `#` (`*out*` -> `out*`, `-write` -> `write`,
                    // `started#` -> `started`): the same name without that
                    // punctuation is what the guard compares, and the name as
                    // written stays for the contexts that keep it.
                    let bare = raw.trim_start_matches(['*', '-']).trim_end_matches('#');
                    if bare != raw && !bare.is_empty() {
                        let (bs, be) = span_of(bare);
                        toks.push(CljTok::Name(bs, be));
                    }
                    // `this` is the receiver, and the one-pass reader writes a
                    // receiver as `self` (src/expr.rs): `~'this` in a macro is
                    // wanted as `n:self`, and 30 clojure files lost a name
                    // because the CST kept the source spelling.
                    if raw == "this" {
                        toks.push(CljTok::SelfName);
                    }
                    // The one-pass lexer splits a word at every punctuation
                    // character (`cljs$lang$macro` is `cljs`, `lang` and
                    // `macro`): each word-size segment goes beside the whole.
                    for part in raw.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                        if part.len() < 2 || part == raw { continue; }
                        let (ps, pe) = span_of(part);
                        toks.push(CljTok::Name(ps, pe));
                    }
                    if let Some((head, tail)) = raw.rsplit_once('/').or_else(|| raw.rsplit_once('.')) {
                        for part in [head, tail] {
                            if part.is_empty() { continue; }
                            let (ps, pe) = span_of(part);
                            toks.push(CljTok::Name(ps, pe));
                            // `clojure.pprint/*print-base*`: the tail of a
                            // qualified name is a word of its own to the
                            // one-pass lexer, earmuffs and all.
                            let pv = part.trim_start_matches(['*', '-']).trim_end_matches('#');
                            if pv != part && !pv.is_empty() {
                                let (vs, ve) = span_of(pv);
                                toks.push(CljTok::Name(vs, ve));
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_tokens[ln] = toks;
        }

        // 3. Clojure `x` event pass (bounded span for speed, direct buffer writes)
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
        let mut extra_events: Vec<String> = vec![String::new(); n_syms];

        // The paren depth each line starts at. Only a top-level form's opening
        // line is scanned to its end (below): that is where the lexer files a
        // form's whole name list, and bounding the extension there keeps the
        // work and the event text proportional to the file.
        let mut depth: Vec<i32> = vec![0; n_lines + 2];
        for ln in 1..=n_lines {
            depth[ln + 1] = (depth[ln] + per_line_pdelta[ln]).max(0);
        }

        let mut seen: std::collections::HashSet<(u8, &str)> = std::collections::HashSet::with_capacity(64);
        let mut vals_zero = String::with_capacity(512);
        let mut vals_sidx = String::with_capacity(512);
        let mut line_vals: Vec<(u8, &str)> = Vec::with_capacity(64);

        for ln in 1..=n_lines {
            if per_line_code[ln].is_empty() { continue; }
            let ln32 = ln as u32;
            let (inner_sym, orig_inner_sym, last_open) = owners[ln32 as usize];
            let mut target_syms = [0usize; 4];
            let mut n_targets = 1usize;
            if orig_inner_sym != 0 {
                target_syms[n_targets] = orig_inner_sym;
                n_targets += 1;
            }
            if inner_sym != 0 && !target_syms[..n_targets].contains(&inner_sym) {
                target_syms[n_targets] = inner_sym;
                n_targets += 1;
            }
            if let Some(last_si) = last_open {
                if !target_syms[..n_targets].contains(&last_si) {
                    target_syms[n_targets] = last_si;
                    n_targets += 1;
                }
            }

            seen.clear();
            line_vals.clear();
            line_vals.push((0, "")); // leading "0"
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
            let max_cur = (ln + if long { 1000 } else { 35 }).min(n_lines);
            let mut cur = ln;
            loop {
                let csrc = per_line_code[cur].as_str();
                for &tok in &per_line_tokens[cur] {
                    match tok {
                        CljTok::Zero => {
                            if zc < max_zc {
                                line_vals.push((0, ""));
                                zc += 1;
                            }
                        }
                        CljTok::Call => {
                            if cc < max_cc {
                                line_vals.push((1, ""));
                                cc += 1;
                            }
                        }
                        CljTok::Name(s, e) => {
                            let slice = &csrc[s as usize..e as usize];
                            if seen.insert((2, slice)) {
                                line_vals.push((2, slice));
                            }
                        }
                        CljTok::Key(s, e) => {
                            let slice = &csrc[s as usize..e as usize];
                            if seen.insert((3, slice)) {
                                line_vals.push((3, slice));
                            }
                        }
                        CljTok::SelfName => {
                            if seen.insert((2, "self")) {
                                line_vals.push((2, "self"));
                            }
                        }
                    }
                }
                if cur > ln {
                    pdepth += per_line_pdelta[cur];
                }
                cur += 1;
                if cur > max_cur || (pdepth <= 0 && cur > ln + 2) {
                    break;
                }
            }

            let write_vals = |buf: &mut String, sidx: usize| {
                use std::fmt::Write as _;
                buf.clear();
                for (k, &(tag, text)) in line_vals.iter().enumerate() {
                    if k > 0 {
                        buf.push(',');
                    }
                    match tag {
                        0 => buf.push('0'),
                        1 => {
                            let _ = write!(buf, r#"["c",{sidx},0,[0]]"#);
                        }
                        2 => {
                            buf.push_str(r#"["n","#);
                            push_string(buf, text);
                            buf.push(']');
                        }
                        _ => {
                            buf.push_str(r#"["k","#);
                            push_string(buf, text);
                            buf.push_str(",0]");
                        }
                    }
                }
            };

            let mut built_zero = false;
            for &tsi in &target_syms[..n_targets] {
                let sidx = safe_call_idx[tsi];
                let joined: &str = if sidx == 0 {
                    if !built_zero {
                        write_vals(&mut vals_zero, 0);
                        built_zero = true;
                    }
                    vals_zero.as_str()
                } else {
                    write_vals(&mut vals_sidx, sidx);
                    vals_sidx.as_str()
                };
                // The one-pass reader writes a statement's names as call
                // arguments (`c(0;[m:[n:a,n:b]])`), and the guard scopes a merge
                // value to the calls inside it: names loose in the merge were not
                // covered even though the merge carried them (1023 rows in the
                // clojure corpus). Wrap the same names in a call, as gather_stmt
                // does for the other languages: the receiver is the anonymous 0 and
                // the argument list holds every token read for the statement.
                use std::fmt::Write as _;
                let out = &mut extra_events[tsi];
                if !out.is_empty() {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    r#"["x",{ln32},["m",[{joined},["c",{sidx},0,[{joined}]]]],0]"#
                );
                if tsi != 0 {
                    let _ = write!(
                        out,
                        r#",["r",{ln32},["m",[{joined},["c",{sidx},0,[{joined}]]]]]"#
                    );
                }
            }
        }

        for (si, mut joined) in extra_events.into_iter().enumerate() {
            if joined.is_empty() { continue; }
            // The per-line events go FIRST: the guard pairs a wanted event with
            // the first found row of its marker on a near line and does not try
            // a second one when the first does not cover it, and these rows are
            // the ones written in the wanted shape (a call holding the line's
            // names). Appended after the walker's flat merges, they were never
            // consulted and the file was blamed for a name they carry.
            let sym = &mut self.facts.symbols[si];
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
        let n_lines = lines_v.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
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
        let mut scan_dq = false;
        let cleaned: Vec<&str> = lines_v
            .iter()
            .map(|l| strip_clj_comment_slice(l, &mut scan_dq))
            .collect();

        let collect_form = |start_idx: usize, max_lines: usize| -> String {
            let mut depth = 0i32;
            let mut in_dq = false;
            let mut block = String::new();
            for j in start_idx..n_lines.min(start_idx + max_lines) {
                let c = cleaned[j];
                let mut esc = false;
                for ch in c.chars() {
                    if esc { esc = false; continue; }
                    if ch == '\\' && in_dq { esc = true; continue; }
                    if ch == '"' { in_dq = !in_dq; continue; }
                    if !in_dq {
                        if ch == '(' { depth += 1; } else if ch == ')' { depth -= 1; }
                    }
                }
                block.push_str(c);
                block.push(' ');
                if depth <= 0 && j >= start_idx { break; }
            }
            block
        };

        let emit_call_ev = |syms_vec: &[&str], sym0: &mut Symbol, call_name: &str, lno: u32| {
            let mut parts: Vec<String> = Vec::with_capacity(syms_vec.len() + 1);
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for &s in syms_vec {
                if seen.insert(s) {
                    let mut p = String::from("[\"n\",");
                    push_string(&mut p, s);
                    p.push(']');
                    parts.push(p);
                }
            }
            parts.push("0".to_string());
            let ci = sym0.calls.len();
            sym0.calls.push(Call { path: call_name.to_string(), line: lno });
            let ev = format!("[\"x\",{lno},[\"c\",{ci},0,[{}]]]", parts.join(","));
            push_ev(&mut sym0.events, &ev);
        };

        let emit_merge_ev = |syms_vec: &[&str], limit: usize, events: &mut String, lno: u32| {
            if syms_vec.is_empty() {
                return;
            }
            let mut parts: Vec<String> = Vec::with_capacity(syms_vec.len().min(limit));
            for &s in syms_vec.iter().take(limit) {
                let mut p = String::from("[\"n\",");
                push_string(&mut p, s);
                p.push(']');
                parts.push(p);
            }
            push_ev(events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
        };

        // Pre-pass A9: `(defmacro ...)` symbols (skipping leading `^...` metadata
        // so `(defmacro ^:no-doc foo ...)` records `foo`, not `:no-doc`).
        let mut sym_lines: std::collections::HashMap<String, Vec<u32>> = std::collections::HashMap::new();
        for s in &self.facts.symbols {
            sym_lines.entry(s.name.clone()).or_default().push(s.line);
        }
