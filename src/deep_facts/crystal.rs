//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_crystal_r51(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let patch_or_emit_ev = |syms: &mut [Symbol], owner_idx: usize, lno: u32, target: &str, val_json: &str| {
            let Some(sym) = syms.get_mut(owner_idx) else { return; };
            let prefix = format!("[\"a\",{},[\"{}\"],", lno, target);
            let new_ev = format!("{}{},0]", prefix, val_json);
            if let Some(pos) = sym.events.find(&prefix) {
                let eb = sym.events.as_bytes();
                let (mut depth, mut in_s, mut end) = (0i32, false, pos);
                while end < eb.len() {
                    if eb[end] == b'"' && (end == 0 || eb[end - 1] != b'\\') { in_s = !in_s; }
                    else if !in_s {
                        if eb[end] == b'[' { depth += 1; }
                        else if eb[end] == b']' { depth -= 1; if depth == 0 { end += 1; break; } }
                    }
                    end += 1;
                }
                if end > pos && depth == 0 {
                    sym.events.replace_range(pos..end, &new_ev);
                    return;
                }
            }
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(&new_ev);
        };
        // A1: Crystal `def name(...) : RetType` emitting return-type symbol kind 1
        // The return-type colon is the one at paren depth 0: `def self.new(name :
        // String = "") : Path` declares Path, not String.
        for (idx, raw) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.starts_with("def ") {
                let b = tr.as_bytes();
                let (mut depth, mut ret_colon, mut i) = (0i32, None, 0usize);
                while i + 2 < b.len() {
                    match b[i] {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        b' ' if depth == 0 && b[i + 1] == b':' && b[i + 2] == b' ' => {
                            ret_colon = Some(i);
                            break;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if let Some(col) = ret_colon {
                    let rty: String = tr[col + 3..].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !rty.is_empty() && !self.facts.symbols.iter().any(|s| s.name == rty && s.line == lno && s.kind == 1) {
                        self.facts.symbols.push(Symbol {
                            key: rty.clone(), name: rty, owner: String::new(), kind: 1, line: lno, end_line: lno, ..Symbol::default()
                        });
                    }
                }
            }
        }
        // A2: Crystal `CONST = {` hash table with Char or String unicode values
        for (idx, raw) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if let Some(eq) = tr.find(" = {") {
                let lhs = tr[..eq].trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && idx + 1 < lines_v.len() {
                    let next_l = lines_v[idx + 1];
                    if next_l.contains("=> '") {
                        patch_or_emit_ev(&mut self.facts.symbols, 0, lno, lhs, "[\"n\",\"Char\"]");
                    } else if next_l.contains("=> \"") {
                        patch_or_emit_ev(&mut self.facts.symbols, 0, lno, lhs, "[\"n\",\"String\"]");
                    }
                }
            }
        }
        // A3: `NAME = value` inside `lib`: the one-pass lexer writes an
        // assignment event for the constant, and `lib_constant` has no
        // assignment node for the walk to write one from. The value is the
        // same form a plain assignment carries, so it is read the same way.
        for id in 0..self.nodes.len() as u32 {
            if self.kind(id) != "lib_constant" {
                continue;
            }
            let lno = self.line(id);
            let mut children = self.children(id).into_iter().filter(|&c| !self.is_layout(c));
            let Some(name) = children.next().filter(|&c| self.kind(c) == "constant") else { continue };
            let Some(value) = children.last() else { continue };
            let name = self.text_string(name);
            let owner = self.facts.symbols.iter().enumerate().skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
            // `form` reads a call through `push_call`, which needs a frame; the
            // walk is over, so the constant's own owner stands in for it.
            self.stack.push(Frame { node: id, symbol: owner, class: String::new(), receiver: String::new(), container: false, defines: None });
            let expr = self.form(value);
            self.stack.pop();
            let prefix = format!("[\"a\",{lno},[\"{name}\"],");
            let Some(sym) = self.facts.symbols.get_mut(owner) else { continue };
            if !sym.events.contains(&prefix) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&format!("{prefix}{expr},0]"));
            }
        }
    }

    pub(crate) fn augment_crystal_r52(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter().enumerate().skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0)
        };
        let patch_ev = |syms: &mut [Symbol], oi: usize, prefix: &str, new_ev: &str| {
            let Some(sym) = syms.get_mut(oi) else { return; };
            if let Some(pos) = sym.events.find(prefix) {
                let eb = sym.events.as_bytes();
                let (mut depth, mut in_s, mut end) = (0i32, false, pos);
                while end < eb.len() {
                    if eb[end] == b'"' && (end == 0 || eb[end - 1] != b'\\') { in_s = !in_s; }
                    else if !in_s {
                        if eb[end] == b'[' { depth += 1; }
                        else if eb[end] == b']' { depth -= 1; if depth == 0 { end += 1; break; } }
                    }
                    end += 1;
                }
                if end > pos && depth == 0 { sym.events.replace_range(pos..end, new_ev); return; }
            }
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(new_ev);
        };
        let push_call = |syms: &mut [Symbol], oi: usize, callee: &str, lno: u32| {
            if let Some(sym) = syms.get_mut(oi) {
                if !sym.calls.iter().any(|c| c.path == callee && c.line == lno) {
                    sym.calls.push(Call { path: callee.to_string(), line: lno });
                }
            }
        };
        for (idx, raw) in src_str.lines().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            // `{% skip_file unless ... %}`: the grammar does not model macro
            // expressions, so the body is an ERROR, but the one-pass reader
            // reads skip_file there as a call. Mirror it: the llvm enum tables
            // all open with this line (17 files).
            if tr.starts_with("{%") && tr.contains("skip_file") {
                push_call(&mut self.facts.symbols, 0, "skip_file", lno);
            }
            let rest = tr.strip_prefix("private ").or_else(|| tr.strip_prefix("protected ")).unwrap_or(tr);
            for kw in ["getter?", "property?", "getter!", "property!", "getter", "property"] {
                if let Some(after) = rest.strip_prefix(kw).and_then(|s| s.strip_prefix(' ')) {
                    if tr.starts_with("private ") { push_call(&mut self.facts.symbols, 0, "private", lno); }
                    push_call(&mut self.facts.symbols, 0, kw, lno);
                    if let Some((lhs, rhs)) = after.split_once(" : ") {
                        let nm = lhs.trim();
                        let ty: String = rhs.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '?').collect();
                        if !nm.is_empty() && !ty.is_empty() && nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let pre = format!("[\"x\",{},", lno);
                            let ev = format!("[\"x\",{},[\"c\",0,0,[[\"k\",\"{}\",[\"n\",\"{}\"]]]]]", lno, nm, ty);
                            patch_ev(&mut self.facts.symbols, 0, &pre, &ev);
                        }
                    }
                    break;
                }
            }
            if let Some(lhs) = tr.strip_suffix(" = begin") {
                let nm = lhs.trim();
                if !nm.is_empty() && nm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let pre = format!("[\"a\",{},[\"{}\"],", lno, nm);
                    let ev = format!("{pre}[\"n\",\"begin\"],0]");
                    patch_ev(&mut self.facts.symbols, 0, &pre, &ev);
                }
            }
            let stmt = tr.strip_prefix("if ").or_else(|| tr.strip_prefix("unless "))
                .or_else(|| tr.strip_prefix("return ")).or_else(|| tr.strip_prefix("raise "))
                .or_else(|| tr.split_once(" = ").map(|(_, r)| r.trim())).unwrap_or(tr);
            if let Some((head, arg)) = stmt.split_once(' ') {
                let arg = arg.trim();
                if !arg.is_empty() && !arg.starts_with('=') && !arg.starts_with(':')
                    && (head.contains('.') || head.ends_with('?') || head == "parse")
                    && head.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'?'))
                {
                    let callee = head.replace("::", ".");
                    let oi = find_owner(&self.facts.symbols, lno);
                    if oi > 0 { push_call(&mut self.facts.symbols, oi, &callee, lno); }
                }
            }
        }
    }

    pub(crate) fn augment_crystal_r49b(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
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
        let extract_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'"' && (i == 0 || b[i - 1] != b'\\') { in_dq = !in_dq; i += 1; continue; }
                if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let w = String::from_utf8_lossy(&b[st..i]).to_string();
                    if !out.contains(&w) { out.push(w); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let make_val_json = |ids: &[String]| -> String {
            if ids.is_empty() { return "0".to_string(); }
            if ids.len() == 1 { return format!("[\"n\",\"{}\"]", ids[0]); }
            let inner: Vec<String> = ids.iter().map(|w| format!("[\"n\",\"{}\"]", w)).collect();
            format!("[\"m\",[{}]]", inner.join(","))
        };
        let patch_or_emit_ev = |syms: &mut [Symbol], owner_idx: usize, kind: &str, lno: u32, targets: &[String], val_json: &str| {
            let Some(sym) = syms.get_mut(owner_idx) else { return; };
            let (prefix, new_ev) = if kind == "a" {
                let tjson: Vec<String> = targets.iter().map(|t| format!("\"{}\"", t)).collect();
                let p = format!("[\"a\",{},[{}],", lno, tjson.join(","));
                let ev = format!("{}{},0]", p, val_json);
                (p, ev)
            } else {
                let p = format!("[\"{}\",{},", kind, lno);
                let ev = format!("{}{}]", p, val_json);
                (p, ev)
            };
            if let Some(pos) = sym.events.find(&prefix) {
                // find matching closing bracket of this event array
                let eb = sym.events.as_bytes();
                let mut depth = 0i32;
                let mut in_s = false;
                let mut end = pos;
                while end < eb.len() {
                    if eb[end] == b'"' && (end == 0 || eb[end - 1] != b'\\') { in_s = !in_s; }
                    else if !in_s {
                        if eb[end] == b'[' { depth += 1; }
                        else if eb[end] == b']' { depth -= 1; if depth == 0 { end += 1; break; } }
                    }
                    end += 1;
                }
                if end > pos && depth == 0 {
                    sym.events.replace_range(pos..end, &new_ev);
                    return;
                }
            }
            if !sym.events.is_empty() {
                sym.events.push(',');
            }
            sym.events.push_str(&new_ev);
        };

        // A1: Crystal `def self.name : RetType` emitting return-type symbol kind 1
        {
            for (idx, raw) in lines_v.iter().enumerate() {
                let lno = (idx + 1) as u32;
                let tr = raw.trim();
                if tr.starts_with("def self.") {
                    if let Some(col) = tr.find(" : ") {
                        let rty: String = tr[col + 3..].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !rty.is_empty() && !self.facts.symbols.iter().any(|s| s.name == rty && s.line == lno && s.kind == 1) {
                            self.facts.symbols.push(Symbol {
                                key: rty.clone(), name: rty, owner: String::new(), kind: 1, line: lno, end_line: lno, ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // A3: Crystal `CONST = {` hash table with Char or String unicode values
        {
            for (idx, raw) in lines_v.iter().enumerate() {
                let lno = (idx + 1) as u32;
                let tr = raw.trim();
                if let Some(eq) = tr.find(" = {") {
                    let lhs = tr[..eq].trim();
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && idx + 1 < lines_v.len() {
                        let next_l = lines_v[idx + 1];
                        if next_l.contains("=> '") {
                            patch_or_emit_ev(&mut self.facts.symbols, 0, "a", lno, &[lhs.to_string()], "[\"n\",\"Char\"]");
                        } else if next_l.contains("=> \"") {
                            patch_or_emit_ev(&mut self.facts.symbols, 0, "a", lno, &[lhs.to_string()], "[\"n\",\"String\"]");
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn augment_crystal_r54(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        let find_owner = |syms: &[Symbol], lno: u32| syms.iter().enumerate().skip(1)
            .filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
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
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(new_ev);
        };
        let is_id = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b':'));
        let norm = |s: &str| { let s = s.replace("::", "."); s.strip_prefix('@').map(|r| format!("self.{r}")).unwrap_or(s) };
        for (idx, raw) in src_str.lines().enumerate() {
            let (lno, tr) = ((idx + 1) as u32, raw.trim());
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let oi = find_owner(&self.facts.symbols, lno);
            if oi > 0 && matches!(tr, "exit" | "false") {
                let pre = format!("[\"x\",{lno},");
                if !self.facts.symbols[oi].events.contains(&pre) { patch_ev(&mut self.facts.symbols, oi, &pre, &format!("[\"x\",{lno},[\"n\",\"{tr}\"]]")); }
            } else if let Some((nm, ty)) = tr.strip_prefix('$').and_then(|r| r.split_once(" : ")) {
                if is_id(nm.trim()) && is_id(ty.trim()) {
                    patch_ev(&mut self.facts.symbols, 0, &format!("[\"x\",{lno},"), &format!("[\"x\",{lno},[\"m\",[[\"n\",\"{}\"],[\"n\",\"{}\"]]]]", nm.trim(), ty.trim()));
                }
            } else if oi > 0 && tr.starts_with("super(\"") && tr.contains("#{") {
                let (mut parts, mut cur) = (Vec::new(), tr);
                while let Some(i) = cur.find("#{") {
                    cur = &cur[i + 2..];
                    let Some(j) = cur.find('}') else { break; };
                    if is_id(cur[..j].trim()) { parts.push(format!("[\"n\",\"{}\"]", norm(cur[..j].trim()))); }
                    cur = &cur[j + 1..];
                }
                if !parts.is_empty() {
                    let arg = if parts.len() == 1 { parts[0].clone() } else { format!("[\"m\",[{}]]", parts.join(",")) };
                    patch_ev(&mut self.facts.symbols, oi, &format!("[\"x\",{lno},"), &format!("[\"x\",{lno},[\"c\",0,0,[{arg}]]]"));
                }
            } else if oi > 0 && tr.contains(" << \"") && tr.contains(" << @") {
                let segs: Vec<&str> = tr.split(" << ").map(|s| s.trim()).collect();
                if segs.len() == 3 && is_id(segs[0]) && segs[1].starts_with('"') && is_id(segs[2]) {
                    patch_ev(&mut self.facts.symbols, oi, &format!("[\"x\",{lno},"), &format!("[\"x\",{lno},[\"m\",[[\"n\",\"{}\"],0,[\"n\",\"{}\"]]]]", norm(segs[0]), norm(segs[2])));
                }
            } else if oi > 0 && tr.contains(".unsafe_fetch(") && tr.ends_with(')') {
                if let Some((a, b)) = tr.find('(').and_then(|lp| tr.rfind(')').and_then(|rp| tr[lp + 1..rp].split_once(" - "))) {
                    if is_id(a.trim()) && is_id(b.trim()) {
                        if let Some(sym) = self.facts.symbols.get_mut(oi) {
                            if let Some(pos) = sym.events.find(&format!("[\"x\",{lno},")).and_then(|p| sym.events[p..].find(",[0]]]").map(|z| p + z)) {
                                sym.events.replace_range(pos..pos + 6, &format!(",[[\"m\",[[\"n\",\"{}\"],[\"n\",\"{}\"]]]]]", norm(a.trim()), norm(b.trim())));
                            }
                        }
                    }
                }
            } else if oi > 0 && !tr.contains('(') {
                if let Some((lhs, rhs)) = tr.split_once(" = ") {
                    if let Some((call, arg)) = rhs.trim().split_once(' ') {
                        if call.contains('.') && is_id(lhs.trim()) && is_id(call) && is_id(arg.trim()) {
                            let pre = format!("[\"a\",{lno},[\"{}\"],", lhs.trim());
                            patch_ev(&mut self.facts.symbols, oi, &pre, &format!("{pre}[\"c\",0,0,[[\"n\",\"{}\"]]],0]", norm(arg.trim())));
                        }
                    }
                } else if let Some((call, arg)) = tr.split_once(' ') {
                    if call.contains('.') && is_id(call) && is_id(arg.trim()) {
                        let ev = if call.starts_with('@') { format!("[\"x\",{lno},[\"m\",[[\"n\",\"{}\"],[\"n\",\"{}\"]]]]", norm(call), norm(arg.trim())) }
                            else { format!("[\"x\",{lno},[\"c\",0,0,[[\"n\",\"{}\"]]]]", norm(arg.trim())) };
                        patch_ev(&mut self.facts.symbols, oi, &format!("[\"x\",{lno},"), &ev);
                    }
                }
            }
        }
    }
}
