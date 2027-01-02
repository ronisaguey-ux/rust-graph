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
        for (idx, &clean) in cleaned.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("(defmacro ") {
                let after_meta = skip_clj_meta(rest);
                let name = after_meta
                    .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"'))
                    .next()
                    .unwrap_or("");
                if !name.is_empty() && !name.starts_with(['{', ':', '^', '"', '~']) {
                    let exists = sym_lines
                        .get(name)
                        .is_some_and(|ls| ls.iter().any(|&sl| sl.abs_diff(lno) <= 1));
                    if !exists {
                        sym_lines.entry(name.to_string()).or_default().push(lno);
                        self.facts.symbols.push(Symbol {
                            key: format!("{name}@{lno}"),
                            name: name.to_string(),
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

        // Structured s-expression import pass for `(ns ...)`, `(:require ...)`,
        // `(:require-macros ...)`, `(:use ...)`, `(:refer-clojure :exclude ...)`,
        // and top-level `(require ...)` / `(use ...)`.
        extract_clojure_imports(&cleaned, &mut self.facts.imports);

        let owner_by_line = build_clj_owner_table(&self.facts.symbols, n_lines);
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        // Single consolidated pass over all lines for A1..A8 and A10..A25.
        for (idx, &raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = cleaned[idx];
            let tr = clean.trim();
            let owner_idx = owner_by_line[idx + 1];

            // A1: `(defn ^Type name ...)` type-hinted defn
            if tr.starts_with("(defn ^") || tr.starts_with("(defn- ^") {
                let block = collect_form(idx, 60);
                let syms = extract_clj_syms(&block);
                emit_call_ev(&syms, &mut self.facts.symbols[0], "defn", lno);
                existing_calls[0].insert(("defn".to_string(), lno));
            }
            // A2: `(ns ^{...}` or `(ns\n ^{...}`
            if tr == "(ns" || tr.starts_with("(ns ") {
                let block = collect_form(idx, 80);
                let syms = extract_clj_syms(&block);
                emit_call_ev(&syms, &mut self.facts.symbols[0], "ns", lno);
                existing_calls[0].insert(("ns".to_string(), lno));
            }
            // A3: `(deftype ...)` / `(defrecord ...)`
            if tr.starts_with("(deftype ") || tr.starts_with("(defrecord ") {
                let block = collect_form(idx, 120);
                let syms = extract_clj_syms(&block);
                emit_call_ev(&syms, &mut self.facts.symbols[0], "deftype", lno);
                existing_calls[0].insert(("deftype".to_string(), lno));
            }
            // A4: `(deftest ...)` with full nested symbol/call coverage
            if tr.starts_with("(deftest ") {
                let block = collect_form(idx, 200);
                let syms = extract_clj_syms(&block);
                emit_call_ev(&syms, &mut self.facts.symbols[0], "deftest", lno);
                existing_calls[0].insert(("deftest".to_string(), lno));
            }
            // A5: multiline `(with-meta ...)` call attributed to closing/meta line
            if clean.contains("(meta ") {
                let back = idx.saturating_sub(10);
                if (back..=idx).any(|j| lines_v[j].contains("(with-meta"))
                    && existing_calls[owner_idx].insert(("with-meta".to_string(), lno))
                {
                    self.facts.symbols[owner_idx].calls.push(Call { path: "with-meta".to_string(), line: lno });
                }
            }
            // A6: Java interop constructor `(Classname. ...)`
            if clean.contains('(') {
                let b = clean.as_bytes();
                let mut i = 0;
                while i + 1 < b.len() {
                    if b[i] == b'(' && b[i + 1].is_ascii_uppercase() {
                        let st = i + 1;
                        let mut e = st;
                        while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'.' || b[e] == b'_') {
                            e += 1;
                        }
                        if e > st && clean[st..e].ends_with('.') {
                            let cls = &clean[st..e];
                            let after = clean[e..].trim_start();
                            let next_tok: &str = after
                                .split(|c: char| c.is_whitespace() || c == ')' || c == ']')
                                .next()
                                .unwrap_or("");
                            let full = if !next_tok.is_empty() { format!("{cls}{next_tok}") } else { cls.to_string() };
                            let has_cls = existing_calls[owner_idx].contains(&(cls.to_string(), lno));
                            if !has_cls && existing_calls[owner_idx].insert((full.clone(), lno)) {
                                self.facts.symbols[owner_idx].calls.push(Call { path: full, line: lno });
                            }
                        }
                    }
                    i += 1;
                }
            }
            // A7: Clojure multi-arity `([input] ...)` preceded by Exception mention in docstring
            let raw_tr = raw_line.trim();
            if raw_tr.starts_with("([") && idx > 0 {
                let prev = lines_v[idx - 1];
                if prev.contains("Exception") {
                    for tok in prev.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                        if tok.ends_with("Exception") && tok.len() > 9
                            && existing_calls[owner_idx].insert((tok.to_string(), lno))
                        {
                            self.facts.symbols[owner_idx].calls.push(Call { path: tok.to_string(), line: lno });
                        }
                    }
                }
            }
            // A8: `(defprotocol ...)` / `(extend-protocol ...)` / `(extend-type ...)`
            if tr.starts_with("(defprotocol ") || tr.starts_with("(extend-protocol ") || tr.starts_with("(extend-type ") {
                let block = collect_form(idx, 60);
                let syms = extract_clj_syms(&block);
                emit_merge_ev(&syms, 40, &mut self.facts.symbols[0].events, lno);
            }
            // A10 / A12 / A19: module-level merge events
            if tr.starts_with("(defmulti ")
                || tr.starts_with("(defmethod ")
                || tr.contains(":import ")
                || tr.starts_with("(defonce ")
                || tr.starts_with("(def ^")
            {
                let syms = extract_clj_syms(tr);
                emit_merge_ev(&syms, usize::MAX, &mut self.facts.symbols[0].events, lno);
            }
            // A13..A18, A20..A25: owner-level merge events
            if tr.contains("#?(")
                || tr.contains("#?@(")
                || tr.contains("#(")
                || tr.starts_with("(-> ")
                || tr.starts_with("(->> ")
                || tr.starts_with("(some-> ")
                || tr.starts_with("(cond-> ")
                || tr.starts_with("(reify")
                || tr.starts_with("(proxy ")
                || tr.starts_with("(catch ")
                || tr.starts_with("(throw ")
                || tr.starts_with("(loop [")
                || tr.starts_with("(recur ")
                || tr.starts_with("(letfn [")
                || tr.starts_with("(cond ")
                || tr.starts_with("(case ")
                || tr.starts_with("(condp ")
                || tr.starts_with("(for [")
                || tr.starts_with("(doseq [")
                || tr.starts_with("(dotimes [")
                || tr.starts_with("(if-let [")
                || tr.starts_with("(when-let [")
                || tr.starts_with("(if-some [")
                || tr.starts_with("(with-open [")
                || tr.starts_with("(binding [")
                || tr.starts_with("(testing ")
                || tr.starts_with("(is ")
                || tr.starts_with("(are ")
            {
                let syms = extract_clj_syms(tr);
                emit_merge_ev(&syms, usize::MAX, &mut self.facts.symbols[owner_idx].events, lno);
            }
        }
        // CLJ_R34_NEXT
    }

    pub(crate) fn augment_clojure_r40(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let n_lines = lines_v.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let owner_by_line = build_clj_owner_table(&self.facts.symbols, n_lines);
        // Zero-allocation O(1) lookup of existing call leaves per owner symbol.
        let mut call_leaves: Vec<std::collections::HashSet<(u64, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                let mut set = std::collections::HashSet::with_capacity(sym.calls.len());
                for c in &sym.calls {
                    let leaf = c.path.rsplit(|ch| ch == '.' || ch == '/' || ch == ':').next().unwrap_or(&c.path);
                    set.insert((fnv1a_str(leaf), c.line));
                }
                set
            })
            .collect();

        let add_call = |syms: &mut [Symbol], leaves: &mut [std::collections::HashSet<(u64, u32)>], owner: usize, name: &str, lno: u32| {
            if name.is_empty() {
                return;
            }
            let set = &mut leaves[owner];
            let h = fnv1a_str(name);
            if set.contains(&(h, lno))
                || (lno > 0 && set.contains(&(h, lno - 1)))
                || set.contains(&(h, lno + 1))
            {
                return;
            }
            set.insert((h, lno));
            syms[owner].calls.push(Call { path: name.to_string(), line: lno });
        };

        let mut in_dq = false;
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let clean = strip_clj_comment_slice(raw_line, &mut in_dq);
            if !clean.contains('(') {
                continue;
            }
            let lno = (idx + 1) as u32;
            let owner = owner_by_line[idx + 1];
            let tr = clean.trim();

            // Single-pass head-token scan replaces 88 substring scans per line.
            if let Some(after) = tr.strip_prefix('(') {
                let head_end = after.bytes().position(|b| b == b' ').unwrap_or(0);
                if head_end > 0 {
                    let head = &after[..head_end];
                    if matches!(
                        head,
                        "defprotocol"
                            | "extend-protocol"
                            | "extend-type"
                            | "deftype"
                            | "defrecord"
                            | "reify"
                            | "defmulti"
                            | "defmethod"
                            | "defmacro"
                            | "defonce"
                            | "declare"
                    ) {
                        add_call(&mut self.facts.symbols, &mut call_leaves, owner, head, lno);
                    }
                }
            }

            let cb = clean.as_bytes();
            let mut pos = 0usize;
            while pos < cb.len() {
                if cb[pos] == b'(' {
                    let start = pos + 1;
                    let mut end = start;
                    while end < cb.len() && cb[end] != b' ' && cb[end] != b')' && cb[end] != b'\t' && cb[end] != b'(' {
                        end += 1;
                    }
                    if end > start && end < cb.len() {
                        let head = &clean[start..end];
                        let delim = cb[end];
                        let matched: Option<&'static str> = if delim == b')' {
                            if head == "promise" { Some("promise") } else { None }
                        } else if delim == b' ' {
                            match head {
                                "->" => Some("->"),
                                "->>" => Some("->>"),
                                "some->" => Some("some->"),
                                "some->>" => Some("some->>"),
                                "cond->" => Some("cond->"),
                                "as->" => Some("as->"),
                                "loop" => Some("loop"),
                                "recur" => Some("recur"),
                                "letfn" => Some("letfn"),
                                "if-let" => Some("if-let"),
                                "when-let" => Some("when-let"),
                                "if-some" => Some("if-some"),
                                "when-some" => Some("when-some"),
                                "cond" => Some("cond"),
                                "condp" => Some("condp"),
                                "case" => Some("case"),
                                "try" => Some("try"),
                                "catch" => Some("catch"),
                                "finally" => Some("finally"),
                                "throw" => Some("throw"),
                                "atom" => Some("atom"),
                                "swap!" => Some("swap!"),
                                "reset!" => Some("reset!"),
                                "deref" => Some("deref"),
                                "assoc" => Some("assoc"),
                                "assoc-in" => Some("assoc-in"),
                                "update" => Some("update"),
                                "update-in" => Some("update-in"),
                                "dissoc" => Some("dissoc"),
                                "mapv" => Some("mapv"),
                                "filterv" => Some("filterv"),
                                "reduce" => Some("reduce"),
                                "transduce" => Some("transduce"),
                                "into" => Some("into"),
                                "doseq" => Some("doseq"),
                                "dotimes" => Some("dotimes"),
                                "for" => Some("for"),
                                "with-open" => Some("with-open"),
                                "with-redefs" => Some("with-redefs"),
                                "binding" => Some("binding"),
                                "deftest" => Some("deftest"),
                                "testing" => Some("testing"),
                                "is" => Some("is"),
                                "are" => Some("are"),
                                "s/def" => Some("def"),
                                "s/fdef" => Some("fdef"),
                                "s/valid?" => Some("valid?"),
                                "s/conform" => Some("conform"),
                                "apply" => Some("apply"),
                                "partial" => Some("partial"),
                                "comp" => Some("comp"),
                                "juxt" => Some("juxt"),
                                "ex-info" => Some("ex-info"),
                                "ex-data" => Some("ex-data"),
                                "ex-message" => Some("ex-message"),
                                "future" => Some("future"),
                                "deliver" => Some("deliver"),
                                "delay" => Some("delay"),
                                "dosync" => Some("dosync"),
                                "alter" => Some("alter"),
                                "ref-set" => Some("ref-set"),
                                "commute" => Some("commute"),
                                "doto" => Some("doto"),
                                "proxy" => Some("proxy"),
                                "gen-class" => Some("gen-class"),
                                "lazy-seq" => Some("lazy-seq"),
                                "lazy-cat" => Some("lazy-cat"),
                                "doall" => Some("doall"),
                                "dorun" => Some("dorun"),
                                "with-meta" => Some("with-meta"),
                                "vary-meta" => Some("vary-meta"),
                                "meta" => Some("meta"),
                                "require" => Some("require"),
                                "refer" => Some("refer"),
                                "in-ns" => Some("in-ns"),
                                "alias" => Some("alias"),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        if let Some(name) = matched {
                            add_call(&mut self.facts.symbols, &mut call_leaves, owner, name, lno);
                        }
                        pos = end;
                        continue;
                    }
                }
                pos += 1;
            }

            // A17: reader conditionals
            if clean.contains("#?(") || clean.contains("#?@(") {
                let b = clean.as_bytes();
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
                let mut in_s = false;
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'\\' && in_s { i += 2; continue; }
                    if b[i] == b'"' { in_s = !in_s; i += 1; continue; }
                    if !in_s && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                        let st = i;
                        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'?' | b'!')) {
                            i += 1;
                        }
                        let tok = &clean[st..i];
                        if !tok.is_empty() && seen.insert(tok) {
                            parts.push(format!("[\"n\",\"{tok}\"]"));
                        }
                        continue;
                    }
                    i += 1;
                }
                if !parts.is_empty() {
                    let ev = format!("{{\"k\":\"x\",\"l\":{lno},\"t\":[],\"v\":[\"m\",[{}]]}}", parts.join(","));
                    let events = &mut self.facts.symbols[owner].events;
                    if !events.is_empty() {
                        events.push(',');
                    }
                    events.push_str(&ev);
                }
            }
        }
    }
}

