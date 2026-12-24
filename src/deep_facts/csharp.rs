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
