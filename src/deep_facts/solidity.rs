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

