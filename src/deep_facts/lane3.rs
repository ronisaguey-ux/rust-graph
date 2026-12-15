//! Lane 3 CST fact readers for Pascal and Swift fallback shapes.

use super::Walker;
use crate::facts::Call;
use crate::json::push_string;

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
        for &tsi in &target_syms {
            let val_json = pas_build_value_json_v2(s, safe_call_idx[tsi]);
            if !names.is_empty() {
                let mut ev = format!("[\"a\",{ln32},[");
                for (ni, nm) in names.iter().enumerate() { if ni > 0 { ev.push(','); } push_string(&mut ev, nm); }
                ev.push_str("],"); ev.push_str(&val_json); ev.push_str(",0]");
                extra_events[tsi].push(ev);
            }
            extra_events[tsi].push(format!("[\"x\",{ln32},{val_json},0]"));
        }
    } else {
        for &tsi in &target_syms {
            extra_events[tsi].push(format!("[\"x\",{ln32},{},0]", pas_build_value_json_v2(s, safe_call_idx[tsi])));
        }
    }
}
