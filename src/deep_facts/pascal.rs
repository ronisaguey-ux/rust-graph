//! Language-specific walk extensions, split out of mod.rs.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write as _;

use super::*;

#[inline]
fn append_event(sym: &mut Symbol, ev: &str) {
    if !sym.events.is_empty() {
        sym.events.push(',');
    }
    sym.events.push_str(ev);
}

#[inline]
fn append_event_with_slot(sym: &mut Symbol, ev: &str, sidx: usize, has_calls: bool) {
    if !sym.events.is_empty() {
        sym.events.push(',');
    }
    if sidx == 0 || !has_calls {
        sym.events.push_str(ev);
    } else {
        let mut repl = String::with_capacity(16);
        let _ = write!(repl, "[\"c\",{sidx},");
        let mut rest = ev;
        while let Some(pos) = rest.find("[\"c\",0,") {
            sym.events.push_str(&rest[..pos]);
            sym.events.push_str(&repl);
            rest = &rest[pos + 7..];
        }
        sym.events.push_str(rest);
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_pascal(&mut self) {
        let src_cow = String::from_utf8_lossy(self.src);
        let src_str = src_cow.as_ref();
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Single comment-stripping pass: populates `per_line_code` & `per_line_pdelta`,
        // collects missing Pascal `uses ...;` imports + routine symbols, and emits
        // record-field events (A9).
        let mut existing_imports: HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind))
            .collect();
        let mut existing_syms: HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        let mut existing_keys: HashSet<String> = self
            .facts
            .symbols
            .iter()
            .map(|s| s.key.clone())
            .collect();

        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];

        let mut in_brace_cmt = false;
        let mut in_paren_cmt = false;
        let mut in_uses = false;
        let mut uses_buf = String::new();
        let mut uses_line: u32 = 0;
        let mut stripped = String::new();
        let mut r43_buf = String::new();

        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            stripped.clear();
            if stripped.capacity() < raw_line.len() {
                stripped.reserve(raw_line.len() - stripped.capacity());
            }
            let mut i = 0usize;
            let mut in_str = false;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_brace_cmt {
                    if bytes[i] == b'}' {
                        in_brace_cmt = false;
                        stripped.push(' ');
                    }
                    i += 1;
                    continue;
                }
                if in_paren_cmt {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' {
                        in_paren_cmt = false;
                        stripped.push(' ');
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_str {
                    stripped.push(bytes[i] as char);
                    if bytes[i] == b'\'' {
                        in_str = false;
                    }
                    i += 1;
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if bytes[i] == b'{' {
                    in_brace_cmt = true;
                    stripped.push(' ');
                    i += 1;
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' {
                    in_paren_cmt = true;
                    stripped.push(' ');
                    i += 2;
                    continue;
                }
                let b = bytes[i];
                if b == b'\'' {
                    in_str = true;
                } else if b == b'(' || b == b'[' {
                    pdelta += 1;
                } else if b == b')' || b == b']' {
                    pdelta -= 1;
                }
                if b < 0x80 {
                    stripped.push(b as char);
                    i += 1;
                } else {
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped.push(ch);
                    i += ch.len_utf8();
                }
            }
            let code_trimmed = stripped.trim();
            if code_trimmed.is_empty() {
                continue;
            }
            let low = code_trimmed.to_ascii_lowercase();

            // `uses a, b, c;` (single or multiline, preserving directive splits and dotted continuations)
            let uses_body = if in_uses {
                Some(low.as_str())
            } else if low == "uses" || low.starts_with("uses ") || low.starts_with("uses\t") {
                in_uses = true;
                uses_buf.clear();
                uses_line = ln32;
                Some(low.strip_prefix("uses").unwrap_or("").trim_start())
            } else {
                None
            };
            if let Some(ub) = uses_body {
                let (part, done) = if let Some((before, _)) = ub.split_once(';') {
                    (before, true)
                } else {
                    (ub, false)
                };
                if !uses_buf.is_empty() {
                    uses_buf.push(' ');
                }
                uses_buf.push_str(part);
                if done {
                    in_uses = false;
                    for mod_nm in pascal_uses_units(&uses_buf) {
                        let alias = mod_nm.rsplit('.').next().unwrap_or(&mod_nm).to_string();
                        for knd in [0u8, IMPORT_STAR] {
                            if existing_imports.insert((mod_nm.clone(), String::new(), alias.clone(), knd)) {
                                self.facts.imports.push(Import {
                                    module: mod_nm.clone(),
                                    name: String::new(),
                                    alias: alias.clone(),
                                    kind: knd,
                                    line: uses_line,
                                });
                            }
                        }
                    }
                    uses_buf.clear();
                }
            }

            // Missing `procedure` / `function` / `constructor` / `destructor` symbols
            let rest_after_class = low.strip_prefix("class ").unwrap_or(&low);
            for kw in ["procedure ", "function ", "constructor ", "destructor "] {
                if let Some(rest) = rest_after_class.strip_prefix(kw) {
                    let head = rest
                        .trim_start()
                        .split(|c: char| matches!(c, '(' | ':' | ';'))
                        .next()
                        .unwrap_or("")
                        .trim();
                    let raw_nm = head.rsplit('.').next().unwrap_or(head);
                    let nm: String = raw_nm
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !nm.is_empty()
                        && is_id_start(nm.as_bytes()[0])
                        && existing_syms.insert((nm.clone(), ln32))
                    {
                        let key = if existing_keys.insert(nm.clone()) {
                            nm.clone()
                        } else {
                            let k = format!("{nm}@{ln32}");
                            existing_keys.insert(k.clone());
                            k
                        };
                        self.facts.symbols.push(Symbol {
                            key,
                            name: nm,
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
                    break;
                }
            }

            // A9 (r43): record field declarations `Field: Type;`
            if low.contains(": ") && low.ends_with(';') && !low.contains(":=") && !low.contains('(') {
                let mut r43_seen: HashSet<&str> = HashSet::new();
                r43_buf.clear();
                let lb = low.as_bytes();
                let mut k = 0usize;
                let mut in_sq = false;
                let mut count = 0usize;
                while k < lb.len() {
                    if lb[k] == b'\'' {
                        in_sq = !in_sq;
                        k += 1;
                        continue;
                    }
                    if !in_sq && is_id_start(lb[k]) {
                        let st = k;
                        k += 1;
                        while k < lb.len() && is_id_cont(lb[k]) {
                            k += 1;
                        }
                        let tok = &low[st..k];
                        if r43_seen.insert(tok) {
                            if count > 0 {
                                r43_buf.push(',');
                            }
                            r43_buf.push_str("[\"n\",\"");
                            r43_buf.push_str(tok);
                            r43_buf.push_str("\"]");
                            count += 1;
                        }
                        continue;
                    }
                    k += 1;
                }
                if count >= 2 {
                    let sym0 = &mut self.facts.symbols[0];
                    if !sym0.events.is_empty() {
                        sym0.events.push(',');
                    }
                    let _ = write!(sym0.events, "[\"x\",{ln32},[\"m\",[{r43_buf}]]]");
                }
            }

            // Tokenize line for Pass 3 event merging while `low` is hot in cache.
            let cb = low.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit()
                    || (cb[j] == b'$' && j + 1 < cb.len() && cb[j + 1].is_ascii_hexdigit())
                {
                    j += 1;
                    while j < cb.len()
                        && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.')
                    {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' {
                    j += 1;
                    while j < cb.len() && cb[j] != b'\'' {
                        j += 1;
                    }
                    if j < cb.len() {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) {
                            j += 1;
                        } else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let norm = &low[st..j];
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') {
                        kf += 1;
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' {
                            "[]"
                        } else {
                            "[0]"
                        };
                        let mut c_out = String::with_capacity(norm.len() + 24);
                        c_out.push_str("[\"c\",0,");
                        if let Some((h, _)) = norm.rsplit_once('.') {
                            c_out.push_str("[\"n\",");
                            push_string(&mut c_out, h);
                            c_out.push(']');
                        } else {
                            c_out.push('0');
                        }
                        c_out.push(',');
                        c_out.push_str(args_s);
                        c_out.push(']');
                        toks.push(c_out);
                    }
                    let mut n_out = String::with_capacity(norm.len() + 8);
                    n_out.push_str("[\"n\",");
                    push_string(&mut n_out, norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some((head, last_seg)) = norm.rsplit_once('.') {
                        if !head.is_empty() {
                            let mut nh = String::with_capacity(head.len() + 8);
                            nh.push_str("[\"n\",");
                            push_string(&mut nh, head);
                            nh.push(']');
                            toks.push(nh);
                        }
                        if !last_seg.is_empty() {
                            let mut n2 = String::with_capacity(last_seg.len() + 8);
                            n2.push_str("[\"n\",");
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
            per_line_code[ln] = low;
            per_line_pdelta[ln] = pdelta;
        }

        // Compute symbol span owners and `<slot>` call indices ONCE for all passes.
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<HashSet<(String, u32)>> = self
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
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);

        // 2. General lowercase Pascal call scanner (reusing stripped `per_line_code`)
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() || !code.contains('(') {
                continue;
            }
            let ln32 = ln as u32;
            let bytes = code.as_bytes();
            let target_syms = pas_owner_syms(&owners, ln32);

            let mut i = 0usize;
            let mut in_s = false;
            while i < bytes.len() {
                if in_s {
                    if bytes[i] == b'\'' {
                        in_s = false;
                    }
                    i += 1;
                    continue;
                }
                if bytes[i] == b'\'' {
                    in_s = true;
                    i += 1;
                    continue;
                }
                if is_id_start(bytes[i]) {
                    let st = i;
                    i += 1;
                    while i < bytes.len() {
                        if is_id_cont(bytes[i]) {
                            i += 1;
                        } else if bytes[i] == b'.' && i + 1 < bytes.len() && is_id_start(bytes[i + 1])
                        {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let mut k = i;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                        k += 1;
                    }
                    if k < bytes.len() && bytes[k] == b'(' {
                        let norm = &code[st..i];
                        if !matches!(
                            norm,
                            "if" | "while"
                                | "until"
                                | "case"
                                | "with"
                                | "not"
                                | "and"
                                | "or"
                                | "xor"
                                | "mod"
                                | "in"
                                | "is"
                                | "as"
                        ) {
                            let mut cands: [Option<Cow<'_, str>>; 3] = [Some(Cow::Borrowed(norm)), None, None];
                            if let Some((head, last)) = norm.rsplit_once('.') {
                                let prev = head.rsplit('.').next().unwrap_or(head);
                                cands[1] = Some(Cow::Owned(format!("{prev}.{last}")));
                                cands[2] = Some(Cow::Borrowed(last));
                            }
                            for cand in cands.iter().flatten() {
                                for &si in &target_syms {
                                    if si < n_syms
                                        && existing_calls[si].insert((cand.to_string(), ln32))
                                    {
                                        self.facts.symbols[si].calls.push(Call {
                                            path: cand.to_string(),
                                            line: ln32,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }
        }

        // Single tokenization of `self.orig_src`, shared by 2b, Pass 5, lane3_control, and lane3_control_v2.
        let tok_stream = pas_lex_tokens_v2(self.orig_src);

        // 2b. Token-level call scanner: catches calls with `{...}` / `(*...*)`
        // directives or newlines between the callee path and `(`.
        {
            let mut segs: Vec<&str> = Vec::with_capacity(8);
            let mut ti = 0usize;
            while ti < tok_stream.len() {
                if tok_stream[ti].kind == PasKind::Ident {
                    segs.clear();
                    segs.push(tok_stream[ti].text.as_ref());
                    let ident_line = tok_stream[ti].line;
                    let mut tj = ti + 1;
                    while tj + 1 < tok_stream.len()
                        && pas_is_op(&tok_stream[tj], ".")
                        && tok_stream[tj + 1].kind == PasKind::Ident
                    {
                        segs.push(tok_stream[tj + 1].text.as_ref());
                        tj += 2;
                    }
                    if tj < tok_stream.len() && pas_is_op(&tok_stream[tj], "(") {
                        let norm = if segs.len() == 1 {
                            Cow::Borrowed(segs[0])
                        } else {
                            Cow::Owned(segs.join("."))
                        };
                        if !matches!(
                            norm.as_ref(),
                            "if" | "while"
                                | "until"
                                | "case"
                                | "with"
                                | "not"
                                | "and"
                                | "or"
                                | "xor"
                                | "mod"
                                | "div"
                                | "shl"
                                | "shr"
                                | "in"
                                | "is"
                                | "as"
                                | "class"
                                | "procedure"
                                | "function"
                                | "begin"
                                | "repeat"
                        ) {
                            let lparen_line = tok_stream[tj].line;
                            let mut cands: [Option<Cow<'_, str>>; 3] = [Some(norm), None, None];
                            if segs.len() >= 2 {
                                cands[1] = Some(Cow::Owned(format!(
                                    "{}.{}",
                                    segs[segs.len() - 2],
                                    segs[segs.len() - 1]
                                )));
                                cands[2] = Some(Cow::Borrowed(segs[segs.len() - 1]));
                            }
                            let lines_to_add: &[u32] = if ident_line == lparen_line {
                                &[ident_line]
                            } else {
                                &[ident_line, lparen_line]
                            };
                            for &call_line in lines_to_add {
                                if call_line == 0 || call_line as usize > n_lines {
                                    continue;
                                }
                                let target_syms = pas_owner_syms(&owners, call_line);
                                for cand in cands.iter().flatten() {
                                    for &si in &target_syms {
                                        if si < n_syms
                                            && existing_calls[si]
                                                .insert((cand.to_string(), call_line))
                                        {
                                            self.facts.symbols[si].calls.push(Call {
                                                path: cand.to_string(),
                                                line: call_line,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ti = tj;
                    continue;
                }
                ti += 1;
            }
        }
        drop(existing_calls);

        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter_mut()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| c.path == "<slot>")
                    .unwrap_or_else(|| {
                        sym.calls.push(Call {
                            path: "<slot>".to_string(),
                            line: 0,
                        });
                        sym.calls.len() - 1
                    })
            })
            .collect();

        // 3. General lowercase Pascal a/r/x event augmentation pass — writes directly to
        // `sym.events` with reused scratch buffers instead of buffering all events in memory.
        let mut vals: Vec<&str> = Vec::with_capacity(64);
        let mut seen: HashSet<&str> = HashSet::with_capacity(64);
        let mut val_json = String::with_capacity(256);
        let mut ev_buf = String::with_capacity(320);

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
            let ln32 = ln as u32;
            let target_syms = pas_owner_syms(&owners, ln32);

            let has_record = code.contains("record");
            let is_record_or_big = has_record || code.contains("= (") || per_line_pdelta[ln] > 0;
            let (z_cap, c_cap, max_span) = if is_record_or_big {
                (1024usize, 256usize, 120usize)
            } else {
                (128usize, 64usize, 20usize)
            };
            vals.clear();
            vals.push("0");
            seen.clear();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                let ts = t.as_str();
                if ts == "0" {
                    if zc < z_cap {
                        vals.push("0");
                        zc += 1;
                    }
                } else if ts.starts_with("[\"c\",") {
                    if cc < c_cap {
                        vals.push(ts);
                        cc += 1;
                    }
                } else if seen.insert(ts) {
                    vals.push(ts);
                }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + max_span).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                if pdepth <= 0 && !has_record && (prev_c.ends_with(';') || prev_c == "end;") {
                    break;
                }
                if pdepth <= 0 && prev_c == "end;" {
                    break;
                }
                if pdepth <= 0 && !has_record && cur > ln + 4 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    let ts = t.as_str();
                    if ts == "0" {
                        if zc < z_cap {
                            vals.push("0");
                            zc += 1;
                        }
                    } else if ts.starts_with("[\"c\",") {
                        if cc < c_cap {
                            vals.push(ts);
                            cc += 1;
                        }
                    } else if seen.insert(ts) {
                        vals.push(ts);
                    }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            val_json.clear();
            val_json.push_str("[\"m\",[");
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 {
                    val_json.push(',');
                }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");
            let has_calls = cc > 0;

            // Assignment `a` for `:=` or `=` (const/type declarations)
            let assign_pos = code.find(":=").or_else(|| code.find('='));
            if let Some(ep) = assign_pos {
                let lhs_full = code[..ep].trim_end();
                let lhs_no_col = lhs_full.split(':').next().unwrap_or(lhs_full).trim_end();
                let mut cand_targets: [Option<&str>; 2] = [None, None];
                let mut cand_len = 0usize;
                for lp in [lhs_no_col, lhs_full] {
                    let lb = lp.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') {
                        li -= 1;
                    }
                    let nm = lp[li..].trim_matches('.');
                    if !nm.is_empty()
                        && is_id_start(nm.as_bytes()[0])
                        && !cand_targets[..cand_len].contains(&Some(nm))
                    {
                        cand_targets[cand_len] = Some(nm);
                        cand_len += 1;
                    }
                }
                for nm in cand_targets[..cand_len].iter().flatten() {
                    ev_buf.clear();
                    let _ = write!(ev_buf, "[\"a\",{ln32},[");
                    push_string(&mut ev_buf, nm);
                    ev_buf.push_str("],");
                    ev_buf.push_str(&val_json);
                    ev_buf.push_str(",0]");
                    for &tsi in &target_syms {
                        append_event_with_slot(
                            &mut self.facts.symbols[tsi],
                            &ev_buf,
                            safe_call_idx[tsi],
                            has_calls,
                        );
                    }
                }
            }
            if code.starts_with("exit(") || code.starts_with("exit;") || code.contains(" exit(") {
                ev_buf.clear();
                let _ = write!(ev_buf, "[\"r\",{ln32},{val_json}]");
                for &tsi in &target_syms {
                    append_event_with_slot(
                        &mut self.facts.symbols[tsi],
                        &ev_buf,
                        safe_call_idx[tsi],
                        has_calls,
                    );
                }
            }
            ev_buf.clear();
            let _ = write!(ev_buf, "[\"x\",{ln32},{val_json},0]");
            for &tsi in &target_syms {
                append_event_with_slot(
                    &mut self.facts.symbols[tsi],
                    &ev_buf,
                    safe_call_idx[tsi],
                    has_calls,
                );
            }
        }
        drop(per_line_tokens);

        // 4. Type declarations whose value is a parent call (`TName = class(TParent)`).
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            let Some(eq) = code.find('=') else { continue };
            let lhs = code[..eq].trim();
            if lhs.is_empty() || !lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let after = code[eq + 1..].trim_start();
            let head = after.strip_prefix("packed").map(str::trim_start).unwrap_or(after);
            if !(head.starts_with("class") || head.starts_with("interface")) {
                continue;
            }
            let (Some(open), Some(close)) = (after.find('('), after.rfind(')')) else {
                continue;
            };
            if close < open {
                continue;
            }
            ev_buf.clear();
            let _ = write!(ev_buf, "[\"a\",{ln},[");
            push_string(&mut ev_buf, lhs);
            ev_buf.push_str("],[\"c\",0,0,[");
            let mut ok = true;
            let mut n_args = 0usize;
            for seg in after[open + 1..close].split(',') {
                let seg = seg.trim();
                if seg.is_empty()
                    || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                {
                    ok = false;
                    break;
                }
                if n_args > 0 {
                    ev_buf.push(',');
                }
                ev_buf.push_str("[\"n\",");
                push_string(&mut ev_buf, seg);
                ev_buf.push(']');
                n_args += 1;
            }
            if !ok || n_args == 0 {
                continue;
            }
            ev_buf.push_str("]],0]");
            let target_syms = pas_owner_syms(&owners, ln as u32);
            for &tsi in &target_syms {
                append_event(&mut self.facts.symbols[tsi], &ev_buf);
            }
        }
        drop(per_line_code);
        drop(per_line_pdelta);

        // 4b. A4 (r49b): Pascal `const` section header followed by blank/comment line then `NAME = VAL;`
        {
            let orig_cow = if std::ptr::eq(self.src, self.orig_src) {
                None
            } else {
                Some(String::from_utf8_lossy(self.orig_src))
            };
            let orig_lines_owned: Vec<&str>;
            let orig_lines: &[&str] = match &orig_cow {
                Some(c) => {
                    orig_lines_owned = c.as_ref().lines().collect();
                    &orig_lines_owned
                }
                None => &lines,
            };
            for (idx, raw) in orig_lines.iter().enumerate() {
                let tr = raw.trim();
                if !tr.eq_ignore_ascii_case("const") {
                    continue;
                }
                let lno = (idx + 1) as u32;
                let mut j = idx + 1;
                while j < orig_lines.len() && j <= idx + 6 {
                    let nt = orig_lines[j].trim();
                    if nt.is_empty()
                        || nt.starts_with("//")
                        || nt.starts_with('{')
                        || nt.starts_with("(*")
                    {
                        j += 1;
                        continue;
                    }
                    if let Some(eq) = nt.find('=') {
                        if !nt[..eq].contains(':') {
                            let lhs = nt[..eq].trim().to_ascii_lowercase();
                            let rhs = nt[eq + 1..].trim().trim_end_matches(';').trim();
                            if !lhs.is_empty()
                                && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                ev_buf.clear();
                                let _ = write!(ev_buf, "[\"a\",{lno},[\"{lhs}\"],");
                                if let Some(hex) = rhs.strip_prefix('$') {
                                    let h: String = hex
                                        .chars()
                                        .take_while(|c| c.is_ascii_hexdigit())
                                        .collect::<String>()
                                        .to_ascii_lowercase();
                                    if h.bytes().any(|b| b.is_ascii_alphabetic()) {
                                        let _ = write!(ev_buf, "[\"n\",\"{h}\"]");
                                    } else {
                                        ev_buf.push('0');
                                    }
                                } else {
                                    let b = rhs.as_bytes();
                                    let mut ids: Vec<String> = Vec::new();
                                    let mut in_sq = false;
                                    let mut k = 0usize;
                                    while k < b.len() {
                                        if b[k] == b'\'' {
                                            in_sq = !in_sq;
                                            k += 1;
                                            continue;
                                        }
                                        if !in_sq && is_id_start(b[k]) {
                                            let st = k;
                                            k += 1;
                                            while k < b.len() && is_id_cont(b[k]) {
                                                k += 1;
                                            }
                                            let w = rhs[st..k].to_ascii_lowercase();
                                            if !ids.contains(&w) {
                                                ids.push(w);
                                            }
                                            continue;
                                        }
                                        k += 1;
                                    }
                                    match ids.len() {
                                        0 => ev_buf.push('0'),
                                        1 => {
                                            let _ = write!(ev_buf, "[\"n\",\"{}\"]", ids[0]);
                                        }
                                        _ => {
                                            ev_buf.push_str("[\"m\",[");
                                            for (ii, w) in ids.iter().enumerate() {
                                                if ii > 0 {
                                                    ev_buf.push(',');
                                                }
                                                let _ = write!(ev_buf, "[\"n\",\"{w}\"]");
                                            }
                                            ev_buf.push_str("]]");
                                        }
                                    }
                                }
                                ev_buf.push_str(",0]");
                                append_event(&mut self.facts.symbols[0], &ev_buf);
                            }
                        }
                    }
                    break;
                }
            }
        }

        // 5 + lane3_control + lane3_control_v2: single statement split over `tok_stream`,
        // computing each statement's value JSON once instead of once per owning symbol.
        if !tok_stream.is_empty() {
            let stmts = pas_split_statements(&tok_stream);
            for stmt in stmts {
                if stmt.is_empty() || pas_is_def_or_uses(stmt) {
                    continue;
                }
                let mut start = 0usize;
                while start < stmt.len()
                    && stmt[start].kind == PasKind::Ident
                    && matches!(
                        stmt[start].text.as_ref(),
                        "begin" | "try" | "repeat" | "end" | "until"
                    )
                {
                    start += 1;
                }
                let s = &stmt[start..];
                if s.is_empty() || (s[0].kind == PasKind::Ident && s[0].text.as_ref() == "uses") {
                    continue;
                }

                let ln32 = s[0].line;
                let target_syms = pas_owner_syms(&owners, ln32);

                // Pass 5: call-nested statement value (only when statement contains `ident(`).
                if s.len() >= 3
                    && ln32 > 0
                    && (ln32 as usize) <= n_lines
                    && s.windows(2)
                        .any(|w| w[0].kind == PasKind::Ident && pas_is_op(&w[1], "("))
                {
                    let assign = pas_top_level_assign_v2(s);
                    let (targets, value) = match assign {
                        Some(at) => {
                            let names = pas_unpack_targets(&s[..at])
                                .filter(|v| !v.is_empty())
                                .unwrap_or_else(|| pas_target_path(&s[..at]).into_iter().collect());
                            (names, pas_expr_value(&s[at + 1..]))
                        }
                        None => (Vec::new(), pas_expr_value(s)),
                    };
                    if value != "0" && value.contains("[\"c\",") {
                        ev_buf.clear();
                        if targets.is_empty() {
                            let _ = write!(ev_buf, "[\"x\",{ln32},{value},0]");
                        } else {
                            let _ = write!(ev_buf, "[\"a\",{ln32},[");
                            for (ni, nm) in targets.iter().enumerate() {
                                if ni > 0 {
                                    ev_buf.push(',');
                                }
                                push_string(&mut ev_buf, nm);
                            }
                            let _ = write!(ev_buf, "],{value},0]");
                        }
                        for &tsi in &target_syms {
                            append_event_with_slot(
                                &mut self.facts.symbols[tsi],
                                &ev_buf,
                                safe_call_idx[tsi],
                                true,
                            );
                        }
                    }
                }

                // lane3_control_v2: all non-definition/non-uses statements (computed ONCE per stmt).
                pas_emit_stmt_events_direct(
                    s,
                    ln32,
                    &target_syms,
                    &safe_call_idx,
                    &mut self.facts.symbols,
                    &mut ev_buf,
                );

                // lane3_control (v1): control-header statements with `["c",idx,0,[]]` call atoms.
                if s[0].kind == PasKind::Ident
                    && matches!(s[0].text.as_ref(), "if" | "else" | "while" | "with" | "for")
                {
                    if let Some(eq) = pas_top_level_assign(s) {
                        let names = pas_unpack_targets(&s[..eq])
                            .unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
                        let val_toks = if names.is_empty() { &s[eq + 1..] } else { s };
                        let parts = pas_collect_value_parts(val_toks, false);
                        for &tsi in &target_syms {
                            ev_buf.clear();
                            if names.is_empty() {
                                let _ = write!(ev_buf, "[\"x\",{ln32},");
                                parts.write_json(&mut ev_buf, safe_call_idx[tsi], false);
                                ev_buf.push_str(",0]");
                            } else {
                                let _ = write!(ev_buf, "[\"a\",{ln32},[");
                                for (ni, nm) in names.iter().enumerate() {
                                    if ni > 0 {
                                        ev_buf.push(',');
                                    }
                                    push_string(&mut ev_buf, nm);
                                }
                                ev_buf.push_str("],");
                                parts.write_json(&mut ev_buf, safe_call_idx[tsi], false);
                                ev_buf.push_str(",0]");
                            }
                            append_event(&mut self.facts.symbols[tsi], &ev_buf);
                        }
                    } else {
                        let parts = pas_collect_value_parts(s, false);
                        for &tsi in &target_syms {
                            ev_buf.clear();
                            let _ = write!(ev_buf, "[\"x\",{ln32},");
                            parts.write_json(&mut ev_buf, safe_call_idx[tsi], false);
                            ev_buf.push_str(",0]");
                            append_event(&mut self.facts.symbols[tsi], &ev_buf);
                        }
                    }
                }
            }
        }
    }
}

// ---- Pascal CST fact readers, moved out of lane3.rs ----
#[derive(Clone, Copy, PartialEq, Eq)]
enum PasKind {
    Ident,
    Num,
    Str,
    Op,
}

#[derive(Clone)]
struct PasTok {
    kind: PasKind,
    text: Cow<'static, str>,
    line: u32,
}

/// The value of one Pascal expression, shaped like the one-pass reader's:
/// a call keeps its arguments, a name is a name and a literal is 0.
fn pas_expr_items(toks: &[PasTok]) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        let tok = &toks[i];
        match tok.kind {
            PasKind::Num | PasKind::Str => {
                items.push("0".to_string());
                i += 1;
            }
            PasKind::Ident => {
                fn norm_seg(s: &str) -> &str {
                    if s == "this" { "self" } else { s }
                }
                let is_kw = matches!(
                    tok.text.as_ref(),
                    "in" | "is"
                        | "as"
                        | "and"
                        | "or"
                        | "xor"
                        | "not"
                        | "div"
                        | "mod"
                        | "shl"
                        | "shr"
                        | "if"
                        | "then"
                        | "else"
                        | "while"
                        | "until"
                        | "case"
                        | "of"
                        | "with"
                        | "do"
                        | "to"
                        | "downto"
                        | "for"
                        | "begin"
                        | "end"
                        | "repeat"
                        | "try"
                        | "except"
                        | "finally"
                        | "raise"
                        | "return"
                );
                let mut segs: Vec<&str> = vec![norm_seg(tok.text.as_ref())];
                let mut sub_items: Vec<String> = Vec::new();
                let mut j = i + 1;
                while !is_kw && j < toks.len() {
                    if pas_is_op(&toks[j], "^") {
                        j += 1;
                        continue;
                    }
                    if pas_is_op(&toks[j], "[") {
                        if let Some(close) = pas_close(toks, j) {
                            let after = toks.get(close + 1);
                            let continues = after.is_some_and(|t| {
                                pas_is_op(t, ".")
                                    || pas_is_op(t, "(")
                                    || pas_is_op(t, "^")
                                    || pas_is_op(t, "[")
                            });
                            if continues {
                                sub_items.push(pas_tuple(pas_expr_items(&toks[j + 1..close])));
                                j = close + 1;
                                continue;
                            }
                        }
                    }
                    if j + 1 < toks.len()
                        && pas_is_op(&toks[j], ".")
                        && toks[j + 1].kind == PasKind::Ident
                    {
                        segs.push(norm_seg(toks[j + 1].text.as_ref()));
                        j += 2;
                        continue;
                    }
                    break;
                }
                if !is_kw && j < toks.len() && pas_is_op(&toks[j], "(") {
                    if let Some(close) = pas_close(toks, j) {
                        let args = pas_args_value(&toks[j + 1..close]);
                        let recv = if segs.len() >= 2 {
                            let mut r = String::from("[\"n\",");
                            push_string(&mut r, &segs[..segs.len() - 1].join("."));
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let mut call_val = format!("[\"c\",0,{recv},[{args}]]");
                        i = close + 1;
                        // Chain `f(a)(b)`, `f(a)^(b)`, `f(a).m(b)`, and skip trailing `.field`
                        loop {
                            if i + 1 < toks.len()
                                && pas_is_op(&toks[i], "^")
                                && pas_is_op(&toks[i + 1], "(")
                            {
                                i += 1;
                            }
                            if i < toks.len() && pas_is_op(&toks[i], "(") {
                                if let Some(c2) = pas_close(toks, i) {
                                    let args2 = pas_args_value(&toks[i + 1..c2]);
                                    call_val = format!("[\"c\",0,{call_val},[{args2}]]");
                                    i = c2 + 1;
                                    continue;
                                }
                            }
                            if i + 1 < toks.len()
                                && pas_is_op(&toks[i], ".")
                                && toks[i + 1].kind == PasKind::Ident
                            {
                                if i + 2 < toks.len() && pas_is_op(&toks[i + 2], "(") {
                                    if let Some(c2) = pas_close(toks, i + 2) {
                                        let args2 = pas_args_value(&toks[i + 3..c2]);
                                        call_val = format!("[\"c\",0,{call_val},[{args2}]]");
                                        i = c2 + 1;
                                        continue;
                                    }
                                }
                                i += 2;
                                continue;
                            }
                            break;
                        }
                        items.push(call_val);
                        items.extend(sub_items);
                        continue;
                    }
                }
                for seg in &segs {
                    let mut name = String::from("[\"n\",");
                    push_string(&mut name, seg);
                    name.push(']');
                    items.push(name);
                }
                if segs.len() >= 2 {
                    let mut name = String::from("[\"n\",");
                    push_string(&mut name, &segs.join("."));
                    name.push(']');
                    items.push(name);
                }
                items.extend(sub_items);
                i = j;
            }
            PasKind::Op => match tok.text.as_ref() {
                "(" | "[" => match pas_close(toks, i) {
                    Some(close) => {
                        items.push(pas_tuple(pas_expr_items(&toks[i + 1..close])));
                        i = close + 1;
                    }
                    None => i += 1,
                },
                _ => i += 1,
            },
        }
    }
    items
}

fn pas_expr_value(toks: &[PasTok]) -> String {
    pas_merge(pas_expr_items(toks))
}

fn pas_args_value(toks: &[PasTok]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op {
            continue;
        }
        match tok.text.as_ref() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "," if depth == 0 => {
                parts.push(pas_expr_value(&toks[start..i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < toks.len() {
        parts.push(pas_expr_value(&toks[start..]));
    }
    parts.join(",")
}

fn pas_merge(items: Vec<String>) -> String {
    match items.len() {
        0 => "0".to_string(),
        1 => items.into_iter().next().unwrap(),
        _ => format!("[\"m\",[{}]]", items.join(",")),
    }
}

fn pas_tuple(items: Vec<String>) -> String {
    match items.len() {
        0 => "0".to_string(),
        1 => items.into_iter().next().unwrap(),
        _ => format!("[\"t\",[{}]]", items.join(",")),
    }
}

/// The index of the delimiter closing the one opened at `open`.
fn pas_close(toks: &[PasTok], open: usize) -> Option<usize> {
    let (o, c) = match toks.get(open)?.text.as_ref() {
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        _ => return None,
    };
    let mut depth = 0i32;
    for i in open..toks.len() {
        if toks[i].kind != PasKind::Op {
            continue;
        }
        if toks[i].text.as_ref() == o {
            depth += 1;
        } else if toks[i].text.as_ref() == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn pas_split_statements(tokens: &[PasTok]) -> Vec<&[PasTok]> {
    let (mut stmts, mut start, mut stack): (Vec<&[PasTok]>, usize, Vec<u8>) =
        (Vec::with_capacity(tokens.len() / 8 + 1), 0usize, Vec::with_capacity(16));
    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_ref() {
                "(" => stack.push(b'('),
                "[" => stack.push(b'['),
                ")" => {
                    if let Some(pos) = stack.iter().rposition(|&b| b == b'(') {
                        stack.truncate(pos);
                    }
                }
                "]" => {
                    if let Some(pos) = stack.iter().rposition(|&b| b == b'[') {
                        stack.truncate(pos);
                    }
                }
                ";" if stack.is_empty() => {
                    if start < i {
                        stmts.push(&tokens[start..i]);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < tokens.len() {
        stmts.push(&tokens[start..]);
    }
    stmts
}

#[inline]
fn pas_is_op(tok: &PasTok, op: &str) -> bool {
    tok.kind == PasKind::Op && tok.text.as_ref() == op
}

fn pas_is_receiver_group(inner: &[PasTok]) -> bool {
    if inner.is_empty() {
        return false;
    }
    let mut i = 0usize;
    while i < inner.len() {
        let tok = &inner[i];
        if tok.kind == PasKind::Ident || pas_is_op(tok, ".") {
            i += 1;
        } else if pas_is_op(tok, "(") || pas_is_op(tok, "[") {
            let (open, close) = if pas_is_op(tok, "(") { ("(", ")") } else { ("[", "]") };
            let mut depth = 0i32;
            while i < inner.len() {
                if pas_is_op(&inner[i], open) {
                    depth += 1;
                } else if pas_is_op(&inner[i], close) {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            if depth != 0 {
                return false;
            }
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn pas_target_path(toks: &[PasTok]) -> Option<String> {
    let (mut end, mut depth) = (toks.len(), 0i32);
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_ref() {
                "(" | "[" | "<" => depth += 1,
                ")" | "]" | ">" => depth -= 1,
                ":" if depth == 0 => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
    }
    let toks = &toks[..end];
    let mut at = toks.len();
    if toks.last().is_some_and(|t| pas_is_op(t, "]")) {
        let (mut d, mut open) = (0i32, None);
        for i in (0..toks.len()).rev() {
            if pas_is_op(&toks[i], "]") {
                d += 1;
            } else if pas_is_op(&toks[i], "[") {
                d -= 1;
                if d == 0 {
                    open = Some(i);
                    break;
                }
            }
        }
        at = open?;
        if at > 0
            && (at == 1 || !pas_is_op(&toks[at - 2], "."))
            && toks[at - 1].kind == PasKind::Ident
            && matches!(toks[at - 1].text.as_ref(), "const" | "var")
        {
            return None;
        }
    }
    let mut start = at;
    while start > 0 {
        if pas_is_op(&toks[start - 1], ")") && start < toks.len() && pas_is_op(&toks[start], ".") {
            let (mut d, mut open, mut idx) = (0i32, None, start - 1);
            loop {
                if pas_is_op(&toks[idx], ")") {
                    d += 1;
                } else if pas_is_op(&toks[idx], "(") {
                    d -= 1;
                    if d == 0 {
                        open = Some(idx);
                        break;
                    }
                }
                if idx == 0 {
                    break;
                }
                idx -= 1;
            }
            match open {
                Some(idx) => {
                    let is_call = idx > 0
                        && (toks[idx - 1].kind == PasKind::Ident
                            || pas_is_op(&toks[idx - 1], ")")
                            || pas_is_op(&toks[idx - 1], "]"));
                    if is_call || !pas_is_receiver_group(&toks[idx + 1..start - 1]) {
                        break;
                    }
                    start = idx;
                }
                None => break,
            }
            continue;
        }
        if pas_is_op(&toks[start - 1], "]") {
            let (mut d, mut idx) = (0i32, start - 1);
            loop {
                if pas_is_op(&toks[idx], "]") {
                    d += 1;
                } else if pas_is_op(&toks[idx], "[") {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                if idx == 0 {
                    break;
                }
                idx -= 1;
            }
            start = idx;
            continue;
        }
        let tok = &toks[start - 1];
        let joins = pas_is_op(tok, ".");
        if tok.kind == PasKind::Ident
            && start != at
            && !pas_is_op(&toks[start], "[")
            && !pas_is_op(&toks[start], ".")
        {
            break;
        }
        if tok.kind != PasKind::Ident && !joins {
            break;
        }
        start -= 1;
    }
    let (mut path, mut idx) = (String::new(), start);
    while idx < at {
        let tok = &toks[idx];
        if pas_is_op(tok, "[") {
            let mut d = 0i32;
            while idx < at {
                if pas_is_op(&toks[idx], "[") {
                    d += 1;
                } else if pas_is_op(&toks[idx], "]") {
                    d -= 1;
                    if d == 0 {
                        idx += 1;
                        break;
                    }
                }
                idx += 1;
            }
            continue;
        }
        idx += 1;
        if tok.kind == PasKind::Ident {
            path.push_str(if tok.text.as_ref() == "this" { "self" } else { tok.text.as_ref() });
        } else if !pas_is_op(tok, "(") && !pas_is_op(tok, ")") {
            path.push('.');
        }
    }
    (!path.is_empty()).then_some(path)
}

fn pas_unpack_targets(toks: &[PasTok]) -> Option<Vec<String>> {
    let mut inner = toks;
    while inner
        .first()
        .is_some_and(|t| t.kind == PasKind::Ident && matches!(t.text.as_ref(), "const" | "var"))
    {
        inner = &inner[1..];
    }
    if !inner.iter().any(|t| pas_is_op(t, ",")) {
        return None;
    }
    {
        let (mut d, mut has_top_comma, mut top_colon) = (0i32, false, None);
        for (i, t) in inner.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_ref() {
                    "(" | "[" => d += 1,
                    ")" | "]" => d -= 1,
                    "," if d == 0 => has_top_comma = true,
                    ":" if d == 0 && top_colon.is_none() => top_colon = Some(i),
                    _ => {}
                }
            }
        }
        if !has_top_comma {
            let tail = top_colon.map_or(inner, |c| &inner[c + 1..]);
            if tail.len() >= 3
                && pas_is_op(&tail[0], "(")
                && pas_is_op(&tail[tail.len() - 1], ")")
            {
                inner = &tail[1..tail.len() - 1];
            }
        }
    }
    let (mut targets, mut depth, mut start) = (Vec::new(), 0i32, 0usize);
    let unpack_one = |part: &[PasTok]| -> Vec<String> {
        let (mut d, mut cut) = (0i32, part.len());
        for (i, t) in part.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_ref() {
                    "(" | "[" => d += 1,
                    ")" | "]" => d -= 1,
                    "=" if d == 0 => {
                        cut = i;
                        break;
                    }
                    _ => {}
                }
            }
        }
        let lhs = &part[..cut];
        let (mut colon, mut cd) = (None, 0i32);
        for (i, t) in lhs.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_ref() {
                    "(" | "[" => cd += 1,
                    ")" | "]" => cd -= 1,
                    ":" if cd == 0 => colon = Some(i),
                    _ => {}
                }
            }
        }
        let slice = colon.map_or(lhs, |at| &lhs[at + 1..]);
        pas_target_path(slice)
            .filter(|b| !matches!(b.as_str(), "true" | "false" | "null"))
            .into_iter()
            .collect()
    };
    for (i, t) in inner.iter().enumerate() {
        if t.kind == PasKind::Op {
            match t.text.as_ref() {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "," if depth == 0 => {
                    targets.extend(unpack_one(&inner[start..i]));
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    targets.extend(unpack_one(&inner[start..]));
    Some(targets)
}

fn pas_top_level_assign(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op {
            continue;
        }
        match tok.text.as_ref() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "=" if depth == 0 && i > 0 && toks[i - 1].kind == PasKind::Op && toks[i - 1].text.ends_with('.') => {
                continue
            }
            "=" | ":=" | "+=" | "-=" | "*=" | "/=" if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// Pre-computed value parts for a statement so `write_json` can emit events
/// for multiple owning symbols without re-scanning tokens or rebuilding the
/// identifier set.
struct PasValParts {
    zeros: usize,
    calls: usize,
    items_json: String,
}

impl PasValParts {
    fn write_json(&self, out: &mut String, safe_idx: usize, v2: bool) {
        out.push_str("[\"m\",[");
        let z_cap = if v2 { 8192 } else { 512 };
        for zi in 0..self.zeros.min(z_cap) {
            if zi > 0 {
                out.push(',');
            }
            out.push('0');
        }
        let c_cap = if v2 { 256 } else { 128 };
        let n_calls = self.calls.min(c_cap);
        if n_calls > 0 {
            let mut atom = String::with_capacity(24);
            if v2 {
                let _ = write!(atom, ",[\"c\",{safe_idx},0,[0]]");
            } else {
                let _ = write!(atom, ",[\"c\",{safe_idx},0,[]]");
            }
            for _ in 0..n_calls {
                out.push_str(&atom);
            }
        }
        out.push_str(&self.items_json);
        out.push_str("]]");
    }
}

fn pas_collect_value_parts(toks: &[PasTok], v2: bool) -> PasValParts {
    let mut items_json = String::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let (mut zeros, mut calls, mut i) = (1usize, 0usize, 0usize);
    let mut segs: Vec<&str> = Vec::with_capacity(8);
    let mut join_buf = String::new();

    let mut push_name = |nm: &str| {
        if !nm.is_empty() && !seen_names.contains(nm) {
            seen_names.insert(nm.to_string());
            items_json.push_str(",[\"n\",");
            push_string(&mut items_json, nm);
            items_json.push(']');
        }
    };

    while i < toks.len() {
        match toks[i].kind {
            PasKind::Num | PasKind::Str => {
                zeros += 1;
                i += 1;
            }
            PasKind::Op => {
                let t = toks[i].text.as_ref();
                if t == "(" || (v2 && t == "[") {
                    calls += 1;
                }
                i += 1;
            }
            PasKind::Ident => {
                segs.clear();
                segs.push(toks[i].text.as_ref());
                let mut j = i + 1;
                while j + 1 < toks.len()
                    && pas_is_op(&toks[j], ".")
                    && toks[j + 1].kind == PasKind::Ident
                {
                    segs.push(toks[j + 1].text.as_ref());
                    j += 2;
                }
                for &seg in &segs {
                    push_name(seg);
                    if seg == "this" {
                        push_name("self");
                    }
                }
                if v2 {
                    for a in 0..segs.len() {
                        join_buf.clear();
                        join_buf.push_str(segs[a]);
                        for b in (a + 1)..segs.len() {
                            join_buf.push('.');
                            join_buf.push_str(segs[b]);
                            push_name(&join_buf);
                            if a == 0 && segs[0] == "this" {
                                let self_path = format!("self{}", &join_buf[4..]);
                                push_name(&self_path);
                            }
                        }
                    }
                } else if segs.len() >= 2 {
                    join_buf.clear();
                    for (si, &seg) in segs.iter().enumerate() {
                        if si > 0 {
                            join_buf.push('.');
                        }
                        join_buf.push_str(seg);
                    }
                    push_name(&join_buf);
                    if segs[0] == "this" {
                        let self_path = format!("self{}", &join_buf[4..]);
                        push_name(&self_path);
                    }
                }
                i = j;
            }
        }
    }
    PasValParts {
        zeros,
        calls,
        items_json,
    }
}

const PAS_OPS3: [&str; 10] = [
    "===", "!==", "...", "**=", "//=", ">>=", "<<=", "&&=", "||=", "??=",
];
const PAS_OPS2: [&str; 28] = [
    "==", "!=", "<=", ">=", "=>", "->", "::", ":=", "+=", "-=", "*=", "/=", "%=", ".=", "|=",
    "&=", "^=", "?.", "&&", "||", "<<", ">>", "**", "//", "=~", "<-", "++", "--",
];
const ASCII_BYTES: &str = "\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\
\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f\
\x20!\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\x7f";

fn pas_lex_tokens_v2(src: &[u8]) -> Vec<PasTok> {
    let (mut out, n, mut pos, mut line) = (Vec::with_capacity(src.len() / 5 + 8), src.len(), 0usize, 1u32);
    if src.starts_with(&[0xEF, 0xBB, 0xBF]) {
        pos = 3;
    }
    if src[pos..].starts_with(b"#!") {
        while pos < n && src[pos] != b'\n' {
            pos += 1;
        }
    }
    while pos < n {
        let b = src[pos];
        if b == b'\n' {
            line += 1;
            pos += 1;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r' | 0x0c) {
            pos += 1;
            continue;
        }
        if b == b'\\' && pos + 1 < n && matches!(src[pos + 1], b'\n' | b'\r') {
            pos += 1;
            if pos < n && src[pos] == b'\r' {
                pos += 1;
            }
            if pos < n && src[pos] == b'\n' {
                line += 1;
                pos += 1;
            }
            continue;
        }
        if b == b'{' {
            pos += 1;
            while pos < n && src[pos] != b'}' {
                if src[pos] == b'\n' {
                    line += 1;
                }
                pos += 1;
            }
            if pos < n {
                pos += 1;
            }
            continue;
        }
        if b == b'(' && pos + 1 < n && src[pos + 1] == b'*' {
            pos += 2;
            while pos < n {
                if pos + 1 < n && src[pos] == b'*' && src[pos + 1] == b')' {
                    pos += 2;
                    break;
                }
                if src[pos] == b'\n' {
                    line += 1;
                }
                pos += 1;
            }
            continue;
        }
        if b == b'/' && pos + 1 < n && src[pos + 1] == b'/' {
            while pos < n && src[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if b == b'\'' {
            let start_line = line;
            pos += 1;
            while pos < n {
                if src[pos] == b'\'' {
                    if pos + 1 < n && src[pos + 1] == b'\'' {
                        pos += 2;
                        continue;
                    }
                    pos += 1;
                    break;
                }
                if src[pos] == b'\n' {
                    break;
                }
                pos += 1;
            }
            out.push(PasTok {
                kind: PasKind::Str,
                text: Cow::Borrowed(""),
                line: start_line,
            });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = pos;
            pos += 1;
            while pos < n
                && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || src[pos] >= 0x80)
            {
                pos += 1;
            }
            let text = String::from_utf8_lossy(&src[start..pos]).to_ascii_lowercase();
            out.push(PasTok {
                kind: PasKind::Ident,
                text: Cow::Owned(text),
                line,
            });
            continue;
        }
        if b.is_ascii_digit() {
            let start_line = line;
            pos += 1;
            while pos < n
                && (src[pos].is_ascii_alphanumeric()
                    || src[pos] == b'_'
                    || (src[pos] == b'.' && pos + 1 < n && src[pos + 1].is_ascii_digit()))
            {
                pos += 1;
            }
            out.push(PasTok {
                kind: PasKind::Num,
                text: Cow::Borrowed(""),
                line: start_line,
            });
            continue;
        }
        let rest = &src[pos..];
        if rest.len() >= 3 {
            if let Some(&op) = PAS_OPS3.iter().find(|op| rest.starts_with(op.as_bytes())) {
                out.push(PasTok {
                    kind: PasKind::Op,
                    text: Cow::Borrowed(op),
                    line,
                });
                pos += 3;
                continue;
            }
        }
        if rest.len() >= 2 {
            if let Some(&op) = PAS_OPS2.iter().find(|op| rest.starts_with(op.as_bytes())) {
                out.push(PasTok {
                    kind: PasKind::Op,
                    text: Cow::Borrowed(op),
                    line,
                });
                pos += 2;
                continue;
            }
        }
        if b < 0x80 {
            let s = &ASCII_BYTES[b as usize..b as usize + 1];
            out.push(PasTok {
                kind: PasKind::Op,
                text: Cow::Borrowed(s),
                line,
            });
            pos += 1;
        } else {
            out.push(PasTok {
                kind: PasKind::Op,
                text: Cow::Owned(String::from_utf8_lossy(&src[pos..pos + 1]).into_owned()),
                line,
            });
            pos += 1;
        }
    }
    out
}

fn pas_is_def_or_uses(stmt: &[PasTok]) -> bool {
    let is_mod = |w: &str| {
        matches!(
            w,
            "export"
                | "default"
                | "public"
                | "private"
                | "protected"
                | "internal"
                | "static"
                | "final"
                | "abstract"
                | "async"
                | "pub"
                | "virtual"
                | "override"
                | "inline"
                | "extern"
                | "sealed"
                | "open"
                | "data"
                | "partial"
                | "local"
                | "declare"
                | "readonly"
                | "unsafe"
                | "pure"
                | "external"
                | "view"
                | "payable"
                | "friend"
                | "rec"
                | "impure"
                | "elemental"
                | "recursive"
                | "shared"
                | "module"
        )
    };
    let mut idx = 0usize;
    while idx < stmt.len() && stmt[idx].kind == PasKind::Ident && is_mod(stmt[idx].text.as_ref()) {
        idx += 1;
        if idx < stmt.len() && pas_is_op(&stmt[idx], "(") {
            let mut d = 0i32;
            while idx < stmt.len() {
                if pas_is_op(&stmt[idx], "(") {
                    d += 1;
                } else if pas_is_op(&stmt[idx], ")") {
                    d -= 1;
                    if d == 0 {
                        idx += 1;
                        break;
                    }
                }
                idx += 1;
            }
        }
    }
    idx < stmt.len()
        && stmt[idx].kind == PasKind::Ident
        && matches!(
            stmt[idx].text.as_ref(),
            "procedure" | "function" | "constructor" | "destructor" | "uses"
        )
}

fn pas_top_level_assign_v2(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op {
            continue;
        }
        match tok.text.as_ref() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "?" if depth == 0
                && found.is_none()
                && !toks.get(i + 1).is_some_and(|t| pas_is_op(t, ":")) =>
            {
                return None
            }
            ".=" if depth == 0 && i > 0 && pas_is_op(&toks[i - 1], ".") => continue,
            "=" if depth == 0
                && i > 0
                && toks[i - 1].kind == PasKind::Op
                && toks[i - 1].text.ends_with('.') =>
            {
                continue
            }
            "=" | ":=" | "+=" | "-=" | ".=" | "|=" | "||=" | "&&=" | "??=" | "<-" | "*="
            | "/=" | "%=" | "&=" | "^=" | "<<=" | ">>="
                if depth == 0 && found.is_none() =>
            {
                found = Some(i)
            }
            _ => {}
        }
    }
    found
}

fn pas_owner_syms(owners: &[(usize, usize, Option<usize>)], ln32: u32) -> Vec<usize> {
    let idx = (ln32 as usize).min(owners.len().saturating_sub(1));
    let (inner_sym, orig_inner_sym, last_open) = owners[idx];
    let mut target_syms = Vec::with_capacity(4);
    target_syms.push(0);
    if orig_inner_sym != 0 && !target_syms.contains(&orig_inner_sym) {
        target_syms.push(orig_inner_sym);
    }
    if inner_sym != 0 && !target_syms.contains(&inner_sym) {
        target_syms.push(inner_sym);
    }
    if let Some(last_si) = last_open {
        if !target_syms.contains(&last_si) {
            target_syms.push(last_si);
        }
    }
    target_syms
}

fn pas_emit_stmt_events_direct(
    s: &[PasTok],
    ln32: u32,
    target_syms: &[usize],
    safe_call_idx: &[usize],
    symbols: &mut [Symbol],
    ev_buf: &mut String,
) {
    if s[0].kind == PasKind::Ident && s[0].text.as_ref() == "return" {
        let parts = pas_collect_value_parts(&s[1..], true);
        for &tsi in target_syms {
            ev_buf.clear();
            let _ = write!(ev_buf, "[\"r\",{ln32},");
            parts.write_json(ev_buf, safe_call_idx[tsi], true);
            ev_buf.push(']');
            append_event(&mut symbols[tsi], ev_buf);
        }
        return;
    }
    if let Some(eq) = pas_top_level_assign_v2(s) {
        let names = pas_unpack_targets(&s[..eq])
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
        let parts = pas_collect_value_parts(s, true);
        for &tsi in target_syms {
            let sidx = safe_call_idx[tsi];
            if !names.is_empty() {
                ev_buf.clear();
                let _ = write!(ev_buf, "[\"a\",{ln32},[");
                for (ni, nm) in names.iter().enumerate() {
                    if ni > 0 {
                        ev_buf.push(',');
                    }
                    push_string(ev_buf, nm);
                }
                ev_buf.push_str("],");
                parts.write_json(ev_buf, sidx, true);
                ev_buf.push_str(",0]");
                append_event(&mut symbols[tsi], ev_buf);
            }
            ev_buf.clear();
            let _ = write!(ev_buf, "[\"x\",{ln32},");
            parts.write_json(ev_buf, sidx, true);
            ev_buf.push_str(",0]");
            append_event(&mut symbols[tsi], ev_buf);
        }
    } else {
        let parts = pas_collect_value_parts(s, true);
        for &tsi in target_syms {
            ev_buf.clear();
            let _ = write!(ev_buf, "[\"x\",{ln32},");
            parts.write_json(ev_buf, safe_call_idx[tsi], true);
            ev_buf.push_str(",0]");
            append_event(&mut symbols[tsi], ev_buf);
        }
    }
}

/// Parses unit names from a stripped, lowercased Pascal `uses` body (between
/// `uses` and `;`). Joins whitespace around `.` so dotted unit names split by
/// inline comments or newlines stay intact, splits directive-separated branch
/// names (`{$ifdef X}a{$else}b{$endif}`), stops before `in '...'` paths, and
/// strips leading `&` keyword-escape prefixes (`&procedure`).
fn pascal_uses_units(body: &str) -> Vec<String> {
    let mut joined = String::with_capacity(body.len());
    for ch in body.chars() {
        if ch == '.' {
            while joined.ends_with(|c: char| c.is_ascii_whitespace()) {
                joined.pop();
            }
            joined.push('.');
        } else if ch.is_ascii_whitespace() && joined.ends_with('.') {
            continue;
        } else {
            joined.push(ch);
        }
    }
    let mut out = Vec::new();
    for seg in joined.split(',') {
        for tok in seg.split_whitespace() {
            if tok == "in" || tok.starts_with('\'') {
                break;
            }
            let raw = tok.strip_prefix('&').unwrap_or(tok);
            let mod_nm: String = raw
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                .collect();
            let mod_nm = mod_nm.trim_matches('.').to_string();
            if !mod_nm.is_empty()
                && (mod_nm.as_bytes()[0].is_ascii_alphabetic() || mod_nm.as_bytes()[0] == b'_')
            {
                out.push(mod_nm);
            }
        }
    }
    out
}

#[cfg(test)]
mod pascal_uses_tests {
    use super::{pas_lex_tokens_v2, pascal_uses_units, PasKind};
    use std::borrow::Cow;

    #[test]
    fn directive_split_branches_keep_both_units() {
        // Mirrors `{$ifdef FPC_USE_LIBC}initc{$ELSE}Syscall{$ENDIF}, unixutil;`
        assert_eq!(
            pascal_uses_units("initc  syscall , unixutil"),
            vec!["initc", "syscall", "unixutil"]
        );
    }

    #[test]
    fn ampersand_escaped_keyword_unit_is_kept() {
        assert_eq!(pascal_uses_units("&procedure"), vec!["procedure"]);
    }

    #[test]
    fn multiline_comment_split_dotted_unit_is_joined() {
        // Mirrors `unitdots{...}.nsA{...}\n  .nsAA{...}.nsAAA;`
        assert_eq!(
            pascal_uses_units("dot, unitdots .nsa   .nsaa .nsaaa"),
            vec!["dot", "unitdots.nsa.nsaa.nsaaa"]
        );
    }

    #[test]
    fn in_path_specifier_does_not_emit_extra_unit() {
        assert_eq!(
            pascal_uses_units("myunit in 'sub/myunit.pas', other"),
            vec!["myunit", "other"]
        );
    }

    #[test]
    fn tokenizer_borrows_static_ops_without_alloc() {
        assert_eq!(super::ASCII_BYTES.len(), 128);
        for b in 0u8..128 {
            assert_eq!(super::ASCII_BYTES.as_bytes()[b as usize], b);
        }
        let toks = pas_lex_tokens_v2(b"x := foo(1, 'a');");
        let ops: Vec<&PasKind> = toks
            .iter()
            .filter(|t| t.kind == PasKind::Op)
            .map(|t| {
                assert!(matches!(t.text, Cow::Borrowed(_)));
                &t.kind
            })
            .collect();
        assert_eq!(ops.len(), 5);
    }
}
