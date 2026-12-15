//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_kotlin(&mut self) {
        let src = self.orig_src;
        let n = src.len();
        let mut li = 0usize;
        let mut lno = 1u32;
        let mut in_block_comment = 0usize;
        while li < n {
            let line_start = li;
            while li < n && src[li] != b'\n' { li += 1; }
            let raw = &src[line_start..li];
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
                if trimmed.contains(&b'(') && !trimmed.starts_with(b"fun ") && !trimmed.starts_with(b"class ")
                    && !trimmed.starts_with(b"interface ") && !trimmed.starts_with(b"object ")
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
                    let abs_start = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize);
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
                if trimmed.contains(&b'{') && !trimmed.starts_with(b"class ") && !trimmed.starts_with(b"fun ") && !trimmed.starts_with(b"interface ") && !trimmed.starts_with(b"object ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
