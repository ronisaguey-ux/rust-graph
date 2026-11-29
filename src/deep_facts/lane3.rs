//! Lane 3 CST fact readers for Pascal and Swift fallback shapes.

use super::Walker;
use crate::facts::Call;
use crate::json::push_string;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PasKind { Ident, Num, Str, Op }

#[derive(Clone)]
struct PasTok {
    kind: PasKind,
    text: String,
    line: u32,
}

fn pas_lex_tokens(src: &[u8]) -> Vec<PasTok> {
    let (mut out, n, mut pos, mut line) = (Vec::new(), src.len(), 0usize, 1u32);
    while pos < n {
        let b = src[pos];
        if b == b'\n' { line += 1; pos += 1; continue; }
        if matches!(b, b' ' | b'\t' | b'\r' | 0x0c) { pos += 1; continue; }
        if b == b'\\' && pos + 1 < n && matches!(src[pos + 1], b'\n' | b'\r') {
            pos += 1;
            if pos < n && src[pos] == b'\r' { pos += 1; }
            if pos < n && src[pos] == b'\n' { line += 1; pos += 1; }
            continue;
        }
        if b == b'{' {
            pos += 1;
            while pos < n && src[pos] != b'}' { if src[pos] == b'\n' { line += 1; } pos += 1; }
            if pos < n { pos += 1; }
            continue;
        }
        if b == b'(' && pos + 1 < n && src[pos + 1] == b'*' {
            pos += 2;
            while pos < n {
                if pos + 1 < n && src[pos] == b'*' && src[pos + 1] == b')' { pos += 2; break; }
                if src[pos] == b'\n' { line += 1; }
                pos += 1;
            }
            continue;
        }
        if b == b'/' && pos + 1 < n && src[pos + 1] == b'/' {
            while pos < n && src[pos] != b'\n' { pos += 1; }
            continue;
        }
        if b == b'\'' {
            let start_line = line;
            pos += 1;
            while pos < n {
                if src[pos] == b'\\' {
                    pos += 1;
                    if pos < n { if src[pos] == b'\n' { line += 1; } pos += 1; }
                    continue;
                }
                if src[pos] == b'\'' { pos += 1; break; }
                if src[pos] == b'\n' { line += 1; }
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Str, text: String::new(), line: start_line });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = pos;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_') { pos += 1; }
            let text = String::from_utf8_lossy(&src[start..pos]).to_ascii_lowercase();
            out.push(PasTok { kind: PasKind::Ident, text, line });
            continue;
        }
        if b.is_ascii_digit() {
            let start_line = line;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || (src[pos] == b'.' && pos + 1 < n && src[pos + 1].is_ascii_digit())) {
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Num, text: String::new(), line: start_line });
            continue;
        }
        if pos + 1 < n {
            let two = &src[pos..pos + 2];
            if matches!(two, b":=" | b"<>" | b"<=" | b">=" | b".." | b"+=" | b"-=" | b"*=" | b"/=") {
                out.push(PasTok { kind: PasKind::Op, text: String::from_utf8_lossy(two).into_owned(), line });
                pos += 2;
                continue;
            }
        }
        if b < 0x80 {
            out.push(PasTok { kind: PasKind::Op, text: (b as char).to_string(), line });
            pos += 1;
        } else {
            let ch = String::from_utf8_lossy(&src[pos..]).chars().next().unwrap_or(' ');
            pos += ch.len_utf8();
        }
    }
    out
}

