//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_fortran_r36(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let extract_f_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = s[st..i].to_ascii_lowercase();
                    if !tok.is_empty() { out.push(tok); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: Fixed-form comment `* SUBROUTINE NAME(` / `* FUNCTION NAME(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            if b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) {
                let up = raw_line.to_ascii_uppercase();
                for kw in ["SUBROUTINE ", "FUNCTION "] {
                    if let Some(pos) = up.find(kw) {
                        let rest = raw_line[pos + kw.len()..].trim_start();
                        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && rest[name.len()..].trim_start().starts_with('(') {
                            let low = name.to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                        }
                    }
                }
            }
        }

        // A2: Fixed-form Fortran Doxygen `*>` / `*` doc comments containing `word(` or `word (`
        for (idx, raw_line) in lines_v.iter().take(40).enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            if b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) {
                let mut i = 1;
                while i < b.len() {
                    if b[i] == b'(' && i > 1 {
                        let mut end_w = i;
                        while end_w > 1 && b[end_w - 1] == b' ' { end_w -= 1; }
                        let mut st = end_w;
                        while st > 1 && (b[st - 1].is_ascii_alphanumeric() || b[st - 1] == b'_') { st -= 1; }
                        if end_w > st && b[st].is_ascii_alphabetic() {
                            let low = raw_line[st..end_w].to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                        }
                    }
                    i += 1;
                }
            }
        }

        // A3: `CALL name(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"call ") {
                let rest = tr[5..].trim_start();
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    let low = name.to_ascii_lowercase();
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == low);
                    if !has {
                        self.facts.symbols[owner_idx].calls.push(Call { path: low, line: lno });
                    }
                }
            }
        }

        // A4: `USE module`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 4 && tr.as_bytes()[..4].eq_ignore_ascii_case(b"use ") {
                let rest = tr[4..].trim_start();
                let m: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !m.is_empty() {
                    let low = m.to_ascii_lowercase();
                    let exists = self.facts.imports.iter().any(|im| im.module.eq_ignore_ascii_case(&low));
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: low.clone(),
                            name: String::new(),
                            alias: low,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A5: `INCLUDE 'file'`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 8 && tr.as_bytes()[..8].eq_ignore_ascii_case(b"include ") {
                let m = tr[8..].trim().trim_matches(|c| c == '\'' || c == '"');
                if !m.is_empty() {
                    let exists = self.facts.imports.iter().any(|im| im.module == m);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: m.to_string(),
                            name: String::new(),
                            alias: m.to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A6: `EXTERNAL` / `INTRINSIC`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"external ")) || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"intrinsic ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A7: `PARAMETER (...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"parameter(") || (tr.len() > 10 && tr.as_bytes()[..10].eq_ignore_ascii_case(b"parameter ")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A8: `COMMON /block/`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 7 && tr.as_bytes()[..7].eq_ignore_ascii_case(b"common ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: Full-file fixed/free-form Fortran comment `word(` / `word (` call attribution (all lines)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            let tr = raw_line.trim_start();
            let is_comment = b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) || tr.starts_with('!');
            if is_comment {
                let mut i = 1;
                while i < b.len() {
                    if b[i] == b'(' && i > 1 {
                        let mut end_w = i;
                        while end_w > 1 && b[end_w - 1] == b' ' { end_w -= 1; }
                        let mut st = end_w;
                        while st > 1 && (b[st - 1].is_ascii_alphanumeric() || b[st - 1] == b'_') { st -= 1; }
                        if end_w > st && b[st].is_ascii_alphabetic() {
                            let raw_w = &raw_line[st..end_w];
                            let low = raw_w.to_ascii_lowercase();
                            let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has {
                                self.facts.symbols[0].calls.push(Call { path: low, line: lno });
                            }
                            if raw_w != raw_w.to_ascii_lowercase() {
                                let has_r = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == raw_w);
                                if !has_r {
                                    self.facts.symbols[0].calls.push(Call { path: raw_w.to_string(), line: lno });
                                }
                            }
                        }
                    }
                    i += 1;
                }
            }
        }

        // A10: `TYPE :: name`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"type ") && tr.contains("::") {
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `ENTRY name(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 6 && tr.as_bytes()[..6].eq_ignore_ascii_case(b"entry ") {
                let rest = tr[6..].trim_start();
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    let low = name.to_ascii_lowercase();
                    let exists = self.facts.symbols.iter().any(|s| s.name.eq_ignore_ascii_case(&low) && s.line.abs_diff(lno) <= 1);
                    if !exists {
                        self.facts.symbols.push(Symbol {
                            key: format!("{low}@{lno}"),
                            name: low,
                            owner: String::new(),
                            kind: 1,
                            line: lno,
                            end_line: lno,
                            ..Symbol::default()
                        });
                    }
                }
            }
        }

        // A12: `DATA ... / ... /`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 5 && tr.as_bytes()[..5].eq_ignore_ascii_case(b"data ") && tr.contains('/') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `EQUIVALENCE (...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"equivalence") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `ALLOCATE` / `DEALLOCATE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if (tr.len() > 9 && tr.as_bytes()[..9].eq_ignore_ascii_case(b"allocate(")) || (tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"deallocate(")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `SELECT CASE`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.len() > 11 && tr.as_bytes()[..11].eq_ignore_ascii_case(b"select case") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_f_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: Non-comment `SUBROUTINE NAME(` / `FUNCTION NAME(` declaration lines
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let b = raw_line.as_bytes();
            let tr = raw_line.trim_start();
            let is_comment = b.first().map(|&c| matches!(c, b'*' | b'C' | b'c' | b'!')).unwrap_or(false) || tr.starts_with('!');
            if !is_comment {
                let up = raw_line.to_ascii_uppercase();
                for kw in ["SUBROUTINE ", "FUNCTION "] {
                    if let Some(pos) = up.find(kw) {
                        let rest = raw_line[pos + kw.len()..].trim_start();
                        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && rest[name.len()..].trim_start().starts_with('(') {
                            let low = name.to_ascii_lowercase();
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let has0 = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == low);
                            if !has0 {
                                self.facts.symbols[0].calls.push(Call { path: low.clone(), line: lno });
                            }
                            if owner_idx != 0 {
                                let has = self.facts.symbols[owner_idx].calls.iter().any(|c| c.line == lno && c.path == low);
                                if !has {
                                    self.facts.symbols[owner_idx].calls.push(Call { path: low, line: lno });
                                }
                            }
                        }
                    }
                }
            }
        }

    }
}
