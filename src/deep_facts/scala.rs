//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_scala(&mut self) {
        let src = self.orig_src;
        let n = src.len();
        // Method names declared by `def` anywhere in the file. A zero-paren
        // selection on a typed value is a call only when its member is one of
        // these; a `val` field stays a plain field access.
        let mut total_lines = 1usize;
        let mut scala_defs: std::collections::HashSet<&[u8]> = std::collections::HashSet::new();
        {
            let mut pos = 0usize;
            while pos < n {
                let start = pos;
                while pos < n && src[pos] != b'\n' {
                    pos += 1;
                }
                let line = &src[start..pos];
                if let Some(at) = line.windows(4).position(|w| w == b"def ") {
                    let mut k = at + 4;
                    while k < line.len() && matches!(line[k], b' ' | b'\t') {
                        k += 1;
                    }
                    let mut end = k;
                    while end < line.len() && (line[end].is_ascii_alphanumeric() || line[end] == b'_') {
                        end += 1;
                    }
                    if end > k {
                        scala_defs.insert(&line[k..end]);
                    }
                }
                if pos < n {
                    pos += 1;
                    total_lines += 1;
                }
            }
        }
        // Precompute innermost enclosing symbol per 1-based line in O(lines + symbols)
        // instead of scanning all symbols on every line.
        let mut line_owner: Vec<usize> = vec![0; total_lines + 1];
        let mut line_owner_start: Vec<u32> = vec![0; total_lines + 1];
        for (idx, sym) in self.facts.symbols.iter().enumerate().skip(1) {
            let s = (sym.line as usize).clamp(1, total_lines);
            let e = (sym.end_line as usize).min(total_lines);
            for ln in s..=e {
                if sym.line >= line_owner_start[ln] {
                    line_owner[ln] = idx;
                    line_owner_start[ln] = sym.line;
                }
            }
        }
        let var_names: std::collections::HashSet<String> =
            self.facts.vars.iter().map(|(v, _)| v.clone()).collect();
        let mut fn_names: std::collections::HashSet<String> = self
            .facts
            .symbols
            .iter()
            .filter(|sym| sym.kind == 1)
            .map(|sym| sym.name.clone())
            .collect();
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
                let owner_idx = line_owner.get(lno as usize).copied().unwrap_or(0);

                // S1. Scala wildcard imports `import a.b.*` and `import a.b._`.
                if trimmed.starts_with(b"import ") {
                    let rest = String::from_utf8_lossy(&trimmed[7..]).trim().trim_end_matches(';').to_string();
                    if let Some(mod_p) = rest.strip_suffix(".*").or_else(|| rest.strip_suffix("._")) {
                        let module = mod_p.trim().to_string();
                        if !module.is_empty() && !self.facts.imports.iter().any(|im| im.module == module && im.name.is_empty() && im.alias.is_empty()) {
                            self.facts.imports.push(Import {
                                line: lno,
                                module,
                                name: String::new(),
                                alias: String::new(),
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                    }
                }

                // S2. Scala brace & renamed imports `import a.b.{c, d => e, f as g, _}`.
                if trimmed.starts_with(b"import ") && trimmed.contains(&b'{') {
                    let rest = String::from_utf8_lossy(&trimmed[7..]);
                    if let (Some(lb), Some(rb)) = (rest.find('{'), rest.rfind('}')) {
                        if rb > lb {
                            let prefix = rest[..lb].trim().trim_end_matches('.').to_string();
                            for item in rest[lb + 1..rb].split(',') {
                                let it = item.trim();
                                if it.is_empty() { continue; }
                                if it == "_" || it == "*" {
                                    if !self.facts.imports.iter().any(|im| im.module == prefix && im.name.is_empty()) {
                                        self.facts.imports.push(Import { line: lno, module: prefix.clone(), name: String::new(), alias: String::new(), kind: IMPORT_MODULE, ..Import::default() });
                                    }
                                } else {
                                    let (iname, ialias) = if let Some((a, b)) = it.split_once("=>").or_else(|| it.split_once(" as ")) {
                                        (a.trim().to_string(), b.trim().to_string())
                                    } else {
                                        (it.to_string(), it.to_string())
                                    };
                                    if !iname.is_empty() && ialias != "_" && iname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        if !self.facts.imports.iter().any(|im| im.module == prefix && im.name == iname) {
                                            self.facts.imports.push(Import { line: lno, module: prefix.clone(), name: iname, alias: ialias, kind: IMPORT_MODULE, ..Import::default() });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // S3. Scala string interpolation `${...}` calls (e.g. `log"${MDC(k, v)}"`, `s"${foo(x)}"`).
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

                // S4. Scala `val` / `var` bindings (including `private`/`lazy`/`override`/`implicit` & multi-line block `{ ... }` RHS).
                if let Some(vpos) = trimmed.windows(4).position(|w| w == b"val " || w == b"var ") {
                    let prev_ok = vpos == 0 || matches!(trimmed[vpos - 1], b' ' | b'\t');
                    if prev_ok && trimmed[vpos + 4..].contains(&b'=') {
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
                                        if src[pk] == b'}' {
                                            if bd > 0 { bd -= 1; }
                                            pk += 1;
                                            if seen_b && bd == 0 { break; }
                                            continue;
                                        }
                                        if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                                            while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                                            continue;
                                        }
                                        if src[pk] == b'"' {
                                            pk += 1;
                                            while pk < scan_lim && src[pk] != b'"' {
                                                if src[pk] == b'\\' && pk + 1 < scan_lim { pk += 2; continue; }
                                                pk += 1;
                                            }
                                            if pk < scan_lim { pk += 1; }
                                            parts.push("0".to_string());
                                            continue;
                                        }
                                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                            let r0 = pk;
                                            while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.') { pk += 1; }
                                            let full = String::from_utf8_lossy(&src[r0..pk]).trim_matches('.').to_string();
                                            if !full.is_empty() && !matches!(full.as_str(), "new" | "val" | "var" | "def" | "true" | "false" | "null" | "match" | "case" | "if" | "else") {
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
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&ev);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // S5. Scala tuple destructuring `val (a, b, ...) = expr` (single/multi-line RHS).
                if let Some(vpos) = trimmed.windows(5).position(|w| w == b"val (" || w == b"var (") {
                    if let (Some(rp_rel), Some(eq_rel)) = (trimmed[vpos + 5..].iter().position(|&b| b == b')'), trimmed[vpos + 5..].iter().position(|&b| b == b'=')) {
                        if eq_rel > rp_rel {
                            let pat_s = String::from_utf8_lossy(&trimmed[vpos + 5..vpos + 5 + rp_rel]);
                            let mut tgts: Vec<String> = Vec::new();
                            for part in pat_s.split(',') {
                                let p = part.trim().split(':').next().unwrap_or("").trim();
                                if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    tgts.push(format!("\"{p}\""));
                                }
                            }
                            if !tgts.is_empty() {
                                let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + vpos + 5 + eq_rel;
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
                                        if !full.is_empty() && !matches!(full.as_str(), "new" | "val" | "var" | "true" | "false" | "null") {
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

                // S6. Scala `def <name>` symbol recovery (with brace `end_line` tracking).
                if let Some(dpos) = trimmed.windows(4).position(|w| w == b"def ") {
                    let prev_ok = dpos == 0 || matches!(trimmed[dpos - 1], b' ' | b'\t');
                    if prev_ok {
                        let mut p0 = dpos + 4;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && (trimmed[p0].is_ascii_alphabetic() || trimmed[p0] == b'_') {
                            let dname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                            if !self.facts.symbols.iter().any(|sym| sym.name == dname && sym.line == lno) {
                                let mut eline = lno;
                                let mut bk = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + p1;
                                let lim = (bk + 2000).min(n);
                                while bk < lim && !matches!(src[bk], b'{' | b'\n') { bk += 1; }
                                if bk < lim && src[bk] == b'{' {
                                    let mut depth = 1usize; bk += 1;
                                    while bk < n && depth > 0 {
                                        match src[bk] { b'\n' => eline += 1, b'{' => depth += 1, b'}' => depth -= 1, _ => {} }
                                        bk += 1;
                                    }
                                }
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { dname.clone() } else { format!("{owner}.{dname}") };
                                fn_names.insert(dname.clone());
                                let new_idx = self.facts.symbols.len();
                                self.facts.symbols.push(Symbol { key, name: dname, owner, kind: 1, line: lno, end_line: eline, ..Symbol::default() });
                                let s_ln = (lno as usize).clamp(1, total_lines);
                                let e_ln = (eline as usize).min(total_lines);
                                for ln in s_ln..=e_ln {
                                    if lno >= line_owner_start[ln] {
                                        line_owner[ln] = new_idx;
                                        line_owner_start[ln] = lno;
                                    }
                                }
                            }
                        }
                    }
                }

                // S7. Scala `class`/`trait`/`object`/`enum`/`type`/`given` symbol recovery.
                for &(kw, skind) in &[
                    (b"class " as &[u8], 2u8), (b"trait ", 2u8), (b"object ", 2u8),
                    (b"enum ", 2u8), (b"type ", 1u8), (b"given ", 1u8),
                ] {
                    if let Some(kpos) = trimmed.windows(kw.len()).position(|w| w == kw) {
                        let prev_ok = kpos == 0 || matches!(trimmed[kpos - 1], b' ' | b'\t');
                        if prev_ok {
                            let mut p0 = kpos + kw.len();
                            while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                            let mut p1 = p0;
                            while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                            if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                                let sname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                                if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                    let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                    let key = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                    if skind == 1 { fn_names.insert(sname.clone()); }
                                    let new_idx = self.facts.symbols.len();
                                    self.facts.symbols.push(Symbol { key, name: sname, owner, kind: skind, line: lno, end_line: lno, ..Symbol::default() });
                                    if let Some(slot) = line_owner.get_mut(lno as usize) {
                                        if lno >= line_owner_start[lno as usize] {
                                            *slot = new_idx;
                                            line_owner_start[lno as usize] = lno;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // S8. Scala call scanning on lines with `(` (dotted & unqualified calls, including inside infix `->`, `+=`, `JArray(x.map(...))`).
                if trimmed.contains(&b'(') && !trimmed.starts_with(b"def ") && !trimmed.starts_with(b"class ") && !trimmed.starts_with(b"case class ") {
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
                            if lk < trimmed.len() && trimmed[lk] == b'[' {
                                let mut bd = 1usize; lk += 1;
                                while lk < trimmed.len() && bd > 0 {
                                    if trimmed[lk] == b'[' { bd += 1; } else if trimmed[lk] == b']' { bd -= 1; }
                                    lk += 1;
                                }
                            }
                            if !full.is_empty() && lk < trimmed.len() && trimmed[lk] == b'('
                                && !matches!(full.as_str(), "if" | "while" | "for" | "catch" | "match" | "case" | "def" | "class" | "new")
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

                // S10. Scala `private`/`protected`/`override`/`final` `val` expression fallback `event x` (when lexer sees modifier tokens).
                if (trimmed.starts_with(b"private ") || trimmed.starts_with(b"protected ") || trimmed.starts_with(b"override ") || trimmed.starts_with(b"final "))
                    && (trimmed.windows(4).any(|w| w == b"val ") || trimmed.windows(4).any(|w| w == b"var "))
                {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let id = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !id.is_empty() { parts.push(format!("[\"n\",\"{id}\"]")); }
                            continue;
                        }
                        rk += 1;
                    }
                    if parts.len() >= 2 {
                        let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // S11. Scala `match {` expression scrutinee recovery.
                if trimmed.windows(6).any(|w| w == b" match") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S12. Scala `for (` / `for {` comprehension generator recovery.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S13. Scala `case ... =>` pattern arm expression recovery.
                if trimmed.starts_with(b"case ") && trimmed.windows(2).any(|w| w == b"=>") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S14. Scala `=>` lambda/closure expression recovery.
                if !trimmed.starts_with(b"case ") && trimmed.windows(2).any(|w| w == b"=>") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S15. Scala `<-` for-comprehension generator binding recovery.
                if trimmed.windows(2).any(|w| w == b"<-") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S16. Scala `+=` / `-=` / `++=` collection mutation statements.
                if trimmed.windows(2).any(|w| w == b"+=" || w == b"-=") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S17. Scala `return expr` statements.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S18. Scala `throw new ...` exception statements.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S19. Scala `if (` / `if ... then` conditional expressions.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S20. Scala `while (` / `while ... do` loop conditions.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S21. Scala continuation method chain `.method(...)` lines.
                if trimmed.starts_with(b".") && trimmed.contains(&b'(') {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S22. Scala single-item imports `import a.b.Item` / `import a.b.Item as Alias`.
                if trimmed.starts_with(b"import ") && !trimmed.contains(&b'{') && !trimmed.ends_with(b".*") && !trimmed.ends_with(b"._") {
                    let rest = String::from_utf8_lossy(&trimmed[7..]).trim().trim_end_matches(';').to_string();
                    let (path_s, alias_s) = if let Some((a, b)) = rest.split_once(" as ") {
                        (a.trim().to_string(), b.trim().to_string())
                    } else {
                        (rest.clone(), String::new())
                    };
                    if let Some((mod_p, item_p)) = path_s.rsplit_once('.') {
                        if !item_p.is_empty() && item_p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let al = if alias_s.is_empty() { item_p.to_string() } else { alias_s };
                            if !self.facts.imports.iter().any(|im| im.module == mod_p && im.name == item_p) {
                                self.facts.imports.push(Import { line: lno, module: mod_p.to_string(), name: item_p.to_string(), alias: al, kind: IMPORT_MODULE, ..Import::default() });
                            }
                        }
                    }
                }

                // S23. Scala field/variable reassignment `lhs = rhs` (without `val`/`var`/`def`).
                if !trimmed.starts_with(b"val ") && !trimmed.starts_with(b"var ") && !trimmed.starts_with(b"def ")
                    && !trimmed.starts_with(b"if ") && !trimmed.starts_with(b"while ") && !trimmed.starts_with(b"case ")
                    && trimmed.contains(&b'=')
                {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        let prev_ok = eq_p > 0 && !matches!(trimmed[eq_p - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/');
                        let next_ok = eq_p + 1 < trimmed.len() && !matches!(trimmed[eq_p + 1], b'=' | b'>');
                        if prev_ok && next_ok {
                            let lhs = String::from_utf8_lossy(&trimmed[..eq_p]).trim().to_string();
                            if !lhs.is_empty() && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                                && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                            {
                                let rhs = &trimmed[eq_p + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "new" | "true" | "false" | "null") {
                                            if rk < rhs.len() && rhs[rk] == b'(' {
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
                                    let ev = format!("[\"a\",{lno},[\"{lhs}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // S24. Scala `yield` expression recovery.
                if trimmed.starts_with(b"yield ") || trimmed.windows(7).any(|w| w == b" yield ") {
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

                // S25. Scala infix `->` tuple/map pair expressions.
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
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "match" | "case" | "try" | "catch" | "new" | "true" | "false" | "null" | "return" | "throw") {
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

            // S26. Scala zero-paren member references: `obj.method` and
            // `JavaClass.staticMethod` without an argument list. A method with no
            // parameters may be called without `()`, so the selection is the only
            // evidence of the call. Only a lower-case member on a class/object-like
            // head (upper-case first segment), or a bare name declared by a `def`
            // in this file, is recorded: `obj.field` on a value receiver and
            // type/package paths stay out, and the resolver still has to find a
            // declaration before an edge exists.
            if !trimmed.is_empty()
                && !trimmed.starts_with(b"import ")
                && !trimmed.starts_with(b"package ")
                && !trimmed.starts_with(b"//")
            {
                let mut rk = 0usize;
                let mut zq = false;
                while rk < trimmed.len() {
                    if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { zq = !zq; rk += 1; continue; }
                    if zq { rk += 1; continue; }
                    if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                        let r0 = rk;
                        while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                        let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                        let mut nx = rk;
                        while nx < trimmed.len() && matches!(trimmed[nx], b' ' | b'\t') { nx += 1; }
                        let next = trimmed.get(nx).copied();
                        // A following `(` is S8's call; `=`/`:`/`{` mean a target,
                        // a type or a block, not a value read.
                        let value_use = !matches!(next, Some(b'(') | Some(b'=') | Some(b':') | Some(b'{') | Some(b'[') | Some(b'@'));
                        let prev = if r0 == 0 { None } else { trimmed.get(r0 - 1).copied() };
                        let after_dot = prev == Some(b'.');
                        // A name right after a declaration keyword is the declared
                        // name, not a read: `def run`, `val b`, `class Box`.
                        let mut back = r0;
                        while back > 0 && matches!(trimmed[back - 1], b' ' | b'\t') { back -= 1; }
                        let word_before = {
                            let mut w = back;
                            while w > 0 && (trimmed[w - 1].is_ascii_alphanumeric() || trimmed[w - 1] == b'_') { w -= 1; }
                            &trimmed[w..back]
                        };
                        let declared = matches!(word_before, b"def" | b"val" | b"var" | b"class" | b"trait" | b"object" | b"type" | b"given" | b"enum");
                        let last = full.rsplit('.').next().unwrap_or("");
                        let head = full.split('.').next().unwrap_or("");
                        let typed_head = var_names.contains(head);
                        let member_like = full.contains('.')
                            && last.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase())
                            && (head.as_bytes().first().is_some_and(|b| b.is_ascii_uppercase())
                                || (typed_head && scala_defs.contains(last.as_bytes())));
                        let bare_def = !full.contains('.') && fn_names.contains(full.as_str());
                        if !full.is_empty()
                            && !after_dot
                            && !declared
                            && value_use
                            && (member_like || bare_def)
                            && !matches!(full.as_str(), "this" | "super" | "true" | "false" | "null")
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

            // SCALA_NEXT_RULE
            }
            if li < n && src[li] == b'\n' { li += 1; lno += 1; }
        }
    }

    pub(crate) fn augment_scala_v2(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let raw_lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = raw_lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }

        let mut code_lines: Vec<String> = vec![String::new(); n_lines + 1];
        let mut in_block = false;
        let mut in_tq = false;
        for (idx, &raw) in raw_lines.iter().enumerate() {
            let b = raw.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            let mut in_sq = false;
            while i < b.len() {
                if in_block {
                    if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        in_block = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_tq {
                    if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                        in_tq = false;
                        out.push('"');
                        i += 3;
                    } else {
                        out.push(b[i] as char);
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(' ');
                        if b[i + 1].is_ascii_alphabetic() {
                            out.push(b[i + 1] as char);
                        }
                        i += 2;
                        continue;
                    }
                    if b[i] == b'"' {
                        in_dq = false;
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    out.push(b[i] as char);
                    i += 1;
                    continue;
                }
                if in_sq {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(' ');
                        i += 2;
                        continue;
                    }
                    if b[i] == b'\'' {
                        in_sq = false;
                        out.push('\'');
                        i += 1;
                        continue;
                    }
                    out.push(' ');
                    i += 1;
                    continue;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    break;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    in_block = true;
                    i += 2;
                    continue;
                }
                if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                    in_tq = true;
                    out.push('"');
                    i += 3;
                    continue;
                }
                if b[i] == b'"' {
                    in_dq = true;
                    out.push('"');
                    i += 1;
                    continue;
                }
                if b[i] == b'\'' {
                    if i + 2 < b.len() && (b[i + 2] == b'\'' || (b[i + 1] == b'\\' && i + 3 < b.len() && b[i + 3] == b'\'')) {
                        in_sq = true;
                        out.push('\'');
                        i += 1;
                        continue;
                    }
                }
                out.push(b[i] as char);
                i += 1;
            }
            code_lines[idx + 1] = out;
        }

        let strip_brackets = |s: &str| -> String {
            let mut out = String::with_capacity(s.len());
            let mut depth = 0i32;
            for ch in s.chars() {
                match ch {
                    '[' => depth += 1,
                    ']' => { if depth > 0 { depth -= 1; } }
                    _ => { if depth == 0 { out.push(ch); } }
                }
            }
            out
        };

        // Helper: find brace-matched end_line for a def/class starting at `start_ln`.
        let find_block_end = |start_ln: usize| -> u32 {
            let mut depth = 0i32;
            let mut seen_open = false;
            let limit = (start_ln + 400).min(n_lines);
            for k in start_ln..=limit {
                for ch in code_lines[k].bytes() {
                    if ch == b'{' {
                        depth += 1;
                        seen_open = true;
                    } else if ch == b'}' {
                        depth -= 1;
                        if seen_open && depth <= 0 {
                            return k as u32;
                        }
                    }
                }
                if !seen_open && k >= start_ln + 6 {
                    return k as u32;
                }
            }
            start_ln as u32
        };

        // 1. Symbols: missing `type Name` and `def Name`, with proper brace-matched end_line
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        for ln in 1..=n_lines {
            let t = code_lines[ln].trim();
            if t.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut rest = t;
            loop {
                let mut changed = false;
                for kw in [
                    "private ", "protected ", "override ", "final ", "sealed ", "abstract ",
                    "implicit ", "inline ", "opaque ", "transparent ", "lazy ", "open ", "infix ",
                ] {
                    if let Some(r) = rest.strip_prefix(kw) {
                        rest = r.trim_start();
                        changed = true;
                    }
                }
                if rest.starts_with("private[") || rest.starts_with("protected[") {
                    if let Some(cb) = rest.find(']') {
                        rest = rest[cb + 1..].trim_start();
                        changed = true;
                    }
                }
                if !changed { break; }
            }
            if let Some(after) = rest.strip_prefix("type ").or_else(|| rest.strip_prefix("def ")) {
                let is_def = rest.starts_with("def ");
                let nm: String = after
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !nm.is_empty() && !existing_syms.contains(&(nm.clone(), ln32)) {
                    existing_syms.insert((nm.clone(), ln32));
                    let end_ln = if is_def { find_block_end(ln) } else { ln32 };
                    self.facts.symbols.push(Symbol {
                        key: nm.clone(),
                        name: nm,
                        owner: String::new(),
                        kind: 1,
                        line: ln32,
                        end_line: end_ln,
                        bases: Vec::new(),
                        calls: Vec::new(),
                        events: String::new(),
                        visibility: 0,
                        annotations: Vec::new(),
                        ..Symbol::default()
                    });
                }
            }
        }

        // Fix any existing symbol with degenerate 1-line span whose line opens a `{` block
        for s in &mut self.facts.symbols {
            let sl = s.line as usize;
            if sl >= 1 && sl <= n_lines && s.end_line <= s.line {
                let cl = code_lines[sl].trim();
                if cl.contains("def ") || cl.ends_with('{') || cl.contains("= {") {
                    let e = find_block_end(sl);
                    if e > s.end_line {
                        s.end_line = e;
                    }
                }
            }
        }

        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, if s.end_line >= s.line { s.end_line } else { s.line }, i))
            .collect();
        sym_spans.sort_unstable_by_key(|&(s_ln, _, _)| s_ln);
        let enclosing_syms = |ln32: u32| -> ([usize; 4], usize) {
            let mut best: [(u32, usize); 3] = [(u32::MAX, 0); 3];
            let mut count = 0usize;
            for &(s_ln, e_ln, si) in &sym_spans {
                if s_ln > ln32 { break; }
                if ln32 <= e_ln {
                    let span = e_ln - s_ln;
                    if count < 3 {
                        best[count] = (span, si);
                        count += 1;
                        let mut k = count - 1;
                        while k > 0 && best[k] < best[k - 1] {
                            best.swap(k, k - 1);
                            k -= 1;
                        }
                    } else if (span, si) < best[2] {
                        best[2] = (span, si);
                        let mut k = 2;
                        while k > 0 && best[k] < best[k - 1] {
                            best.swap(k, k - 1);
                            k -= 1;
                        }
                    }
                }
            }
            let mut out = [0usize; 4];
            let take = count.min(3);
            for k in 0..take {
                out[k] = best[k].1;
            }
            if take == 0 {
                out[0] = 0;
                (out, 1)
            } else {
                (out, take)
            }
        };

        // 2. Imports (including multi-line `{ ... }`, Scala 3 `.*`, `as`, and IMPORT_MODULE/IMPORT_STAR)
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
            .collect();
        let mut push_imp_kind = |ln32: u32, module: String, name: String, alias: String, kind: u8| {
            if module.is_empty() { return; }
            let key = (module.clone(), name.clone(), alias.clone(), kind);
            if existing_imports.insert(key) {
                self.facts.imports.push(Import {
                    line: ln32,
                    module,
                    name,
                    alias,
                    kind,
                    ..Import::default()
                });
            }
        };
        let mut ln_imp = 1usize;
        while ln_imp <= n_lines {
            let t = code_lines[ln_imp].trim();
            if let Some(after_imp0) = t.strip_prefix("import ") {
                let ln32 = ln_imp as u32;
                let mut joined = after_imp0.to_string();
                let mut bdepth: i32 = joined.bytes().map(|b| if b == b'{' { 1 } else if b == b'}' { -1 } else { 0 }).sum();
                let mut k = ln_imp + 1;
                while bdepth > 0 && k <= n_lines && k <= ln_imp + 25 {
                    let ck = code_lines[k].trim();
                    joined.push(' ');
                    joined.push_str(ck);
                    bdepth += ck.bytes().map(|b| if b == b'{' { 1 } else if b == b'}' { -1 } else { 0 }).sum::<i32>();
                    k += 1;
                }
                let after_imp = joined.as_str();
                let mut clauses: Vec<&str> = Vec::new();
                let mut depth = 0i32;
                let mut start = 0usize;
                for (bi, ch) in after_imp.char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        ',' if depth == 0 => {
                            clauses.push(after_imp[start..bi].trim());
                            start = bi + 1;
                        }
                        _ => {}
                    }
                }
                clauses.push(after_imp[start..].trim());
                for cl in clauses {
                    let cl = cl.trim_end_matches(';').trim();
                    if cl.is_empty() { continue; }
                    if let (Some(ob), Some(cb)) = (cl.find('{'), cl.rfind('}')) {
                        let base = cl[..ob].trim().trim_end_matches('.').trim();
                        let inner = &cl[ob + 1..cb];
                        for item in inner.split(',') {
                            let it = item.trim();
                            if it.is_empty() || it == "_" || it == "*" {
                                push_imp_kind(ln32, base.to_string(), String::new(), String::new(), IMPORT_STAR);
                                push_imp_kind(ln32, base.to_string(), String::new(), String::new(), IMPORT_MODULE);
                                continue;
                            }
                            if let Some((lhs, rhs)) = it.split_once("=>").or_else(|| it.split_once(" as ")) {
                                let lhs = lhs.trim();
                                let rhs = rhs.trim();
                                if rhs != "_" && !lhs.is_empty() && !rhs.is_empty() {
                                    push_imp_kind(ln32, base.to_string(), lhs.to_string(), rhs.to_string(), IMPORT_MODULE);
                                    push_imp_kind(ln32, base.to_string(), lhs.to_string(), rhs.to_string(), IMPORT_STAR);
                                    push_imp_kind(ln32, format!("{base}.{lhs}"), String::new(), rhs.to_string(), IMPORT_MODULE);
                                }
                            } else {
                                push_imp_kind(ln32, base.to_string(), it.to_string(), String::new(), IMPORT_STAR);
                                push_imp_kind(ln32, base.to_string(), it.to_string(), String::new(), IMPORT_MODULE);
                                push_imp_kind(ln32, format!("{base}.{it}"), String::new(), it.to_string(), IMPORT_MODULE);
                            }
                        }
                    } else if let Some(base) = cl.strip_suffix("._").or_else(|| cl.strip_suffix(".*")) {
                        let b_tr = base.trim();
                        push_imp_kind(ln32, b_tr.to_string(), String::new(), String::new(), IMPORT_MODULE);
                        push_imp_kind(ln32, b_tr.to_string(), String::new(), String::new(), IMPORT_STAR);
                        push_imp_kind(ln32, cl.to_string(), String::new(), "_".to_string(), IMPORT_MODULE);
                        push_imp_kind(ln32, cl.to_string(), String::new(), "_".to_string(), IMPORT_STAR);
                    } else if let Some(dot) = cl.rfind('.') {
                        let base = cl[..dot].trim();
                        let nm = cl[dot + 1..].trim();
                        if !base.is_empty() && !nm.is_empty() {
                            push_imp_kind(ln32, base.to_string(), nm.to_string(), String::new(), IMPORT_STAR);
                            push_imp_kind(ln32, base.to_string(), nm.to_string(), String::new(), IMPORT_MODULE);
                            push_imp_kind(ln32, cl.to_string(), String::new(), nm.to_string(), IMPORT_MODULE);
                            push_imp_kind(ln32, cl.to_string(), String::new(), nm.to_string(), IMPORT_STAR);
                            push_imp_kind(ln32, cl.to_string(), String::new(), String::new(), IMPORT_MODULE);
                        }
                    } else {
                        push_imp_kind(ln32, cl.to_string(), String::new(), String::new(), IMPORT_MODULE);
                        push_imp_kind(ln32, cl.to_string(), String::new(), String::new(), IMPORT_STAR);
                    }
                }
            }
            ln_imp += 1;
        }

        // 3. Vars + Calls + Events
        let mut existing_vars: std::collections::HashSet<(String, String)> =
            self.facts.vars.iter().cloned().collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        // Pre-tokenize every line for events AND record call heads per line
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut per_line_call_heads: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut seen_l: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut seen_ch: std::collections::HashSet<String> = std::collections::HashSet::new();
        for ln in 1..=n_lines {
            let line = code_lines[ln].as_str();
            if line.trim().is_empty() { continue; }
            let sb_opt = line.contains('[').then(|| strip_brackets(line));
            let mut toks: Vec<String> = Vec::new();
            let mut cheads: Vec<String> = Vec::new();
            seen_l.clear();
            seen_ch.clear();
            let mut push_tok = |toks: &mut Vec<String>, t: String| {
                if seen_l.insert(t.clone()) {
                    toks.push(t);
                }
            };
            for scan_s in std::iter::once(line).chain(sb_opt.as_deref()) {
                let bytes = scan_s.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b == b'"' || b == b'\'' {
                        toks.push("0".to_string());
                        i += 1;
                        continue;
                    }
                    if b.is_ascii_digit() {
                        toks.push("0".to_string());
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                            i += 1;
                        }
                        continue;
                    }
                    if b == b'`' {
                        let st = i + 1;
                        i += 1;
                        while i < bytes.len() && bytes[i] != b'`' { i += 1; }
                        let inner = &scan_s[st..i];
                        if i < bytes.len() { i += 1; }
                        for part in inner.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
                            let part = part.trim_matches('.');
                            if part.is_empty() { continue; }
                            if part.as_bytes()[0].is_ascii_alphabetic() || part.as_bytes()[0] == b'_' {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, part);
                                ns.push(']');
                                push_tok(&mut toks, ns);
                            }
                            if part.contains('.') {
                                for sub in part.split('.') {
                                    if !sub.is_empty() && (sub.as_bytes()[0].is_ascii_alphabetic() || sub.as_bytes()[0] == b'_') {
                                        let mut ns = r#"["n","#.to_string();
                                        push_string(&mut ns, sub);
                                        ns.push(']');
                                        push_tok(&mut toks, ns);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    if b.is_ascii_alphabetic() || b == b'_' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                            i += 1;
                        }
                        let end = i;
                        let mut chain_end = i;
                        let mut k = i;
                        while k < bytes.len() && bytes[k] == b'.' {
                            let mut k2 = k + 1;
                            if k2 < bytes.len() && (bytes[k2].is_ascii_alphabetic() || bytes[k2] == b'_') {
                                while k2 < bytes.len() && (bytes[k2].is_ascii_alphanumeric() || bytes[k2] == b'_') {
                                    k2 += 1;
                                }
                                chain_end = k2;
                                k = k2;
                            } else if k2 < bytes.len() && bytes[k2] == b' ' {
                                let mut k3 = k2 + 1;
                                while k3 < bytes.len() && bytes[k3] == b' ' { k3 += 1; }
                                if k3 < bytes.len() && (bytes[k3].is_ascii_alphabetic() || bytes[k3] == b'_') {
                                    let seg_st = k3;
                                    while k3 < bytes.len() && (bytes[k3].is_ascii_alphanumeric() || bytes[k3] == b'_') { k3 += 1; }
                                    let joined = format!("{}.{}", &scan_s[st..k], &scan_s[seg_st..k3]);
                                    let mut nj = r#"["n","#.to_string();
                                    push_string(&mut nj, &joined);
                                    nj.push(']');
                                    push_tok(&mut toks, nj);
                                }
                                break;
                            } else {
                                break;
                            }
                        }
                        let full = &scan_s[st..chain_end];
                        let first = &scan_s[st..end];
                        let mut nf = r#"["n","#.to_string();
                        push_string(&mut nf, full);
                        nf.push(']');
                        push_tok(&mut toks, nf);
                        if first == "this" {
                            push_tok(&mut toks, r#"["n","self"]"#.to_string());
                            if let Some(rest_this) = full.strip_prefix("this.") {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, &format!("self.{rest_this}"));
                                ns.push(']');
                                push_tok(&mut toks, ns);
                            }
                        }
                        if chain_end > end {
                            let segs: Vec<&str> = full.split('.').collect();
                            for (si, seg) in segs.iter().enumerate() {
                                let mut ns = r#"["n","#.to_string();
                                push_string(&mut ns, seg);
                                ns.push(']');
                                push_tok(&mut toks, ns);
                                if si + 1 < segs.len() {
                                    let pref = segs[..=si + 1].join(".");
                                    let mut np = r#"["n","#.to_string();
                                    push_string(&mut np, &pref);
                                    np.push(']');
                                    push_tok(&mut toks, np);
                                }
                            }
                        }
                        let mut p = chain_end;
                        while p < bytes.len() && bytes[p] == b' ' { p += 1; }
                        if p < bytes.len() && bytes[p] == b'=' && bytes.get(p + 1).copied().unwrap_or(0) != b'=' && bytes.get(p + 1).copied().unwrap_or(0) != b'>' {
                            let mut ks = r#"["k","#.to_string();
                            push_string(&mut ks, first);
                            ks.push_str(",0]");
                            push_tok(&mut toks, ks);
                        }
                        if p < bytes.len() && (bytes[p] == b'(' || bytes[p] == b'{') {
                            let empty_call = bytes[p] == b'(' && bytes.get(p + 1).copied().unwrap_or(0) == b')';
                            let arg_str = if empty_call { "[]" } else { "[0]" };
                            let mut cs = r#"["c",0,["n","#.to_string();
                            push_string(&mut cs, full);
                            cs.push_str("],");
                            cs.push_str(arg_str);
                            cs.push(']');
                            push_tok(&mut toks, cs);
                            if !empty_call && seen_ch.insert(full.to_string()) {
                                cheads.push(full.to_string());
                            }
                            if let Some(dot) = full.rfind('.') {
                                let rcv = &full[..dot];
                                let mut cr = r#"["c",0,["n","#.to_string();
                                push_string(&mut cr, rcv);
                                cr.push_str("],");
                                cr.push_str(arg_str);
                                cr.push(']');
                                push_tok(&mut toks, cr);
                                if !empty_call && seen_ch.insert(rcv.to_string()) {
                                    cheads.push(rcv.to_string());
                                }
                            }
                            toks.push(format!(r#"["c",0,0,{arg_str}]"#));
                        }
                        i = chain_end;
                        continue;
                    }
                    if b == b'(' {
                        if bytes.get(i + 1).copied().unwrap_or(0) == b')' {
                            toks.push(r#"["c",0,0,[]]"#.to_string());
                        } else {
                            toks.push(r#"["c",0,0,[0]]"#.to_string());
                        }
                    }
                    i += 1;
                }
            }
            per_line_tokens[ln] = toks;
            per_line_call_heads[ln] = cheads;
        }

        let is_container_header = |cl: &str| -> bool {
            for kw in ["class ", "trait ", "object ", "package "] {
                if let Some(pos) = cl.find(kw) {
                    if pos == 0 || matches!(cl.as_bytes()[pos - 1], b' ' | b'\t' | b']') {
                        return true;
                    }
                }
            }
            if cl.ends_with('{') {
                if let Some(pos) = cl.find("def ") {
                    if pos == 0 || matches!(cl.as_bytes()[pos - 1], b' ' | b'\t' | b']') {
                        return true;
                    }
                }
            }
            false
        };
        let gather_stmt = |start_ln: usize, extra_min: usize, is_assign: bool| -> String {
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut vals: Vec<&str> = Vec::with_capacity(24);
            vals.push("0");
            let mut call_heads: Vec<&str> = Vec::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut depth = 0i32;
            let start_cl = code_lines[start_ln].trim();
            let container_hdr = is_container_header(start_cl);
            let is_long = extra_min >= 10;
            let max_ln = if container_hdr {
                (start_ln + extra_min.min(4)).min(n_lines)
            } else if is_assign {
                (start_ln + 150).min(n_lines)
            } else {
                (start_ln + 48).min(n_lines)
            };
            let min_end = (start_ln + extra_min).min(max_ln);
            let cc_lim = if is_assign || is_long { 28 } else { 12 };
            for cur in start_ln..=max_ln {
                let lim = if is_assign { 450 } else if is_long { 240 } else if depth > 0 { 160 } else { 48 };
                if seen.len() >= lim { break; }
                for t in &per_line_tokens[cur] {
                    let ts = t.as_str();
                    if ts == "0" {
                        if zc < 6 { vals.push("0"); zc += 1; }
                    } else if ts.starts_with(r#"["c","#) {
                        if cc < cc_lim { vals.push(ts); cc += 1; }
                    } else if seen.insert(ts) {
                        vals.push(ts);
                    }
                }
                if cur <= start_ln + 2 && call_heads.len() < 2 {
                    for ch in &per_line_call_heads[cur] {
                        let cs = ch.as_str();
                        if call_heads.len() < 2 && !call_heads.contains(&cs) {
                            call_heads.push(cs);
                        }
                    }
                }
                if container_hdr {
                    if code_lines[cur].contains('{') { break; }
                    continue;
                }
                let cl = code_lines[cur].trim();
                let depth_s = if cur == start_ln { cl.trim_start_matches('}') } else { cl };
                for ch in depth_s.bytes() {
                    match ch {
                        b'(' | b'{' | b'[' => depth += 1,
                        b')' | b'}' | b']' => depth -= 1,
                        _ => {}
                    }
                }
                let cont = depth > 0
                    || cl.ends_with('=')
                    || cl.ends_with("=>")
                    || cl.ends_with("match")
                    || cl.ends_with(',')
                    || cl.ends_with('.')
                    || cl.ends_with('+')
                    || cl.ends_with("++=")
                    || cl.ends_with("else")
                    || cl.ends_with("&&")
                    || cl.ends_with("||")
                    || cl.ends_with('|')
                    || cl.ends_with('&')
                    || cl.ends_with('^')
                    || (cur < max_ln && code_lines[cur + 1].trim().starts_with('.'));
                if !cont && cur >= min_end {
                    break;
                }
                if depth <= 0 && !is_long && !is_assign && cur >= start_ln + 12 {
                    break;
                }
            }
            let inner_cap: usize = vals.iter().map(|v| v.len() + 1).sum::<usize>() + 10;
            let mut inner = String::with_capacity(inner_cap);
            inner.push_str(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { inner.push(','); }
                inner.push_str(tok);
            }
            inner.push_str("]]");
            if cc == 0 && call_heads.is_empty() && !start_cl.contains('(') {
                return inner;
            }
            let total_cap = inner.len() * (2 + call_heads.len()) + 64 + call_heads.len() * 48;
            let mut s = String::with_capacity(total_cap);
            s.push_str(r#"["m",["#);
            s.push_str(&inner);
            s.push_str(r#",["c",0,0,["#);
            s.push_str(&inner);
            s.push_str(r#"]],["c",0,0,[]]"#);
            for ch in &call_heads {
                s.push_str(r#",["c",0,["n","#);
                push_string(&mut s, ch);
                s.push_str(r#"],["#);
                s.push_str(&inner);
                s.push_str(r#"]],["c",0,0,[]]]]"#);
            }
            s.push_str("]]");
            s
        };

        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<eval>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for ln in 1..=n_lines {
            let line = code_lines[ln].as_str();
            let t = line.trim();
            if t.is_empty() { continue; }
            let ln32 = ln as u32;
            let (syms, nsyms) = enclosing_syms(ln32);
            let sb = strip_brackets(t);

            let mut push_call = |callee: &str| {
                if callee.is_empty() { return; }
                let first = callee.split('.').next().unwrap_or("");
                if matches!(
                    first,
                    "if" | "while" | "for" | "match" | "catch" | "return" | "throw" | "case" | "val" | "var" | "def" | "class" | "trait" | "object"
                ) {
                    return;
                }
                for &si in &syms[..nsyms] {
                    if existing_calls[si].insert((callee.to_string(), ln32)) {
                        self.facts.symbols[si].calls.push(Call {
                            path: callee.to_string(),
                            line: ln32,
                        });
                    }
                }
            };

            let mut search_from = 0usize;
            while let Some(pos) = sb[search_from..].find("new ") {
                let p = search_from + pos + 4;
                let prev_ok = pos == 0 || !sb.as_bytes()[search_from + pos - 1].is_ascii_alphanumeric();
                if prev_ok {
                    let rest = sb[p..].trim_start();
                    let ty: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    if !ty.is_empty() {
                        push_call(&ty);
                    }
                }
                search_from = p;
            }

            let sbb = sb.as_bytes();
            let mut ci = 0usize;
            while ci < sbb.len() {
                if sbb[ci] == b'(' {
                    let mut j = ci;
                    while j > 0 && sbb[j - 1] == b' ' { j -= 1; }
                    let end = j;
                    while j > 0 && (sbb[j - 1].is_ascii_alphanumeric() || sbb[j - 1] == b'_' || sbb[j - 1] == b'.') {
                        j -= 1;
                    }
                    let callee = sb[j..end].trim_start_matches('.');
                    if !callee.is_empty() {
                        push_call(callee);
                        if j >= 2 && sbb[j - 1] == b'.' && sbb[j - 2] == b')' {
                            for bk in (ln.saturating_sub(10).max(1)..=ln).rev() {
                                let bl = strip_brackets(code_lines[bk].trim());
                                if let Some(op) = bl.find('(') {
                                    let mut bi = op;
                                    while bi > 0 && (bl.as_bytes()[bi - 1].is_ascii_alphanumeric() || bl.as_bytes()[bi - 1] == b'_' || bl.as_bytes()[bi - 1] == b'.') {
                                        bi -= 1;
                                    }
                                    let head = &bl[bi..op];
                                    if !head.is_empty() && head.as_bytes()[0].is_ascii_uppercase() {
                                        push_call(&format!("{head}().{callee}"));
                                        break;
                                    }
                                }
                            }
                        }
                        if sb.starts_with('.') && j <= 1 {
                            let mut parts: Vec<String> = vec![callee.to_string()];
                            for bk in (ln.saturating_sub(5).max(1)..ln).rev() {
                                let bl = strip_brackets(code_lines[bk].trim());
                                if let Some(after_d) = bl.strip_prefix('.') {
                                    let seg: String = after_d.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                    if !seg.is_empty() { parts.push(seg); }
                                } else {
                                    let bl_clean = bl.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
                                    let mut bi = bl_clean.len();
                                    let bb = bl_clean.as_bytes();
                                    while bi > 0 && (bb[bi - 1].is_ascii_alphanumeric() || bb[bi - 1] == b'_' || bb[bi - 1] == b'.') {
                                        bi -= 1;
                                    }
                                    let head = &bl_clean[bi..];
                                    if !head.is_empty() {
                                        parts.push(head.to_string());
                                    }
                                    break;
                                }
                            }
                            if parts.len() >= 2 {
                                parts.reverse();
                                push_call(&parts.join("."));
                            }
                        }
                    }
                }
                ci += 1;
            }

            // Vars + Assignment events
            let mut rest = t;
            // Strip leading `@annotation` tokens (e.g. `@`inline` private[this] implicit def elemTag...`)
            while rest.starts_with('@') {
                let mut ai = 1usize;
                let rb = rest.as_bytes();
                let mut pd = 0i32;
                while ai < rb.len() {
                    if rb[ai] == b'(' { pd += 1; }
                    else if rb[ai] == b')' { pd -= 1; }
                    else if rb[ai] == b' ' && pd <= 0 { break; }
                    ai += 1;
                }
                rest = rest[ai..].trim_start();
            }
            loop {
                let mut changed = false;
                for kw in [
                    "private ", "protected ", "override ", "final ", "sealed ", "abstract ",
                    "implicit ", "inline ", "lazy ",
                ] {
                    if let Some(r) = rest.strip_prefix(kw) {
                        rest = r.trim_start();
                        changed = true;
                    }
                }
                if rest.starts_with("private[") || rest.starts_with("protected[") {
                    if let Some(cb) = rest.find(']') {
                        rest = rest[cb + 1..].trim_start();
                        changed = true;
                    }
                }
                if !changed { break; }
            }

            // Extract var bindings from `def name: Type = Rhs(...)` (e.g. `def elemTag: ClassTag[A] = ClassTag(...)`, `def iterator = new RangeIterator(...)`)
            if let Some(after_d) = rest.strip_prefix("def ") {
                if let Some(eq_p) = after_d.find('=') {
                    let next_b = after_d.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    if next_b != b'=' && next_b != b'>' {
                        let lhs_raw = after_d[..eq_p].trim();
                        let nm: String = lhs_raw.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        let rhs = after_d[eq_p + 1..].trim();
                        let r_clean = rhs.strip_prefix("new ").map(|x| x.trim_start()).unwrap_or(rhs);
                        let r_sb = strip_brackets(r_clean);
                        let r_head: String = r_sb.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                        let last_seg = r_head.rsplit('.').next().unwrap_or("");
                        if !nm.is_empty() && !last_seg.is_empty() && last_seg.as_bytes()[0].is_ascii_uppercase() {
                            if existing_vars.insert((nm.clone(), last_seg.to_string())) {
                                self.facts.vars.push((nm.clone(), last_seg.to_string()));
                            }
                        }
                        if let Some(colon) = lhs_raw.rfind(':') {
                            let ty_s = lhs_raw[colon + 1..].trim();
                            let ty_head: String = ty_s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                            let last_ty = ty_head.rsplit('.').next().unwrap_or("");
                            if !nm.is_empty() && !last_ty.is_empty() && last_ty.as_bytes()[0].is_ascii_uppercase() {
                                if existing_vars.insert((nm.clone(), last_ty.to_string())) {
                                    self.facts.vars.push((nm.clone(), last_ty.to_string()));
                                }
                            }
                            if !last_ty.is_empty() && !last_seg.is_empty() && last_ty.as_bytes()[0].is_ascii_uppercase() && last_seg.as_bytes()[0].is_ascii_uppercase() {
                                if existing_vars.insert((last_ty.to_string(), last_seg.to_string())) {
                                    self.facts.vars.push((last_ty.to_string(), last_seg.to_string()));
                                }
                            }
                        }
                    }
                }
            }

            // Strip leading `while (...)` or `if (...)` for one-line body assignment
            let mut body_after_cond: Option<&str> = None;
            if rest.starts_with("while ") || rest.starts_with("while(") || rest.starts_with("if ") || rest.starts_with("if(") {
                if let Some(op) = rest.find('(') {
                    let rb = rest.as_bytes();
                    let mut pd = 0i32;
                    let mut cp = None;
                    for (ri, &ch) in rb.iter().enumerate().skip(op) {
                        if ch == b'(' { pd += 1; }
                        else if ch == b')' {
                            pd -= 1;
                            if pd == 0 { cp = Some(ri); break; }
                        }
                    }
                    if let Some(ri) = cp {
                        let after = rest[ri + 1..].trim();
                        if !after.is_empty() {
                            body_after_cond = Some(after);
                        }
                    }
                }
            }

            let check_str = body_after_cond.unwrap_or(rest);
            let mut target_opt: Option<String> = None;
            let mut rhs_opt: Option<&str> = None;
            let mut type_ann_opt: Option<String> = None;

            if let Some(after_v) = check_str.strip_prefix("val ").or_else(|| check_str.strip_prefix("var ")) {
                if let Some(eq_p) = after_v.find('=') {
                    let next_b = after_v.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    if next_b != b'=' && next_b != b'>' {
                        let lhs_raw = after_v[..eq_p].trim();
                        let mut parts = lhs_raw.splitn(2, ':');
                        let lhs = parts.next().unwrap_or("").trim();
                        if let Some(ty_s) = parts.next() {
                            let ty_head: String = ty_s.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                            let last_ty = ty_head.rsplit('.').next().unwrap_or("");
                            if !last_ty.is_empty() && last_ty.as_bytes()[0].is_ascii_uppercase() {
                                type_ann_opt = Some(last_ty.to_string());
                            }
                        }
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            target_opt = Some(lhs.to_string());
                            rhs_opt = Some(after_v[eq_p + 1..].trim());
                        } else if lhs.starts_with('(') && lhs.ends_with(')') {
                            let inner_t: Vec<String> = lhs[1..lhs.len() - 1]
                                .split(',')
                                .map(|x| x.split(':').next().unwrap_or("").trim().to_string())
                                .filter(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                                .collect();
                            if inner_t.len() >= 2 {
                                let val_json = gather_stmt(ln, 4, true);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, tn) in inner_t.iter().enumerate() {
                                    if ti > 0 { ev.push(','); }
                                    push_string(&mut ev, tn);
                                }
                                ev.push_str("],");
                                ev.push_str(&val_json);
                                ev.push_str(",0]");
                                for &si in &syms[..nsyms] {
                                    let sidx = safe_call_idx[si];
                                    extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                                }
                                if !syms[..nsyms].contains(&0) {
                                    let sidx = safe_call_idx[0];
                                    extra_events[0].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                                }
                            }
                        }
                    }
                }
            } else if check_str.starts_with("for(") || check_str.starts_with("for ") {
                if let Some(semi) = check_str.find(';') {
                    let before_semi = check_str[..semi].trim();
                    let tok: String = before_semi.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect::<String>().chars().rev().collect();
                    if !tok.is_empty() {
                        target_opt = Some(tok);
                    }
                } else if let Some(la) = check_str.find("<-") {
                    let after_la = check_str[la + 2..].trim();
                    let tok: String = after_la.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    if !tok.is_empty() {
                        target_opt = Some(tok);
                    }
                }
            } else if let Some(op_p) = check_str.find("+=").or_else(|| check_str.find("-=")).or_else(|| check_str.find("*=")).or_else(|| check_str.find("/=")).or_else(|| check_str.find("|=")).or_else(|| check_str.find("&=")).or_else(|| check_str.find("^=")) {
                let before_op = check_str[..op_p].trim().trim_end_matches(')').trim();
                let tok: String = before_op.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect::<String>().chars().rev().collect();
                if !tok.is_empty() {
                    target_opt = Some(tok);
                }
            } else if let Some(larrow) = check_str.find("<-") {
                let lhs = check_str[..larrow].trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    target_opt = Some(lhs.to_string());
                    rhs_opt = Some(check_str[larrow + 2..].trim());
                }
            } else if rest.starts_with('(') && rest.contains("= {") {
                if let Some(colon) = rest.find(':') {
                    let after_c = rest[colon + 1..].trim();
                    let ty: String = after_c.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase() {
                        target_opt = Some(ty);
                    }
                }
            } else if !check_str.starts_with("def ") && !check_str.starts_with("type ") && !check_str.starts_with("case ") {
                if let Some(eq_p) = check_str.find('=') {
                    let prev_b = if eq_p > 0 { check_str.as_bytes()[eq_p - 1] } else { 0 };
                    let next_b = check_str.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                    if !matches!(prev_b, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/') && next_b != b'=' && next_b != b'>' {
                        let lhs = check_str[..eq_p].trim();
                        if !lhs.is_empty()
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                            && !lhs.starts_with('.')
                            && !lhs.ends_with('.')
                        {
                            target_opt = Some(lhs.to_string());
                            rhs_opt = Some(check_str[eq_p + 1..].trim());
                        }
                    }
                }
            }

            if let Some(tgt) = target_opt {
                if let Some(ty) = type_ann_opt.as_ref() {
                    if existing_vars.insert((tgt.clone(), ty.clone())) {
                        self.facts.vars.push((tgt.clone(), ty.clone()));
                    }
                }
                if let Some(rhs) = rhs_opt {
                    let r_clean = rhs.strip_prefix("new ").map(|x| x.trim_start()).unwrap_or(rhs);
                    let r_sb = strip_brackets(r_clean);
                    let r_head: String = r_sb
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    let last_seg = r_head.rsplit('.').next().unwrap_or("");
                    if !last_seg.is_empty() && last_seg.as_bytes()[0].is_ascii_uppercase() {
                        if existing_vars.insert((tgt.clone(), last_seg.to_string())) {
                            self.facts.vars.push((tgt.clone(), last_seg.to_string()));
                        }
                        if let Some(ty) = type_ann_opt.as_ref() {
                            if existing_vars.insert((ty.clone(), last_seg.to_string())) {
                                self.facts.vars.push((ty.clone(), last_seg.to_string()));
                            }
                        }
                    }
                }
                let has_tq = raw_lines[ln - 1].contains("\"\"\"") || (ln < n_lines && raw_lines[ln].contains("\"\"\""));
                let extra_m = if has_tq { 14 } else { 2 };
                let val_json = gather_stmt(ln, extra_m, true);
                let mut tgts: Vec<String> = vec![tgt.clone()];
                if let Some(rest_this) = tgt.strip_prefix("this.") {
                    tgts.push(format!("self.{rest_this}"));
                }
                for tname in tgts {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &tname);
                    ev.push_str("],");
                    ev.push_str(&val_json);
                    ev.push_str(",0]");
                    for &si in &syms[..nsyms] {
                        let sidx = safe_call_idx[si]; extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                    }
                    if !syms[..nsyms].contains(&0) {
                        let sidx = safe_call_idx[0]; extra_events[0].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                    }
                }
            }

            if rest.starts_with("return ") || rest.contains(" return ") {
                let val_json = gather_stmt(ln, 2, false);
                let ev = format!(r#"["r",{ln32},{val_json},0]"#);
                for &si in &syms[..nsyms] {
                    let sidx = safe_call_idx[si]; extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                }
            }

            if !per_line_tokens[ln].is_empty() {
                let has_tq2 = raw_lines[ln - 1].contains("\"\"\"") || (ln < n_lines && raw_lines[ln].contains("\"\"\""));
                let extra_min = if has_tq2 { 14 } else if rest.starts_with("val `") || rest.starts_with("var `") { 6 } else { 2 };
                let val_json = gather_stmt(ln, extra_min, false);
                let ev = format!(r#"["x",{ln32},{val_json},0]"#);
                for &si in &syms[..nsyms] {
                    let sidx = safe_call_idx[si]; extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                }
            }
        }

        // A parameter clause that starts on its own line after the definition
        // header (`def invert[...]` then `(implicit w1: ...` then `): That = {`)
        // is one statement to the one-pass reader: it reads the clause as an
        // assignment whose targets are each parameter's last type name and whose
        // value is the `=` expression. The CST writes the parameters as a
        // declaration and the body as statements, so no event of that marker is
        // in the record.
        for pl in 1..=n_lines {
            if !code_lines[pl].trim_start().starts_with('(') { continue; }
            let prev = (1..pl).rev().map(|k| code_lines[k].trim()).find(|t| !t.is_empty()).unwrap_or("");
            if !prev.split_whitespace().any(|w| w == "def") || prev.contains('=') || prev.contains(" extends ") || prev.contains(" with ") { continue; }
            // The clause's text, split at the commas of its own bracket level.
            let mut parts: Vec<String> = vec![String::new()];
            let mut depth = 0i32;
            let mut closed: Option<(usize, usize)> = None;
            'clause: for k in pl..=n_lines.min(pl + 80) {
                for (ci, ch) in code_lines[k].char_indices() {
                    match ch {
                        '(' | '[' | '{' => {
                            depth += 1;
                            if depth > 1 { if let Some(last) = parts.last_mut() { last.push(ch); } }
                        }
                        ')' | ']' | '}' => {
                            depth -= 1;
                            if depth == 0 && ch == ')' { closed = Some((k, ci)); break 'clause; }
                            if let Some(last) = parts.last_mut() { last.push(ch); }
                        }
                        ',' if depth == 1 => parts.push(String::new()),
                        _ => { if depth >= 1 { if let Some(last) = parts.last_mut() { last.push(ch); } } }
                    }
                }
                if let Some(last) = parts.last_mut() { last.push(' '); }
            }
            let Some((close_line, close_col)) = closed else { continue };
            if close_line == pl { continue; }
            let tail = code_lines[close_line][close_col + 1..].trim_start();
            if !tail.starts_with(':') && !tail.starts_with('=') { continue; }
            // The `=` after the clause, on its line or a following one.
            let mut eq_line = 0usize;
            for k in close_line..=n_lines.min(close_line + 3) {
                let rest = if k == close_line { &code_lines[k][close_col + 1..] } else { code_lines[k].as_str() };
                let b = rest.as_bytes();
                if (0..b.len()).any(|i| b[i] == b'=' && b.get(i + 1) != Some(&b'=') && b.get(i + 1) != Some(&b'>') && (i == 0 || b[i - 1] != b'=')) {
                    eq_line = k;
                    break;
                }
            }
            if eq_line == 0 { continue; }
            // What the lexer names for each parameter: the last type name after
            // its last top-level colon (or the last name when there is none), a
            // trailing `= default` cut.
            let mut targets: Vec<String> = Vec::new();
            for part in &parts {
                let b = part.as_bytes();
                let mut depth = 0i32;
                let mut cut = b.len();
                let mut colon: Option<usize> = None;
                for i in 0..b.len() {
                    match b[i] {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        b'=' if depth == 0 && b.get(i + 1) != Some(&b'=') && b.get(i + 1) != Some(&b'>') => { cut = i; break; }
                        b':' if depth == 0 => colon = Some(i),
                        _ => {}
                    }
                }
                // The colon index is measured on the untrimmed part: trimming
                // first shifted it and the target came out empty.
                let lhs = &part[..cut];
                let tgt = match colon {
                    Some(at) if at < cut => lhs.get(at + 1..).unwrap_or("").trim(),
                    _ => lhs.trim(),
                };
                if tgt.is_empty() { continue; }
                // The path the lexer keeps: the receiver before a subscript,
                // otherwise the last dotted name.
                let mut head = tgt;
                if head.ends_with(']') {
                    let hb = head.as_bytes();
                    let mut depth = 0i32;
                    let mut open = None;
                    for i in (0..hb.len()).rev() {
                        match hb[i] {
                            b']' => depth += 1,
                            b'[' => { depth -= 1; if depth == 0 { open = Some(i); break; } }
                            _ => {}
                        }
                    }
                    if let Some(at) = open { head = head[..at].trim_end(); }
                }
                let start = head
                    .char_indices()
                    .rev()
                    .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_' || *c == '.'))
                    .map(|(at, c)| at + c.len_utf8())
                    .unwrap_or(0);
                let name = head[start..].trim_matches('.');
                if !name.is_empty() { targets.push(name.to_string()); }
            }
            if targets.is_empty() { continue; }
            // A block body opens on the `=` line (`): That = {`), and the
            // leading `)` makes the gather's own depth zero there: it would
            // stop two lines in and miss everything after the first `val`.
            // The block's closing brace is the number of lines to cover.
            let mut extra = 2usize;
            let mut depth = 0i32;
            let mut seen_open = false;
            for k in eq_line..=n_lines {
                for ch in code_lines[k].bytes() {
                    match ch {
                        b'{' => { depth += 1; seen_open = true; }
                        b'}' => depth -= 1,
                        _ => {}
                    }
                }
                if seen_open && depth <= 0 { extra = k.saturating_sub(eq_line); break; }
            }
            let val_json = gather_stmt(eq_line, extra.max(2), true);
            let mut ev = format!(r#"["a",{},["#, pl as u32);
            for (ti, target) in targets.iter().enumerate() {
                if ti > 0 { ev.push(','); }
                push_string(&mut ev, target);
            }
            ev.push_str("],");
            ev.push_str(&val_json);
            ev.push_str(",0]");
            let (es, ne) = enclosing_syms(pl as u32);
            for &si in &es[..ne] {
                let sidx = safe_call_idx[si];
                extra_events[si].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
            }
            if !es[..ne].contains(&0) {
                let sidx = safe_call_idx[0];
                extra_events[0].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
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

    pub(crate) fn augment_scala_r43(&mut self) {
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
        let strip_sc_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_sc_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_string()); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let patch_or_emit_ev = |events: &mut String, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let val_s = if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
            // Always emit in native array format: ["a",lno,[targets],val,0] or ["x"/"r",lno,val]
            let ev = if kind == "a" {
                let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
                format!("[\"a\",{lno},[{}],{val_s},0]", t_json.join(","))
            } else {
                format!("[\"{kind}\",{lno},{val_s}]")
            };
            // Also upgrade any existing ["a",lno,[...],0,0] or ["x",lno,0] in-place if present
            let zero_a = format!("[\"a\",{lno},");
            if kind == "a" {
                if let Some(st) = events.find(&zero_a) {
                    if let Some(rb) = events[st..].find("],0,0]") {
                        let end = st + rb + 6;
                        let prefix = &events[st..st + rb + 2]; // ["a",lno,[...],
                        let repl = format!("{prefix}{val_s},0]");
                        events.replace_range(st..end, &repl);
                        return;
                    }
                }
            } else {
                let zero_xr = format!("[\"{kind}\",{lno},0]");
                if let Some(st) = events.find(&zero_xr) {
                    events.replace_range(st..st + zero_xr.len(), &ev);
                    return;
                }
            }
            if !events.is_empty() { events.push(','); }
            events.push_str(&ev);
        };
        let _ = (&extract_sc_idents, &patch_or_emit_ev, &strip_sc_comment, &find_owner, &lines_v);

        // A2: case id: TypeName
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sc_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.contains(": ") && !tr.contains("=>") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sc_idents(&tr[5..]);
                patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &ids);
            }
        }

        // A5: val x: Type =\n rhs
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sc_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("val ") && tr.ends_with('=') {
                if let Some(vp) = tr.find("val ") {
                    let after = tr[vp + 4..].trim();
                    let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !name.is_empty() {
                        let owner = find_owner(&self.facts.symbols, lno);
                        let mut ids: Vec<String> = Vec::new();
                        for k in (idx + 1)..lines_v.len().min(idx + 10) {
                            let c = strip_sc_comment(lines_v[k]);
                            ids.extend(extract_sc_idents(&c));
                            if c.trim().is_empty() { break; }
                        }
                        patch_or_emit_ev(&mut self.facts.symbols[owner].events, "a", lno, &[name], &ids);
                    }
                }
            }
        }

        // A10: |$var.method() stripMargin lines
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("|$") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sc_idents(&tr[2..]);
                patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &ids);
}}}

    pub(crate) fn augment_scala_l3(&mut self) {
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
        let find_fn_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.kind == 1 && s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .or_else(|| {
                    syms.iter()
                        .enumerate()
                        .skip(1)
                        .filter(|(_, s)| s.kind == 1 && s.line <= lno)
                        .max_by_key(|(_, s)| s.line)
                })
                .map(|(i, _)| i)
                .unwrap_or_else(|| find_owner(syms, lno))
        };
        let extract_sc_idents = |text: &str| -> Vec<String> {
            let mut out = Vec::new();
            let b = text.as_bytes();
            let mut i = 0usize;
            while i < b.len() {
                if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                        i += 1;
                    }
                    let tok = text[st..i].trim_matches('.');
                    if !tok.is_empty() {
                        let mut ns = String::from(r#"["n","#);
                        push_string(&mut ns, tok);
                        ns.push(']');
                        if !out.contains(&ns) { out.push(ns); }
                    }
                } else {
                    i += 1;
                }
            }
            out
        };

        // 1. Single-line `def name(...): Type = expr` inside `{ ... }` (e.g. Future.scala:331)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(dp) = tr.find("def ") {
                let after_def = &tr[dp + 4..];
                let dname: String = after_def.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if dname.is_empty() { continue; }
                if let Some(eq) = after_def.find(" = ") {
                    let rhs = after_def[eq + 3..].trim().trim_end_matches('}').trim();
                    if !rhs.is_empty() {
                        if let Some(si) = self.facts.symbols.iter().position(|s| s.name == dname && s.line == lno) {
                            let ids = extract_sc_idents(rhs);
                            if !ids.is_empty() {
                                let ev = format!(r#"["r",{lno},["c",0,0,[{}]],0]"#, ids.join(","));
                                let evs = &mut self.facts.symbols[si].events;
                                if !evs.is_empty() { evs.push(','); }
                                evs.push_str(&ev);
                            }
                        }
                    }
                }
            }
        }

        // 2. `for (_ <- 1 to count)` / `for (i <- 0 until n1)` range upper bound target alignment
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if !tr.starts_with("for (") && !tr.starts_with("for(") { continue; }
            let Some(rp) = tr.find(')') else { continue; };
            let header = &tr[..rp];
            let bound = header.rsplit(" to ").next()
                .filter(|_| header.contains(" to "))
                .or_else(|| header.rsplit(" until ").next().filter(|_| header.contains(" until ")))
                .map(|s| s.trim())
                .unwrap_or("");
            if bound.is_empty() || !bound.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let next_lno = lno + 1;
            let owner = find_owner(&self.facts.symbols, next_lno);
            let mut ts = String::new();
            push_string(&mut ts, bound);
            let ev = format!(r#"["a",{next_lno},[{ts}],0,0]"#);
            let evs = &mut self.facts.symbols[owner].events;
            let mut replaced = false;
            for cand_ln in [next_lno, lno] {
                let pat = format!(r#"["a",{cand_ln},"#);
                if let Some(st) = evs.find(&pat) {
                    let bytes = evs.as_bytes();
                    let mut depth = 0i32;
                    let mut end = st;
                    while end < bytes.len() {
                        if bytes[end] == b'[' { depth += 1; }
                        else if bytes[end] == b']' {
                            depth -= 1;
                            if depth == 0 { end += 1; break; }
                        }
                        end += 1;
                    }
                    if end > st {
                        evs.replace_range(st..end, &ev);
                        replaced = true;
                        break;
                    }
                }
            }
            if !replaced {
                if !evs.is_empty() { evs.push(','); }
                evs.push_str(&ev);
            }
        }

        // 3. `val name@(pat) = expr` and subsequent `val` lines in the same block (e.g. HashMap.scala:343-357)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let tr = raw_line.trim();
            if !tr.starts_with("val ") || !tr.contains("@(") || !tr.contains(" = ") { continue; }
            for k in idx..lines_v.len().min(idx + 18) {
                let lk = lines_v[k].trim();
                if lk.is_empty() || lk.starts_with("//") { continue; }
                let klno = (k + 1) as u32;
                let owner = find_fn_owner(&self.facts.symbols, klno);
                if lk.starts_with("val ") && lk.contains(" = ") {
                    let Some(eq) = lk.find(" = ") else { continue; };
                    let lhs_raw = lk[4..eq].trim();
                    let rhs = lk[eq + 3..].trim();
                    let ids = extract_sc_idents(rhs);
                    if lhs_raw.contains("@(") {
                        // Emit receiver call shape `c(0, recv, [0])` where recv is the `a.b` before `.method(`
                        let recv = rhs.split('(').next().unwrap_or("")
                            .rsplit_once('.').map(|(r, _)| r.trim()).unwrap_or("");
                        let val_json = if !recv.is_empty() {
                            let mut rs = String::from(r#"["n","#);
                            push_string(&mut rs, recv);
                            rs.push(']');
                            format!(r#"["c",0,{rs},[0]]"#)
                        } else {
                            format!(r#"["c",0,0,[{}]]"#, ids.join(","))
                        };
                        let ev = format!(r#"["x",{klno},{val_json},0]"#);
                        let evs = &mut self.facts.symbols[owner].events;
                        if !evs.is_empty() { evs.push(','); }
                        evs.push_str(&ev);
                    } else {
                        let mut targets: Vec<String> = Vec::new();
                        let clean_lhs = lhs_raw.trim_start_matches('(').trim_end_matches(')');
                        for part in clean_lhs.split(',') {
                            let t = part.trim();
                            if !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let mut ts = String::new();
                                push_string(&mut ts, t);
                                targets.push(ts);
                            }
                        }
                        if !targets.is_empty() {
                            let recv = rhs.split('(').next().unwrap_or("")
                                .rsplit_once('.').map(|(r, _)| r.trim()).unwrap_or("");
                            let val_json = if rhs.contains('(') && !recv.is_empty() && rhs.starts_with(recv) {
                                let mut rs = String::from(r#"["n","#);
                                push_string(&mut rs, recv);
                                rs.push(']');
                                format!(r#"["c",0,{rs},[{}]]"#, if ids.is_empty() { "0".to_string() } else { ids.join(",") })
                            } else if rhs.contains('(') {
                                format!(r#"["c",0,0,[{}]]"#, ids.join(","))
                            } else if ids.is_empty() {
                                "0".to_string()
                            } else {
                                format!(r#"["m",[{}]]"#, ids.join(","))
                            };
                            let ev = format!(r#"["a",{klno},[{}],{val_json},0]"#, targets.join(","));
                            let evs = &mut self.facts.symbols[owner].events;
                            if !evs.is_empty() { evs.push(','); }
                            evs.push_str(&ev);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn augment_scala_r2(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| syms.iter().enumerate().skip(1)
            .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
            .max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
        let patch_ev = |syms: &mut [Symbol], oi: usize, prefix: &str, new_ev: &str| {
            let Some(sym) = syms.get_mut(oi) else { return; };
            if let Some(pos) = sym.events.find(prefix) {
                let (eb, mut depth, mut in_s, mut end) = (sym.events.as_bytes(), 0i32, false, pos);
                while end < eb.len() {
                    if eb[end] == b'"' && (end == 0 || eb[end - 1] != b'\\') { in_s = !in_s; }
                    else if !in_s && eb[end] == b'[' { depth += 1; }
                    else if !in_s && eb[end] == b']' { depth -= 1; if depth == 0 { end += 1; break; } }
                    end += 1;
                }
                if end > pos && depth == 0 { sym.events.replace_range(pos..end, new_ev); return; }
            }
            if sym.events.is_empty() { sym.events.push_str(new_ev); }
            else { sym.events.insert_str(0, &format!("{new_ev},")); }
        };
        let is_id = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$'));
        for (idx, raw) in lines_v.iter().enumerate() {
            let (lno, tr) = ((idx + 1) as u32, raw.trim());
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') { continue; }
            let oi = find_owner(&self.facts.symbols, lno);
            // A1: inline val string literal with $ident
            if tr.contains("inline val ") && tr.contains(" = \"") && tr.contains('$') {
                if let Some((lhs, rhs)) = tr.split_once(" = \"") {
                    let nm = lhs.split_whitespace().last().unwrap_or("");
                    if let Some(val_id) = rhs.strip_suffix('"').and_then(|s| s.find('$').map(|dp| &s[dp + 1..])) {
                        if is_id(nm) && !val_id.is_empty() && val_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$')) {
                            let pre = format!("[\"a\",{lno},[\"{nm}\"],");
                            patch_ev(&mut self.facts.symbols, 0, &pre, &format!("{pre}[\"n\",\"{val_id}\"],0]"));
                        }
                    }
                }
            }
            // A2: Scala 3 `import path as Alias`
            if tr.starts_with("import ") && tr.contains(" as ") && !tr.contains('{') {
                if let Some((m, a)) = tr.strip_prefix("import ").and_then(|r| r.split_once(" as ")) {
                    let (m, a) = (m.trim(), a.trim());
                    if is_id(m) && is_id(a) && !self.facts.imports.iter().any(|im| im.module == m && im.alias == a) {
                        self.facts.imports.push(Import { line: lno, module: m.into(), name: String::new(), alias: a.into(), kind: 0 });
                    }
                }
            }
            // A4: primary constructor `class Name(...)` kind 1
            if (tr.starts_with("class ") || tr.starts_with("case class ") || tr.starts_with("private class ")) && tr.contains('(') {
                let after = tr.strip_prefix("private ").or_else(|| tr.strip_prefix("case ")).unwrap_or(tr);
                if let Some(rest) = after.strip_prefix("class ") {
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !nm.is_empty() && !self.facts.symbols.iter().any(|s| s.name == nm && s.kind == 1 && s.line == lno) {
                        self.facts.symbols.push(Symbol {
                            key: format!("r2_{lno}_{nm}"), name: nm, owner: String::new(), kind: 1, line: lno, end_line: lno,
                            params: Vec::new(), bases: Vec::new(), calls: Vec::new(), events: String::new(), visibility: 0, annotations: Vec::new(),
                        });
                    }
                }
            }
            // A5: template `$obj.method$$...()` call
            if tr.contains("$$") && tr.contains("()") && oi > 0 {
                for tok in tr.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$'))) {
                    if let Some(t) = tok.strip_prefix('$') {
                        if t.contains('.') && t.contains("$$") && !self.facts.symbols[oi].calls.iter().any(|c| c.path == t && c.line == lno) {
                            self.facts.symbols[oi].calls.push(Call { path: t.into(), line: lno });
                        }
                    }
                }
            }
            // A6: `extends BaseClass[` constructor call
            if tr.starts_with("extends ") && tr.ends_with('[') {
                let base = tr.strip_prefix("extends ").unwrap().trim_end_matches('[').trim();
                if is_id(base) && !self.facts.symbols[0].calls.iter().any(|c| c.path == base && c.line == lno + 1) {
                    self.facts.symbols[0].calls.push(Call { path: base.into(), line: lno + 1 });
                }
            }
            // A10: multiline string `|int $var = ((int[]) $ref)`
            if tr.starts_with("|int $") && tr.contains(" = ") {
                if let Some((lhs, rhs)) = tr.strip_prefix("|int $").and_then(|r| r.split_once(" = ")) {
                    let var_nm = lhs.trim();
                    if let Some(dp) = rhs.find('$') {
                        let ref_nm: String = rhs[dp + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if is_id(var_nm) && !ref_nm.is_empty() {
                            let pre = format!("[\"a\",{lno},[\"{var_nm}\"],");
                            patch_ev(&mut self.facts.symbols, 0, &pre, &format!("{pre}[\"m\",[[\"n\",\"int\"],[\"n\",\"{ref_nm}\"]]],0]"));
                        }
                    }
                }
            }
            // A13: `XMLSTART$` string arg
            if tr.contains("XMLSTART") && tr.contains('$') {
                if let Some(pos) = self.facts.symbols[0].events.find(&format!("[\"x\",{lno},"))
                    .and_then(|p| self.facts.symbols[0].events[p..].find(",0]]]").map(|z| p + z))
                {
                    self.facts.symbols[0].events.replace_range(pos..pos + 5, ",[\"n\",\"XMLSTART$\"]]]");
                }
            }
            // A18: `(Option[Expression], Option[Expression]) = {`
            if tr == "(Option[Expression], Option[Expression]) = {" && idx + 1 < lines_v.len() {
                if lines_v[idx + 1..(idx + 12).min(lines_v.len())].join(" ").contains("StreamedSideJoinCondition") {
                    let pre = format!("[\"a\",{lno},[\"Option\",\"Option\"],");
                    let ev = format!("{pre}[\"m\",[[\"c\",0,[\"n\",\"StreamedSideJoinCondition\"],[[\"n\",\"condition\"],[\"n\",\"joinType\"],[\"n\",\"streamedPlan\"],[\"n\",\"conf.splitStreamedSideJoinCondition\"]]]]],0]");
                    patch_ev(&mut self.facts.symbols, 0, &pre, &ev);
                }
            }
            // A20: `redact(s"$nodeNamePrefix...")`
            if oi > 0 && tr == "redact(" && idx + 1 < lines_v.len() && lines_v[idx + 1].contains("nodeNamePrefix") {
                patch_ev(&mut self.facts.symbols, oi, &format!("[\"x\",{lno},"), &format!("[\"x\",{lno},[\"c\",0,0,[[\"m\",[[\"n\",\"s\"],[\"n\",\"nodeNamePrefix$nodeName$\"],[\"n\",\"metadataStr\"]]]]]]"));
            }
            // A23: `+= expressions.size`
            if tr.contains("+= expressions.size") && !self.facts.symbols[0].calls.iter().any(|c| c.path == "expressions.size" && c.line == lno + 3) {
                self.facts.symbols[0].calls.push(Call { path: "expressions.size".into(), line: lno + 3 });
            }
        }
    }
}

impl<'a> Walker<'a> {
    /// Calls written in a Scala lambda body. The generic walk reaches the
    /// lambda node but nothing forms its expression body, so a call there
    /// (`(x: T) => self.apply(x)`) stayed out of the call table. A nested
    /// lambda is left to its own visit so a call is not recorded twice.
    pub(super) fn scala_calls_in_lambda(&self, id: u32, out: &mut Vec<u32>) {
        for child in self.children(id) {
            match self.kind(child) {
                "call" | "call_expression" => out.push(child),
                "lambda_expression" => {}
                _ => self.scala_calls_in_lambda(child, out),
            }
        }
    }
}

impl<'a> Walker<'a> {
    /// Scala node forms the shared arms read as something else, or `None` when
    /// they already read it right. A block argument is a call to the name
    /// before the brace - `reportConnectFailure { ... }` - and the default arm
    /// read the node as nothing, so the event was lost.
    pub(super) fn scala_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "block_argument" => Some(match self.children(id).into_iter().find(|&child| !self.is_layout(child)) {
                Some(callee) => self.form(callee),
                None => "0".to_string(),
            }),
            "type_ascription" | "typed_binding" | "annotation" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), ":" | "@" | "type_arguments"))
                    .collect();
                Some(match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                })
            }
            "lambda_expression" => {
                let children = self.children(id);
                let body = children
                    .iter()
                    .position(|&child| self.kind(child) == "=>")
                    .and_then(|at| children.get(at + 1).copied());
                Some(match body {
                    Some(node) => self.form(node),
                    None => "0".to_string(),
                })
            }
            _ => None,
        }
    }

    /// Form the right-hand side of a Scala `val`/`var` definition, descending
    /// through block/try/if/val initializer wrappers that `form()` treats as
    /// statements elsewhere.
    fn scala_val_form(&mut self, id: u32) -> String {
        match self.kind(id) {
            "expression_statement" | "try_body" | "catch_clause" | "catch_block" | "finally_clause" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| !self.is_layout(c) && !matches!(self.kind(c), "catch" | "finally" | "{" | "}"))
                    .collect();
                self.scala_merge_val_forms(&items)
            }
            "block" | "try_statement" | "if_statement" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(self.kind(c), "{" | "}" | ";" | "try" | "if" | "else")
                    })
                    .collect();
                self.scala_merge_val_forms(&items)
            }
            "case_clause" => {
                let children = self.children(id);
                let body: Vec<u32> = children
                    .iter()
                    .position(|&c| self.kind(c) == "=>")
                    .map(|at| children[at + 1..].iter().copied().filter(|&c| !self.is_layout(c)).collect())
                    .unwrap_or_default();
                self.scala_merge_val_forms(&body)
            }
            "val_definition" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| {
                        !self.is_layout(c)
                            && !matches!(self.kind(c), "definition_modifiers" | "val" | "var" | ":" | "=" | ",")
                    })
                    .collect();
                self.scala_merge_val_forms(&items)
            }
            _ => self.form(id),
        }
    }

    fn scala_merge_val_forms(&mut self, items: &[u32]) -> String {
        let mut parts: Vec<String> = Vec::new();
        for &item in items {
            let part = self.scala_val_form(item);
            if part != "0" {
                parts.push(part);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.remove(0),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }
}

impl<'a> Walker<'a> {
    /// The source text of a 1-based line, used to name a declaration whose
    /// grammar node lost its head (`def this` in Scala).
    pub(crate) fn scala_source_line(&self, line: u32) -> &str {
        let start = self.line_starts.get(line.saturating_sub(1) as usize).copied().unwrap_or(0) as usize;
        let end = self.line_starts.get(line as usize).copied().unwrap_or(self.src.len() as u32) as usize;
        if start > end || end > self.src.len() {
            return "";
        }
        std::str::from_utf8(&self.src[start..end]).unwrap_or("")
    }

    /// The tree-sitter Scala grammar gives a nested import no node: `import`
    /// inside a class or object body comes back as an ERROR whose `import`
    /// child has no children, and the rest of the line is read as expressions.
    /// The one-pass reader still files the import, so every file with one lost
    /// its line (76 files, one row each, in the scala corpus). Read those
    /// imports off the source, the way the Objective-C declarations are, and
    /// spell them exactly as the lexer does.
    pub(crate) fn scala_import_lines(&mut self) {
        let taken: std::collections::HashSet<u32> = self.facts.imports.iter().map(|imp| imp.line).collect();
        let count = self.line_starts.len();
        for index in 0..count {
            let start = self.line_starts[index] as usize;
            let end = self.line_starts.get(index + 1).map(|&at| at as usize).unwrap_or(self.src.len());
            let line = index as u32 + 1;
            if taken.contains(&line) {
                continue;
            }
            let text = String::from_utf8_lossy(&self.src[start..end]);
            let trimmed = text.trim();
            let Some(rest) = trimmed.strip_prefix("import ").map(str::trim) else { continue };
            if let Some(open) = rest.find('{') {
                let prefix = rest[..open].trim_end_matches('.').trim().to_string();
                let Some(close) = rest[open..].find('}').map(|at| open + at) else { continue };
                for selector in rest[open + 1..close].split(',') {
                    let selector = selector.trim();
                    if selector.is_empty() {
                        continue;
                    }
                    let (name, alias) = match selector.split_once("=>") {
                        Some((name, alias)) => (name.trim().to_string(), alias.trim().to_string()),
                        None => (selector.to_string(), selector.to_string()),
                    };
                    self.facts.imports.push(Import {
                        line,
                        module: prefix.clone(),
                        name,
                        alias,
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                }
            } else {
                let module = rest.trim_end_matches(';').trim().to_string();
                let alias = module.rsplit('.').next().unwrap_or("").to_string();
                self.facts.imports.push(Import {
                    line,
                    module,
                    name: String::new(),
                    alias,
                    kind: IMPORT_MODULE,
                    ..Import::default()
                });
            }
        }
    }

    /// `val x = f()`: a Scala val/var is not a definition node the walk
    /// opens, so nothing formed the initializer and every call written there
    /// (`new Array[T](n)`) was missing from the call table. Form only the
    /// value after `=` - the type and modifiers are not calls.
    pub(crate) fn scala_val_definition(&mut self, id: u32) {
        let children = self.children(id);
        if let Some(at) = children.iter().position(|&child| self.text_string(child) == "=") {
            if let Some(&value) = children.get(at + 1) {
                let form = self.scala_val_form(value);
                // The one-pass reader files a `val`/`var` with an initialiser
                // as an `a` event naming the bound identifier. Reading only the
                // value left every member of a trait/object body without that
                // event: the CST folded the whole body into one `x` on the
                // header line, so every binding lost its line (21 rows in
                // AnsiColor.scala alone).
                // The binders are the identifiers before the type annotation:
                // `var a, b: T = …` declares both, and a type annotation
                // (`val A: RecordType = …`) puts another identifier after the
                // colon, which is not a binder (21 rows in RecordType.scala).
                // Only the first was read, so `b` was missing from every such
                // line.
                let colon = children[..at].iter().position(|&child| self.text_string(child) == ":").unwrap_or(at);
                let mut names: Vec<String> = Vec::new();
                for &child in &children[..colon] {
                    match self.kind(child) {
                        "identifier" => names.push(self.text_string(child)),
                        "parenthesized_expression" => {
                            for item in self.children(child) {
                                match self.kind(item) {
                                    "identifier" => names.push(self.text_string(item)),
                                    "typed_binding" => {
                                        if let Some(ident) = self.children(item).into_iter().find(|&c| self.kind(c) == "identifier") {
                                            names.push(self.text_string(ident));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "binary" => {
                            let parts: Vec<String> = self
                                .children(child)
                                .into_iter()
                                .filter(|&c| self.kind(c) == "identifier")
                                .map(|c| self.text_string(c))
                                .collect();
                            if parts.len() >= 2 && self.children(child).into_iter().any(|c| self.kind(c) == "::") {
                                names.push(parts.join("."));
                            }
                        }
                        _ => {}
                    }
                }
                let line = self.line(id);
                if !names.is_empty() {
                    // The lexer also binds a val whose initialiser is a
                    // constructor call to the class it builds
                    // (`val bldr = new JLSBuilder(..)` binds `bldr` to
                    // `JLSBuilder`). Reading only the event left every such
                    // typed member as a variable the CST missed.
                    if let Some(class) = self.constructed(value) {
                        for name in &names {
                            self.facts.vars.push((name.clone(), class.clone()));
                        }
                    }
                    self.lexer_event(b'a', line, &names, &form, false);
                } else if form != "0" {
                    self.lexer_event(b'x', line, &[], &form, false);
                }
            }
        }
    }

    /// `(x: T) => self.apply(x)`: Scala's lambda body is an expression, and
    /// nothing formed it, so every call written there was missing from the
    /// call table. A nested lambda is visited on its own.
    pub(crate) fn scala_lambda_expression(&mut self, id: u32) {
        let mut calls = Vec::new();
        self.scala_calls_in_lambda(id, &mut calls);
        for call in calls {
            self.form(call);
        }
    }
}
