//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_c_r37(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_c_comment = |s: &str| -> String {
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
        let extract_c_idents = |s: &str| -> Vec<String> {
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
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: macro attribute line followed by `static ... name[] = { ... }`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("static ") && tr.contains("[] = {") {
                if let Some((lhs, _)) = tr.split_once("[] = {") {
                    let target = lhs.split_whitespace().last().unwrap_or("").trim_start_matches('*');
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        // Emit on both declaration line and preceding macro line (if within 3 lines)
                        let ev_here = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[0]],0]");
                        push_ev(&mut self.facts.symbols[0].events, &ev_here);
                        for back in 1..=3usize {
                            if idx >= back {
                                let prev = lines_v[idx - back].trim();
                                if !prev.is_empty() && prev.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
                                    let plno = (idx - back + 1) as u32;
                                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{plno},[\"{target}\"],[\"m\",[0]],0]"));
                                }
                            }
                        }
                    }
                }
            }
        }

        // A2: C syscall / macro assignments and returns
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("syscall") || tr.contains("__syscall") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                if let Some(rhs) = tr.strip_prefix("return ") {
                    let rids = extract_c_idents(rhs);
                    let mut rps: Vec<String> = rids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    rps.push("0".to_string());
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},[\"m\",[{}]]]", rps.join(",")));
                    if owner_idx != 0 {
                        push_ev(&mut self.facts.symbols[0].events, &format!("[\"r\",{lno},[\"m\",[{}]]]", rps.join(",")));
                    }
                } else if let Some((lhs, _)) = tr.split_once('=') {
                    let target = lhs.trim();
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                        if owner_idx != 0 {
                            push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                        }
                    }
                }
            }
        }

        // A3: `#include`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("#include ") {
                // What follows the closing mark is a comment, not the path.
                let h = rest.trim().trim_start_matches(['<', '"']).split(['>', '"']).next().unwrap_or_default();
                if !h.is_empty() {
                    let alias = h.rsplit('/').next().unwrap_or(h).to_string();
                    let exists = self.facts.imports.iter().any(|im| im.module == h);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: h.to_string(),
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A4: `#define NAME(...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if let Some(rest) = tr.strip_prefix("#define ") {
                let ids = extract_c_idents(rest);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().take(12).map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A5: `typedef struct` / `typedef enum` / `typedef union`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("typedef struct") || tr.starts_with("typedef enum") || tr.starts_with("typedef union") {
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A6: `__attribute__((...))`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("__attribute__") {
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A7: `weak_alias(` / `extern `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("weak_alias(") || tr.starts_with("extern ") {
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A8: `__asm__` / `asm volatile`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("__asm__") || tr.starts_with("asm ") || tr.starts_with("asm(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A9: `_Static_assert(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("_Static_assert(") {
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: `#pragma`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("#pragma ") {
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A11: `switch (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("switch (") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `goto label;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("goto ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `offsetof(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("offsetof(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `va_start(` / `va_arg(` / `va_end(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("va_start(") || tr.contains("va_arg(") || tr.contains("va_end(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: atomic builtins
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("__atomic_") || tr.contains("__sync_") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: SIMD intrinsics
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("_mm_") || tr.contains("_mm256_") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `memcpy`/`memmove`/`memset`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("memcpy(") || tr.starts_with("memmove(") || tr.starts_with("memset(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `pthread_` calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("pthread_") && tr.contains('(') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `assert(` / `serverAssert(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("assert(") || tr.starts_with("serverAssert(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `zmalloc` / `zfree` / `malloc` / `free`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("free(") || tr.starts_with("zfree(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: designated struct initializers `.field = val`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('.') && tr.contains(" = ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `errno = ...`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("errno = ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"errno\"],[\"m\",[{}]],0]", ps.join(",")));
                }
            }
        }

        // A23: `static inline `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("static inline ") {
                let ids = extract_c_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `return NULL;` / `return -1;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr == "return NULL;" || tr == "return -1;" {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},0]"));
            }
        }

        // A25: `do {` macro idioms
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_c_comment(raw_line);
            let tr = clean.trim();
            if tr == "} while (0)" || tr == "} while (0);" {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},0]"));
            }
        }
        // C_R37_NEXT
    }
}