/// Token for lightweight s-expression parsing of Clojure `ns` / `require` / `use` forms.
enum CljSex<'a> {
    Open(u8, u32),   // b'(' | b'[' | b'{'
    Close,
    Atom(&'a str, u32),
    Str(&'a str, u32),
}

fn tokenize_clj_sex<'a>(cleaned: &[&'a str], start_line: usize, max_lines: usize) -> Vec<CljSex<'a>> {
    let mut out = Vec::with_capacity(64);
    let mut depth = 0i32;
    let mut in_dq = false;
    for j in start_line..cleaned.len().min(start_line + max_lines) {
        let lno = (j + 1) as u32;
        let line = cleaned[j];
        let b = line.as_bytes();
        let mut i = 0usize;
        while i < b.len() {
            if in_dq {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 2;
                    continue;
                }
                if b[i] == b'"' {
                    in_dq = false;
                }
                i += 1;
                continue;
            }
            match b[i] {
                b';' => break,
                b' ' | b'\t' | b'\r' | b'\n' | b',' | b'\'' | b'`' | b'~' | b'@' => {
                    i += 1;
                }
                b'#' => {
                    // Skip reader conditional `#?(` / `#?@(` prefix, keeping the `(`.
                    i += 1;
                    if i < b.len() && b[i] == b'?' {
                        i += 1;
                        if i < b.len() && b[i] == b'@' {
                            i += 1;
                        }
                    } else if i < b.len() && b[i] == b'_' {
                        i += 1;
                    }
                }
                b'^' => {
                    // Skip metadata annotation `^:foo`, `^Type`, or `^{...}`.
                    i += 1;
                    if i < b.len() && b[i] == b'{' {
                        let mut md = 0i32;
                        let mut md_dq = false;
                        while i < b.len() {
                            if md_dq {
                                if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
                                if b[i] == b'"' { md_dq = false; }
                            } else if b[i] == b'"' {
                                md_dq = true;
                            } else if b[i] == b'{' {
                                md += 1;
                            } else if b[i] == b'}' {
                                md -= 1;
                                if md == 0 { i += 1; break; }
                            }
                            i += 1;
                        }
                    } else {
                        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                            i += 1;
                        }
                    }
                }
                b'"' => {
                    let st = i + 1;
                    i += 1;
                    let mut closed = false;
                    while i < b.len() {
                        if b[i] == b'\\' && i + 1 < b.len() {
                            i += 2;
                            continue;
                        }
                        if b[i] == b'"' {
                            out.push(CljSex::Str(&line[st..i], lno));
                            i += 1;
                            closed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !closed {
                        in_dq = true;
                    }
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    out.push(CljSex::Open(b[i], lno));
                    i += 1;
                }
                b')' | b']' | b'}' => {
                    depth -= 1;
                    out.push(CljSex::Close);
                    i += 1;
                    if depth <= 0 {
                        return out;
                    }
                }
                _ => {
                    let st = i;
                    while i < b.len()
                        && !b[i].is_ascii_whitespace()
                        && !matches!(b[i], b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b',' | b';')
                    {
                        i += 1;
                    }
                    if i > st {
                        out.push(CljSex::Atom(&line[st..i], lno));
                    } else {
                        i += 1;
                    }
                }
            }
        }
        if depth <= 0 && !out.is_empty() {
            break;
        }
    }
    out
}