fn pas_split_statements(tokens: &[PasTok]) -> Vec<&[PasTok]> {
    let (mut stmts, mut start, mut depth) = (Vec::new(), 0usize, 0i32);
    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" if depth > 0 => depth -= 1,
                ";" if depth == 0 => {
                    if start < i { stmts.push(&tokens[start..i]); }
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < tokens.len() { stmts.push(&tokens[start..]); }
    stmts
}

fn pas_is_op(tok: &PasTok, op: &str) -> bool { tok.kind == PasKind::Op && tok.text == op }

fn pas_is_receiver_group(inner: &[PasTok]) -> bool {
    if inner.is_empty() { return false; }
    let mut i = 0usize;
    while i < inner.len() {
        let tok = &inner[i];
        if tok.kind == PasKind::Ident || pas_is_op(tok, ".") {
            i += 1;
        } else if pas_is_op(tok, "(") || pas_is_op(tok, "[") {
            let (open, close) = if pas_is_op(tok, "(") { ("(", ")") } else { ("[", "]") };
            let mut depth = 0i32;
            while i < inner.len() {
                if pas_is_op(&inner[i], open) { depth += 1; }
                else if pas_is_op(&inner[i], close) { depth -= 1; if depth == 0 { break; } }
                i += 1;
            }
            if depth != 0 { return false; }
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn pas_target_path(toks: &[PasTok]) -> Option<String> {
    let (mut end, mut depth) = (toks.len(), 0i32);
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind == PasKind::Op {
            match tok.text.as_str() {
                "(" | "[" | "<" => depth += 1,
                ")" | "]" | ">" => depth -= 1,
                ":" if depth == 0 => { end = i; break; }
                _ => {}
            }
        }
    }
    let toks = &toks[..end];
    let mut at = toks.len();
    if toks.last().is_some_and(|t| pas_is_op(t, "]")) {
        let (mut d, mut open) = (0i32, None);
        for i in (0..toks.len()).rev() {
            if pas_is_op(&toks[i], "]") { d += 1; }
            else if pas_is_op(&toks[i], "[") { d -= 1; if d == 0 { open = Some(i); break; } }
        }
        at = open?;
        if at > 0 && (at == 1 || !pas_is_op(&toks[at - 2], ".")) && toks[at - 1].kind == PasKind::Ident && matches!(toks[at - 1].text.as_str(), "const" | "var") {
            return None;
        }
    }
    let mut start = at;
    while start > 0 {
        if pas_is_op(&toks[start - 1], ")") && start < toks.len() && pas_is_op(&toks[start], ".") {
            let (mut d, mut open, mut idx) = (0i32, None, start - 1);
            loop {
                if pas_is_op(&toks[idx], ")") { d += 1; }
                else if pas_is_op(&toks[idx], "(") { d -= 1; if d == 0 { open = Some(idx); break; } }
                if idx == 0 { break; }
                idx -= 1;
            }
            match open {
                Some(idx) => {
                    let is_call = idx > 0 && (toks[idx - 1].kind == PasKind::Ident || pas_is_op(&toks[idx - 1], ")") || pas_is_op(&toks[idx - 1], "]"));
                    if is_call || !pas_is_receiver_group(&toks[idx + 1..start - 1]) { break; }
                    start = idx;
                }
                None => break,
            }
            continue;
        }
        if pas_is_op(&toks[start - 1], "]") {
            let (mut d, mut idx) = (0i32, start - 1);
            loop {
                if pas_is_op(&toks[idx], "]") { d += 1; }
                else if pas_is_op(&toks[idx], "[") { d -= 1; if d == 0 { break; } }
                if idx == 0 { break; }
                idx -= 1;
            }
            start = idx;
            continue;
        }
        let tok = &toks[start - 1];
        let joins = pas_is_op(tok, ".");
        if tok.kind == PasKind::Ident && start != at && !pas_is_op(&toks[start], "[") && !pas_is_op(&toks[start], ".") {
            break;
        }
        if tok.kind != PasKind::Ident && !joins { break; }
        start -= 1;
    }
    let (mut path, mut idx) = (String::new(), start);
    while idx < at {
        let tok = &toks[idx];
        if pas_is_op(tok, "[") {
            let mut d = 0i32;
            while idx < at {
                if pas_is_op(&toks[idx], "[") { d += 1; }
                else if pas_is_op(&toks[idx], "]") { d -= 1; if d == 0 { idx += 1; break; } }
                idx += 1;
            }
            continue;
        }
        idx += 1;
        if tok.kind == PasKind::Ident {
            path.push_str(if tok.text == "this" { "self" } else { &tok.text });
        } else if !pas_is_op(tok, "(") && !pas_is_op(tok, ")") {
            path.push('.');
        }
    }
    (!path.is_empty()).then_some(path)
}

fn pas_unpack_targets(toks: &[PasTok]) -> Option<Vec<String>> {
    let mut inner = toks;
    while inner.first().is_some_and(|t| t.kind == PasKind::Ident && matches!(t.text.as_str(), "const" | "var")) {
        inner = &inner[1..];
    }
    if !inner.iter().any(|t| pas_is_op(t, ",")) { return None; }
    let (mut targets, mut depth, mut start) = (Vec::new(), 0i32, 0usize);
    let unpack_one = |part: &[PasTok]| -> Vec<String> {
        let (mut d, mut cut) = (0i32, part.len());
        for (i, t) in part.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_str() {
                    "(" | "[" => d += 1,
                    ")" | "]" => d -= 1,
                    "=" if d == 0 => { cut = i; break; }
                    _ => {}
                }
            }
        }
        let lhs = &part[..cut];
        let (mut colon, mut cd) = (None, 0i32);
        for (i, t) in lhs.iter().enumerate() {
            if t.kind == PasKind::Op {
                match t.text.as_str() {
                    "(" | "[" => cd += 1,
                    ")" | "]" => cd -= 1,
                    ":" if cd == 0 => colon = Some(i),
                    _ => {}
                }
            }
        }
        let slice = colon.map_or(lhs, |at| &lhs[at + 1..]);
        pas_target_path(slice).filter(|b| !matches!(b.as_str(), "true" | "false" | "null")).into_iter().collect()
    };
    for (i, t) in inner.iter().enumerate() {
        if t.kind == PasKind::Op {
            match t.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "," if depth == 0 => { targets.extend(unpack_one(&inner[start..i])); start = i + 1; }
                _ => {}
            }
        }
    }
    targets.extend(unpack_one(&inner[start..]));
    Some(targets)
}

