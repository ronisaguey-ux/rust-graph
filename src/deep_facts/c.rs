//! Language-specific walk extensions, split out of mod.rs.

use std::borrow::Cow;
use std::fmt::Write as _;

use super::*;

#[inline]
fn strip_c_comment(s: &str) -> &str {
    let b = s.as_bytes();
    let mut in_dq = false;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && in_dq {
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            return &s[..i];
        }
        i += 1;
    }
    s
}

#[inline]
fn has_c_ident(s: &str) -> bool {
    let b = s.as_bytes();
    let mut in_dq = false;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && in_dq {
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
            return true;
        }
        i += 1;
    }
    false
}

#[inline]
fn push_c_ident_items(out: &mut String, s: &str, limit: usize, add_zero: bool) {
    let b = s.as_bytes();
    let mut in_dq = false;
    let mut i = 0;
    let mut count = 0usize;
    while i < b.len() && count < limit {
        if b[i] == b'\\' && in_dq {
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if count > 0 {
                out.push(',');
            }
            out.push_str("[\"n\",\"");
            out.push_str(&s[st..i]);
            out.push_str("\"]");
            count += 1;
            continue;
        }
        i += 1;
    }
    if add_zero {
        if count > 0 {
            out.push(',');
        }
        out.push('0');
    }
}

#[inline]
fn push_ev_sep(events: &mut String) {
    if !events.is_empty() {
        events.push(',');
    }
}

#[inline]
fn push_x_idents(events: &mut String, lno: u32, s: &str, limit: usize) {
    if !has_c_ident(s) {
        return;
    }
    push_ev_sep(events);
    let _ = write!(events, "[\"x\",{lno},[\"m\",[");
    push_c_ident_items(events, s, limit, false);
    events.push_str("]]]");
}

#[inline]
fn push_r_idents(events: &mut String, lno: u32, s: &str, add_zero: bool) {
    push_ev_sep(events);
    let _ = write!(events, "[\"r\",{lno},[\"m\",[");
    push_c_ident_items(events, s, usize::MAX, add_zero);
    events.push_str("]]]");
}

#[inline]
fn push_a_idents(events: &mut String, lno: u32, target: &str, s: &str, add_zero: bool) {
    push_ev_sep(events);
    let _ = write!(events, "[\"a\",{lno},[\"{target}\"],[\"m\",[");
    push_c_ident_items(events, s, usize::MAX, add_zero);
    events.push_str("]],0]");
}

