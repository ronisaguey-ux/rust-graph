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
