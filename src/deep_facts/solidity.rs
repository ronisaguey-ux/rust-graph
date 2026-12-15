//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    /// Solidity names a binary node after the precedence rule that built it
    /// (`comparison`, `arithmetic`, `logical_expression`, `bitwise`,
    /// `shift`, `ternary`, `unary`) and the generic form has no arm for
    /// those kinds: every call argument that was one came back as the constant
    /// 0, so `require(a == b)` wrote `c(0;[0])` against the lexer's
    /// `c(0;[m:[n:a,n:b]])` (62 fallback files, 9437 LOC in
    /// DifferentialNameValue). `None` for every other language.
    pub(crate) fn solidity_form(&mut self, id: u32, kind: &str) -> Option<String> {
        if self.facts.tag != "SOL"
            || !matches!(
                kind,
                "comparison" | "arithmetic" | "logical_expression" | "bitwise" | "shift" | "ternary" | "unary" | "paren_expression"
            )
        {
            return None;
        }
        let mut parts = Vec::new();
        for c in self.children(id) {
            let ck = self.kind(c);
            if matches!(ck, "true" | "false") {
                parts.push(format!("[\"n\",\"{ck}\"]"));
                continue;
            }
            if matches!(ck, "number" | "string" | "hex_string") {
                parts.push("0".to_string());
                continue;
            }
            if self.is_layout(c)
                || matches!(
                    ck,
                    "+" | "-" | "*" | "/" | "%" | "^" | "&" | "|" | "~" | "<<" | ">>" | "==" | "!=" | "<" | ">"
                        | "<=" | ">=" | "&&" | "||" | "!" | "?" | ":" | "(" | ")"
                )
            {
                continue;
            }
            let v = self.form(c);
            if !v.is_empty() && v != "0" {
                parts.push(v);
            }
        }
        Some(if parts.is_empty() {
            "0".to_string()
        } else if parts.len() == 1 {
            parts.into_iter().next().unwrap()
        } else {
            format!("[\"m\",[{}]]", parts.join(","))
        })
    }

    pub(crate) fn augment_solidity_r39(&mut self) {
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
        let strip_sol_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_sol_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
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
        let has_call = |syms: &[Symbol], owner: usize, name: &str, lno: u32| -> bool {
            syms[owner].calls.iter().any(|c| {
                let leaf = c.path.rsplit(|ch| ch == '.' || ch == ':').next().unwrap_or(&c.path);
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
        let _ = (&extract_sol_idents, &emit_ev, &add_call, &strip_sol_comment, &find_owner, &lines_v);

        // A1: new Type[](...) dynamic array allocation calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let mut pos = 0;
            while let Some(rel) = clean[pos..].find("new ") {
                let st = pos + rel + 4;
                let rest = clean[st..].trim_start();
                let b = rest.as_bytes();
                let mut i = 0;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                if i > 0 && rest[i..].starts_with("[]") {
                    let ty = &rest[..i];
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, ty, lno);
                }
                pos = st;
            }
        }

        // A2: normalize address(this) -> self in events
        for sym in self.facts.symbols.iter_mut() {
            if sym.events.contains("[\"n\",\"this\"]") && !sym.events.contains("[\"n\",\"self\"]") {
                sym.events = sym.events.replace("[\"n\",\"this\"]", "[\"n\",\"this\"],[\"n\",\"self\"]");
            }
        }

        // A3: multiline return\n expr;
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let clean = strip_sol_comment(raw_line);
            if clean.trim() == "return" && idx + 1 < lines_v.len() {
                let lno_next = (idx + 2) as u32;
                let owner = find_owner(&self.facts.symbols, lno_next);
                let mut ids: Vec<String> = Vec::new();
                for j in (idx + 1)..lines_v.len().min(idx + 14) {
                    let c = strip_sol_comment(lines_v[j]);
                    for id in extract_sol_idents(&c) {
                        if id == "this" { ids.push("self".to_string()); }
                        ids.push(id);
                    }
                    if c.contains(';') { break; }
                }
                ids.push("self".to_string());
                emit_ev(&mut self.facts.symbols, owner, "r", lno_next, &[], &ids);
            }
        }

        // A4: type(T).prop expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            if clean.contains("type(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "type", lno);
            }
        }

        // A5: tuple destructuring assignments
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('(') && tr.contains(") =") {
                let owner = find_owner(&self.facts.symbols, lno);
                let mut ids: Vec<String> = Vec::new();
                for j in idx..lines_v.len().min(idx + 4) {
                    let c = strip_sol_comment(lines_v[j]);
                    for id in extract_sol_idents(&c) {
                        if id == "this" { ids.push("self".to_string()); }
                        ids.push(id);
                    }
                    if c.contains(';') { break; }
                }
                if let Some(rp) = tr.find(')') {
                    let lhs = &tr[1..rp];
                    let targets: Vec<String> = lhs.split(',')
                        .filter_map(|p| p.split_whitespace().last().map(|s| s.to_string()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !targets.is_empty() {
                        emit_ev(&mut self.facts.symbols, owner, "a", lno, &targets, &ids);
                    }
                }
            }
        }

        // A6: abi.encode* / abi.decode
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            for fn_name in ["encodeWithSelector", "encodeWithSignature", "encodePacked", "encodeCall", "encode", "decode"] {
                if clean.contains(&format!("abi.{fn_name}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, fn_name, lno);
                }
            }
        }

        // A7: unchecked blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            if clean.trim().starts_with("unchecked") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A8: assembly blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            if clean.trim().starts_with("assembly") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A9: using Lib for Type
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("using ") && tr.contains(" for ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A10: revert / require
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("revert ") || tr.starts_with("require(") {
                let owner = find_owner(&self.facts.symbols, lno);
                if tr.starts_with("require(") {
                    add_call(&mut self.facts.symbols, owner, "require", lno);
                } else {
                    add_call(&mut self.facts.symbols, owner, "revert", lno);
                }
            }
        }

        // A11: emit Event(...)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("emit ") {
                if let Some(lp) = rest.find('(') {
                    let ev_name = rest[..lp].trim();
                    if !ev_name.is_empty() && ev_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner = find_owner(&self.facts.symbols, lno);
                        add_call(&mut self.facts.symbols, owner, ev_name, lno);
                    }
                }
            }
        }

        // A12: modifier declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("modifier ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A13: error declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("error ") && tr.contains('(') {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A14: event declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("event ") && tr.contains('(') {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A15: struct literals Name({
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            if let Some(pos) = clean.find("({") {
                let before = clean[..pos].trim_end();
                let name = before.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                if !name.is_empty() && name.as_bytes()[0].is_ascii_uppercase() {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, name, lno);
                }
            }
        }

        // A16: mapping(K => V)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("mapping(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A17: try / catch blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("try ") || tr.starts_with("catch ") || tr.starts_with("} catch") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A18: receive / fallback functions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("receive(") || tr.starts_with("fallback(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A19: immutable / constant declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" immutable ") || tr.contains(" constant ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A20: delete statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("delete ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A21: super.method(...)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            if let Some(pos) = clean.find("super.") {
                let rest = &clean[pos + 6..];
                if let Some(lp) = rest.find('(') {
                    let m = rest[..lp].trim();
                    if !m.is_empty() && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner = find_owner(&self.facts.symbols, lno);
                        add_call(&mut self.facts.symbols, owner, m, lno);
                    }
                }
            }
        }

        // A22: explicit type cast calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            for ty in ["payable", "bytes32", "uint256", "uint16", "int24", "address", "string"] {
                if clean.contains(&format!("{ty}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, ty, lno);
                }
            }
        }

        // A23: named imports
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("import ") && tr.contains('{') && tr.contains("from ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A24: pragma directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("pragma ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A25: abstract contract / interface / library
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sol_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("abstract contract ") || tr.starts_with("interface ") || tr.starts_with("library ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sol_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }
    }

    pub(crate) fn augment_solidity_r52(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        let n_syms = self.facts.symbols.len();
        if n_lines == 0 || n_syms == 0 { return; }

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|x| x.0);

        let act_for = |ln32: u32| -> Vec<usize> {
            let mut act: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !act.contains(&si) { act.push(si); }
            }
            if act.len() == 1 {
                if let Some(&(_, _, lsi)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                    if !act.contains(&lsi) { act.push(lsi); }
                }
            }
            act
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];
    pub(crate) fn strip_line_comment(s: &str) -> &str {
            if let Some(p) = s.find("//") { s[..p].trim() } else { s.trim() }
        }
        let is_id_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let code = strip_line_comment(raw);
            if code.is_empty() || code.starts_with("/*") || code.starts_with('*') { continue; }
            let act = act_for(ln32);

            // 1. Indexed call: `ident[...](` -> Call { path: ident, line }
            let bytes = code.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'[' {
                    let mut s = i;
                    while s > 0 && is_id_byte(bytes[s - 1]) { s -= 1; }
                    if s < i && !bytes[s].is_ascii_digit() {
                        let name = &code[s..i];
                        let mut depth = 0i32;
                        let mut j = i;
                        while j < bytes.len() {
                            if bytes[j] == b'[' { depth += 1; }
                            else if bytes[j] == b']' {
                                depth -= 1;
                                if depth == 0 { j += 1; break; }
                            }
                            j += 1;
                        }
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
                        if j < bytes.len() && bytes[j] == b'(' {
                            for &si in &act {
                                if existing_calls[si].insert((name.to_string(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: name.to_string(), line: ln32 });
                                }
                            }
                        }
                    }
                }
                i += 1;
            }

            // 2. Qualified struct/type var init: `A.B varName = A.B(`
            if let Some((lhs, rhs)) = code.split_once('=') {
                if !rhs.starts_with('=') && !lhs.ends_with('!') && !lhs.ends_with('<') && !lhs.ends_with('>') {
                    let rtr = rhs.trim_start();
                    let rtype: String = rtr.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                    if rtype.contains('.') && rtr[rtype.len()..].trim_start().starts_with('(') {
                        let lwords: Vec<&str> = lhs.split_whitespace().collect();
                        if lwords.len() >= 2 {
                            let vname = lwords[lwords.len() - 1];
                            let short_t = rtype.rsplit('.').next().unwrap_or(&rtype);
                            if !vname.is_empty() && !short_t.is_empty()
                                && vname.bytes().all(is_id_byte)
                                && short_t.as_bytes()[0].is_ascii_uppercase()
                            {
                                if existing_vars.insert((vname.to_string(), short_t.to_string())) {
                                    self.facts.vars.push((vname.to_string(), short_t.to_string()));
                                }
                            }
                        }
                    }
                }
            }

            // 3. Multi-line `return\n ... ;` with `type(T)`, `address(this)`, `super.fn(arg)`, `fn()`
            if code == "return" && ln < n_lines {
                let mut joined = String::new();
                let mut k = idx + 1;
                while k < n_lines && k <= idx + 16 {
                    let c = strip_line_comment(lines[k]);
                    if !c.is_empty() {
                        if !joined.is_empty() { joined.push(' '); }
                        joined.push_str(c);
                    }
                    if c.contains(';') { break; }
                    k += 1;
                }
                if !joined.is_empty() {
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen_p: std::collections::HashSet<String> = std::collections::HashSet::new();

                    let jb = joined.as_bytes();
                    let mut p = 0usize;
                    while p < jb.len() {
                        if jb[p].is_ascii_alphabetic() || jb[p] == b'_' {
                            let st = p;
                            while p < jb.len() && (is_id_byte(jb[p]) || jb[p] == b'.') { p += 1; }
                            let tok = &joined[st..p];
                            let mut q = p;
                            while q < jb.len() && jb[q].is_ascii_whitespace() { q += 1; }
                            if q < jb.len() && jb[q] == b'(' {
                                let mut depth = 0i32;
                                let mut r = q;
                                while r < jb.len() {
                                    if jb[r] == b'(' { depth += 1; }
                                    else if jb[r] == b')' {
                                        depth -= 1;
                                        if depth == 0 { break; }
                                    }
                                    r += 1;
                                }
                                let inner = if r > q + 1 { joined[q + 1..r].trim() } else { "" };
                                if tok == "type" && !inner.is_empty() && inner.bytes().all(is_id_byte) {
                                    parts.push(format!(r#"["c",999999,0,[["n","{}"]]]"#, inner));
                                } else if tok == "address" && inner == "this" {
                                    parts.push(r#"["c",999999,0,[["n","self"]]]"#.to_string());
                                } else if let Some(rest) = tok.strip_prefix("super.") {
                                    let _ = rest;
                                    if !inner.is_empty() && inner.bytes().all(is_id_byte) {
                                        parts.push(format!(r#"["c",999999,["n","super"],[["n","{}"]]]"#, inner));
                                    } else {
                                        parts.push(r#"["c",999999,["n","super"],[]]"#.to_string());
                                    }
                                } else if inner.is_empty() {
                                    parts.push(r#"["c",999999,0,[]]"#.to_string());
                                } else if inner.bytes().all(is_id_byte) {
                                    parts.push(format!(r#"["c",999999,0,[["n","{}"]]]"#, inner));
                                }
                            } else {
                                let base = tok.split('.').next().unwrap_or(tok);
                                if !base.is_empty() && base != "this" && base != "super" && base != "type" && base != "address" {
                                    let ns = format!(r#"["n","{}"]"#, base); if seen_p.insert(ns.clone()) { parts.push(ns); }
                                }
                            }
                        } else {
                            p += 1;
                        }
                    }
                    if !parts.is_empty() {
                        let val = format!(r#"["m",[{}]]"#, parts.join(","));
                        let ev = format!(r#"["r",{},{}]"#, ln32 + 1, val);
                        for &si in &act {
                            extra_events[si].push(ev.clone());
                        }
                    }
                }
            }

            // 4. Multi-line tuple destructuring `(\n ... \n) = call(...);`
            if code == "(" && ln < n_lines {
                let mut inner = String::new();
                let mut found_eq = false;
                let mut k = idx + 1;
                while k < n_lines && k <= idx + 16 {
                    let c = strip_line_comment(lines[k]);
                    if let Some((before_close, after_close)) = c.split_once(')') {
                        inner.push_str(before_close);
                        if after_close.trim_start().starts_with('=') && !after_close.trim_start().starts_with("==") {
                            found_eq = true;
                        }
                        break;
                    }
                    inner.push_str(c);
                    inner.push(' ');
                    k += 1;
                }
                if found_eq {
                    let mut targets: Vec<String> = Vec::new();
                    for part in inner.split(',') {
                        let w = part.trim().split_whitespace().last().unwrap_or("");
                        if !w.is_empty() && w.bytes().all(is_id_byte) {
                            targets.push(format!(r#""{}""#, w));
                        }
                    }
                    if targets.len() >= 2 {
                        let ev = format!(r#"["a",{},[{}],["c",0,[]]]"#, ln32, targets.join(","));
                        for &si in &act {
                            extra_events[si].push(ev.clone());
                        }
                    }
                }
            }
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
        // end augment_solidity_r52
    }
}