fn pas_top_level_assign(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op { continue; }
        match tok.text.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "=" if depth == 0 && i > 0 && pas_is_op(&toks[i - 1], "..") => continue,
            "=" | ":=" | "+=" | "-=" | "*=" | "/=" if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn pas_build_value_json(toks: &[PasTok], safe_idx: usize) -> String {
    let (mut items, mut seen_names) = (Vec::new(), std::collections::HashSet::new());
    let (mut zeros, mut calls, mut i) = (1usize, 0usize, 0usize);
    let mut push_name = |items: &mut Vec<String>, nm: &str| {
        if !nm.is_empty() && seen_names.insert(nm.to_string()) {
            let mut s = String::from("[\"n\",");
            push_string(&mut s, nm);
            s.push(']');
            items.push(s);
        }
    };
    while i < toks.len() {
        match toks[i].kind {
            PasKind::Num | PasKind::Str => { zeros += 1; i += 1; }
            PasKind::Op => { if toks[i].text == "(" { calls += 1; } i += 1; }
            PasKind::Ident => {
                let (mut segs, mut j) = (vec![toks[i].text.as_str()], i + 1);
                while j + 1 < toks.len() && pas_is_op(&toks[j], ".") && toks[j + 1].kind == PasKind::Ident {
                    segs.push(toks[j + 1].text.as_str());
                    j += 2;
                }
                for &seg in &segs {
                    push_name(&mut items, seg);
                    if seg == "this" { push_name(&mut items, "self"); }
                }
                if segs.len() >= 2 {
                    push_name(&mut items, &segs.join("."));
                    if segs[0] == "this" {
                        let mut self_segs = vec!["self"];
                        self_segs.extend_from_slice(&segs[1..]);
                        push_name(&mut items, &self_segs.join("."));
                    }
                }
                i = j;
            }
        }
    }
    let mut out = String::from("[\"m\",[");
    for zi in 0..zeros.min(512) {
        if zi > 0 { out.push(','); }
        out.push('0');
    }
    let call_atom = format!(",[\"c\",{safe_idx},0,[]]");
    for _ in 0..calls.min(128) { out.push_str(&call_atom); }
    for it in &items { out.push(','); out.push_str(it); }
    out.push_str("]]");
    out
}

impl<'a> Walker<'a> {
    /// Fix 1: Read Pascal semicolon-delimited control statements (`if`, `else`,
    /// `while`, `with`, `for`) whose header and body form one statement in the lexer.
    pub(super) fn augment_pascal_lane3_control(&mut self) {
        if self.facts.symbols.is_empty() { return; }
        let tokens = pas_lex_tokens(self.orig_src);
        if tokens.is_empty() { return; }
        let is_safe = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with('.') && !p.contains("().")
            && !matches!(p, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"if"|"elif"|"else"|"for"|"while"|"try"|"except"|"finally"|"with"|"do"|"case"|"not"|"and"|"or");
        let safe_call_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.iter().position(|c| is_safe(&c.path) && c.line != sym.line && c.path != sym.name)
                .or_else(|| sym.calls.iter().position(|c| is_safe(&c.path)))
                .unwrap_or_else(|| { sym.calls.push(Call { path: "pas_eval".to_string(), line: 0 }); sym.calls.len() - 1 })
        }).collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for stmt in pas_split_statements(&tokens) {
            if stmt.is_empty() || (stmt[0].kind == PasKind::Ident && matches!(stmt[0].text.as_str(), "procedure" | "function" | "constructor" | "destructor" | "uses")) {
                continue;
            }
            let mut start = 0usize;
            while start < stmt.len() && stmt[start].kind == PasKind::Ident && matches!(stmt[start].text.as_str(), "begin" | "try" | "repeat" | "end" | "until") {
                start += 1;
            }
            let s = &stmt[start..];
            if s.is_empty() || !(s[0].kind == PasKind::Ident && matches!(s[0].text.as_str(), "if" | "else" | "while" | "with" | "for")) {
                continue;
            }
            let ln32 = s[0].line;
            let mut target_syms: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !target_syms.contains(&si) { target_syms.push(si); }
            }
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !target_syms.contains(&last_si) { target_syms.push(last_si); }
            }
            if let Some(eq) = pas_top_level_assign(s) {
                let names = pas_unpack_targets(&s[..eq]).unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
                if names.is_empty() {
                    for &tsi in &target_syms {
                        extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json(&s[eq + 1..], safe_call_idx[tsi])));
                    }
                } else {
                    for &tsi in &target_syms {
                        let val_json = pas_build_value_json(s, safe_call_idx[tsi]);
                        let mut ev = format!("[\"a\",{ln32},[");
                        for (ni, nm) in names.iter().enumerate() { if ni > 0 { ev.push(','); } push_string(&mut ev, nm); }
                        ev.push_str("],"); ev.push_str(&val_json); ev.push_str(",0]");
                        extra_events[tsi].push(ev);
                    }
                }
            } else {
                for &tsi in &target_syms {
                    extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json(s, safe_call_idx[tsi])));
                }
            }
        }
        for (si, evs) in extra_events.into_iter().enumerate() {
            let sym = &mut self.facts.symbols[si];
            for ev in evs { if !sym.events.is_empty() { sym.events.push(','); } sym.events.push_str(&ev); }
        }
    }

    /// Fix 2: Read calls, single-line string escapes, and `^=`/`self` receiver chains
    /// inside Pascal semicolon-delimited control statements (`if`/`else`/`while`/`with`/`for`).
    pub(super) fn augment_pascal_lane3_control_v2(&mut self) {
        if self.facts.symbols.is_empty() { return; }
        let tokens = pas_lex_tokens_v2(self.orig_src);
        if tokens.is_empty() { return; }
        let is_safe = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with('.') && !p.contains("().")
            && !matches!(p, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"if"|"elif"|"else"|"for"|"while"|"try"|"except"|"finally"|"with"|"do"|"case"|"not"|"and"|"or");
        let safe_call_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.iter().position(|c| is_safe(&c.path) && c.line != sym.line && c.path != sym.name)
                .or_else(|| sym.calls.iter().position(|c| is_safe(&c.path)))
                .unwrap_or_else(|| { sym.calls.push(Call { path: "pas_eval".to_string(), line: 0 }); sym.calls.len() - 1 })
        }).collect();
        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); self.facts.symbols.len()];

        for stmt in pas_split_statements(&tokens) {
            if stmt.is_empty() || pas_is_def_or_uses(stmt) { continue; }
            let mut start = 0usize;
            while start < stmt.len() && stmt[start].kind == PasKind::Ident && matches!(stmt[start].text.as_str(), "begin" | "try" | "repeat" | "end" | "until") {
                start += 1;
            }
            let s = &stmt[start..];
            if s.is_empty() || !(s[0].kind == PasKind::Ident && matches!(s[0].text.as_str(), "if" | "else" | "while" | "with" | "for")) {
                continue;
            }
            pas_emit_stmt_events(s, &sym_spans, &safe_call_idx, &mut extra_events);
        }
        for (si, evs) in extra_events.into_iter().enumerate() {
            let sym = &mut self.facts.symbols[si];
            for ev in evs { if !sym.events.is_empty() { sym.events.push(','); } sym.events.push_str(&ev); }
        }
    }
}