fn skip_sex_form(toks: &[CljSex<'_>], mut i: usize) -> usize {
    if i >= toks.len() {
        return i;
    }
    match toks[i] {
        CljSex::Open(_, _) => {
            let mut d = 1i32;
            i += 1;
            while i < toks.len() && d > 0 {
                match toks[i] {
                    CljSex::Open(_, _) => d += 1,
                    CljSex::Close => d -= 1,
                    _ => {}
                }
                i += 1;
            }
            i
        }
        _ => i + 1,
    }
}

fn push_unique_import(
    imports: &mut Vec<Import>,
    seen: &mut std::collections::HashSet<(String, String, String, u8)>,
    line: u32,
    module: String,
    name: String,
    alias: String,
    kind: u8,
) {
    if module.is_empty() {
        return;
    }
    let key = (module.clone(), name.clone(), alias.clone(), kind);
    if seen.insert(key) {
        imports.push(Import { line, module, name, alias, kind });
    }
}

fn parse_clj_require_spec(
    toks: &[CljSex<'_>],
    start: usize,
    prefix: Option<&str>,
    is_use: bool,
    imports: &mut Vec<Import>,
    seen: &mut std::collections::HashSet<(String, String, String, u8)>,
) -> usize {
    if start >= toks.len() {
        return start;
    }
    match toks[start] {
        CljSex::Atom(sym, lno) => {
            if !sym.starts_with(':') {
                let module = match prefix {
                    Some(p) => format!("{p}.{sym}"),
                    None => sym.to_string(),
                };
                if is_use {
                    push_unique_import(imports, seen, lno, module, String::new(), String::new(), crate::facts::IMPORT_STAR);
                } else {
                    push_unique_import(imports, seen, lno, module.clone(), String::new(), module, crate::facts::IMPORT_MODULE);
                }
            }
            start + 1
        }
        CljSex::Open(open_ch, open_lno) if open_ch == b'[' || open_ch == b'(' => {
            let end = skip_sex_form(toks, start);
            let inner = &toks[start + 1..end.saturating_sub(1)];
            if inner.is_empty() {
                return end;
            }
            let (raw_ns, ns_lno) = match inner[0] {
                CljSex::Atom(s, l) if !s.starts_with(':') => (s, l),
                CljSex::Str(s, l) if !s.is_empty() => (s, l),
                _ => {
                    // Reader conditional `(:clj [...] :cljs [...])` inside a clause.
                    let mut k = 0;
                    while k < inner.len() {
                        if let CljSex::Atom(s, _) = inner[k] {
                            if s.starts_with(':') && k + 1 < inner.len() {
                                k = parse_clj_require_spec(inner, k + 1, prefix, is_use, imports, seen);
                                continue;
                            }
                        }
                        k = skip_sex_form(inner, k);
                    }
                    return end;
                }
            };
            let module = match prefix {
                Some(p) => format!("{p}.{raw_ns}"),
                None => raw_ns.to_string(),
            };
            // Check for prefix list: `[clojure [string :as str] [set :refer [union]]]`
            let is_prefix_list = inner.len() > 1
                && match inner[1] {
                    CljSex::Open(b'[' | b'(', _) => true,
                    CljSex::Atom(s, _) => !s.starts_with(':'),
                    _ => false,
                };
            if is_prefix_list {
                let mut k = 1;
                while k < inner.len() {
                    k = parse_clj_require_spec(inner, k, Some(&module), is_use, imports, seen);
                }
                return end;
            }

            let mut alias: Option<String> = None;
            let mut had_refer = false;
            let mut had_star = false;
            let mut k = 1;
            while k < inner.len() {
                if let CljSex::Atom(kw, _) = inner[k] {
                    match kw {
                        ":as" | ":as-alias" => {
                            if let Some(CljSex::Atom(al, _)) = inner.get(k + 1) {
                                if !al.starts_with(':') {
                                    alias = Some((*al).to_string());
                                }
                                k += 2;
                                continue;
                            }
                        }
                        ":refer" | ":refer-macros" | ":only" => {
                            match inner.get(k + 1) {
                                Some(CljSex::Atom(":all", l)) => {
                                    had_star = true;
                                    push_unique_import(imports, seen, *l, module.clone(), String::new(), String::new(), crate::facts::IMPORT_STAR);
                                    k += 2;
                                    continue;
                                }
                                Some(CljSex::Open(b'[' | b'(', _)) => {
                                    let sub_end = skip_sex_form(inner, k + 1);
                                    for item in &inner[k + 2..sub_end.saturating_sub(1)] {
                                        if let CljSex::Atom(sym, l) = item {
                                            if !sym.starts_with(':') {
                                                had_refer = true;
                                                push_unique_import(
                                                    imports,
                                                    seen,
                                                    *l,
                                                    module.clone(),
                                                    (*sym).to_string(),
                                                    (*sym).to_string(),
                                                    crate::facts::IMPORT_MODULE,
                                                );
                                            }
                                        }
                                    }
                                    k = sub_end;
                                    continue;
                                }
                                _ => {}
                            }
                        }
                        ":exclude" => {
                            if let Some(CljSex::Open(b'[' | b'(', _)) = inner.get(k + 1) {
                                let sub_end = skip_sex_form(inner, k + 1);
                                for item in &inner[k + 2..sub_end.saturating_sub(1)] {
                                    if let CljSex::Atom(sym, l) = item {
                                        if !sym.starts_with(':') {
                                            push_unique_import(
                                                imports,
                                                seen,
                                                *l,
                                                module.clone(),
                                                (*sym).to_string(),
                                                String::new(),
                                                crate::facts::IMPORT_HIDE,
                                            );
                                        }
                                    }
                                }
                                k = sub_end;
                                continue;
                            }
                        }
                        ":rename" => {
                            if let Some(CljSex::Open(b'{', _)) = inner.get(k + 1) {
                                let sub_end = skip_sex_form(inner, k + 1);
                                let pairs = &inner[k + 2..sub_end.saturating_sub(1)];
                                let mut p = 0;
                                while p + 1 < pairs.len() {
                                    if let (CljSex::Atom(orig, l), CljSex::Atom(new_nm, _)) = (&pairs[p], &pairs[p + 1]) {
                                        if !orig.starts_with(':') && !new_nm.starts_with(':') {
                                            had_refer = true;
                                            push_unique_import(
                                                imports,
                                                seen,
                                                *l,
                                                module.clone(),
                                                (*orig).to_string(),
                                                (*new_nm).to_string(),
                                                crate::facts::IMPORT_MODULE,
                                            );
                                        }
                                    }
                                    p += 2;
                                }
                                k = sub_end;
                                continue;
                            }
                        }
                        _ => {}
                    }
                }
                k = skip_sex_form(inner, k);
            }

            if let Some(al) = alias {
                push_unique_import(imports, seen, ns_lno.max(open_lno), module, String::new(), al, crate::facts::IMPORT_MODULE);
            } else if is_use && !had_refer && !had_star {
                push_unique_import(imports, seen, ns_lno.max(open_lno), module, String::new(), String::new(), crate::facts::IMPORT_STAR);
            } else if !had_refer && !had_star {
                push_unique_import(imports, seen, ns_lno.max(open_lno), module.clone(), String::new(), module, crate::facts::IMPORT_MODULE);
            }
            end
        }
        _ => skip_sex_form(toks, start),
    }
}

fn extract_clojure_imports(cleaned: &[&str], imports: &mut Vec<Import>) {
    let mut seen: std::collections::HashSet<(String, String, String, u8)> = imports
        .iter()
        .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
        .collect();

    for (idx, &clean) in cleaned.iter().enumerate() {
        let tr = clean.trim();
        let is_ns = tr == "(ns" || tr.starts_with("(ns ");
        let is_req = tr.starts_with("(require ") || tr.starts_with("(require-macros ");
        let is_use = tr.starts_with("(use ");
        if !is_ns && !is_req && !is_use {
            continue;
        }
        let toks = tokenize_clj_sex(cleaned, idx, if is_ns { 200 } else { 40 });
        if toks.len() < 3 {
            continue;
        }
        if is_ns {
            // Walk top-level children of `(ns name ...clauses)`.
            let mut k = 2; // skip `(` and `ns`
            // Skip ns name and optional docstring / attr-map
            if k < toks.len() {
                k = skip_sex_form(&toks, k);
            }
            while k < toks.len() {
                match toks[k] {
                    CljSex::Close => break,
                    CljSex::Open(b'(', _) => {
                        let clause_end = skip_sex_form(&toks, k);
                        let inner = &toks[k + 1..clause_end.saturating_sub(1)];
                        if let Some(CljSex::Atom(head, _)) = inner.first() {
                            match *head {
                                ":require" | ":require-macros" => {
                                    let mut c = 1;
                                    while c < inner.len() {
                                        c = parse_clj_require_spec(inner, c, None, false, imports, &mut seen);
                                    }
                                }
                                ":use" => {
                                    let mut c = 1;
                                    while c < inner.len() {
                                        c = parse_clj_require_spec(inner, c, None, true, imports, &mut seen);
                                    }
                                }
                                ":refer-clojure" => {
                                    let mut c = 1;
                                    while c < inner.len() {
                                        if let CljSex::Atom(":exclude", _) = inner[c] {
                                            if let Some(CljSex::Open(b'[' | b'(', _)) = inner.get(c + 1) {
                                                let sub_end = skip_sex_form(inner, c + 1);
                                                for item in &inner[c + 2..sub_end.saturating_sub(1)] {
                                                    if let CljSex::Atom(sym, l) = item {
                                                        if !sym.starts_with(':') {
                                                            push_unique_import(
                                                                imports,
                                                                &mut seen,
                                                                *l,
                                                                "clojure.core".to_string(),
                                                                (*sym).to_string(),
                                                                String::new(),
                                                                crate::facts::IMPORT_HIDE,
                                                            );
                                                        }
                                                    }
                                                }
                                                c = sub_end;
                                                continue;
                                            }
                                        }
                                        c = skip_sex_form(inner, c);
                                    }
                                }
                                _ => {}
                            }
                        }
                        k = clause_end;
                    }
                    _ => {
                        k = skip_sex_form(&toks, k);
                    }
                }
            }
        } else {
            let mut k = 2; // skip `(` and `require`/`use`
            while k + 1 < toks.len() {
                if matches!(toks[k], CljSex::Close) {
                    break;
                }
                k = parse_clj_require_spec(&toks, k, None, is_use, imports, &mut seen);
            }
        }
    }
}

/// Skip one or more leading Clojure metadata annotations (`^:no-doc`, `^String`, `^{...}`).
fn skip_clj_meta(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if !s.starts_with('^') {
            return s;
        }
        s = &s[1..];
        if s.starts_with('{') {
            let bytes = s.as_bytes();
            let mut depth = 0i32;
            let mut in_dq = false;
            let mut i = 0;
            while i < bytes.len() {
                if in_dq {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        in_dq = false;
                    }
                } else {
                    match bytes[i] {
                        b'"' => in_dq = true,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                i += 1;
            }
            s = &s[i.min(bytes.len())..];
        } else {
            match s.find(char::is_whitespace) {
                Some(pos) => s = &s[pos..],
                None => return "",
            }
        }
    }
}

/// Zero-copy comment stripper for a Clojure line, preserving string quote state across lines.
fn strip_clj_comment_slice<'s>(s: &'s str, in_dq: &mut bool) -> &'s str {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && *in_dq {
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            *in_dq = !*in_dq;
            i += 1;
            continue;
        }
        if !*in_dq && b[i] == b';' {
            return &s[..i];
        }
        i += 1;
    }
    s
}

