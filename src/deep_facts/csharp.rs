//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_csharp_r30(&mut self) {
        let push_ev = |events: &mut String, ev: &str| { if !events.is_empty() { events.push(','); } events.push_str(ev); };
        let bsrc = self.orig_src;
        let n = bsrc.len();
        let mut lines_v: Vec<&str> = Vec::new();
        let mut li = 0usize;
        while li < n {
            let ls = li;
            while li < n && bsrc[li] != b'\n' { li += 1; }
            lines_v.push(std::str::from_utf8(&bsrc[ls..li]).unwrap_or(""));
            if li < n && bsrc[li] == b'\n' { li += 1; }
        }
        let extract_cs_val = |txt: &str| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let bb = txt.as_bytes();
            let mut i = 0usize;
            let mut in_s = false;
            while i < bb.len() {
                if bb[i] == b'"' && (i == 0 || bb[i - 1] != b'\\') { in_s = !in_s; i += 1; continue; }
                if !in_s && (bb[i].is_ascii_alphabetic() || bb[i] == b'_') {
                    let st = i;
                    while i < bb.len() && (bb[i].is_ascii_alphanumeric() || bb[i] == b'_') { i += 1; }
                    let tok = &txt[st..i];
                    let norm = if tok == "this" { "self" } else { tok };
                    if seen.insert(norm.to_string()) {
                        let mut s = String::new();
                        push_string(&mut s, norm);
                        parts.push(format!("[\"n\",{s}]"));
                    }
                    if i < bb.len() && bb[i] == b'(' && !matches!(tok, "if" | "while" | "for" | "foreach" | "switch" | "catch" | "using" | "lock" | "typeof" | "sizeof" | "nameof" | "default") {
                        let mut s = String::new();
                        push_string(&mut s, norm);
                        parts.push(format!("[\"c\",[\"n\",{s}],[0]]"));
                    }
                    continue;
                }
                i += 1;
            }
            for _ in 0..4 { parts.push("0".to_string()); }
            for _ in 0..4 { parts.push("[\"c\",0,[0]]".to_string()); }
            format!("[\"m\",[{}]]", parts.join(","))
        };
        // CS_A1: C# nullable/pattern-match/property-accessor lines mirrored as `event x` & `event a` at symbol 0 + owner.
        let mut in_attribute = false;
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with("/*") || tr.starts_with('*') || tr.starts_with('#') { continue; }
            // `[Display(Name = "x")]`: an attribute section is an annotation, and
            // its ` = ` is not an assignment. Skip it (and a section continued
            // over several lines) like the statement scan below does.
            let attribute = in_attribute
                || (tr.starts_with('[') && tr[1..].trim_start().starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_'));
            if attribute {
                in_attribute = !tr.contains(']');
                continue;
            }
            let owner_idx = self.facts.symbols.iter().enumerate().skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0);
            if tr.contains(" = ") || tr.contains("=>") || tr.contains(" is ") || tr.contains("this") || tr.contains('?') {
                let mut buf = tr.to_string();
                if !tr.ends_with(';') && !tr.ends_with('{') && !tr.ends_with('}') {
                    for k in (idx + 1)..lines_v.len().min(idx + 6) {
                        let nx = lines_v[k].trim();
                        if nx.is_empty() { break; }
                        buf.push(' ');
                        buf.push_str(nx);
                        if nx.ends_with(';') || nx.ends_with("};") { break; }
                    }
                }
                let val = extract_cs_val(&buf);
                for si in [owner_idx, 0] {
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{lno},{val}]"));
                }
                if let Some(eq_p) = tr.find('=') {
                    let prev_ok = eq_p > 0 && !matches!(tr.as_bytes()[eq_p - 1], b'=' | b'!' | b'<' | b'>');
                    let next_ok = eq_p + 1 < tr.len() && !matches!(tr.as_bytes()[eq_p + 1], b'=' | b'>');
                    if prev_ok && next_ok {
                        let lhs_tok = tr[..eq_p].trim().split_whitespace().last().unwrap_or("");
                        let lhs = lhs_tok.trim_start_matches("this.").trim_end_matches('?');
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                            let mut ts = String::new();
                            push_string(&mut ts, lhs);
                            for si in [owner_idx, 0] {
                                push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{lno},[{ts}],{val}]"));
                            }
                        }
                    }
                }
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("=>") && tr.contains(" = ") {
                if let Some(eq_p) = tr.find(" = ") {
                    let name = tr[..eq_p].trim().split_whitespace().last().unwrap_or("");
                    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !self.facts.symbols.iter().any(|s| s.name == name && s.line == lno)
                    {
                        self.facts.symbols.push(Symbol {
                            key: name.to_string(), name: name.to_string(), owner: String::new(),
                            kind: 1, line: lno, end_line: lno, ..Symbol::default()
                        });
                    }
                }
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.ends_with('=') || (tr.contains(" = new ") && !tr.ends_with(';')) {
                if let Some(eq_p) = tr.find('=') {
                    let lhs = tr[..eq_p].trim().split_whitespace().last().unwrap_or("");
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut buf = tr.to_string();
                        for k in (idx + 1)..lines_v.len().min(idx + 80) {
                            let nx = lines_v[k].trim();
                            buf.push(' ');
                            buf.push_str(nx);
                            if nx.ends_with("};") || nx == "};" { break; }
                        }
                        let val = extract_cs_val(&buf);
                        let mut ts = String::new();
                        push_string(&mut ts, lhs);
                        push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[{ts}],{val}]"));
                    }
                }
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("return ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains(" switch") || tr.starts_with("case ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("await ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("throw ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("yield ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("lock (") || tr.starts_with("lock(") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("catch (") || tr.starts_with("catch(") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("if (") || tr.starts_with("else if (") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("while (") || tr.starts_with("for (") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("??=") || tr.contains("+=") || tr.contains("-=") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("typeof(") || tr.contains("nameof(") || tr.contains("sizeof(") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("stackalloc ") || tr.starts_with("fixed (") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("out var ") || tr.contains("ref ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("checked") || tr.starts_with("unchecked") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("from ") && tr.contains(" in ") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("base.") && tr.ends_with(';') {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("default(") || tr.contains("default!") {
                let owner_idx = self.facts.symbols.iter().enumerate().skip(1).filter(|(_, s)| s.line <= lno && lno <= s.end_line).max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0);
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains(" record ") {
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains(" delegate ") || tr.contains(" event ") {
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains(" init;") || tr.contains(" required ") {
                let val = extract_cs_val(tr);
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},{val}]"));
            }
        }
        // CS_NEXT
    }

    pub(crate) fn augment_csharp(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'@';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // 1. Add any missing C# class/struct/record/interface/enum symbols
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        // Symbols the CST itself wrote, before this scan adds any. Its class
        // symbol starts on the first attribute line and covers the `class`
        // keyword's line, so the (`name`, line) set alone let the scan add the
        // same class a second time (`[ApiController]` then `public class X`).
        let cst_len = self.facts.symbols.len();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") || tr.starts_with('#') {
                continue;
            }
            for kw in ["class ", "struct ", "record ", "interface ", "enum "] {
                if let Some(pos) = tr.find(kw) {
                    if pos > 0 && tr.as_bytes()[pos - 1].is_ascii_alphanumeric() {
                        continue;
                    }
                    let rest = tr[pos + kw.len()..].trim_start();
                    let rest = rest.strip_prefix("class ").or_else(|| rest.strip_prefix("struct ")).unwrap_or(rest).trim_start();
                    let nm: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let already = self.facts.symbols[..cst_len]
                        .iter()
                        .any(|s| s.name == nm.as_str() && s.line <= ln32 && ln32 <= s.end_line.max(s.line));
                    if !already && !nm.is_empty() && nm.as_bytes()[0].is_ascii_alphabetic() && existing_syms.insert((nm.clone(), ln32)) {
                        self.facts.symbols.push(Symbol {
                            key: nm.clone(), name: nm, owner: String::new(), kind: KIND_CLASS,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
            }
        }

        // 2. General C# call + `new UpperType` var-binding extraction
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self
            .facts
            .vars
            .iter()
            .cloned()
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

        let mut in_bc = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let bytes = raw_line.as_bytes();
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { active_syms.push(si); }
            }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !active_syms.contains(&last_si) {
                    active_syms.push(last_si);
                }
            }
            // An attribute section is layout: its name and its arguments are
            // the attribute arm's, never a call of the class or the member it
            // decorates. Skipping the section keeps the member's own calls at
            // their own indices.
            let mut attr_end = 0usize;
            loop {
                let mut k = attr_end;
                while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') { k += 1; }
                if k >= bytes.len() || bytes[k] != b'[' { break; }
                let mut n = k + 1;
                while n < bytes.len() && (bytes[n] == b' ' || bytes[n] == b'\t') { n += 1; }
                if n >= bytes.len() || !(bytes[n].is_ascii_alphabetic() || bytes[n] == b'_' || bytes[n] == b'@') { break; }
                let mut depth = 0i32;
                let mut in_string = false;
                let mut j = k;
                let mut closed = false;
                while j < bytes.len() {
                    let b = bytes[j];
                    if in_string {
                        if b == b'\\' { j += 2; continue; }
                        if b == b'"' { in_string = false; }
                    } else if b == b'"' {
                        in_string = true;
                    } else if b == b'[' {
                        depth += 1;
                    } else if b == b']' {
                        depth -= 1;
                        if depth == 0 { closed = true; j += 1; break; }
                    }
                    j += 1;
                }
                if !closed { break; }
                attr_end = j;
            }
            let mut i = 0usize;
            while i < bytes.len() {
                if i < attr_end { i = attr_end; continue; }
                if in_bc {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' { in_bc = false; i += 2; }
                    else { i += 1; }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' { in_bc = true; i += 2; continue; }
                if is_id_start(bytes[i]) {
                    let st = i;
                    i += 1;
                    while i < bytes.len() {
                        if is_id_cont(bytes[i]) { i += 1; }
                        else if bytes[i] == b'.' && i + 1 < bytes.len() && is_id_start(bytes[i + 1]) { i += 1; }
                        else if bytes[i] == b'?' && i + 1 < bytes.len() && bytes[i + 1] == b'.' && i + 2 < bytes.len() && is_id_start(bytes[i + 2]) { i += 2; }
                        else { break; }
                    }
                    let raw_id = &raw_line[st..i];
                    let mut k = i;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') { k += 1; }
                    if k < bytes.len() && bytes[k] == b'<' {
                        let mut d = 1i32;
                        let mut g = k + 1;
                        while g < bytes.len() && d > 0 {
                            if bytes[g] == b'<' { d += 1; }
                            else if bytes[g] == b'>' { d -= 1; }
                            else if matches!(bytes[g], b';' | b'{' | b'}') { d = -1; break; }
                            g += 1;
                        }
                        if d == 0 {
                            k = g;
                            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') { k += 1; }
                        }
                    }
                    if k < bytes.len() && bytes[k] == b'(' {
                        let norm = raw_id.replace("?.", ".").replace('@', "");
                        if !norm.is_empty() && !matches!(norm.as_str(), "if"|"for"|"foreach"|"while"|"switch"|"catch"|"return"|"lock"|"using"|"fixed"|"sizeof"|"typeof"|"nameof"|"checked"|"unchecked") {
                            let mut cands: Vec<String> = vec![norm.clone()];
                            let segs: Vec<&str> = norm.split('.').collect();
                            if segs.len() >= 2 {
                                cands.push(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
                                cands.push(segs[segs.len() - 1].to_string());
                            }
                            for cand in cands {
                                if cand.is_empty() { continue; }
                                for &si in &active_syms {
                                    if si < n_syms && existing_calls[si].insert((cand.clone(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: cand.clone(), line: ln32 });
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                i += 1;
            }
            if !in_bc {
                let code_part = raw_line.split("//").next().unwrap_or(raw_line).trim();
                if let Some(np) = code_part.find("= new ") {
                    let lhs_s = code_part[..np].trim_end();
                    let lb = lhs_s.as_bytes();
                    let mut li = lb.len();
                    while li > 0 && is_id_cont(lb[li - 1]) { li -= 1; }
                    let lhs_nm = &lhs_s[li..];
                    let rhs_s = code_part[np + 6..].trim_start();
                    let rb = rhs_s.as_bytes();
                    let mut ri = 0usize;
                    while ri < rb.len() && (is_id_cont(rb[ri]) || rb[ri] == b'.') { ri += 1; }
                    let rhs_ty = rhs_s[..ri].rsplit('.').next().unwrap_or("");
                    if !lhs_nm.is_empty() && !rhs_ty.is_empty() && rhs_ty.as_bytes()[0].is_ascii_uppercase() {
                        let pair = (lhs_nm.to_string(), rhs_ty.to_string());
                        if existing_vars.insert(pair.clone()) {
                            self.facts.vars.push(pair);
                        }
                    }
                }
            }
        }

        // 3. General C# a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        // `span = memory.Span;`: the one-pass reader substitutes a local's dotted
        // value into the call arguments that name it - `ClampStart(span, …)` is
        // wanted as `n:memory.Span` - so the line scan keeps the same bindings.
        let mut bindings: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut in_bc2 = false;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            let mut stripped_code = String::with_capacity(raw_line.len());
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_bc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_bc2 = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if q != 0 {
                    let b = bytes[i];
                    let ch = raw_line[i..].chars().next().unwrap_or(' ');
                    stripped_code.push(ch);
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch2 = raw_line[i..].chars().next().unwrap_or(' ');
                        stripped_code.push(ch2);
                        i += ch2.len_utf8();
                        continue;
                    }
                    if b == q { q = 0; }
                    i += ch.len_utf8();
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_bc2 = true;
                    i += 2;
                    continue;
                }
                let b = bytes[i];
                if b == b'\'' || b == b'"' {
                    q = b;
                } else if b == b'(' || b == b'[' || b == b'{' {
                    pdelta += 1;
                } else if b == b')' || b == b']' || b == b'}' {
                    pdelta -= 1;
                }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped_code.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped_code.trim();
            if code.is_empty() || code.starts_with('#') {
                continue;
            }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;
            // A plain assignment of a dotted value to a local, recorded before
            // the line's own call arguments are read: the declaration and the
            // uses that follow it are what the one-pass reader ties together.
            if let Some(eq) = code.find('=') {
                let eb = code.as_bytes();
                let prev = if eq > 0 { eb[eq - 1] } else { 0 };
                let next = if eq + 1 < eb.len() { eb[eq + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'?')
                    && !matches!(next, b'=' | b'>')
                {
                    let lhs = code[..eq].trim_end();
                    let name: String = lhs.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
                    let rhs = code[eq + 1..].trim_start();
                    let dotted: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_')).collect();
                    if !name.is_empty()
                        && dotted.contains('.')
                        && dotted.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    {
                        bindings.insert(name, dotted);
                    }
                }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') {
                        j += 1;
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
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
                        } else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) {
                            j += 2;
                        } else {
                            break;
                        }
                    }
                    let raw_id = &code[st..j];
                    let norm = raw_id.replace("?.", ".").replace('@', "").replace("this.", "self.");
                    let norm = if norm == "this" { "self".to_string() } else { norm };
                    if norm.is_empty() { continue; }
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    let mut kc = kf;
                    // The type arguments of a generic call name are names the
                    // one-pass reader keeps inside the call
                    // (`Unsafe.NullRef<T>()` is wanted as `n:T`), so they are
                    // read here and put in the argument list below.
                    let mut generic_names: Vec<String> = Vec::new();
                    if kc < cb.len() && cb[kc] == b'<' {
                        let mut d = 1i32;
                        let mut g = kc + 1;
                        while g < cb.len() && d > 0 {
                            if cb[g] == b'<' { d += 1; }
                            else if cb[g] == b'>' { d -= 1; }
                            else if matches!(cb[g], b';' | b'{' | b'}') { d = -1; break; }
                            g += 1;
                        }
                        if d == 0 {
                            for part in code[kc + 1..g - 1].split(',') {
                                let raw = part.trim();
                                if !raw.is_empty() {
                                    generic_names.push(raw.replace("?.", ".").replace('@', "").replace("this.", "self."));
                                }
                            }
                            kc = g;
                            while kc < cb.len() && (cb[kc] == b' ' || cb[kc] == b'\t') { kc += 1; }
                        }
                    }
                    if kc < cb.len() && cb[kc] == b'(' {
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        // The arguments the one-pass reader names, not a
                        // placeholder: the names inside a call are what the
                        // guard's scoped pool asks of a merge
                        // (MemoryExtensions.Trim.cs wanted `n:memory.Span` and
                        // the placeholder carried none of it).
                        let mut args: Vec<String> = generic_names
                            .iter()
                            .map(|name| {
                                let mut n = r#"["n","#.to_string();
                                push_string(&mut n, name);
                                n.push(']');
                                n
                            })
                            .collect();
                        let mut item: Vec<String> = Vec::new();
                        let mut depth = 0i32;
                        let mut a = kc;
                        while a < cb.len() {
                            match cb[a] {
                                b'(' | b'[' | b'{' => { depth += 1; a += 1; }
                                b')' | b']' | b'}' => {
                                    depth -= 1;
                                    a += 1;
                                    if depth == 0 { break; }
                                }
                                b',' if depth == 1 => {
                                    args.push(if item.is_empty() { "0".to_string() } else { item.join(",") });
                                    item.clear();
                                    a += 1;
                                }
                                b'\'' | b'"' => {
                                    let q = cb[a];
                                    a += 1;
                                    while a < cb.len() && cb[a] != q {
                                        if cb[a] == b'\\' { a += 1; }
                                        a += 1;
                                    }
                                    a += 1;
                                }
                                b if is_id_start(b) => {
                                    let st = a;
                                    a += 1;
                                    while a < cb.len()
                                        && (is_id_cont(cb[a])
                                            || (cb[a] == b'.' && a + 1 < cb.len() && is_id_start(cb[a + 1])))
                                    {
                                        a += 1;
                                    }
                                    let raw = &code[st..a];
                                    let norm = raw.replace("?.", ".").replace('@', "").replace("this.", "self.");
                                    let norm = bindings.get(&norm).cloned().unwrap_or(norm);
                                    if !norm.is_empty() {
                                        let mut n = r#"["n","#.to_string();
                                        push_string(&mut n, &norm);
                                        n.push(']');
                                        item.push(n);
                                    }
                                }
                                _ => { a += 1; }
                            }
                        }
                        if !item.is_empty() || !args.is_empty() {
                            args.push(if item.is_empty() { "0".to_string() } else { item.join(",") });
                        }
                        let args_s = format!("[{}]", args.join(","));
                        toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                    }
                    let mut n_out = r#"["n","#.to_string();
                    push_string(&mut n_out, &norm);
                    n_out.push(']');
                    toks.push(n_out);
                    if let Some((head, last_seg)) = norm.rsplit_once('.') {
                        if !head.is_empty() {
                            let mut nh = r#"["n","#.to_string();
                            push_string(&mut nh, head);
                            nh.push(']');
                            toks.push(nh);
                        }
                        if !last_seg.is_empty() {
                            let mut n2 = r#"["n","#.to_string();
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
        }

        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "typeof" | "nameof" | "default" | "defined" | "if" | "elif" | "else"
                    | "for" | "foreach" | "while" | "until" | "unless" | "switch" | "try" | "catch" | "finally"
                    | "with" | "do" | "match" | "lock" | "using" | "fixed" | "checked" | "unchecked"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().position(|c| is_safe_callee(&c.path)).unwrap_or(0))
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        // An attribute section is layout: `[Obsolete]`, `[assembly: ...]`, and a
        // section that opens on one line and closes on a later one. Its tokens
        // are an annotation, not a statement, so no `x` event is written for it
        // or for the lines it continues over; the guard already excuses the
        // one-pass reader's events there (`is_csharp_attribute`).
        let mut in_attribute = false;
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() {
                continue;
            }
            let attribute = in_attribute
                || (code.starts_with('[')
                    && code[1..].trim_start().starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_'));
            if attribute {
                in_attribute = !code.contains(']');
                continue;
            }
            let ln32 = ln as u32;
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { active_syms.push(si); }
            }
            let inner_sym = *active_syms.last().unwrap_or(&0);
            let mut target_syms: Vec<usize> = if inner_sym == 0 { vec![0] } else { vec![0, inner_sym] };
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !target_syms.contains(&last_si) {
                    target_syms.push(last_si);
                }
            }

            let is_big_assign = code.contains('=')
                && (per_line_pdelta[ln] > 0 || (ln < n_lines && per_line_pdelta[ln + 1] > 0));
            let gather = |start_ln: usize| -> Vec<String> {
                let mut vals: Vec<String> = vec!["0".to_string()];
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut zc = 1usize;
                let mut cc = 0usize;
                let (z_cap, c_cap, max_span) = if is_big_assign {
                    (2048usize, 512usize, 400usize)
                } else {
                    (128usize, 64usize, 60usize)
                };
                let mut pdepth = per_line_pdelta[start_ln];
                for t in &per_line_tokens[start_ln] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                let mut cur = start_ln + 1;
                let max_cur = (start_ln + max_span).min(n_lines);
                while cur <= max_cur {
                    let prev_c = per_line_code[cur - 1].as_str();
                    if pdepth <= 0 && (prev_c.ends_with(';') || prev_c.ends_with('}')) {
                        break;
                    }
                    if pdepth <= 0 && cur > start_ln + 4 {
                        break;
                    }
                    for t in &per_line_tokens[cur] {
                        if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                        else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                        else if seen.insert(t.clone()) { vals.push(t.clone()); }
                    }
                    pdepth += per_line_pdelta[cur];
                    cur += 1;
                }
                vals
            };

            let vals = gather(ln);
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            // Check assignment `lhs = rhs` (excluding ==, =>, !=, <=, >=)
            let cb_a = code.as_bytes();
            let mut eq_pos: Option<usize> = None;
            let mut qch: u8 = 0;
            let mut bdepth = 0i32;
            for ci in 0..cb_a.len() {
                let b = cb_a[ci];
                if qch != 0 {
                    if b == b'\\' { continue; }
                    if b == qch { qch = 0; }
                    continue;
                }
                if b == b'\'' || b == b'"' { qch = b; continue; }
                if b == b'(' || b == b'[' || b == b'{' { bdepth += 1; continue; }
                if b == b')' || b == b']' || b == b'}' { if bdepth > 0 { bdepth -= 1; } continue; }
                if bdepth == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_part = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                let lb = lhs_part.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') {
                    li -= 1;
                }
                let lhs_nm = lhs_part[li..].trim_matches('.').trim_start_matches('@');
                if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                    let mut cand_targets: Vec<Vec<String>> = vec![vec![lhs_nm.to_string()]];
                    if let Some((_, last_seg)) = lhs_nm.rsplit_once('.') {
                        if !last_seg.is_empty() {
                            cand_targets.push(vec![last_seg.to_string()]);
                        }
                    }
                    if let (Some(lt), Some(gt)) = (lhs_part.find('<'), lhs_part.rfind('>')) {
                        // `MemberClass<T>.t_status = 1`: the one-pass reader cannot
                        // name a generic base, so it writes the member with a leading
                        // dot (`.t_status`) - the same convention the Java reader
                        // follows in `decl_call`. Without this candidate the target
                        // lists never matched and every such assignment fell back
                        // (Conformance.dynamic.context.indexer.genclass.cs).
                        if lt < gt && gt + 1 < lhs_part.len() && lhs_part.as_bytes()[gt + 1] == b'.' {
                            cand_targets.push(vec![format!(".{lhs_nm}")]);
                        }
                        if lt < gt && lhs_part[lt..gt].contains(',') {
                            let inner_g = &lhs_part[lt + 1..gt];
                            let mut g_targets: Vec<String> = Vec::new();
                            let parts: Vec<&str> = inner_g.split(',').collect();
                            for p in &parts[..parts.len() - 1] {
                                let pt = p.trim();
                                let pb = pt.as_bytes();
                                let mut wi = pb.len();
                                while wi > 0 && is_id_cont(pb[wi - 1]) { wi -= 1; }
                                let w = &pt[wi..];
                                if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                    g_targets.push(w.to_string());
                                }
                            }
                            if !g_targets.is_empty() {
                                g_targets.push(lhs_nm.to_string());
                                cand_targets.push(g_targets);
                            }
                        }
                    }
                    for tlist in cand_targets {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, t) in tlist.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, t);
                        }
                        ev.push_str("],");
                        ev.push_str(&val_json);
                        ev.push_str(",0]");
                        for &tsi in &target_syms {
                            let sidx = safe_call_idx[tsi];
                            if sidx == 0 {
                                extra_events[tsi].push(ev.clone());
                            } else {
                                extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                            }
                        }
                    }
                }
            }
            if code.starts_with("return ") || code.starts_with("return\t") || code == "return;" || code.starts_with("yield return ") || code.contains("=>") {
                let ev = format!(r#"["r",{ln32},{val_json}]"#);
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    if sidx == 0 {
                        extra_events[tsi].push(ev.clone());
                    } else {
                        extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                    }
                }
            }
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_x.clone());
                } else {
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                }
            }
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() {
                continue;
            }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() {
                    sym.events.push(',');
                }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_csharp_r41(&mut self) {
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
        let strip_cs_comment = |s: &str| -> String {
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
        let extract_cs_idents = |s: &str| -> Vec<String> {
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
        let add_var = |vars: &mut Vec<(String, String)>, k: &str, ty: &str| {
            if !k.is_empty() && !ty.is_empty() && !vars.iter().any(|(a, b)| a == k && b == ty) {
                vars.push((k.to_string(), ty.to_string()));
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
        let _ = (&extract_cs_idents, &emit_ev, &add_call, &add_var, &strip_cs_comment, &find_owner, &lines_v);

        // A1: LINQ select (...) projection calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_cs_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("select ") && tr.contains('(') {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "select", lno);
            }
        }

        // A3: explicit Type var = new Type(...)
        for raw_line in &lines_v {
            let clean = strip_cs_comment(raw_line);
            let tr = clean.trim();
            if let Some(pos) = tr.find(" = new ") {
                let lhs = tr[..pos].trim();
                let toks: Vec<&str> = lhs.split_whitespace().collect();
                if toks.len() >= 2 {
                    let ty = toks[toks.len() - 2];
                    let var = toks[toks.len() - 1];
                    if !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase()
                        && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        add_var(&mut self.facts.vars, var, ty);
                    }
                }
            }
        }
    }

    pub(crate) fn augment_csharp_r2(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        if src_str.is_empty() || self.facts.symbols.is_empty() { return; }
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter().enumerate().skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line).map(|(i, _)| i).unwrap_or(0)
        };
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() { events.push(','); }
            events.push_str(ev);
        };
        let mk_val = |txt: &str| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let bb = txt.as_bytes();
            let mut i = 0usize;
            let mut in_s = false;
            while i < bb.len() {
                if bb[i] == b'"' && (i == 0 || bb[i - 1] != b'\\') { in_s = !in_s; i += 1; continue; }
                if !in_s && (bb[i].is_ascii_alphabetic() || bb[i] == b'_') {
                    let st = i;
                    while i < bb.len() && (bb[i].is_ascii_alphanumeric() || bb[i] == b'_' || bb[i] == b'.') { i += 1; }
                    let tok = &txt[st..i];
                    let norm = if tok == "this" { "self" } else { tok };
                    if seen.insert(norm.to_string()) {
                        let mut ss = String::new();
                        push_string(&mut ss, norm);
                        parts.push(format!(r#"["n",{ss}]"#));
                    }
                    if i < bb.len() && bb[i] == b'(' && !matches!(tok, "if" | "while" | "for" | "foreach" | "switch" | "catch" | "using" | "lock" | "typeof" | "sizeof" | "nameof" | "default") {
                        let mut ss = String::new();
                        push_string(&mut ss, norm);
                        parts.push(format!(r#"["c",["n",{ss}],[0]]"#));
                    }
                    continue;
                }
                i += 1;
            }
            if parts.is_empty() { return "0".to_string(); }
            format!(r#"["m",[{}]]"#, parts.join(","))
        };
        let mut existing_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        for (v, t) in &self.facts.vars {
            *existing_var_counts.entry((v.clone(), t.clone())).or_default() += 1;
        }
        let mut seen_new_vars: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        for (idx, raw) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let owner_idx = find_owner(&self.facts.symbols, lno);
            if let Some(eq_p) = tr.find('=') {
                let prev_ok = eq_p > 0 && !matches!(tr.as_bytes()[eq_p - 1], b'=' | b'!' | b'<' | b'>');
                let next_ok = eq_p + 1 < tr.len() && !matches!(tr.as_bytes()[eq_p + 1], b'=' | b'>');
                if prev_ok && next_ok {
                    let lhs = tr[..eq_p].trim();
                    let rhs = tr[eq_p + 1..].trim();
                    // CS1/CS2a: subscript assignment `base[idx] = rhs`
                    if lhs.ends_with(']') {
                        if let Some(lb) = lhs.find('[') {
                            let base = lhs[..lb].trim().split_whitespace().last().unwrap_or("").trim_start_matches("this.");
                            let inner = lhs[lb + 1..lhs.len() - 1].trim();
                            if !base.is_empty() && base.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                                let last_id = inner.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                                if !last_id.is_empty() {
                                    let pat_bad = format!(r#"["a",{lno},["{last_id}"]"#);
                                    let pat_good = format!(r#"["a",{lno},["{base}"]"#);
                                    for sym in &mut self.facts.symbols {
                                        if sym.events.contains(&pat_bad) {
                                            sym.events = sym.events.replace(&pat_bad, &pat_good);
                                        }
                                    }
                                }
                                let pat_has = format!(r#"["a",{lno},["{base}"]"#);
                                if !self.facts.symbols.iter().any(|s| s.events.contains(&pat_has)) {
                                    let val = mk_val(rhs);
                                    let mut ts = String::new();
                                    push_string(&mut ts, base);
                                    for si in if owner_idx == 0 { vec![0] } else { vec![owner_idx, 0] } {
                                        push_ev(&mut self.facts.symbols[si].events, &format!(r#"["a",{lno},[{ts}],{val}]"#));
                                    }
                                }
                            }
                        }
                    }
                    // CS2b: tuple deconstruction `(T1 a, T2 b) = rhs`
                    if lhs.starts_with('(') && lhs.ends_with(')') {
                        let inner = &lhs[1..lhs.len() - 1];
                        let targs: Vec<String> = inner.split(',')
                            .filter_map(|p| p.trim().split_whitespace().last())
                            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .map(|t| t.to_string())
                            .collect();
                        if targs.len() >= 2 {
                            let t_json: Vec<String> = targs.iter().map(|t| { let mut ss = String::new(); push_string(&mut ss, t); ss }).collect();
                            let val = mk_val(rhs);
                            for si in if owner_idx == 0 { vec![0] } else { vec![owner_idx, 0] } {
                                push_ev(&mut self.facts.symbols[si].events, &format!(r#"["a",{lno},[{}],{val}]"#, t_json.join(",")));
                            }
                        }
                    }
                }
            }
            if let Some(pos) = tr.find(" = new ") {
                let lhs = tr[..pos].trim();
                let rhs = tr[pos + 7..].trim_start();
                let mut rhs_end = 0usize;
                let rb = rhs.as_bytes();
                while rhs_end < rb.len() && (rb[rhs_end].is_ascii_alphanumeric() || matches!(rb[rhs_end], b'_' | b'.')) {
                    rhs_end += 1;
                }
                let rhs_after = rhs[rhs_end..].trim_start();
                let is_ctor = rhs_after.starts_with('(') || (rhs_after.starts_with('<') && rhs_after.contains('('));
                let rhs_ty = rhs[..rhs_end].rsplit('.').next().unwrap_or("");
                let lhs_nobr = if let Some(lb) = lhs.find('[') {
                    if lhs.ends_with(']') { lhs[..lb].trim() } else { lhs }
                } else {
                    lhs
                };
                let toks: Vec<&str> = lhs_nobr.split_whitespace().collect();
                let var = toks.last().copied().unwrap_or("").trim_start_matches('(');
                let ty = if is_ctor && !rhs_ty.is_empty() && rhs_ty.as_bytes()[0].is_ascii_uppercase() {
                    rhs_ty
                } else if toks.len() >= 2 {
                    toks[toks.len() - 2].trim_start_matches('(')
                } else {
                    ""
                };
                if !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase()
                    && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    let key = (var.to_string(), ty.to_string());
                    let wanted = {
                        let c = seen_new_vars.entry(key.clone()).or_default();
                        *c += 1;
                        *c
                    };
                    let have = existing_var_counts.entry(key.clone()).or_default();
                    if *have < wanted {
                        *have += 1;
                        self.facts.vars.push(key);
                    }
                }
            }
            let bb = tr.as_bytes();
            let mut bi = 0usize;
            while bi < bb.len() {
                if bb[bi] == b'"' || bb[bi] == b'\'' {
                    let q = bb[bi]; bi += 1;
                    while bi < bb.len() && bb[bi] != q { if bb[bi] == b'\\' && bi + 1 < bb.len() { bi += 2; continue; } bi += 1; }
                    if bi < bb.len() { bi += 1; }
                    continue;
                }
                if bb[bi].is_ascii_alphabetic() || bb[bi] == b'_' {
                    let bst = bi;
                    while bi < bb.len() && (bb[bi].is_ascii_alphanumeric() || bb[bi] == b'_' || bb[bi] == b'.') { bi += 1; }
                    let callee = &tr[bst..bi];
                    let mut k = bi;
                    let has_bang = k < bb.len() && bb[k] == b'!';
                    if has_bang { k += 1; }
                    while k < bb.len() && bb[k] == b' ' { k += 1; }
                    if k < bb.len() && bb[k] == b'(' && (has_bang || matches!(callee, "Debug.Assert" | "Assert.Fail" | "EmitAsyncCallstack")) {
                        let leaf = callee.rsplit('.').next().unwrap_or(callee);
                        if !existing_calls[owner_idx].iter().any(|(c, cl)| (c == callee || c.rsplit('.').next() == Some(leaf)) && cl.abs_diff(lno) <= 1) {
                            existing_calls[owner_idx].insert((callee.to_string(), lno));
                            self.facts.symbols[owner_idx].calls.push(Call { path: callee.to_string(), line: lno });
                        }
                    }
                    continue;
                }
                bi += 1;
            }
        }
    }
}

fn cs_strip_primary_constructors(src: &[u8]) -> Option<Vec<u8>> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    let mut prev_word: &[u8] = b"";

    while i < src.len() {
        if let Some(next) = cs_skip_string_or_char(src, i) {
            i = next;
            prev_word = b"";
            continue;
        }
        if src[i] == b'#' || src.get(i..i + 2) == Some(b"//") || src.get(i..i + 2) == Some(b"/*") {
            i = cs_skip_ws_and_comments(src, i);
            continue;
        }
        // `[...] = expr`: a dictionary indexer initializer in an object
        // initializer is not in the C# grammar yet, so blanking `[` and `]`
        // turns `["k"] = v` into `"k" = v` without shifting any line.
        if src[i] == b'[' {
            if let Some(after_br) = cs_skip_balanced(src, i, b'[', b']') {
                let after_ws = cs_skip_ws_and_comments(src, after_br);
                if src.get(after_ws) == Some(&b'=') && src.get(after_ws + 1) != Some(&b'=') && src.get(after_ws + 1) != Some(&b'>') {
                    spans.push((i, i + 1));
                    spans.push((after_br - 1, after_br));
                    i = after_br;
                    prev_word = b"";
                    continue;
                }
            }
        }
        // `= [];`, `??= [];`, `=> [];`, `return [];`: an empty C# 12 collection
        // expression has no rule in the grammar yet, and replacing `[]` with
        // `""` (two bytes for two bytes) lets the surrounding class or method
        // parse cleanly with the same constant `0` value.
        if src.get(i..i + 2) == Some(b"[]") {
            let mut p = i;
            while p > 0 && src[p - 1].is_ascii_whitespace() {
                p -= 1;
            }
            let preceded_by_val = p > 0
                && (src[p - 1] == b'='
                    || src[p - 1] == b'('
                    || src[p - 1] == b','
                    || src[p - 1] == b':'
                    || src[p - 1] == b'?'
                    || src[p - 1] == b'['
                    || (p >= 2 && &src[p - 2..p] == b"=>")
                    || (p >= 6 && &src[p - 6..p] == b"return" && (p == 6 || !cs_is_ident_cont(src[p - 7]))));
            if preceded_by_val {
                let after_ws = cs_skip_ws_and_comments(src, i + 2);
                if matches!(src.get(after_ws), Some(b';' | b',' | b')' | b'}' | b']' | b'.')) {
                    spans.push((i, i + 2));
                    i += 2;
                    prev_word = b"";
                    continue;
                }
            }
        }
        // `= [a, b];`, `=> [a, b];`, `return [a, b];`, `Foo(a, [b, c])`: a
        // non-empty C# 12 collection expression `[...]` in value position has
        // no grammar rule yet, and replacing `[` and `]` with `(` and `)`
        // parses as a parenthesized tuple with the exact `t:[...]` flow form.
        // Named arguments (`messages: [a]`), nested collections (`[[a], b]`),
        // and spread elements (`[..a, b]`) are included; top-level `..`
        // spreads are blanked to spaces so `(  a, b)` parses without ERROR.
        if src[i] == b'[' {
            let mut p = i;
            while p > 0 && src[p - 1].is_ascii_whitespace() {
                p -= 1;
            }
            let preceded_by_val = p > 0
                && ((src[p - 1] == b'=' && (p < 2 || !matches!(src[p - 2], b'=' | b'!' | b'<' | b'>')))
                    || src[p - 1] == b'('
                    || src[p - 1] == b','
                    || src[p - 1] == b':'
                    || src[p - 1] == b'['
                    || (src[p - 1] == b'?' && (p < 2 || src[p - 2] != b'?'))
                    || (p >= 2 && &src[p - 2..p] == b"??")
                    || (p >= 2 && &src[p - 2..p] == b"=>")
                    || (p >= 6 && &src[p - 6..p] == b"return" && (p == 6 || !cs_is_ident_cont(src[p - 7]))));
            if preceded_by_val {
                if let Some(after_br) = cs_skip_balanced(src, i, b'[', b']') {
                    let after_ws = cs_skip_ws_and_comments(src, after_br);
                    if matches!(src.get(after_ws), Some(b';' | b',' | b')' | b'}' | b']' | b'.')) {
                        spans.push((i, i + 1));
                        spans.push((after_br - 1, after_br));
                        // Blank top-level `..` spread operators inside `[...]`.
                        let mut k = cs_skip_ws_and_comments(src, i + 1);
                        let end_inner = after_br - 1;
                        if k + 1 < end_inner && &src[k..k + 2] == b".." {
                            spans.push((k, k + 2));
                            k += 2;
                        }
                        while k < end_inner {
                            if let Some(next) = cs_skip_string_or_char(src, k) {
                                k = next;
                                continue;
                            }
                            if src.get(k..k + 2) == Some(b"//") || src.get(k..k + 2) == Some(b"/*") {
                                k = cs_skip_ws_and_comments(src, k);
                                continue;
                            }
                            if let Some(next) = match src[k] {
                                b'(' => cs_skip_balanced(src, k, b'(', b')'),
                                b'[' => cs_skip_balanced(src, k, b'[', b']'),
                                b'{' => cs_skip_balanced(src, k, b'{', b'}'),
                                _ => None,
                            } {
                                k = next;
                                continue;
                            }
                            if src[k] == b',' {
                                k = cs_skip_ws_and_comments(src, k + 1);
                                if k + 1 < end_inner && &src[k..k + 2] == b".." {
                                    spans.push((k, k + 2));
                                    k += 2;
                                }
                                continue;
                            }
                            k += 1;
                        }
                        i += 1;
                        prev_word = b"";
                        continue;
                    }
                }
            }
        }
        if !cs_is_ident_start(src[i]) {
            if !src[i].is_ascii_whitespace() {
                prev_word = b"";
            }
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < src.len() && cs_is_ident_cont(src[i]) {
            i += 1;
        }
        let word = &src[start..i];
        if (word == b"class" || word == b"struct") && prev_word != b"record" {
            let mut j = cs_skip_ws_and_comments(src, i);
            if j < src.len() && cs_is_ident_start(src[j]) {
                j += 1;
                while j < src.len() && cs_is_ident_cont(src[j]) {
                    j += 1;
                }
                j = cs_skip_ws_and_comments(src, j);
                if src.get(j) == Some(&b'<') {
                    if let Some(after_gen) = cs_skip_balanced(src, j, b'<', b'>') {
                        j = cs_skip_ws_and_comments(src, after_gen);
                    }
                }
                if src.get(j) == Some(&b'(') {
                    if let Some(after_params) = cs_skip_balanced(src, j, b'(', b')') {
                        let mut local_spans = vec![(j, after_params)];
                        let mut k = cs_skip_ws_and_comments(src, after_params);
                        // Optional base list `: Base(args), IFoo` before `where` or `{`.
                        if src.get(k) == Some(&b':') {
                            k += 1;
                            while k < src.len() {
                                k = cs_skip_ws_and_comments(src, k);
                                if k >= src.len() || src[k] == b'{' || src[k] == b';' {
                                    break;
                                }
                                if src.get(k) == Some(&b'<') {
                                    if let Some(after_gen) = cs_skip_balanced(src, k, b'<', b'>') {
                                        k = after_gen;
                                        continue;
                                    }
                                }
                                if src.get(k) == Some(&b'(') {
                                    if let Some(after_args) = cs_skip_balanced(src, k, b'(', b')') {
                                        local_spans.push((k, after_args));
                                        k = after_args;
                                        continue;
                                    }
                                }
                                if cs_is_ident_start(src[k]) {
                                    let w_start = k;
                                    k += 1;
                                    while k < src.len() && cs_is_ident_cont(src[k]) {
                                        k += 1;
                                    }
                                    if &src[w_start..k] == b"where" {
                                        break;
                                    }
                                    continue;
                                }
                                k += 1;
                            }
                        }
                        // Advance past optional `where` constraints to confirm `{` body.
                        while k < src.len() {
                            if let Some(next) = cs_skip_string_or_char(src, k) {
                                k = next;
                                continue;
                            }
                            if src.get(k..k + 2) == Some(b"//") || src.get(k..k + 2) == Some(b"/*") {
                                k = cs_skip_ws_and_comments(src, k);
                                continue;
                            }
                            if src[k] == b'{' {
                                spans.extend(local_spans);
                                break;
                            }
                            if src[k] == b';' || src[k] == b'}' {
                                break;
                            }
                            k += 1;
                        }
                    }
                }
            }
        }
        prev_word = word;
    }

    if spans.is_empty() {
        return None;
    }
    let mut patched = src.to_vec();
    for (start, end) in spans {
        if end == start + 2 && &src[start..end] == b"[]" {
            patched[start] = b'"';
            patched[start + 1] = b'"';
            continue;
        }
        if end == start + 1 && src[start] == b'[' {
            let after_ws = cs_skip_ws_and_comments(src, cs_skip_balanced(src, start, b'[', b']').unwrap_or(end));
            if src.get(after_ws) != Some(&b'=') {
                patched[start] = b'(';
                continue;
            }
        }
        if end == start + 1 && src[start] == b']' {
            let after_ws = cs_skip_ws_and_comments(src, end);
            if src.get(after_ws) != Some(&b'=') {
                patched[start] = b')';
                continue;
            }
        }
        for byte in &mut patched[start..end] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    Some(patched)
}

impl<'a> Walker<'a> {
    /// C# 12 primary constructors on `class` and `struct` (`class C(int x) { ... }`)
    /// are not in the C# grammar yet, so tree-sitter terminates the class at
    /// its name and dumps `(x) { ... }` into an `ERROR` region. Blanking the
    /// parameter list (and any `: Base(x)` argument list) with spaces preserves
    /// every line number and lets the CST read the class body normally. Returns
    /// the facts of the re-parse when it read more than the first tree did.
    pub(super) fn csharp_primary_constructor_retry(root: &[u8], tree: &Cst, lang: Lang) -> Option<Facts> {
        if lang != Lang::CSharp || tree.errors == 0 {
            return None;
        }
        let patched = cs_strip_primary_constructors(root)?;
        let re_tree = crate::deep_integration::parse_file(&patched, lang)?;
        if re_tree.errors < tree.errors || re_tree.nodes.len() > tree.nodes.len() {
            let mut walker = Walker::new(&patched, &re_tree, lang);
            walker.orig_src = root;
            walker.run();
            walker.augment_csharp_r2();
            return Some(walker.facts);
        }
        None
    }
}

fn cs_skip_ws_and_comments(src: &[u8], mut i: usize) -> usize {
    while i < src.len() {
        if src[i].is_ascii_whitespace() {
            i += 1;
        } else if src[i] == b'#' {
            i += 1;
            while i < src.len() && src[i] != b'\n' {
                i += 1;
            }
        } else if src.get(i..i + 2) == Some(b"//") {
            i += 2;
            while i < src.len() && src[i] != b'\n' {
                i += 1;
            }
        } else if src.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < src.len() && src.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            i = (i + 2).min(src.len());
        } else {
            break;
        }
    }
    i
}

fn cs_skip_string_or_char(src: &[u8], i: usize) -> Option<usize> {
    if src.get(i..i + 2) == Some(b"@\"") {
        let mut j = i + 2;
        while j < src.len() {
            if src[j] == b'"' {
                if src.get(j + 1) == Some(&b'"') {
                    j += 2;
                } else {
                    return Some(j + 1);
                }
            } else {
                j += 1;
            }
        }
        return Some(src.len());
    }
    let quote = src[i];
    if quote == b'"' || quote == b'\'' {
        let mut j = i + 1;
        while j < src.len() {
            if src[j] == b'\\' {
                j += 2;
            } else if src[j] == quote {
                return Some(j + 1);
            } else {
                j += 1;
            }
        }
        return Some(src.len());
    }
    None
}

fn cs_skip_balanced(src: &[u8], i: usize, open: u8, close: u8) -> Option<usize> {
    if src.get(i) != Some(&open) {
        return None;
    }
    let mut depth = 1usize;
    let mut j = i + 1;
    while j < src.len() {
        if let Some(next) = cs_skip_string_or_char(src, j) {
            j = next;
            continue;
        }
        if src.get(j..j + 2) == Some(b"//") || src.get(j..j + 2) == Some(b"/*") {
            j = cs_skip_ws_and_comments(src, j);
            continue;
        }
        if src[j] == open {
            depth += 1;
        } else if src[j] == close {
            depth -= 1;
            if depth == 0 {
                return Some(j + 1);
            }
        }
        j += 1;
    }
    None
}

fn cs_is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'@'
}

fn cs_is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}


impl<'a> Walker<'a> {
    /// C# node forms the shared arms read as something else, or `None` when
    /// they already read it right. `true`/`false`/`null` are literals the
    /// record writes as names, not as the constant a missing value becomes.
    pub(super) fn csharp_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "true" | "false" | "null" => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                Some(out)
            }
            _ => None,
        }
    }
}

impl<'a> Walker<'a> {
    /// `uint A(int hc) => hc.ToHashCode();`: an expression-bodied member
    /// writes its body after the arrow, and the one-pass reader drops the
    /// member header before `=>` and records only that body.
    pub(crate) fn cs_expression_bodied_member(&mut self, id: u32) {
        self.cs_arrow_body(id, self.line(id));
    }

    /// `Assert.Throws(null, () => G(1))` and `Export(def, () => part.Get())`:
    /// a lambda passed as an argument is the whole content of that argument,
    /// and the expression reader gives a lambda no form, so every call written
    /// inside one stayed in the tree and out of the call table. They are calls
    /// all the same - the cast arm has the same shape of gap - so they are read
    /// here, and only the call table is written: a lambda has no value of its
    /// own to compare.
    pub(crate) fn cs_lambda_expression(&mut self, id: u32) {
        self.cs_lambda_assignment_symbol(id);
        let mut calls = Vec::new();
        self.lambda_calls(id, &mut calls);
        for call in calls {
            self.form(call);
        }
    }

    /// `yield return v;` hands `v` out of the body exactly as `return v;`
    /// does, so it is read by the return handler.
    pub(crate) fn cs_yield_statement(&mut self, id: u32) {
        self.return_statement(id);
    }

    /// An `ERROR` node in a C# tree still holds calls and events the
    /// recovered-statement reader can salvage.
    pub(crate) fn cs_error(&mut self, id: u32) {
        self.cs_recovered_calls(id);
        self.cs_recovered_events(id);
    }

    /// `lock (obj) stmt`: evaluates the lock expression and opens a block,
    /// like `while`, rather than walking the body via `lambda_calls`.
    pub(crate) fn cs_lock_statement(&mut self, id: u32) {
        self.condition_before(id);
        self.event("[\"b\"]");
    }
}