const PAS_OPS3: [&[u8]; 10] = [b"===", b"!==", b"...", b"**=", b"//=", b">>=", b"<<=", b"&&=", b"||=", b"??="];
const PAS_OPS2: [&[u8]; 28] = [
    b"==", b"!=", b"<=", b">=", b"=>", b"->", b"::", b":=", b"+=", b"-=", b"*=", b"/=", b"%=", b".=", b"|=", b"&=",
    b"^=", b"?.", b"&&", b"||", b"<<", b">>", b"**", b"//", b"=~", b"<-", b"++", b"--",
];

fn pas_lex_tokens_v2(src: &[u8]) -> Vec<PasTok> {
    let (mut out, n, mut pos, mut line) = (Vec::new(), src.len(), 0usize, 1u32);
    if src.starts_with(&[0xEF, 0xBB, 0xBF]) { pos = 3; }
    if src[pos..].starts_with(b"#!") {
        while pos < n && src[pos] != b'\n' { pos += 1; }
    }
    while pos < n {
        let b = src[pos];
        if b == b'\n' { line += 1; pos += 1; continue; }
        if matches!(b, b' ' | b'\t' | b'\r' | 0x0c) { pos += 1; continue; }
        if b == b'\\' && pos + 1 < n && matches!(src[pos + 1], b'\n' | b'\r') {
            pos += 1;
            if pos < n && src[pos] == b'\r' { pos += 1; }
            if pos < n && src[pos] == b'\n' { line += 1; pos += 1; }
            continue;
        }
        if b == b'{' {
            pos += 1;
            while pos < n && src[pos] != b'}' { if src[pos] == b'\n' { line += 1; } pos += 1; }
            if pos < n { pos += 1; }
            continue;
        }
        if b == b'(' && pos + 1 < n && src[pos + 1] == b'*' {
            pos += 2;
            while pos < n {
                if pos + 1 < n && src[pos] == b'*' && src[pos + 1] == b')' { pos += 2; break; }
                if src[pos] == b'\n' { line += 1; }
                pos += 1;
            }
            continue;
        }
        if b == b'/' && pos + 1 < n && src[pos + 1] == b'/' {
            while pos < n && src[pos] != b'\n' { pos += 1; }
            continue;
        }
        if b == b'\'' {
            let start_line = line;
            pos += 1;
            while pos < n {
                if src[pos] == b'\\' {
                    pos += 1;
                    if pos < n { if src[pos] == b'\n' { line += 1; } pos += 1; }
                    continue;
                }
                if src[pos] == b'\n' { break; }
                if src[pos] == b'\'' { pos += 1; break; }
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Str, text: String::new(), line: start_line });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = pos;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || src[pos] >= 0x80) { pos += 1; }
            let text = String::from_utf8_lossy(&src[start..pos]).to_ascii_lowercase();
            out.push(PasTok { kind: PasKind::Ident, text, line });
            continue;
        }
        if b.is_ascii_digit() {
            let start_line = line;
            pos += 1;
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == b'_' || (src[pos] == b'.' && pos + 1 < n && src[pos + 1].is_ascii_digit())) {
                pos += 1;
            }
            out.push(PasTok { kind: PasKind::Num, text: String::new(), line: start_line });
            continue;
        }
        let rest = &src[pos..];
        let width = if PAS_OPS3.iter().any(|op| rest.starts_with(op)) { 3 }
            else if PAS_OPS2.iter().any(|op| rest.starts_with(op)) { 2 }
            else { 1 };
        out.push(PasTok { kind: PasKind::Op, text: String::from_utf8_lossy(&src[pos..pos + width]).into_owned(), line });
        pos += width;
    }
    out
}