/// Precompute the innermost enclosing symbol index for every 1-based line in O((n_syms + n_lines) log n_syms).
fn build_clj_owner_table(syms: &[Symbol], n_lines: usize) -> Vec<usize> {
    let mut owners = vec![0usize; n_lines + 1];
    if syms.len() <= 1 || n_lines == 0 {
        return owners;
    }
    let mut spans: Vec<(u32, usize, u32)> = syms
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, s)| (s.line, i, s.end_line.max(s.line)))
        .collect();
    spans.sort_unstable_by_key(|&(start, idx, _)| (start, idx));
    let mut active: std::collections::BinaryHeap<(u32, usize, u32)> = std::collections::BinaryHeap::new();
    let mut pos = 0usize;
    for lno in 1..=(n_lines as u32) {
        while pos < spans.len() && spans[pos].0 <= lno {
            let (st, idx, end) = spans[pos];
            if end >= lno {
                active.push((st, idx, end));
            }
            pos += 1;
        }
        while active.peek().is_some_and(|&(_, _, end)| end < lno) {
            active.pop();
        }
        owners[lno as usize] = active.peek().map(|&(_, idx, _)| idx).unwrap_or(0);
    }
    owners
}

fn extract_clj_syms(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out: Vec<&str> = Vec::new();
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
                out.push(tok);
                if let Some((ns, nm)) = tok.split_once('/') {
                    if !ns.is_empty() { out.push(ns); }
                    if !nm.is_empty() { out.push(nm); }
                }
            }
            continue;
        }
        i += 1;
    }
    out
}