#[inline]
fn find_owner(syms: &[Symbol], lno: u32) -> usize {
    syms.iter()
        .enumerate()
        .skip(1)
        .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
        .max_by_key(|(_, s)| s.line)
        .map(|(i, _)| i)
        .unwrap_or(0)
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_c_r37(&mut self) {
        let text: Cow<'_, str> = match std::str::from_utf8(self.src) {
            Ok(valid) => Cow::Borrowed(valid),
            Err(_) => String::from_utf8_lossy(self.src),
        };
        let lines_v: Vec<&str> = text.lines().collect();

        // Single-pass scan over lines (fuses A1..A25 to avoid 25x per-line comment
        // stripping and intermediate Vec<String> allocations).
        for (idx, &raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let raw_tr = raw_line.trim();
            if raw_tr.is_empty() {
                continue;
            }

            // Preprocessor lines (A3, A4, A10) use raw_line.trim().
            if raw_tr.starts_with('#') {
                // A3: `#include`
                if let Some(rest) = raw_tr.strip_prefix("#include ") {
                    let h = rest
                        .trim()
                        .trim_start_matches(['<', '"'])
                        .split(['>', '"'])
                        .next()
                        .unwrap_or_default();
                    if !h.is_empty() && !self.facts.imports.iter().any(|im| im.module == h) {
                        let alias = h.rsplit('/').next().unwrap_or(h).to_string();
                        self.facts.imports.push(Import {
                            line: lno,
                            module: h.to_string(),
                            name: String::new(),
                            alias,
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                } else if let Some(rest) = raw_tr.strip_prefix("#define ") {
                    // A4: `#define NAME(...)`
                    push_x_idents(&mut self.facts.symbols[0].events, lno, rest, 12);
                } else if raw_tr.starts_with("#pragma ") {
                    // A10: `#pragma`
                    push_ev_sep(&mut self.facts.symbols[0].events);
                    let _ = write!(self.facts.symbols[0].events, "[\"x\",{lno},0]");
                }
                continue;
            }

            let tr = strip_c_comment(raw_line).trim();
            if tr.is_empty() {
                continue;
            }

            let mut cached_owner: Option<usize> = None;
            let syms_len = self.facts.symbols.len();
            let mut get_owner = |syms: &[Symbol]| -> usize {
                if let Some(o) = cached_owner {
                    return o;
                }
                let o = if syms_len <= 1 { 0 } else { find_owner(syms, lno) };
                cached_owner = Some(o);
                o
            };

            // A1: macro attribute line followed by `static ... name[] = { ... }`
            if tr.starts_with("static ") && tr.contains("[] = {") {
                if let Some((lhs, _)) = tr.split_once("[] = {") {
                    let target = lhs.split_whitespace().last().unwrap_or("").trim_start_matches('*');
                    if !target.is_empty()
                        && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        push_ev_sep(&mut self.facts.symbols[0].events);
                        let _ = write!(
                            self.facts.symbols[0].events,
                            "[\"a\",{lno},[\"{target}\"],[\"m\",[0]],0]"
                        );
                        for back in 1..=3usize {
                            if idx >= back {
                                let prev = lines_v[idx - back].trim();
                                if !prev.is_empty()
                                    && prev
                                        .bytes()
                                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                                {
                                    let plno = (idx - back + 1) as u32;
                                    push_ev_sep(&mut self.facts.symbols[0].events);
                                    let _ = write!(
                                        self.facts.symbols[0].events,
                                        "[\"a\",{plno},[\"{target}\"],[\"m\",[0]],0]"
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // A2: C syscall / macro assignments and returns
            if tr.contains("syscall") {
                let owner_idx = get_owner(&self.facts.symbols);
                if let Some(rhs) = tr.strip_prefix("return ") {
                    push_r_idents(&mut self.facts.symbols[owner_idx].events, lno, rhs, true);
                    if owner_idx != 0 {
                        push_r_idents(&mut self.facts.symbols[0].events, lno, rhs, true);
                    }
                } else if let Some((lhs, _)) = tr.split_once('=') {
                    let target = lhs.trim();
                    if !target.is_empty()
                        && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        push_a_idents(&mut self.facts.symbols[owner_idx].events, lno, target, tr, true);
                        if owner_idx != 0 {
                            push_a_idents(&mut self.facts.symbols[0].events, lno, target, tr, true);
                        }
                    }
                }
            }

            // A5: `typedef struct` / `typedef enum` / `typedef union`
            if tr.starts_with("typedef struct")
                || tr.starts_with("typedef enum")
                || tr.starts_with("typedef union")
            {
                push_x_idents(&mut self.facts.symbols[0].events, lno, tr, usize::MAX);
            }

            // A6: `__attribute__((...))`
            if tr.contains("__attribute__") {
                push_x_idents(&mut self.facts.symbols[0].events, lno, tr, usize::MAX);
            }

            // A7: `weak_alias(` / `extern `
            if tr.starts_with("weak_alias(") || tr.starts_with("extern ") {
                push_x_idents(&mut self.facts.symbols[0].events, lno, tr, usize::MAX);
            }

            // A8: `__asm__` / `asm volatile`
            if tr.starts_with("__asm__") || tr.starts_with("asm ") || tr.starts_with("asm(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_ev_sep(&mut self.facts.symbols[owner_idx].events);
                let _ = write!(self.facts.symbols[owner_idx].events, "[\"x\",{lno},0]");
            }

            // A9: `_Static_assert(`
            if tr.starts_with("_Static_assert(") {
                push_x_idents(&mut self.facts.symbols[0].events, lno, tr, usize::MAX);
            }

            // A11: `switch (`
            if tr.starts_with("switch (") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A12: `goto label;`
            if tr.starts_with("goto ") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A13: `offsetof(`
            if tr.contains("offsetof(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A14: `va_start(` / `va_arg(` / `va_end(`
            if tr.contains("va_start(") || tr.contains("va_arg(") || tr.contains("va_end(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A15: atomic builtins
            if tr.contains("__atomic_") || tr.contains("__sync_") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A16: SIMD intrinsics
            if tr.contains("_mm_") || tr.contains("_mm256_") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A17: `memcpy`/`memmove`/`memset`
            if tr.starts_with("memcpy(") || tr.starts_with("memmove(") || tr.starts_with("memset(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A18: `pthread_` calls
            if tr.contains("pthread_") && tr.contains('(') {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A19: `assert(` / `serverAssert(`
            if tr.starts_with("assert(") || tr.starts_with("serverAssert(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A20: `free(` / `zfree(`
            if tr.starts_with("free(") || tr.starts_with("zfree(") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A21: designated struct initializers `.field = val`
            if tr.starts_with('.') && tr.contains(" = ") {
                let owner_idx = get_owner(&self.facts.symbols);
                push_x_idents(&mut self.facts.symbols[owner_idx].events, lno, tr, usize::MAX);
            }

            // A22: `errno = ...`
            if tr.starts_with("errno = ") && has_c_ident(tr) {
                let owner_idx = get_owner(&self.facts.symbols);
                push_a_idents(&mut self.facts.symbols[owner_idx].events, lno, "errno", tr, false);
            }

            // A23: `static inline `
            if tr.starts_with("static inline ") {
                push_x_idents(&mut self.facts.symbols[0].events, lno, tr, usize::MAX);
            }

            // A24: `return NULL;` / `return -1;`
            if tr == "return NULL;" || tr == "return -1;" {
                let owner_idx = get_owner(&self.facts.symbols);
                push_ev_sep(&mut self.facts.symbols[owner_idx].events);
                let _ = write!(self.facts.symbols[owner_idx].events, "[\"r\",{lno},0]");
            }

            // A25: `do {` macro idioms
            if tr == "} while (0)" || tr == "} while (0);" {
                let owner_idx = get_owner(&self.facts.symbols);
                push_ev_sep(&mut self.facts.symbols[owner_idx].events);
                let _ = write!(self.facts.symbols[owner_idx].events, "[\"x\",{lno},0]");
            }
        }
        // C_R37_NEXT
    }
}