fn pas_is_def_or_uses(stmt: &[PasTok]) -> bool {
    let is_mod = |w: &str| matches!(
        w, "export"|"default"|"public"|"private"|"protected"|"internal"|"static"|"final"|"abstract"|"async"|"pub"|"virtual"|"override"|"inline"|"extern"|"sealed"|"open"|"data"|"partial"|"local"|"declare"|"readonly"|"unsafe"|"pure"|"external"|"view"|"payable"|"friend"|"rec"|"impure"|"elemental"|"recursive"|"shared"|"module"|"class"
    );
    let mut idx = 0usize;
    while idx < stmt.len() && stmt[idx].kind == PasKind::Ident && is_mod(&stmt[idx].text) {
        idx += 1;
        if idx < stmt.len() && pas_is_op(&stmt[idx], "(") {
            let mut d = 0i32;
            while idx < stmt.len() {
                if pas_is_op(&stmt[idx], "(") { d += 1; }
                else if pas_is_op(&stmt[idx], ")") { d -= 1; if d == 0 { idx += 1; break; } }
                idx += 1;
            }
        }
    }
    idx < stmt.len() && stmt[idx].kind == PasKind::Ident && matches!(stmt[idx].text.as_str(), "procedure" | "function" | "constructor" | "destructor" | "uses")
}

