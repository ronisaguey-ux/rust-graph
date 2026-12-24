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
