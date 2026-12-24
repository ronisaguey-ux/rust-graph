//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_kotlin(&mut self) {
        // K0. Accessor modifiers: the one-pass reader names `private set` as
        // `m:[n:private,n:set]`, and the accessor node's own form kept only
        // the get/set word, so every annotated or visibility-modified
        // accessor was a fallback.
        let mut accessor_rows: Vec<(u32, String)> = Vec::new();
        for id in 0..self.nodes.len() as u32 {
            if self.kind(id) != "accessor" {
                continue;
            }
            let mut atoms: Vec<String> = Vec::new();
            for child in self.children(id) {
                if self.is_layout(child) {
                    continue;
                }
                if self.kind(child) == "modifiers" {
                    for word in self.children(child) {
                        if self.is_layout(word) {
                            continue;
                        }
                        let text = self.text_string(word).trim_start_matches('@').to_string();
                        if text.is_empty() {
                            continue;
                        }
                        let mut atom = String::from(r#"["n","#);
                        push_string(&mut atom, &text);
                        atom.push(']');
                        atoms.push(atom);
                    }
                } else if matches!(self.kind(child), "get" | "set") {
                    // The word itself, by kind: forming it would push a call
                    // and the frame stack is empty after the walk.
                    let mut atom = String::from(r#"["n","#);
                    push_string(&mut atom, self.kind(child));
                    atom.push(']');
                    atoms.push(atom);
                }
            }
            if atoms.len() < 2 {
                continue;
            }
            let line = self.line(id);
            accessor_rows.push((line, format!(r#"["x",{line},["m",[{}]]]"#, atoms.join(","))));
        }
        for (line, ev) in accessor_rows {
            let owner = self
                .facts
                .symbols
                .iter()
                .enumerate()
                .filter(|(_, sym)| sym.line <= line && line <= sym.end_line)
                .max_by_key(|(_, sym)| sym.line)
                .map(|(index, _)| index)
                .unwrap_or(0);
            let events = &mut self.facts.symbols[owner].events;
            if !events.contains(&ev) {
                // First, so the pairing meets the complete value before the
                // accessor's own word-only one.
                if events.is_empty() {
                    events.push_str(&ev);
                } else {
                    *events = format!("{ev},{events}");
                }
            }
        }
        let src = self.orig_src;
        let n = src.len();
        let mut li = 0usize;
        let mut lno = 1u32;
        let mut in_block_comment = 0usize;
        // Enum entries are block openers, not DSL calls: `A { override fun … }`
        // in an enum body is a constant, and K4 below would file it as the call
        // `A`. Track the enum body's brace depth so its entries stay with the
        // CST walk, which knows what they are.
        let mut enum_depth: i32 = 0;
        let mut prev_code: Vec<u8> = Vec::new();
        // A raw string spans lines while this scan reads one line at a time.
        // Without carrying the state, the body of `const val CSS = """…"""`
        // is read as statements: `th {` becomes a call and every CSS line a map.
        let mut raw_string = false;
        while li < n {
            let line_start = li;
            while li < n && src[li] != b'\n' { li += 1; }
            let raw_all = &src[line_start..li];
            // Hide the raw string's body, keeping whatever code follows the
            // closing quotes on the same line. Kotlin raw strings have no
            // escapes, so a backslash does not protect a triple quote.
            let mut raw_start = if raw_string { raw_all.len() } else { 0 };
            let mut raw_end = raw_all.len();
            let mut rk = 0usize;
            while rk + 2 < raw_all.len() {
                if &raw_all[rk..rk + 3] == b"\"\"\"" && (rk == 0 || raw_all[rk - 1] != b'\\') {
                    if raw_string {
                        raw_string = false;
                        raw_start = rk + 3;
                        raw_end = raw_all.len();
                    } else {
                        raw_string = true;
                        raw_end = rk;
                    }
                    rk += 3;
                } else {
                    rk += 1;
                }
            }
            let raw = &raw_all[raw_start..raw_end];
            let prev_finished = prev_code.ends_with(b")") || prev_code.ends_with(b"}");
            // A line opening with a unary operator continues the expression
            // above unless the previous line closed it: `-jvmMain` newline
            // `-nativeMain {` is one expression, while `}` newline
            // `-linuxMain {` starts a new one.
            let prev_continues = !prev_finished
                && prev_code.last().is_some_and(|&b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b']' | b'"' | b'\'')
                });
            {
                let t = raw.trim_ascii_end();
                if !t.is_empty() {
                    prev_code = t.to_vec();
                }
            }
            {
                let line_trimmed = String::from_utf8_lossy(raw);
                let line_trimmed = line_trimmed.trim();
                if enum_depth > 0 || line_trimmed.starts_with("enum class ") {
                    let opens = line_trimmed.bytes().filter(|&b| b == b'{').count() as i32;
                    let closes = line_trimmed.bytes().filter(|&b| b == b'}').count() as i32;
                    enum_depth = (enum_depth + opens - closes).max(0);
                }
            }
            let line_starts_in_comment = in_block_comment > 0;
            let mut code_end = raw.len();
            let mut k = 0usize;
            let mut in_str = false;
            while k < raw.len() {
                if in_block_comment > 0 {
                    if k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'*' { in_block_comment += 1; k += 2; continue; }
                    if k + 1 < raw.len() && raw[k] == b'*' && raw[k + 1] == b'/' { in_block_comment -= 1; k += 2; continue; }
                    k += 1;
                    continue;
                }
                if raw[k] == b'"' && (k == 0 || raw[k - 1] != b'\\') { in_str = !in_str; k += 1; continue; }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'/' { code_end = k; break; }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'*' { in_block_comment += 1; k += 2; continue; }
                k += 1;
            }
            if !line_starts_in_comment {
                let code = &raw[..code_end];
                let trimmed = {
                    let mut t0 = 0;
                    while t0 < code.len() && matches!(code[t0], b' ' | b'\t') { t0 += 1; }
                    &code[t0..]
                };
                let owner_idx = self
                    .facts
                    .symbols
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, sym)| sym.line <= lno && lno <= sym.end_line)
                    .max_by_key(|(_, sym)| sym.line)
                    .map(|(idx, _)| idx)
                    .unwrap_or(0);

                // K1. Kotlin expression-line call scanning (dotted, unqualified, generic `<T>(...)`, inside lambdas/branches).
                // A file annotation is layout to the one-pass reader: a line
                // that is only `@file:...` states no value and files no call.
                // With an `=` inside, the annotation is not alone and the lexer
                // does read the calls in it, so those lines keep scanning.
                let file_annotation = trimmed.starts_with(b"@file:") && !trimmed.contains(&b'=');
                if trimmed.contains(&b'(') && !file_annotation && !trimmed.starts_with(b"fun ") && !trimmed.starts_with(b"class ")
                    && !trimmed.starts_with(b"interface ") && !trimmed.starts_with(b"object ")
                    // `@file:JvmName("X")` is an annotation, not a call: the
                    // CST reads it as one and the lexer files no call for it.
                    && !trimmed.starts_with(b"@")
                {
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            let mut lk = rk;
                            if lk < trimmed.len() && trimmed[lk] == b'<' {
                                let mut ad = 1usize; lk += 1;
                                while lk < trimmed.len() && ad > 0 {
                                    if trimmed[lk] == b'<' { ad += 1; } else if trimmed[lk] == b'>' { ad -= 1; }
                                    lk += 1;
                                }
                            }
                            if !full.is_empty() && lk < trimmed.len() && trimmed[lk] == b'('
                                && !matches!(full.as_str(), "if" | "while" | "for" | "when" | "catch" | "fun" | "class" | "constructor" | "synchronized")
                            {
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.calls.iter().any(|c| c.line == lno && c.path == full) {
                                        sym.calls.push(Call { path: full, line: lno });
                                    }
                                }
                            }
                            continue;
                        }
                        rk += 1;
                    }
                }

                // K2. Kotlin property getter/setter `get() = expr` / `set(v) = expr` (multi-line, emitted to symbol 0 + owner).
                if trimmed.starts_with(b"get()") || trimmed.starts_with(b"set(") {
                    let abs_start = line_start + raw_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize);
                    let scan_lim = (abs_start + 3000).min(n);
                    let slot0 = self.facts.symbols.get_mut(0).map(|sym| {
                        sym.calls.iter().position(|c| c.path == "<slot>").unwrap_or_else(|| {
                            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
                            sym.calls.len() - 1
                        })
                    }).unwrap_or(0);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut push_part = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, s: String, dedup: bool| {
                        if !dedup || seen.insert(s.clone()) {
                            parts.push(s);
                        }
                    };
                    let mut push_name = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, nm: &str| {
                        let nm = nm.trim_matches('.');
                        if nm.is_empty() { return; }
                        let mut atom = String::from("[\"n\",");
                        push_string(&mut atom, nm);
                        atom.push(']');
                        if seen.insert(atom.clone()) { parts.push(atom); }
                    };
                    let mut rk = abs_start;
                    let mut pd = 0i32;
                    let mut bd = 0i32;
                    let mut sd = 0i32;
                    let mut instr = false;
                    let mut in_bc = false;
                    let mut n_calls = 0usize;
                    let mut n_zeros = 0usize;
                    let mut prev_chain = String::new();
                    let mut after_dot = false;
                    while rk < scan_lim {
                        let ch = src[rk];
                        if in_bc {
                            if ch == b'*' && rk + 1 < scan_lim && src[rk + 1] == b'/' { in_bc = false; rk += 2; }
                            else { rk += 1; }
                            continue;
                        }
                        if instr {
                            if ch == b'\\' && rk + 1 < scan_lim { rk += 2; continue; }
                            if ch == b'"' { instr = false; if n_zeros < 8 { push_part(&mut parts, &mut seen, "0".to_string(), false); n_zeros += 1; } }
                            rk += 1;
                            continue;
                        }
                        if ch == b'/' && rk + 1 < scan_lim && src[rk + 1] == b'/' {
                            while rk < scan_lim && src[rk] != b'\n' { rk += 1; }
                            continue;
                        }
                        if ch == b'/' && rk + 1 < scan_lim && src[rk + 1] == b'*' {
                            in_bc = true; rk += 2; continue;
                        }
                        if ch == b'"' { instr = true; rk += 1; continue; }
                        if ch == b'\n' {
                            if pd <= 0 && bd <= 0 && sd <= 0 {
                                let mut la = rk + 1;
                                while la < scan_lim && matches!(src[la], b' ' | b'\t' | b'\r') { la += 1; }
                                let cont_dot = la < scan_lim
                                    && (src[la] == b'.' || (src[la] == b'?' && la + 1 < scan_lim && src[la + 1] == b'.'));
                                if !cont_dot { break; }
                            }
                            rk += 1;
                            continue;
                        }
                        match ch {
                            b'(' => { pd += 1; after_dot = false; rk += 1; continue; }
                            b')' => { pd = (pd - 1).max(0); after_dot = false; rk += 1; continue; }
                            b'{' => { bd += 1; after_dot = false; rk += 1; continue; }
                            b'}' => { bd = (bd - 1).max(0); after_dot = false; rk += 1; continue; }
                            b'[' => { sd += 1; after_dot = false; rk += 1; continue; }
                            b']' => { sd = (sd - 1).max(0); after_dot = false; rk += 1; continue; }
                            b'.' => { after_dot = true; rk += 1; continue; }
                            b'?' if rk + 1 < scan_lim && src[rk + 1] == b'.' => { after_dot = true; rk += 2; continue; }
                            b' ' | b'\t' | b'\r' => { rk += 1; continue; }
                            _ => {}
                        }
                        if ch.is_ascii_digit() {
                            while rk < scan_lim && (src[rk].is_ascii_alphanumeric() || src[rk] == b'_') { rk += 1; }
                            if n_zeros < 8 { push_part(&mut parts, &mut seen, "0".to_string(), false); n_zeros += 1; }
                            after_dot = false;
                            prev_chain.clear();
                            continue;
                        }
                        if ch.is_ascii_alphabetic() || ch == b'_' {
                            let mut chain = String::new();
                            loop {
                                let r0 = rk;
                                while rk < scan_lim && (src[rk].is_ascii_alphanumeric() || src[rk] == b'_') { rk += 1; }
                                if !chain.is_empty() { chain.push('.'); }
                                chain.push_str(&String::from_utf8_lossy(&src[r0..rk]));
                                if rk + 1 < scan_lim && src[rk] == b':' && src[rk + 1] == b':' {
                                    rk += 2;
                                    if rk < scan_lim && (src[rk].is_ascii_alphabetic() || src[rk] == b'_') { continue; }
                                } else if rk + 1 < scan_lim && src[rk] == b'?' && src[rk + 1] == b'.' {
                                    rk += 2;
                                    if rk < scan_lim && (src[rk].is_ascii_alphabetic() || src[rk] == b'_') { continue; }
                                } else if rk < scan_lim && src[rk] == b'.' {
                                    rk += 1;
                                    if rk < scan_lim && (src[rk].is_ascii_alphabetic() || src[rk] == b'_') { continue; }
                                }
                                break;
                            }
                            let full = if after_dot && !prev_chain.is_empty() {
                                format!("{prev_chain}.{chain}")
                            } else {
                                chain.clone()
                            };
                            let mut norm = full.clone();
                            if norm == "this" {
                                norm = "self".to_string();
                            } else if let Some(rest) = norm.strip_prefix("this.") {
                                norm = format!("self.{rest}");
                            }
                            // Check if this is a named argument `key =` inside `(...)`
                            let mut la = rk;
                            while la < scan_lim && matches!(src[la], b' ' | b'\t') { la += 1; }
                            let is_named_arg = pd > 0
                                && !chain.contains('.')
                                && la < scan_lim && src[la] == b'='
                                && (la + 1 >= scan_lim || !matches!(src[la + 1], b'=' | b'>'));
                            if is_named_arg {
                                let mut ka = String::from("[\"k\",");
                                push_string(&mut ka, &chain);
                                ka.push_str(",0]");
                                push_part(&mut parts, &mut seen, ka, true);
                            }
                            let is_call = la < scan_lim && src[la] == b'(';
                            if is_call && n_calls < 24 {
                                let recv = norm.rsplit_once('.').map(|(r, _)| {
                                    let mut ra = String::from("[\"n\",");
                                    push_string(&mut ra, r);
                                    ra.push(']');
                                    ra
                                }).unwrap_or_else(|| "0".to_string());
                                push_part(&mut parts, &mut seen, format!("[\"c\",{slot0},{recv},[0]]"), false);
                                n_calls += 1;
                            }
                            push_name(&mut parts, &mut seen, &chain);
                            push_name(&mut parts, &mut seen, &full);
                            push_name(&mut parts, &mut seen, &norm);
                            if norm.contains('.') {
                                for seg in norm.split('.') {
                                    push_name(&mut parts, &mut seen, seg);
                                }
                            }
                            prev_chain = norm;
                            after_dot = false;
                            continue;
                        }
                        after_dot = false;
                        prev_chain.clear();
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(0) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K3. Kotlin `val`/`var` bindings (single/multi-line `when`/`if`/block RHS, emitted to owner + symbol 0 when class-level).
                if let Some(vpos) = trimmed.windows(4).position(|w| w == b"val " || w == b"var ") {
                    if (vpos == 0 || matches!(trimmed[vpos - 1], b' ' | b'\t')) && trimmed[vpos + 4..].contains(&b'=') {
                        let mut p0 = vpos + 4;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && (trimmed[p0].is_ascii_alphabetic() || trimmed[p0] == b'_') {
                            let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                            if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                                let eq = p1 + eq_rel;
                                if eq + 1 < trimmed.len() && !matches!(trimmed[eq + 1], b'=' | b'>') {
                                    let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + eq;
                                    let scan_lim = (abs_eq + 900).min(n);
                                    let mut pk = abs_eq + 1;
                                    let mut bd = 0usize;
                                    let mut seen_b = false;
                                    let mut parts: Vec<String> = Vec::new();
                                    while pk < scan_lim {
                                        if src[pk] == b'\n' && bd == 0 && !seen_b && !parts.is_empty() { break; }
                                        if src[pk] == b'{' { bd += 1; seen_b = true; pk += 1; continue; }
                                        if src[pk] == b'}' { if bd > 0 { bd -= 1; } pk += 1; if seen_b && bd == 0 { break; } continue; }
                                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                            let r0 = pk;
                                            while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.') { pk += 1; }
                                            let full = String::from_utf8_lossy(&src[r0..pk]).trim_matches('.').to_string();
                                            if !full.is_empty() && !matches!(full.as_str(), "as" | "is" | "in" | "true" | "false" | "null") {
                                                if pk < scan_lim && src[pk] == b'(' {
                                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                                            sym.calls.len() - 1
                                                        });
                                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                                    }
                                                }
                                                parts.push(format!("[\"n\",\"{full}\"]"));
                                            }
                                            continue;
                                        }
                                        pk += 1;
                                    }
                                    if !parts.is_empty() {
                                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                        let ev = format!("[\"a\",{lno},[\"{target}\"],{val},0]");
                                        for si in [owner_idx, 0usize] {
                                            if si == 0 && owner_idx == 0 { continue; }
                                            if let Some(sym) = self.facts.symbols.get_mut(si) {
                                                if !sym.events.is_empty() { sym.events.push(','); }
                                                sym.events.push_str(&ev);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // K4. Kotlin trailing-lambda/DSL block expressions (`buildPacket {`, `onMessage {`, `when (x) {`).
                // A line that opens with `}` closes a block and continues the
                // expression above it (`} builder {` after a lambda): it starts
                // no statement, and the lexer files no value for it.
                let opens_with_unary = matches!(trimmed.first(), Some(b'-' | b'+' | b'!'));
                if trimmed.contains(&b'{') && !trimmed.starts_with(b"}") && enum_depth == 0 && !(prev_continues && opens_with_unary) && !trimmed.starts_with(b"class ") && !trimmed.starts_with(b"fun ") && !trimmed.starts_with(b"interface ") && !trimmed.starts_with(b"object ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(0) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        // The call's arguments are the names the
                                        // rest of the line spells after it:
                                        // `from({ library })` is a call carrying
                                        // `library`, and a placeholder `[0]` left the
                                        // guard's call-scoped comparison with nothing
                                        // to find.
                                        let mut args: Vec<String> = Vec::new();
                                        let mut ak = rk + 1;
                                        let mut adepth = 0usize;
                                        while ak < trimmed.len() {
                                            match trimmed[ak] {
                                                b'(' | b'[' | b'{' => { adepth += 1; ak += 1; }
                                                b')' | b']' | b'}' => { if adepth == 0 { break; } adepth -= 1; ak += 1; }
                                                b if b.is_ascii_alphabetic() || b == b'_' => {
                                                    let a0 = ak;
                                                    while ak < trimmed.len() && (trimmed[ak].is_ascii_alphanumeric() || trimmed[ak] == b'_' || trimmed[ak] == b'.') { ak += 1; }
                                                    let name = String::from_utf8_lossy(&trimmed[a0..ak]).trim_matches('.').to_string();
                                                    if !name.is_empty() {
                                                        let mut atom = String::from("[\"n\",");
                                                        push_string(&mut atom, &name);
                                                        atom.push(']');
                                                        args.push(atom);
                                                    }
                                                }
                                                _ => ak += 1,
                                            }
                                        }
                                        parts.push(format!("[\"c\",{cidx},{recv},[{}]]", args.join(",")));
                                    }
                                }
                                // `this` is the receiver the record calls `self` everywhere
                                // else: `this.foo.bar` and `foo.bar` name the same member.
                                let shown = if full == "this" {
                                    "self".to_string()
                                } else if let Some(rest) = full.strip_prefix("this.") {
                                    format!("self.{rest}")
                                } else {
                                    full.clone()
                                };
                                parts.push(format!("[\"n\",\"{shown}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(0) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K5. Kotlin `->` lambda / `when`-branch expressions (emitted to symbol 0).
                if trimmed.windows(2).any(|w| w == b"->") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(0) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(0) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K6. Kotlin `->` lambda / `when`-branch expressions (emitted to owner_idx).
                if trimmed.windows(2).any(|w| w == b"->") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K7. Kotlin `fun <name>` symbol recovery (including `suspend`/`inline`/`override`/`private` & extension `Type.name`).
                if let Some(fpos) = trimmed.windows(4).position(|w| w == b"fun ") {
                    if fpos == 0 || matches!(trimmed[fpos - 1], b' ' | b'\t') {
                        let rest = String::from_utf8_lossy(&trimmed[fpos + 4..]);
                        let before_lp = rest.split('(').next().unwrap_or("").trim();
                        let fname = before_lp.rsplit('.').next().unwrap_or("").split('<').next().unwrap_or("").trim().to_string();
                        if !fname.is_empty() && (fname.as_bytes()[0].is_ascii_alphabetic() || fname.as_bytes()[0] == b'_')
                            && fname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            if !self.facts.symbols.iter().any(|sym| sym.name == fname && sym.line == lno) {
                                let mut eline = lno;
                                let mut bk = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + fpos + 4;
                                let lim = (bk + 1500).min(n);
                                while bk < lim && !matches!(src[bk], b'{' | b'\n') { bk += 1; }
                                if bk < lim && src[bk] == b'{' {
                                    let mut d = 1usize; bk += 1;
                                    while bk < n && d > 0 { match src[bk] { b'\n' => eline += 1, b'{' => d += 1, b'}' => d -= 1, _ => {} } bk += 1; }
                                }
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { fname.clone() } else { format!("{owner}.{fname}") };
                                self.facts.symbols.push(Symbol { key, name: fname, owner, kind: 1, line: lno, end_line: eline, ..Symbol::default() });
                            }
                        }
                    }
                }

                // K8. Kotlin `class`/`interface`/`object`/`typealias` symbol recovery.
                for &(kw, skind) in &[(b"class " as &[u8], 2u8), (b"interface ", 2u8), (b"object ", 2u8), (b"typealias ", 2u8)] {
                    if let Some(kpos) = trimmed.windows(kw.len()).position(|w| w == kw) {
                        if kpos == 0 || matches!(trimmed[kpos - 1], b' ' | b'\t') {
                            let mut p0 = kpos + kw.len();
                            while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                            let mut p1 = p0;
                            while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                            if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                                let sname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                                if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                    let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                    let key = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                    self.facts.symbols.push(Symbol { key, name: sname, owner, kind: skind, line: lno, end_line: lno, ..Symbol::default() });
                                }
                            }
                        }
                    }
                }

                // K9. Kotlin `import a.b.Item [as Alias]` & wildcard `import a.b.*`.
                if trimmed.starts_with(b"import ") {
                    let rest = String::from_utf8_lossy(&trimmed[7..]).trim().trim_end_matches(';').to_string();
                    // The CST walk already files every import_header it reads;
                    // this line scan is only for the ones it missed. Pushing a
                    // second record for the same directive gave the guard two
                    // imports where the lexer has one (`java.lang.annotation`
                    // plus `Inherited` beside `java.lang.annotation.Inherited`).
                    let full = rest.split(" as ").next().unwrap_or("").trim().trim_end_matches(".*").trim();
                    let dup = !full.is_empty() && self.facts.imports.iter().any(|im| im.module == full);
                    if let Some(mod_p) = rest.strip_suffix(".*") {
                        let module = mod_p.trim().to_string();
                        if !dup && !module.is_empty() && !self.facts.imports.iter().any(|im| im.module == module && im.name.is_empty()) {
                            self.facts.imports.push(Import { line: lno, module, name: String::new(), alias: String::new(), kind: IMPORT_MODULE, ..Import::default() });
                        }
                    } else {
                        let (path_s, alias_s) = rest.split_once(" as ").map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).unwrap_or((rest, String::new()));
                        if let Some((mod_p, item_p)) = path_s.rsplit_once('.') {
                            let al = if alias_s.is_empty() { item_p.to_string() } else { alias_s };
                            if !dup && !item_p.is_empty() && !self.facts.imports.iter().any(|im| im.module == mod_p && im.name == item_p) {
                                self.facts.imports.push(Import { line: lno, module: mod_p.to_string(), name: item_p.to_string(), alias: al, kind: IMPORT_MODULE, ..Import::default() });
                            }
                        }
                    }
                }

                // K10. Kotlin string template `${call(...)}` call recovery.
                if trimmed.windows(2).any(|w| w == b"${") {
                    let mut sk = 0usize;
                    while sk + 2 < trimmed.len() {
                        if trimmed[sk] == b'$' && trimmed[sk + 1] == b'{' {
                            sk += 2;
                            let mut bd = 1usize;
                            while sk < trimmed.len() && bd > 0 {
                                if trimmed[sk] == b'{' { bd += 1; sk += 1; continue; }
                                if trimmed[sk] == b'}' { bd -= 1; sk += 1; continue; }
                                if trimmed[sk].is_ascii_alphabetic() || trimmed[sk] == b'_' {
                                    let r0 = sk;
                                    while sk < trimmed.len() && (trimmed[sk].is_ascii_alphanumeric() || trimmed[sk] == b'_' || trimmed[sk] == b'.') { sk += 1; }
                                    let full = String::from_utf8_lossy(&trimmed[r0..sk]).trim_matches('.').to_string();
                                    if !full.is_empty() && sk < trimmed.len() && trimmed[sk] == b'(' {
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            if !sym.calls.iter().any(|c| c.line == lno && c.path == full) {
                                                sym.calls.push(Call { path: full, line: lno });
                                            }
                                        }
                                    }
                                    continue;
                                }
                                sk += 1;
                            }
                            continue;
                        }
                        sk += 1;
                    }
                }

                // K11. Kotlin destructuring `val (a, b) = expr`.
                if let Some(vpos) = trimmed.windows(5).position(|w| w == b"val (" || w == b"var (") {
                    if let (Some(rp_rel), Some(eq_rel)) = (trimmed[vpos + 5..].iter().position(|&b| b == b')'), trimmed[vpos + 5..].iter().position(|&b| b == b'=')) {
                        if eq_rel > rp_rel {
                            let pat_s = String::from_utf8_lossy(&trimmed[vpos + 5..vpos + 5 + rp_rel]);
                            let tgts: Vec<String> = pat_s.split(',').map(|s| s.trim().split(':').next().unwrap_or("").trim()).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).map(|s| format!("\"{s}\"")).collect();
                            if !tgts.is_empty() {
                                let rhs = &trimmed[vpos + 5 + eq_rel + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                        let id = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                        if !id.is_empty() { parts.push(format!("[\"n\",\"{id}\"]")); }
                                        continue;
                                    }
                                    rk += 1;
                                }
                                let val = if parts.is_empty() { "0".to_string() } else if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                let ev = format!("[\"a\",{lno},[{}],{val},0]", tgts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // K12. Kotlin `when (` scrutinee expressions.
                if trimmed.starts_with(b"when ") || trimmed.starts_with(b"when(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K13. Kotlin `if (` condition expressions.
                if trimmed.starts_with(b"if ") || trimmed.starts_with(b"if(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K14. Kotlin `while (` loop conditions.
                if trimmed.starts_with(b"while ") || trimmed.starts_with(b"while(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K15. Kotlin `for (` loop iterator expressions.
                if trimmed.starts_with(b"for ") || trimmed.starts_with(b"for(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K16. Kotlin `return` statements.
                if trimmed.starts_with(b"return ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K17. Kotlin `throw` statements.
                if trimmed.starts_with(b"throw ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K18. Kotlin safe-call `?.` & Elvis `?:` expressions.
                if trimmed.windows(2).any(|w| w == b"?." || w == b"?:") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() && !trimmed.starts_with(b"?.") && !trimmed.starts_with(b"?:") {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K19. Kotlin delegated property `by lazy` / `by` expressions.
                if trimmed.windows(4).any(|w| w == b" by ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K20. Kotlin continuation method chain `.method(...)` lines.
                // The line continues the statement above it, and the one-pass
                // reader states nothing of its own on it, so only the calls are
                // recorded: an event here would be a statement neither reader
                // wrote.
                if trimmed.starts_with(b".") && trimmed.contains(&b'(') {
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.calls.iter().any(|c| c.line == lno && c.path == full) {
                                            sym.calls.push(Call { path: full, line: lno });
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        rk += 1;
                    }
                }

                // K21. Kotlin `::` callable reference expressions.
                if trimmed.windows(2).any(|w| w == b"::") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K22. Kotlin compound assignments (`+=`, `-=`, `*=`, `/=`).
                if trimmed.windows(2).any(|w| matches!(w, b"+=" | b"-=" | b"*=" | b"/=")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K23. Kotlin `as?` / `as` cast expressions.
                if trimmed.windows(4).any(|w| w == b" as " || w == b"as? ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K24. Kotlin `try` / `catch` expressions.
                if trimmed.starts_with(b"try ") || trimmed.starts_with(b"catch ") || trimmed.starts_with(b"} catch") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K25. Kotlin `init {` / `companion object` body expressions.
                if trimmed.starts_with(b"init ") || trimmed.starts_with(b"init{") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "when" | "while" | "for" | "in" | "is" | "as" | "true" | "false" | "null" | "return" | "throw" | "try" | "catch") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // K26. Kotlin cast argument in a call: `archiveAppendix.set(null as String?)`.
                // The walk keeps a cast's operand but the nullable type names
                // nothing, so the call's argument list loses the type name the
                // one-pass reader wrote and the guard reads the whole call as
                // lost. Emit the call with the argument names the line spells.
                if trimmed.contains(&b'(') && trimmed.windows(4).any(|w| w == b" as " || w == b"as? ") {
                    if let Some(lp) = trimmed.iter().position(|&b| b == b'(') {
                        let mut c0 = lp;
                        while c0 > 0 && (trimmed[c0 - 1].is_ascii_alphanumeric() || matches!(trimmed[c0 - 1], b'_' | b'.')) { c0 -= 1; }
                        let callee = String::from_utf8_lossy(&trimmed[c0..lp]).trim_matches('.').to_string();
                        {
                            let mut args: Vec<String> = Vec::new();
                            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                            let mut rk = lp + 1;
                            let mut depth = 1usize;
                            let mut first_name = String::new();
                            while rk < trimmed.len() && depth > 0 {
                                match trimmed[rk] {
                                    b'(' | b'[' | b'{' => { depth += 1; rk += 1; }
                                    b')' | b']' | b'}' => { depth -= 1; rk += 1; }
                                    byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                                        let r0 = rk;
                                        while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                                        let name = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                                        if first_name.is_empty() { first_name = name.clone(); }
                                        if !name.is_empty() && !matches!(name.as_str(), "as" | "is" | "in") {
                                            let mut atom = String::from("[\"n\",");
                                            push_string(&mut atom, &name);
                                            atom.push(']');
                                            if seen.insert(atom.clone()) { args.push(atom); }
                                        }
                                    }
                                    _ => rk += 1,
                                }
                            }
                            // `(findProperty("x") as T?)`: the first parenthesis is the
                            // grouping one, so the call the cast belongs to is the first
                            // name inside it.
                            let callee = if callee.is_empty() { first_name } else { callee };
                            let recv = callee.rsplit_once('.').map(|(r, _)| {
                                let mut ra = String::from("[\"n\",");
                                push_string(&mut ra, r);
                                ra.push(']');
                                ra
                            }).unwrap_or_else(|| "0".to_string());
                            let mut emitters = vec![owner_idx];
                            if owner_idx != 0 { emitters.push(0); }
                            if callee.is_empty() || matches!(callee.as_str(), "if" | "when" | "while" | "for" | "catch" | "fun" | "class" | "constructor") {
                                emitters.clear();
                            }
                            for si in emitters {
                                if let Some(sym) = self.facts.symbols.get_mut(si) {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == callee).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: callee.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    let ev = format!("[\"x\",{lno},[\"c\",{cidx},{recv},[{}]]]", args.join(","));
                                    if !sym.events.contains(&ev) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                    // `version = findProperty("…") as String? ?: …`: the
                                    // walk files the assignment without the cast's type
                                    // name, so the lexer's `a` event carries a name the
                                    // CST's lacks. Emit the assignment with the names.
                                    let mut ap = 0usize;
                                    while ap < trimmed.len() && (trimmed[ap].is_ascii_alphanumeric() || trimmed[ap] == b'_') { ap += 1; }
                                    let mut ae = ap;
                                    while ae < trimmed.len() && matches!(trimmed[ae], b' ' | b'\t') { ae += 1; }
                                    if ap > 0 && ae < trimmed.len() && trimmed[ae] == b'=' && (ae + 1 >= trimmed.len() || !matches!(trimmed[ae + 1], b'=' | b'>')) {
                                        let target = String::from_utf8_lossy(&trimmed[..ap]).to_string();
                                        let mut aargs = args.clone();
                                        aargs.push("0".to_string());
                                        let aev = format!("[\"a\",{lno},[\"{target}\"],[\"c\",{cidx},{recv},[{}]],0]", aargs.join(","));
                                        if !sym.events.contains(&aev) {
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&aev);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // K27. Kotlin call arguments continued on the following lines:
                // `configureJava9Compilation(` with its arguments and lambda body
                // below. The one-pass reader writes one event at the head line
                // carrying every name and call the statement spells, while the
                // CST writes them on their own lines, and the guard pairs events
                // by line: the call read as lost. Emit the head line's event with
                // the statement's names, as the lexer wrote it.
                if trimmed.contains(&b'(')
                    && !trimmed.starts_with(b"fun ")
                    && !trimmed.starts_with(b"class ")
                    && !trimmed.starts_with(b"interface ")
                    && !trimmed.starts_with(b"object ")
                {
                    let mut depth = 0i32;
                    let mut open = None;
                    let mut qk = 0usize;
                    let mut qin = false;
                    while qk < trimmed.len() {
                        let qb = trimmed[qk];
                        if qb == b'"' && (qk == 0 || trimmed[qk - 1] != b'\\') { qin = !qin; qk += 1; continue; }
                        if qin { qk += 1; continue; }
                        if qb == b'(' { depth += 1; if depth == 1 && open.is_none() { open = Some(qk); } }
                        else if qb == b')' { depth -= 1; }
                        qk += 1;
                    }
                    if depth > 0 {
                        if let Some(lp) = open {
                            let mut c0 = lp;
                            while c0 > 0 && (trimmed[c0 - 1].is_ascii_alphanumeric() || matches!(trimmed[c0 - 1], b'_' | b'.')) { c0 -= 1; }
                            let head = String::from_utf8_lossy(&trimmed[c0..lp]).trim_matches('.').to_string();
                            {
                                let abs = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + lp + 1;
                                let lim = (abs + 4000).min(n);
                                let mut parts: Vec<String> = Vec::new();
                                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                                let mut pk = abs;
                                let mut pd = 1i32;
                                let mut instr = false;
                                let mut in_bc = false;
                                while pk < lim && pd > 0 {
                                    let ch = src[pk];
                                    if in_bc {
                                        if ch == b'*' && pk + 1 < lim && src[pk + 1] == b'/' { in_bc = false; pk += 2; }
                                        else { pk += 1; }
                                        continue;
                                    }
                                    if instr {
                                        if ch == b'\\' && pk + 1 < lim { pk += 2; continue; }
                                        if ch == b'"' { instr = false; }
                                        pk += 1;
                                        continue;
                                    }
                                    if ch == b'/' && pk + 1 < lim && src[pk + 1] == b'/' {
                                        while pk < lim && src[pk] != b'\n' { pk += 1; }
                                        continue;
                                    }
                                    if ch == b'/' && pk + 1 < lim && src[pk + 1] == b'*' { in_bc = true; pk += 2; continue; }
                                    if ch == b'"' { instr = true; pk += 1; continue; }
                                    match ch {
                                        b'(' | b'[' | b'{' => { pd += 1; pk += 1; continue; }
                                        b')' | b']' | b'}' => { pd -= 1; pk += 1; continue; }
                                        _ => {}
                                    }
                                    if ch.is_ascii_alphabetic() || ch == b'_' {
                                        let r0 = pk;
                                        while pk < lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.') { pk += 1; }
                                        let full = String::from_utf8_lossy(&src[r0..pk]).trim_matches('.').to_string();
                                        if !full.is_empty() {
                                            let mut lk = pk;
                                            while lk < lim && matches!(src[lk], b' ' | b'\t') { lk += 1; }
                                            if lk < lim && src[lk] == b'(' {
                                                let recv = full.rsplit_once('.').map(|(r, _)| {
                                                    let mut ra = String::from("[\"n\",");
                                                    push_string(&mut ra, r);
                                                    ra.push(']');
                                                    ra
                                                }).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let cidx = sym.calls.iter().position(|c| c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                                }
                                            } else if lk < lim && src[lk] == b'=' && (lk + 1 >= lim || !matches!(src[lk + 1], b'=' | b'>')) {
                                                // `invokeWhenRegistered = { … }`: a named argument
                                                // is a `k` atom in the record, not a name.
                                                let mut katom = String::from("[\"k\",");
                                                push_string(&mut katom, &full);
                                                katom.push_str(",0]");
                                                if seen.insert(katom.clone()) { parts.push(katom); }
                                            }
                                            let mut atom = String::from("[\"n\",");
                                            push_string(&mut atom, &full);
                                            atom.push(']');
                                            if seen.insert(atom.clone()) { parts.push(atom); }
                                        }
                                        continue;
                                    }
                                    pk += 1;
                                }
                                let mut emitters = vec![owner_idx];
                                if owner_idx != 0 { emitters.push(0); }
                                for si in emitters {
                                    if let Some(sym) = self.facts.symbols.get_mut(si) {
                                        let val = if head.is_empty() {
                                            format!("[\"m\",[{}]]", parts.join(","))
                                        } else {
                                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == head).unwrap_or_else(|| {
                                                sym.calls.push(Call { path: head.clone(), line: lno });
                                                sym.calls.len() - 1
                                            });
                                            let recv = head.rsplit_once('.').map(|(r, _)| {
                                                let mut ra = String::from("[\"n\",");
                                                push_string(&mut ra, r);
                                                ra.push(']');
                                                ra
                                            }).unwrap_or_else(|| "0".to_string());
                                            format!("[\"c\",{cidx},{recv},[{}]]", parts.join(","))
                                        };
                                        let ev = format!("[\"x\",{lno},{val}]");
                                        if !sym.events.contains(ev.as_str()) {
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&ev);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // K28. Kotlin branch and assignment bodies opened at the end of
                // a line: `JvmTestFramework.JUnit5 -> {`, `_callInterceptor.value = {`.
                // The one-pass reader keeps the statement in one event at the
                // head line and merges the body's names into it, while the CST
                // writes them on their own lines: the guard pairs no event and
                // reads the statement as lost. Emit the head line's event with
                // the body's names, as the lexer wrote it.
                if ((trimmed.ends_with(b"{")
                    && (trimmed.windows(2).any(|w| w == b"->") || trimmed.windows(3).any(|w| w == b"= {")))
                    || (trimmed.ends_with(b"->") && trimmed.contains(&b'{')))
                    && !trimmed.starts_with(b"fun ")
                    && !trimmed.starts_with(b"class ")
                    && !trimmed.starts_with(b"interface ")
                    && !trimmed.starts_with(b"object ")
                {
                    let lp = trimmed.iter().rposition(|&b| b == b'{').unwrap_or(trimmed.len() - 1);
                    // The chain before the brace, with a `->` or `=` in front of it skipped.
                    let mut he = lp;
                    while he > 0 && matches!(trimmed[he - 1], b' ' | b'\t') { he -= 1; }
                    if he >= 2 && &trimmed[he - 2..he] == b"->" { he -= 2; }
                    else if he >= 1 && trimmed[he - 1] == b'=' { he -= 1; }
                    while he > 0 && matches!(trimmed[he - 1], b' ' | b'\t') { he -= 1; }
                    let mut h0 = he;
                    while h0 > 0 && (trimmed[h0 - 1].is_ascii_alphanumeric() || matches!(trimmed[h0 - 1], b'_' | b'.')) { h0 -= 1; }
                    let head = String::from_utf8_lossy(&trimmed[h0..he]).trim_matches('.').to_string();
                    let abs = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + lp + 1;
                    let lim = (abs + 4000).min(n);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut pk = abs;
                    let mut pd = 1i32;
                    let mut instr = false;
                    let mut in_bc = false;
                    while pk < lim && pd > 0 {
                        let ch = src[pk];
                        if in_bc {
                            if ch == b'*' && pk + 1 < lim && src[pk + 1] == b'/' { in_bc = false; pk += 2; }
                            else { pk += 1; }
                            continue;
                        }
                        if instr {
                            if ch == b'\\' && pk + 1 < lim { pk += 2; continue; }
                            if ch == b'"' { instr = false; }
                            pk += 1;
                            continue;
                        }
                        if ch == b'/' && pk + 1 < lim && src[pk + 1] == b'/' {
                            while pk < lim && src[pk] != b'\n' { pk += 1; }
                            continue;
                        }
                        if ch == b'/' && pk + 1 < lim && src[pk + 1] == b'*' { in_bc = true; pk += 2; continue; }
                        if ch == b'"' { instr = true; pk += 1; continue; }
                        match ch {
                            b'(' | b'[' | b'{' => { pd += 1; pk += 1; continue; }
                            b')' | b']' | b'}' => { pd -= 1; pk += 1; continue; }
                            _ => {}
                        }
                        if ch.is_ascii_alphabetic() || ch == b'_' {
                            let r0 = pk;
                            while pk < lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.') { pk += 1; }
                            let full = String::from_utf8_lossy(&src[r0..pk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "is" | "in" | "return" | "throw") {
                                let mut lk = pk;
                                while lk < lim && matches!(src[lk], b' ' | b'\t') { lk += 1; }
                                if lk < lim && src[lk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| {
                                        let mut ra = String::from("[\"n\",");
                                        push_string(&mut ra, r);
                                        ra.push(']');
                                        ra
                                    }).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                let mut atom = String::from("[\"n\",");
                                push_string(&mut atom, &full);
                                atom.push(']');
                                if seen.insert(atom.clone()) { parts.push(atom); }
                            }
                            continue;
                        }
                        pk += 1;
                    }
                    if !parts.is_empty() {
                        let mut emitters = vec![owner_idx];
                        if owner_idx != 0 { emitters.push(0); }
                        for si in emitters {
                            if let Some(sym) = self.facts.symbols.get_mut(si) {
                                let val = if head.is_empty() {
                                    format!("[\"m\",[{}]]", parts.join(","))
                                } else {
                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == head).unwrap_or_else(|| {
                                        sym.calls.push(Call { path: head.clone(), line: lno });
                                        sym.calls.len() - 1
                                    });
                                    let recv = head.rsplit_once('.').map(|(r, _)| {
                                        let mut ra = String::from("[\"n\",");
                                        push_string(&mut ra, r);
                                        ra.push(']');
                                        ra
                                    }).unwrap_or_else(|| "0".to_string());
                                    format!("[\"c\",{cidx},{recv},[{}]]", parts.join(","))
                                };
                                if !sym.events.contains(val.as_str()) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&format!("[\"x\",{lno},{val}]"));
                                }
                            }
                        }
                    }
                }

            // KOTLIN_NEXT_RULE
            }
            if li < n && src[li] == b'\n' { li += 1; lno += 1; }
        }
    }

    pub(crate) fn augment_kotlin_r42(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        // The index only names a call in an event; a symbol with no call needs
        // no placeholder in its call list, where the one-pass reader never has
        // one and the call-set comparison would see it as an invented call.
        let safe_idx: Vec<usize> = self.facts.symbols.iter().map(|sym| {
            sym.calls.iter().position(|c| !c.path.is_empty() && !c.path.starts_with('.')).unwrap_or(0)
        }).collect();

        let is_kw = |w: &str| -> bool {
            matches!(w, "if" | "for" | "while" | "when" | "catch" | "return" | "fun" | "class"
                | "interface" | "object" | "constructor" | "super" | "this" | "val" | "var"
                | "else" | "try" | "throw" | "is" | "in" | "as" | "get" | "set" | "by"
                | "package" | "import" | "override" | "private" | "public" | "internal"
                | "protected" | "open" | "abstract" | "data" | "sealed" | "enum" | "suspend")
        };

        // Whether the identifier starting at `st` is a Kotlin infix operator
        // rather than a callee: `a shl (b)`, `returns() implies (c)`. The
        // one-pass reader already reads these as infix expressions (see
        // expr.rs kt_is_expr_end), so recording a call here would add one the
        // CST never writes. The decision needs the token before the name, and
        // for a name that is itself an identifier only the one before that:
        // `expr infix_op expr` alternates, so `"x" to listOf(..)` keeps
        // `listOf` a call while `value shr (..)` does not.
        let is_infix_op = |code: &str, st: usize| -> bool {
            // Token kinds: 0 name, 1 number, 2 string, 3 operator.
            let mut toks: Vec<(u8, String)> = Vec::new();
            let b = code[..st].as_bytes();
            let mut i = 0usize;
            while i < b.len() {
                let c = b[i];
                if c.is_ascii_whitespace() { i += 1; continue; }
                if c == b'"' {
                    i += 1;
                    while i < b.len() {
                        if b[i] == b'\\' { i += 2; continue; }
                        if b[i] == b'"' { i += 1; break; }
                        i += 1;
                    }
                    toks.push((2, String::new()));
                    continue;
                }
                if c.is_ascii_alphabetic() || c == b'_' {
                    let s0 = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    toks.push((0, code[s0..i].to_string()));
                    continue;
                }
                if c.is_ascii_digit() {
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') { i += 1; }
                    toks.push((1, String::new()));
                    continue;
                }
                let two = if i + 1 < b.len() { String::from_utf8_lossy(&b[i..i + 2]).to_string() } else { String::new() };
                if matches!(two.as_str(), "!!" | "?." | "?:" | "::" | ".." | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "->" | "+=" | "-=" | "*=" | "/=" | "%=") {
                    toks.push((3, two));
                    i += 2;
                    continue;
                }
                toks.push((3, (c as char).to_string()));
                i += 1;
            }