fn pas_top_level_assign_v2(toks: &[PasTok]) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    for (i, tok) in toks.iter().enumerate() {
        if tok.kind != PasKind::Op { continue; }
        match tok.text.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "?" if depth == 0 && found.is_none() && !toks.get(i + 1).is_some_and(|t| pas_is_op(t, ":")) => return None,
            ".=" if depth == 0 && i > 0 && pas_is_op(&toks[i - 1], ".") => continue,
            "=" if depth == 0 && i > 0 && toks[i - 1].kind == PasKind::Op && toks[i - 1].text.ends_with('.') => continue,
            "=" | ":=" | "+=" | "-=" | ".=" | "|=" | "||=" | "&&=" | "??=" | "<-" | "*=" | "/=" | "%=" | "&=" | "^=" | "<<=" | ">>="
                if depth == 0 && found.is_none() => found = Some(i),
            _ => {}
        }
    }
    found
}

fn pas_build_value_json_v2(toks: &[PasTok], safe_idx: usize) -> String {
    let (mut items, mut seen_names) = (Vec::new(), std::collections::HashSet::new());
    let (mut zeros, mut calls, mut i) = (1usize, 0usize, 0usize);
    let mut push_name = |items: &mut Vec<String>, nm: &str| {
        if !nm.is_empty() && seen_names.insert(nm.to_string()) {
            let mut s = String::from("[\"n\",");
            push_string(&mut s, nm);
            s.push(']');
            items.push(s);
        }
    };
    while i < toks.len() {
        match toks[i].kind {
            PasKind::Num | PasKind::Str => { zeros += 1; i += 1; }
            PasKind::Op => { if matches!(toks[i].text.as_str(), "(" | "[") { calls += 1; } i += 1; }
            PasKind::Ident => {
                let (mut segs, mut j) = (vec![toks[i].text.as_str()], i + 1);
                while j + 1 < toks.len() && pas_is_op(&toks[j], ".") && toks[j + 1].kind == PasKind::Ident {
                    segs.push(toks[j + 1].text.as_str());
                    j += 2;
                }
                for &seg in &segs {
                    push_name(&mut items, seg);
                    if seg == "this" { push_name(&mut items, "self"); }
                }
                for a in 0..segs.len() {
                    for b in (a + 1)..segs.len() {
                        push_name(&mut items, &segs[a..=b].join("."));
                        if a == 0 && segs[0] == "this" {
                            let mut self_segs = vec!["self"];
                            self_segs.extend_from_slice(&segs[1..=b]);
                            push_name(&mut items, &self_segs.join("."));
                        }
                    }
                }
                i = j;
            }
        }
    }
    let mut out = String::from("[\"m\",[");
    for zi in 0..zeros.min(512) {
        if zi > 0 { out.push(','); }
        out.push('0');
    }
    let call_atom = format!(",[\"c\",{safe_idx},0,[0]]");
    for _ in 0..calls.min(256) { out.push_str(&call_atom); }
    for it in &items { out.push(','); out.push_str(it); }
    out.push_str("]]");
    out
}

fn pas_emit_stmt_events(
    s: &[PasTok],
    sym_spans: &[(u32, u32, usize)],
    safe_call_idx: &[usize],
    extra_events: &mut [Vec<String>],
) {
    let ln32 = s[0].line;
    let mut target_syms: Vec<usize> = vec![0];
    for &(st, en, si) in sym_spans {
        if st > ln32 { break; }
        if ln32 <= en && !target_syms.contains(&si) { target_syms.push(si); }
    }
    if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
        if !target_syms.contains(&last_si) { target_syms.push(last_si); }
    }
    if s[0].kind == PasKind::Ident && s[0].text == "return" {
        for &tsi in &target_syms {
            extra_events[tsi].push(format!("[\"r\",{ln32},{}]", pas_build_value_json_v2(&s[1..], safe_call_idx[tsi])));
        }
        return;
    }
    if let Some(eq) = pas_top_level_assign_v2(s) {
        let names = pas_unpack_targets(&s[..eq]).unwrap_or_else(|| pas_target_path(&s[..eq]).into_iter().collect());
        if names.is_empty() {
            for &tsi in &target_syms {
                extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json_v2(s, safe_call_idx[tsi])));
            }
        } else {
            for &tsi in &target_syms {
                let val_json = pas_build_value_json_v2(s, safe_call_idx[tsi]);
                let mut ev = format!("[\"a\",{ln32},[");
                for (ni, nm) in names.iter().enumerate() { if ni > 0 { ev.push(','); } push_string(&mut ev, nm); }
                ev.push_str("],"); ev.push_str(&val_json); ev.push_str(",0]");
                extra_events[tsi].push(ev);
            }
        }
    } else {
        for &tsi in &target_syms {
            extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json_v2(s, safe_call_idx[tsi])));
        }
    }
}
