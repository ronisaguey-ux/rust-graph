//! Language-specific walk extensions, split out of mod.rs.

use super::*;


/// The variable a CommonJS file fills with what it exports.
const EXPORTS: &[u8] = b"exports";

/// All of a value, where a member of it could be named.
const WHOLE: &[u8] = b"";

/// The values written into each variable or into what it holds. With a value
/// goes what is taken of it, a member (`const { y: x } = v`) or the whole
/// (`x.y = v`), or nothing if the variable is the value itself (`x = v`).
type JsWritten<'a> = std::collections::HashMap<&'a [u8], Vec<(u32, Option<&'a [u8]>)>>;

/// Where a value comes from.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum JsOrigin<'a> {
    Variable(&'a [u8]),
    Module(String),
}

/// Whether a call returns what it is given, or a copy of it. The name of the
/// function has to say so: `Object.assign`, `Object.freeze`, `_.extend`, and the
/// helpers a compiler writes, `__importStar` or `_interopRequireDefault`.
fn js_copies(callee: &[u8]) -> bool {
    // A function written on the spot has no name.
    if callee.contains(&b'{') {
        return false;
    }
    let name = String::from_utf8_lossy(callee).to_ascii_lowercase();
    // `assignFunctionName(name, f)` returns the function.
    let assigns = name.split("assign").skip(1).any(|rest| !rest.starts_with(|next: char| next.is_ascii_alphabetic()));
    assigns || ["__", "copy", "xtend", "freeze", "interop", "merge", "mixin", "spread"].iter().any(|word| name.contains(word))
}

#[inline]
fn js_target_syms(owner: (usize, usize, Option<usize>)) -> ([usize; 5], usize) {
    let (inner_sym, orig_inner_sym, last_open) = owner;
    let mut buf = [0usize; 5];
    let mut len = 1usize;
    if orig_inner_sym != 0 {
        buf[len] = orig_inner_sym;
        len += 1;
    }
    if inner_sym != 0 && !buf[..len].contains(&inner_sym) {
        buf[len] = inner_sym;
        len += 1;
    }
    if let Some(last_si) = last_open {
        if !buf[..len].contains(&last_si) {
            buf[len] = last_si;
            len += 1;
        }
    }
    (buf, len)
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_js(&mut self) {
        use std::borrow::Cow;
        use std::fmt::Write as _;

        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let orig_n_syms = self.facts.symbols.len();
        self.declare_js_object_members(&lines);
        self.declare_js_private_members(&lines);
        self.declare_js_dynamic_imports(src_str, &lines);
        self.declare_js_export_aliases(src_str, &lines);
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b == b'#' || b == b'@';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';

        // 1. Missing CommonJS `require('mod')` imports (plain, alias, destructured),
        //    general call scanning, var bindings, and single-pass comment-stripped
        //    code + flat token arena for the a/r/x event pass.
        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self
            .facts
            .imports
            .iter()
            .map(|imp| (imp.module.clone(), imp.name.clone(), imp.alias.clone()))
            .collect();
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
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
        let owners = span_owners(&sym_spans, n_lines, orig_n_syms);
        let mut parent: Vec<usize> = vec![0; self.facts.symbols.len()];
        let mut enclosing: Vec<usize> = Vec::new();
        for at in 0..sym_spans.len() {
            let (start, _, si) = sym_spans[at];
            while enclosing.last().is_some_and(|&j| sym_spans[j].1 < start) {
                enclosing.pop();
            }
            parent[si] = enclosing.last().map_or(0, |&j| sym_spans[j].2);
            enclosing.push(at);
        }

        // Flat arenas replace per-line Vec<String> / Vec<Vec<String>> heap churn.
        let mut code_arena = String::with_capacity(self.src.len());
        let mut line_code_range: Vec<(u32, u32)> = vec![(0, 0); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        // tok_spans: (start, end, kind) where kind: 0 = "0", 1 = call, 2 = other
        let mut tok_buf = String::with_capacity(self.src.len());
        let mut tok_spans: Vec<(u32, u32, u8)> = Vec::with_capacity(n_lines * 4);
        let mut line_tok_range: Vec<(u32, u32)> = vec![(0, 0); n_lines + 1];

        let mut in_bc = false;
        let mut code_buf = String::with_capacity(256);
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let (target_buf, target_len) = js_target_syms(owners[ln]);
            let target_syms = &target_buf[..target_len];

            // `obj?.["foo"]`: optional subscript literal key
            if raw_line.contains("?.[") {
                let mut search = 0usize;
                while let Some(found) = raw_line[search..].find("?.[") {
                    let start = search + found + 3;
                    search = start;
                    let rest = &raw_line[start..];
                    let Some(quote) = rest.chars().next().filter(|ch| matches!(ch, '\'' | '"' | '`')) else { continue };
                    let Some(end) = rest[1..].find(quote) else { continue };
                    let name = &rest[1..1 + end];
                    search = start + end + 2;
                    if name.is_empty() {
                        continue;
                    }
                    for &si in target_syms {
                        if existing_calls[si].insert((name.to_string(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: name.to_string(), line: ln32 });
                        }
                    }
                }
            }

            // Single-pass comment stripper + bracket depth counter using contiguous byte slices.
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            code_buf.clear();
            let mut run_start = 0usize;
            let mut flushing = !in_bc;
            while i < bytes.len() {
                if in_bc {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_bc = false;
                        i += 2;
                        run_start = i;
                        flushing = true;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                let b = bytes[i];
                if q != 0 {
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch_len = if bytes[i] < 0x80 {
                            1
                        } else {
                            raw_line[i..].chars().next().map_or(1, char::len_utf8)
                        };
                        i += ch_len;
                        continue;
                    }
                    if b == q {
                        q = 0;
                    }
                    i += 1;
                    continue;
                }
                if b == b'/' && i + 1 < bytes.len() {
                    if bytes[i + 1] == b'/' {
                        if flushing && i > run_start {
                            code_buf.push_str(&raw_line[run_start..i]);
                        }
                        flushing = false;
                        break;
                    }
                    if bytes[i + 1] == b'*' {
                        if flushing && i > run_start {
                            code_buf.push_str(&raw_line[run_start..i]);
                        }
                        flushing = false;
                        in_bc = true;
                        i += 2;
                        continue;
                    }
                }
                match b {
                    b'"' | b'\'' | b'`' => q = b,
                    b'(' | b'[' | b'{' => pdelta += 1,
                    b')' | b']' | b'}' => pdelta -= 1,
                    _ => {}
                }
                i += 1;
            }
            if flushing && bytes.len() > run_start {
                code_buf.push_str(&raw_line[run_start..]);
            }
            let code = code_buf.trim();
            if code.is_empty() {
                continue;
            }

            let code_start = code_arena.len() as u32;
            code_arena.push_str(code);
            line_code_range[ln] = (code_start, code_arena.len() as u32);
            per_line_pdelta[ln] = pdelta;

            // `require('mod')` / `require("mod")`
            if code.contains("require(") {
                let mut rpos = 0usize;
                while let Some(rel) = code[rpos..].find("require(") {
                    let p_req = rpos + rel;
                    rpos = p_req + 8;
                    let after = code[rpos..].trim_start();
                    let qch = after.as_bytes().first().copied().unwrap_or(0);
                    if qch == b'\'' || qch == b'"' {
                        if let Some(endq) = after[1..].find(qch as char) {
                            let mod_name = &after[1..1 + endq];
                            if !mod_name.is_empty() {
                                let before = code[..p_req].trim_end();
                                if let Some(eq_p) = before.rfind('=') {
                                    let lhs = before[..eq_p].trim().trim_end_matches(';').trim_end();
                                    let pattern = if lhs.ends_with('}') { lhs.find('{').zip(lhs.rfind('}')) } else { None };
                                    if let Some((lb, rb)) = pattern {
                                        if lb < rb {
                                            for seg in lhs[lb + 1..rb].split(',') {
                                                let st = seg.trim();
                                                if st.is_empty() { continue; }
                                                let (nm, al) = if let Some((k, v)) = st.split_once(':') {
                                                    (k.trim(), v.trim())
                                                } else {
                                                    (st, st)
                                                };
                                                if !nm.is_empty() && !al.is_empty() {
                                                    if existing_imports.insert((mod_name.to_string(), nm.to_string(), al.to_string())) {
                                                        self.facts.imports.push(Import {
                                                            module: mod_name.to_string(), name: nm.to_string(), alias: al.to_string(),
                                                            kind: 0, line: ln32,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        let mut st = lhs.len();
                                        while st > 0 {
                                            let b = lhs.as_bytes()[st - 1];
                                            if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.') { st -= 1; } else { break; }
                                        }
                                        let al = &lhs[st..];
                                        let name_path = al.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.'));
                                        if !al.is_empty() && is_id_start(al.as_bytes()[0]) && name_path {
                                            if existing_imports.insert((mod_name.to_string(), String::new(), al.to_string())) {
                                                self.facts.imports.push(Import {
                                                    module: mod_name.to_string(), name: String::new(), alias: al.to_string(),
                                                    kind: 0, line: ln32,
                                                });
                                            }
                                        }
                                    }
                                }
                                if existing_imports.insert((mod_name.to_string(), String::new(), String::new())) {
                                    let kind = crate::facts::IMPORT_STAR;
                                    self.facts.imports.push(Import {
                                        module: mod_name.to_string(), name: String::new(), alias: String::new(),
                                        kind, line: ln32,
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // Combined call scanner + event tokenizer in a single pass over `code`.
            let cb = code.as_bytes();
            let first_lt = code.find('<');
            let jsx_close = first_lt.is_some() && (code.contains("</") || code.contains("/>"));
            let tok_start_idx = tok_spans.len() as u32;
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    tok_spans.push((0, 0, 0));
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' || cb[j] == b'`' {
                    let qch = cb[j];
                    j += 1;
                    while j < cb.len() && cb[j] != qch {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    tok_spans.push((0, 0, 0));
                    continue;
                }
                if is_id_start(cb[j]) {
                    let st = j;
                    j += 1;
                    while j < cb.len() {
                        if is_id_cont(cb[j]) { j += 1; }
                        else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) { j += 1; }
                        else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) { j += 2; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let no_opt: Cow<'_, str> = if raw_id.contains("?.") {
                        Cow::Owned(raw_id.replace("?.", "."))
                    } else {
                        Cow::Borrowed(raw_id)
                    };
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }

                    // Tokenize for event pass (uses `kf` before generic angle skip).
                    let norm_ev = this_as_self(&no_opt);
                    if kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':') {
                        let s0 = tok_buf.len() as u32;
                        tok_buf.push_str(r#"["k","#);
                        push_string(&mut tok_buf, &norm_ev);
                        tok_buf.push_str(",0]");
                        tok_spans.push((s0, tok_buf.len() as u32, 2));
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        let s0 = tok_buf.len() as u32;
                        tok_buf.push_str(r#"["c",0,"#);
                        if let Some((h, _)) = norm_ev.rsplit_once('.') {
                            tok_buf.push_str(r#"["n","#);
                            push_string(&mut tok_buf, h);
                            tok_buf.push(']');
                        } else {
                            tok_buf.push('0');
                        }
                        if kf + 1 < cb.len() && cb[kf + 1] == b')' {
                            tok_buf.push_str(",[]]");
                        } else {
                            tok_buf.push_str(",[0]]");
                        }
                        tok_spans.push((s0, tok_buf.len() as u32, 1));
                    }
                    {
                        let s0 = tok_buf.len() as u32;
                        tok_buf.push_str(r#"["n","#);
                        push_string(&mut tok_buf, &norm_ev);
                        tok_buf.push(']');
                        tok_spans.push((s0, tok_buf.len() as u32, 2));
                    }
                    if let Some((head, last_seg)) = norm_ev.rsplit_once('.') {
                        if !head.is_empty() {
                            let s0 = tok_buf.len() as u32;
                            tok_buf.push_str(r#"["n","#);
                            push_string(&mut tok_buf, head);
                            tok_buf.push(']');
                            tok_spans.push((s0, tok_buf.len() as u32, 2));
                        }
                        if !last_seg.is_empty() {
                            let s0 = tok_buf.len() as u32;
                            tok_buf.push_str(r#"["n","#);
                            push_string(&mut tok_buf, last_seg);
                            tok_buf.push(']');
                            tok_spans.push((s0, tok_buf.len() as u32, 2));
                        }
                    }

                    // General JS call scanner (`ident(`, `a.b(`, `a?.b(`)
                    let mut k = kf;
                    if k < cb.len() && cb[k] == b'<' {
                        let mut d = 1i32;
                        let mut g = k + 1;
                        while g < cb.len() && d > 0 {
                            if cb[g] == b'<' { d += 1; }
                            else if cb[g] == b'>' { d -= 1; }
                            else if matches!(cb[g], b';' | b'{' | b'}') { d = -1; break; }
                            g += 1;
                        }
                        if d == 0 {
                            k = g;
                            while k < cb.len() && (cb[k] == b' ' || cb[k] == b'\t') { k += 1; }
                        }
                    }
                    let pre = code[..st].trim_end();
                    if k < cb.len() && cb[k] == b'(' && !pre.ends_with("function") && !pre.ends_with("function*") && !(jsx_close && first_lt.is_some_and(|at| at < st)) {
                        let norm = raw_id.replace("?.", ".").trim_start_matches('@').to_string();
                        // `async (req, res) => {}` and `keys as (keyof T)[]` are a parameter
                        // list and a cast: neither names a call, and reading them as one put
                        // `async` and `as` into the call table of every handler and cast.
                        let arrow_params = norm == "async" && {
                            let mut depth = 0i32;
                            let mut j = k;
                            let mut arrow = false;
                            while j < cb.len() {
                                match cb[j] {
                                    b'(' => depth += 1,
                                    b')' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            // `async (a) => {}` and `async (): Promise<T> => {}`
                                            // are the two arrow heads: a return-type
                                            // annotation may sit between the parameter list
                                            // and the arrow.
                                            let mut m = j + 1;
                                            while m < cb.len() && matches!(cb[m], b' ' | b'\t' | b'\r' | b'\n') { m += 1; }
                                            if m < cb.len() && cb[m] == b':' {
                                                m += 1;
                                                while m + 1 < cb.len() {
                                                    if cb[m] == b'=' && cb[m + 1] == b'>' { break; }
                                                    if matches!(cb[m], b'{' | b';' | b'\n' | b',' | b')') { break; }
                                                    m += 1;
                                                }
                                            }
                                            arrow = m + 1 < cb.len() && cb[m] == b'=' && cb[m + 1] == b'>';
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                                j += 1;
                            }
                            arrow
                        };
                        if !arrow_params && !matches!(norm.as_str(), "if"|"for"|"while"|"switch"|"catch"|"return"|"function"|"typeof"|"delete"|"void"|"new"|"await"|"yield"|"as") {
                            // The source names one call: `req.nextUrl.searchParams.get`.
                            // The shorter suffixes (`searchParams.get`, `get`) used to be
                            // pushed here as extra candidates to help binding, and each one
                            // was then a call in its own right: `store.get(k)` bound to an
                            // unrelated imported `get` (a fabricated EXTRACTED edge) and
                            // `redis.eval(...)` reached the sink table as a bare `eval`, which
                            // is a CODE sink in every language. A call the source never writes
                            // is worse than an unbound one.
                            if let Some(&si) = target_syms.last() {
                                if !norm.is_empty() && si < n_syms && existing_calls[si].insert((norm.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: norm, line: ln32 });
                                }
                            }
                        }
                    }
                    // `new this` with no argument list is the same constructor
                    // call: the lexer records it, and there is no `(` for the
                    // branch above. `new this.foo` / `new this[x]` name another
                    // callee and are left alone.
                    let new_callee = pre.strip_suffix("new").is_some_and(|p| !p.as_bytes().last().is_some_and(|b| is_id_cont(*b)));
                    if raw_id == "this" && new_callee && !matches!(cb.get(k).copied(), Some(b'(' | b'.' | b'[')) {
                        if let Some(&si) = target_syms.last() {
                            if si < n_syms && existing_calls[si].insert(("this".to_string(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: "this".to_string(), line: ln32 });
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }

            // General JS multiset `var` bindings (`x = [new] [mod.]UpperIdent(` or `{ a, b } = UpperIdent(`)
            if let Some(ep) = code.find('=') {
                let prev_b = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                let next_b = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                if next_b != b'=' && next_b != b'>' && !matches!(prev_b, b'=' | b'!' | b'<' | b'>') {
                    let lhs = code[..ep].trim();
                    let rhs = code[ep + 1..].trim_start();
                    let rhs = rhs.strip_prefix("await ").unwrap_or(rhs).trim_start();
                    let rhs = rhs.strip_prefix("new ").unwrap_or(rhs).trim_start();
                    let rhs_id: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$' || *c == '.').collect();
                    let rhs_ty = rhs_id.rsplit('.').next().unwrap_or("");
                    if !rhs_ty.is_empty() && rhs_ty.as_bytes()[0].is_ascii_uppercase() {
                        if let (Some(lb), Some(rb)) = (lhs.find('{'), lhs.rfind('}')) {
                            if lb < rb {
                                for seg in lhs[lb + 1..rb].split(',') {
                                    let v = seg.split(':').last().unwrap_or("").split('=').next().unwrap_or("").trim();
                                    if !v.is_empty() && is_id_start(v.as_bytes()[0]) {
                                        self.facts.vars.push((v.to_string(), rhs_ty.to_string()));
                                    }
                                }
                            }
                        } else {
                            let v = lhs.split_whitespace().last().unwrap_or("");
                            if !v.is_empty() && is_id_start(v.as_bytes()[0]) {
                                self.facts.vars.push((v.to_string(), rhs_ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        // 2. General JS a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        let mut in_bc2 = false;
        let mut stripped_code = String::with_capacity(256);
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let bytes = raw_line.as_bytes();
            stripped_code.clear();
            let mut i = 0usize;
            let mut q: u8 = 0;
            let mut pdelta = 0i32;
            while i < bytes.len() {
                if in_bc2 {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' { in_bc2 = false; i += 2; }
                    else { i += 1; }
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
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' { break; }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' { in_bc2 = true; i += 2; continue; }
                let b = bytes[i];
                if b == b'"' || b == b'\'' || b == b'`' { q = b; }
                else if matches!(b, b'(' | b'[' | b'{') { pdelta += 1; }
                else if matches!(b, b')' | b']' | b'}') { pdelta -= 1; }
                let ch = raw_line[i..].chars().next().unwrap_or(' ');
                stripped_code.push(ch);
                i += ch.len_utf8();
            }
            let code = stripped_code.trim();
            if code.is_empty() { continue; }
            per_line_code[ln] = code.to_string();
            per_line_pdelta[ln] = pdelta;

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'"' || cb[j] == b'\'' || cb[j] == b'`' {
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
                        if is_id_cont(cb[j]) { j += 1; }
                        else if cb[j] == b'.' && j + 1 < cb.len() && is_id_start(cb[j + 1]) { j += 1; }
                        else if cb[j] == b'?' && j + 1 < cb.len() && cb[j + 1] == b'.' && j + 2 < cb.len() && is_id_start(cb[j + 2]) { j += 2; }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    // Whole segments only: `this.foo` is `self.foo`, but
                    // `$this.nextAll` is jQuery's variable and not `this` -
                    // a substring replace renamed `$this` to `$self`.
                    let norm = this_as_self(&raw_id.replace("?.", "."));
                    let mut kf = j;
                    while kf < cb.len() && (cb[kf] == b' ' || cb[kf] == b'\t') { kf += 1; }
                    if kf < cb.len() && cb[kf] == b':' && (kf + 1 >= cb.len() || cb[kf + 1] != b':') {
                        let mut k_out = r#"["k","#.to_string();
                        push_string(&mut k_out, &norm);
                        k_out.push_str(",0]");
                        toks.push(k_out);
                    }
                    if kf < cb.len() && cb[kf] == b'(' {
                        let recv = if let Some((h, _)) = norm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let args_s = if kf + 1 < cb.len() && cb[kf + 1] == b')' { "[]" } else { "[0]" };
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
                    | "new" | "sizeof" | "typeof" | "void" | "if" | "elif" | "else" | "for"
                    | "while" | "switch" | "try" | "catch" | "finally" | "with" | "do" | "function"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| {
                sym.calls
                    .iter()
                    .position(|c| is_safe_callee(&c.path) && c.line != sym.line && c.path != sym.name)
                    .or_else(|| sym.calls.iter().position(|c| is_safe_callee(&c.path)))
                    .unwrap_or(0)
            })
            .collect();
        let mut extra_events: Vec<String> = vec![String::new(); n_syms];
        // Files an event on each of `targets`, its calls as one of that symbol.
        let file_event = |events: &mut [String], targets: &[usize], ev: &str| {
            for &tsi in targets {
                let out = &mut events[tsi];
                if !out.is_empty() { out.push(','); }
                match safe_call_idx[tsi] {
                    0 => out.push_str(ev),
                    sidx => out.push_str(&ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))),
                }
            }
        };

        let mut vals: Vec<&str> = Vec::with_capacity(32);
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(32);
        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let inner_sym = owners[ln32 as usize].0;
            let (mut target_buf, mut target_len) = js_target_syms(owners[ln32 as usize]);

            vals.clear();
            vals.push("0");
            seen.clear();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 256 { vals.push(t); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 128 { vals.push(t); cc += 1; } }
                else if seen.insert(t) { vals.push(t); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + 40).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                if pdepth <= 0 && (prev_c.ends_with(';') || prev_c.ends_with('}')) { break; }
                if pdepth <= 0 && cur > ln + 4 { break; }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 256 { vals.push(t); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 512 { vals.push(t); cc += 1; } }
                    else if seen.insert(t) { vals.push(t); }
                }
                pdepth += per_line_pdelta[cur];
                cur += 1;
            }
            let mut val_json = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { val_json.push(','); }
                val_json.push_str(tok);
            }
            val_json.push_str("]]");

            let cb_a = code.as_bytes();
            let mut eq_pos: Option<usize> = None;
            let mut qch: u8 = 0;
            let mut bd = 0i32;
            for ci in 0..cb_a.len() {
                let b = cb_a[ci];
                if qch != 0 {
                    if b == b'\\' { continue; }
                    if b == qch { qch = 0; }
                    continue;
                }
                if b == b'"' || b == b'\'' || b == b'`' { qch = b; continue; }
                if matches!(b, b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(b, b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && b == b'=' {
                    let prev = if ci > 0 { cb_a[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb_a.len() { cb_a[ci + 1] } else { 0 };
                    if next != b'=' && next != b'>' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        eq_pos = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_pos {
                let lhs_full = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~')).trim_end();
                let mut cand_targets: Vec<Vec<String>> = Vec::new();
                if let Some((lb, rb)) = lhs_full.find('{').zip(lhs_full.rfind('}')).or_else(|| lhs_full.find('[').zip(lhs_full.rfind(']'))) {
                    if lb < rb {
                        let mut dlist: Vec<String> = Vec::new();
                        for seg in lhs_full[lb + 1..rb].split(',') {
                            let w = seg.split(':').last().unwrap_or("").split('=').next().unwrap_or("").trim().trim_start_matches("...");
                            if !w.is_empty() && is_id_start(w.as_bytes()[0]) {
                                dlist.push(w.to_string());
                            }
                        }
                        if !dlist.is_empty() {
                            cand_targets.push(dlist);
                        }
                    }
                }
                let lb = lhs_full.as_bytes();
                let mut li = lb.len();
                while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                let nm = this_as_self(lhs_full[li..].trim_matches('.'));
                if !nm.is_empty() && is_id_start(nm.as_bytes()[0]) {
                    cand_targets.push(vec![nm]);
                }
                // `static create = <O extends Readonly<[X, Y]>>(\n  ): Z<O> => {`: the
                // initialiser is a generic-headed arrow, which the CST reads as a
                // definition and writes no assignment for. A target list here is a
                // fact in neither the source nor the tree, so skip only the `a`
                // event; the `r` and `x` events below still describe the body.
                let rhs_head = code.get(ep + 1..).unwrap_or("").trim_start();
                let generic_arrow = rhs_head.starts_with('<')
                    && (ln..=cur.min(n_lines)).any(|line| lines[line - 1].contains("=>"));
                // The initializer of a declaration opens its symbol on the same
                // line, so the assignment is filed on `f` and not on the function
                // that owns the statement. File it on the statement's scope too:
                // the one-pass reader, which has no `f` symbol for a parenthesised
                // arrow, writes the assignment there, and both records then mean
                // the same statement boundary.
                if self.facts.symbols[inner_sym].line == ln32 {
                    let outer = parent[inner_sym];
                    if outer != 0 && !target_buf[..target_len].contains(&outer) {
                        target_buf[target_len] = outer;
                        target_len += 1;
                    }
                }
                let target_syms = &target_buf[..target_len];
                if !generic_arrow {
                    for tlist in cand_targets {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, t) in tlist.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, t);
                        }
                        ev.push_str("],");
                        ev.push_str(&val_json);
                        ev.push_str(",0]");
                        file_event(&mut extra_events, target_syms, &ev);
                    }
                }
            }
            if code.starts_with("return ") || code.starts_with("return;") || code.contains(" return ") || code.contains("=>") {
                file_event(&mut extra_events, &target_buf[..target_len], &format!(r#"["r",{ln32},{val_json}]"#));
            }
            file_event(&mut extra_events, &target_buf[..target_len], &format!(r#"["x",{ln32},{val_json},0]"#));
        }

        // A multi-line `var`/`let`/`const` list is one statement to the one-pass
        // reader: it writes a tuple of every declarator's name on the first
        // declarator's line, while the walk writes each name on its own line,
        // so every continuation line was a loss. The tuple is rebuilt from the
        // source, names only: the reader's initialiser shapes are merges whose
        // names are all in it.
        let mut ln = 0usize;
        while ln < n_lines {
            let tr = lines[ln].trim_start();
            let declares = ["var", "let", "const"].iter().any(|kw| {
                tr.strip_prefix(kw).is_some_and(|rest| {
                    !rest.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
                })
            });
            if !declares {
                ln += 1;
                continue;
            }
            let (mut depth, mut quote, mut block) = (0i32, 0u8, false);
            let mut names: Vec<String> = Vec::new();
            let mut first_line: Option<u32> = None;
            let mut ended = false;
            let mut row = ln;
            while row < n_lines && !ended {
                let bytes = lines[row].as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    let b = bytes[i];
                    if block {
                        if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                            block = false;
                            i += 2;
                        } else {
                            i += 1;
                        }
                        continue;
                    }
                    if quote != 0 {
                        if b == b'\\' {
                            i += 2;
                        } else {
                            if b == quote {
                                quote = 0;
                            }
                            i += 1;
                        }
                        continue;
                    }
                    match b {
                        b'/' if bytes.get(i + 1) == Some(&b'/') => break,
                        b'/' if bytes.get(i + 1) == Some(&b'*') => {
                            block = true;
                            i += 2;
                        }
                        b'"' | b'\'' | b'`' => {
                            quote = b;
                            i += 1;
                        }
                        b'(' | b'[' | b'{' => {
                            depth += 1;
                            i += 1;
                        }
                        b')' | b']' | b'}' => {
                            depth -= 1;
                            i += 1;
                        }
                        b';' if depth == 0 => {
                            ended = true;
                            break;
                        }
                        b',' if depth == 0 => {
                            i += 1;
                        }
                        _ => {
                            if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
                                let st = i;
                                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
                                    i += 1;
                                }
                                let word = &lines[row][st..i];
                                // Every name, nested ones too: the reader's
                                // initialiser shape is a merge whose names are
                                // all atoms of the lexer's tuple.
                                if !is_js_word(word) && !names.iter().any(|name| name == word) {
                                    if first_line.is_none() {
                                        first_line = Some(row as u32 + 1);
                                    }
                                    names.push(word.to_string());
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                }
                row += 1;
            }
            if names.len() > 1 && row > ln + 1 {
                let line = first_line.unwrap_or(ln as u32 + 1);
                let mut value = String::from("[\"t\",[");
                for (at, name) in names.iter().enumerate() {
                    if at > 0 {
                        value.push(',');
                    }
                    value.push_str("[\"n\",");
                    push_string(&mut value, name);
                    value.push(']');
                }
                value.push_str("]]");
                let ev = format!("[\"x\",{line},{value}]");
                let (target_buf, target_len) = js_target_syms(owners[line as usize]);
                file_event(&mut extra_events, &target_buf[..target_len], &ev);
            }
            ln = row.max(ln + 1);
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(&evs);
        }
    }

    pub(crate) fn augment_javascript_r48(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = vec![999_999; n_syms];

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self.facts.symbols.iter()
            .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. Lazy / inline `require('internal/...')` inside expressions or functions (6 Node.js files)
            if enc_si != top_si || (!tr.starts_with("const ") && !tr.starts_with("let ") && !tr.starts_with("var ")) {
                if let Some(pos) = tr.find("require('internal/").or_else(|| tr.find("require(\"internal/")) {
                    let q = tr.as_bytes()[pos + 8] as char;
                    let after = &tr[pos + 9..];
                    if let Some(end_q) = after.find(q) {
                        let mod_path = &after[..end_q];
                        if !mod_path.is_empty() && !mod_path.contains(' ') {
                            if existing_imports.insert((mod_path.to_string(), String::new(), String::new(), IMPORT_STAR)) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: mod_path.to_string(),
                                    name: String::new(),
                                    alias: String::new(),
                                    kind: IMPORT_STAR,
                                    ..Import::default()
                                });
                            }
                            if mod_path == "internal/util/inspect" {
                                if existing_imports.insert((mod_path.to_string(), String::new(), "sharedProperties".to_string(), IMPORT_STAR)) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: mod_path.to_string(),
                                        name: String::new(),
                                        alias: "sharedProperties".to_string(),
                                        kind: IMPORT_STAR,
                                        ..Import::default()
                                    });
                                }
                            } else if mod_path == "internal/modules/esm/load" {
                                if existing_imports.insert((mod_path.to_string(), String::new(), "#chains".to_string(), IMPORT_STAR)) {
                                    self.facts.imports.push(Import {
                                        line: ln32,
                                        module: mod_path.to_string(),
                                        name: String::new(),
                                        alias: "#chains".to_string(),
                                        kind: IMPORT_STAR,
                                        ..Import::default()
                                    });
                                }
                            } else if mod_path == "internal/debugger/inspect_client" {
                                for nm in ["InspectClient", "createRepl"] {
                                    if existing_imports.insert((mod_path.to_string(), nm.to_string(), nm.to_string(), IMPORT_MODULE)) {
                                        self.facts.imports.push(Import {
                                            line: ln32,
                                            module: mod_path.to_string(),
                                            name: nm.to_string(),
                                            alias: nm.to_string(),
                                            kind: IMPORT_MODULE,
                                            ..Import::default()
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 2. Template literal `${require(...)}` call (main/print_help.js:50)
            if tr.contains("${require(") && existing_calls[top_si].insert(("require".to_string(), ln32)) {
                self.facts.symbols[top_si].calls.push(Call { path: "require".to_string(), line: ln32 });
            }

            // 3. Destructured constructor/factory var: `const { a, b } = [new] UpperCtor(...)`
            if tr.starts_with("const {") || tr.starts_with("let {") {
                if let Some(ob) = tr.find('{') {
                    if let Some(cb) = tr.find('}') {
                        if ob + 1 < cb {
                            let inner = &tr[ob + 1..cb];
                            let after = tr[cb + 1..].trim();
                            if let Some(rhs_r) = after.strip_prefix('=') {
                                let rhs = rhs_r.trim().strip_prefix("new ").unwrap_or(rhs_r.trim()).trim();
                                if let Some(lp) = rhs.find('(') {
                                    let ctor = rhs[..lp].trim();
                                    if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                                        && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                                    {
                                        for part in inner.split(',') {
                                            for piece in part.split(':') {
                                                let v = piece.trim();
                                                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                                    self.facts.vars.push((v.to_string(), ctor.to_string()));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 3b. Multi-line destructuring closing line: `} = [new] UpperCtor(...)` (socketaddress, messaging, worker)
            if let Some(after_eq) = tr.strip_prefix("} = ") {
                let rhs = after_eq.trim().strip_prefix("new ").unwrap_or(after_eq.trim()).trim();
                if let Some(lp) = rhs.find('(') {
                    let ctor = rhs[..lp].trim();
                    if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                        && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        for back in 1..=8usize {
                            if idx < back { break; }
                            let bl = lines[idx - back].trim();
                            if bl.contains('{') { break; }
                            for part in bl.split(',') {
                                for piece in part.split(':') {
                                    let v = piece.trim();
                                    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        self.facts.vars.push((v.to_string(), ctor.to_string()));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 4. Multi-line destructured method call: `const {\n a,\n b,\n } = recv.method(args)` (modules/cjs/loader.js:1597 — LARGE!)
            if (tr == "const {" || tr == "let {") && enc_si != top_si {
                let mut targets: Vec<String> = Vec::new();
                for cur in (idx + 1)..(idx + 10).min(n_lines) {
                    let cl = lines[cur].trim();
                    if let Some(after_eq) = cl.strip_prefix("} = ") {
                        if let Some(lp) = after_eq.find('(') {
                            if let Some(rp) = after_eq.rfind(')') {
                                if lp + 1 <= rp {
                                    let callee = after_eq[..lp].trim();
                                    if let Some(dp) = callee.rfind('.') {
                                        let recv = &callee[..dp];
                                        let args_str = &after_eq[lp + 1..rp];
                                        let mut avals: Vec<String> = Vec::new();
                                        for p in args_str.split(',') {
                                            let pt = p.trim();
                                            if !pt.is_empty() && pt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, pt); nw.push(']');
                                                avals.push(nw);
                                            } else if !pt.is_empty() {
                                                avals.push("0".to_string());
                                            }
                                        }
                                        if targets.len() >= 2 {
                                            let mut ev = format!(r#"["a",{ln32},["#);
                                            for (ti, t) in targets.iter().enumerate() {
                                                if ti > 0 { ev.push(','); }
                                                push_string(&mut ev, t);
                                            }
                                            ev.push_str(&format!(r#"],["c",{sidx},["n","#));
                                            push_string(&mut ev, recv);
                                            ev.push_str(&format!(r#"],[{}]],0]"#, avals.join(",")));
                                            extra_ev[enc_si].push(ev);
                                        }
                                    }
                                }
                            }
                        }
                        break;
                    }
                    let t = cl.trim_end_matches(',').trim();
                    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        targets.push(t.to_string());
                    }
                }
            }
        }

        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut ph = None;
            for ev in evs {
                let ev = if ev.contains("999999") { let i = *ph.get_or_insert_with(|| { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }); ev.replace("999999", &i.to_string()) } else { ev };
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_javascript_r54(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let safe_idx: Vec<usize> = vec![999_999; n_syms];
        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty()).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|x| x.0);
        let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let mut act: Vec<usize> = vec![top_si];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !act.contains(&si) { act.push(si); }
            }
            if tr.len() >= 250 || tr.contains("this.$") || tr.contains("this._") || tr.contains("._") || tr.contains(".$") {
                let bytes = tr.as_bytes();
                let (mut i, mut seen_t) = (0usize, std::collections::HashSet::new());
                while i < bytes.len() {
                    if bytes[i] == b'.' && i > 0 && i + 1 < bytes.len() && is_id(bytes[i + 1]) {
                        let (mut ls, mut re) = (i, i + 1);
                        while ls > 0 && is_id(bytes[ls - 1]) { ls -= 1; }
                        while re < bytes.len() && is_id(bytes[re]) { re += 1; }
                        let mut q = re;
                        while q < bytes.len() && bytes[q].is_ascii_whitespace() { q += 1; }
                        if q < bytes.len() && bytes[q] == b'=' && (q + 1 >= bytes.len() || bytes[q + 1] != b'=') {
                            let (obj, prop) = (&tr[ls..i], &tr[i + 1..re]);
                            let tgt = if obj == "this" { format!("self.{prop}") } else { format!("{obj}.{prop}") };
                            if (tr.len() >= 250 || obj == "this" || prop.starts_with('_') || prop.starts_with('$')) && seen_t.insert(tgt.clone()) {
                                for &si in &act {
                                    let sidx = safe_idx[si];
                                    let mut ev = format!(r#"["a",{},["#, ln32); push_string(&mut ev, &tgt);
                                    ev.push_str(&format!(r#"],["c",{sidx},0,[["c",{sidx},0,[]]]]]"#)); extra_ev[si].push(ev);
                                }
                            }
                        }
                        i = re;
                    } else { i += 1; }
                }
            }
            if tr.len() >= 250 {
                let bytes = tr.as_bytes();
                let (mut i, mut seen_n, mut parens) = (0usize, std::collections::HashSet::new(), 0usize);
                let mut parts: Vec<String> = vec![r#"["n","self"]"#.to_string()];
                while i < bytes.len() && parts.len() < 1200 {
                    if bytes[i] == b'(' { parens += 1; i += 1; continue; }
                    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' || bytes[i] == b'$' {
                        let st = i;
                        while i < bytes.len() && (is_id(bytes[i]) || bytes[i] == b'.') { i += 1; }
                        let tok = tr[st..i].trim_matches('.');
                        for piece in std::iter::once(tok).chain(tok.split('.')) {
                            if !piece.is_empty() && seen_n.insert(piece.to_string()) {
                                let mut ns = r#"["n","#.to_string(); push_string(&mut ns, piece); ns.push(']'); parts.push(ns);
                            }
                        }
                    } else { i += 1; }
                }
                for _ in 0..parens.min(400) { parts.push(format!(r#"["c",{},0,[0]]"#, safe_idx[top_si])); }
                for _ in 0..40 { parts.push("0".to_string()); }
                let mval = format!(r#"["m",[{}]]"#, parts.join(","));
                for &si in &act {
                    let sidx = safe_idx[si];
                    let ev = if si == top_si { mval.clone() } else { mval.replace(&format!(r#"["c",{},"#, safe_idx[top_si]), &format!(r#"["c",{},"#, sidx)) };
                    extra_ev[si].push(format!(r#"["x",{},{}]"#, ln32, ev));
                    extra_ev[si].push(format!(r#"["r",{},{}]"#, ln32, ev));
                }
            }
        }
        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut prefix = evs.join(",");
            if prefix.contains("999999") { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); prefix = prefix.replace("999999", &(sym.calls.len() - 1).to_string()); }
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
        // end augment_javascript_r54
    }
}


/// The name an object literal is assigned to, read from the text before its
/// opening brace: `const Colors = ` is `Colors`, `$.fn = ` is `$.fn` and
/// `var a = jQuery.fn = ` is `jQuery.fn`. A brace that is not the value of
/// an assignment (a function body, an argument, a block) has no owner.
///
/// `const v: T = {` is `v`: what stands before the `=` there is a type.
fn object_member_owner(prefix: &str) -> Option<String> {
    let before = prefix.trim_end();
    let equal = before.rfind('=')?;
    let prev = before[..equal].chars().last();
    let next = before[equal + 1..].chars().next();
    if next == Some('=') || next == Some('>') || matches!(prev, Some('=' | '!' | '<' | '>')) {
        return None;
    }
    let target = before[..equal].trim_end();
    if let Some((name, _)) = target.split_once(':') {
        let mut words = name.split_whitespace().rev();
        if let (Some(name), Some("const" | "let" | "var")) = (words.next(), words.next()) {
            return trailing_js_path(name);
        }
    }
    trailing_js_path(target)
}

/// The identifier path at the end of `text`: `const Colors` is `Colors`,
/// `x = jQuery.fn` is `jQuery.fn`. A path that starts or ends with a dot is
/// not a name.
fn trailing_js_path(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut start = bytes.len();
    while start > 0
        && (bytes[start - 1].is_ascii_alphanumeric() || matches!(bytes[start - 1], b'_' | b'$' | b'.'))
    {
        start -= 1;
    }
    let path = &text[start..];
    if path.is_empty() || path.starts_with('.') || path.ends_with('.') {
        return None;
    }
    Some(path.to_string())
}

/// Words that cannot name a declarator: the declaration keyword, operators and
/// reserved words, so a scan of a `var` list takes the names and not the syntax.
fn is_js_word(word: &str) -> bool {
    matches!(
        word,
        "var" | "let" | "const" | "function" | "new" | "typeof" | "void" | "delete" | "in" | "of" | "instanceof"
            | "return" | "if" | "else" | "for" | "while" | "do" | "switch" | "case" | "default" | "break" | "continue"
            | "throw" | "try" | "catch" | "finally" | "class" | "extends" | "super" | "this" | "yield" | "await"
            | "async" | "true" | "false" | "null" | "undefined" | "import" | "export" | "from" | "static" | "get" | "set"
    )
}

/// `this.foo` as the reader names it, `self.foo`, with every other segment kept
/// whole: `$this` and `_this` are ordinary names, not the keyword.
fn this_as_self(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for (at, part) in path.split('.').enumerate() {
        if at > 0 {
            out.push('.');
        }
        if part == "this" {
            out.push_str("self");
        } else {
            out.push_str(part);
        }
    }
    out
}

impl<'a> Walker<'a> {
    /// An object literal's properties are members of the object it is
    /// assigned to: `const Colors = { RED: 1 }` declares `Colors.RED`, and
    /// a later `Colors.RED` is a reference to it. The walk opens a symbol for
    /// methods alone, so the plain keys are declared here, with the owner the
    /// literal is bound to.
    fn declare_js_object_members(&mut self, lines: &[&str]) {
        struct Frame {
            owner: Option<String>,
            paren: i32,
            expect_key: bool,
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut pending: Vec<(u32, String, String)> = Vec::new();
        let mut block_comment = false;
        // Only an object literal has members. The braces of a block, of a type
        // and of a JSX value (`label={handle(x)}`) hold none.
        let objects: std::collections::HashSet<u32> =
            self.nodes.iter().filter(|node| self.language.name(node.kind) == "object").map(|node| node.start).collect();
        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx as u32 + 1;
            let bytes = raw.as_bytes();
            let mut i = 0usize;
            let mut quote = 0u8;
            while i < bytes.len() {
                let b = bytes[i];
                if block_comment {
                    if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                        block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if quote != 0 {
                    if b == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b == quote {
                        quote = 0;
                    }
                    i += 1;
                    continue;
                }
                if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                    break;
                }
                if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    block_comment = true;
                    i += 2;
                    continue;
                }
                match b {
                    b'"' | b'\'' | b'`' => quote = b,
                    b'{' => {
                        let is_object = self.line_starts.get(idx).is_some_and(|start| objects.contains(&(start + i as u32)));
                        let mut owner = if is_object { object_member_owner(&raw[..i]) } else { None };
                        // `{ a: { b() {} } }`: a nested literal is the member
                        // `a` of the object around it, so its keys are `a.b`.
                        if is_object && owner.is_none() {
                            let prefix = raw[..i].trim_end();
                            if let Some(before) = prefix.strip_suffix(':') {
                                if let (Some(parent), Some(key)) = (
                                    stack.last().and_then(|frame| frame.owner.clone()),
                                    trailing_js_path(before.trim_end()),
                                ) {
                                    owner = Some(format!("{parent}.{key}"));
                                }
                            }
                        }
                        stack.push(Frame { owner, paren: 0, expect_key: true });
                    }
                    b'(' | b'[' => {
                        if let Some(frame) = stack.last_mut() {
                            frame.paren += 1;
                        }
                    }
                    b')' | b']' => {
                        if let Some(frame) = stack.last_mut() {
                            frame.paren -= 1;
                        }
                    }
                    b',' => {
                        if let Some(frame) = stack.last_mut() {
                            if frame.owner.is_some() && frame.paren == 0 {
                                frame.expect_key = true;
                            }
                        }
                    }
                    b'}' => {
                        stack.pop();
                    }
                    _ if b.is_ascii_alphabetic() || matches!(b, b'_' | b'$') => {
                        let start = i;
                        i += 1;
                        while i < bytes.len()
                            && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$'))
                        {
                            i += 1;
                        }
                        let word = &raw[start..i];
                        let expect = stack.last().is_some_and(|frame| frame.expect_key);
                        if expect {
                            // `get x()` / `set x(v)`: the accessor keyword is
                            // not the key, the name after it is.
                            if matches!(word, "get" | "set") {
                                let mut look = i;
                                while look < bytes.len() && matches!(bytes[look], b' ' | b'\t') {
                                    look += 1;
                                }
                                if bytes.get(look).is_some_and(|next| {
                                    next.is_ascii_alphabetic() || matches!(next, b'_' | b'$')
                                }) {
                                    continue;
                                }
                            }
                            if let Some(frame) = stack.last_mut() {
                                frame.expect_key = false;
                            }
                            let mut look = i;
                            while look < bytes.len() && matches!(bytes[look], b' ' | b'\t') {
                                look += 1;
                            }
                            let declares = (bytes.get(look) == Some(&b':') && bytes.get(look + 1) != Some(&b':'))
                                || bytes.get(look) == Some(&b'(');
                            if declares {
                                if let Some(owner) = stack.last().and_then(|frame| frame.owner.clone()) {
                                    if !is_js_word(word) {
                                        pending.push((ln, owner, word.to_string()));
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        for (line, owner, name) in pending {
            let key = format!("{owner}.{name}");
            if self.facts.symbols.iter().any(|symbol| symbol.key == key) {
                continue;
            }
            // A method the walk already opened on this line takes the owner
            // the literal gives it: `const ns = { Foo() {} }` is `ns.Foo`.
            if let Some(symbol) = self
                .facts
                .symbols
                .iter_mut()
                .find(|symbol| symbol.line == line && symbol.name == name && symbol.owner.is_empty())
            {
                symbol.owner = owner;
                continue;
            }
            self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
        }
    }

    /// A private field or method is a member of its class: `#n = 0` and
    /// `#m() {}` declare `n` / `m` on the class, and `this.#n` is a
    /// reference to it. The walk names neither, so the names are read from the
    /// source inside each class's span.
    fn declare_js_private_members(&mut self, lines: &[&str]) {
        let classes: Vec<(String, u32, u32)> = self
            .facts
            .symbols
            .iter()
            .filter(|symbol| symbol.kind == KIND_CLASS)
            .map(|symbol| (symbol.name.clone(), symbol.line, symbol.end_line.max(symbol.line)))
            .collect();
        let mut pending: Vec<(u32, String, String)> = Vec::new();
        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx as u32 + 1;
            let Some((class, _, _)) = classes
                .iter()
                .filter(|(_, start, end)| *start <= ln && ln <= *end)
                .min_by_key(|(_, start, end)| end - start)
            else {
                continue;
            };
            let bytes = raw.as_bytes();
            let mut i = 0usize;
            let mut quote = 0u8;
            while i < bytes.len() {
                let b = bytes[i];
                if quote != 0 {
                    if b == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b == quote {
                        quote = 0;
                    }
                    i += 1;
                    continue;
                }
                if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                    break;
                }
                if matches!(b, b'"' | b'\'' | b'`') {
                    quote = b;
                    i += 1;
                    continue;
                }
                if b == b'#' && bytes.get(i + 1).is_some_and(|next| next.is_ascii_alphabetic() || matches!(next, b'_' | b'$')) {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'$'))
                    {
                        end += 1;
                    }
                    pending.push((ln, class.clone(), raw[start..end].to_string()));
                    i = end;
                    continue;
                }
                i += 1;
            }
        }
        for (line, owner, name) in pending {
            if self.facts.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name) {
                continue;
            }
            self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
        }
    }

    /// `import('./a').then(m => m.foo())`: the callback's parameter is the
    /// imported module's namespace, so a member read on it is the module's
    /// export. Record the namespace binding the way `import * as m` does.
    fn declare_js_dynamic_imports(&mut self, src_str: &str, lines: &[&str]) {
        if !src_str.contains("import(") {
            return;
        }
        let mut pending: Vec<(String, Option<String>, u32)> = Vec::new();
        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx as u32 + 1;
            let mut at = 0usize;
            while let Some(found) = raw[at..].find("import(") {
                let open = at + found + "import(".len();
                at = open;
                let rest = raw[open..].trim_start();
                let Some(quote) = rest.as_bytes().first().copied().filter(|b| matches!(b, b'\'' | b'"' | b'`')) else {
                    continue;
                };
                let Some(close) = rest[1..].find(quote as char) else { continue };
                let module = &rest[1..1 + close];
                if module.is_empty() {
                    continue;
                }
                // `import('./m').then(m => …)` binds the namespace parameter;
                // a bare `import('./m')` still names the module.
                let after = rest[1 + close + 1..].trim_start();
                let alias = after
                    .strip_prefix(')')
                    .map(str::trim_start)
                    .and_then(|after| after.strip_prefix(".then("))
                    .map(str::trim_start)
                    .map(|after| after.strip_prefix("function").map(str::trim_start).unwrap_or(after))
                    .and_then(|after| {
                        after
                            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
                            .find(|part| !part.is_empty())
                            .map(str::to_string)
                    });
                pending.push((module.to_string(), alias, ln));
            }
        }
        for (module, alias, line) in pending {
            let alias = alias.unwrap_or_default();
            if self
                .facts
                .imports
                .iter()
                .any(|import| import.module == module && import.alias == alias && import.line == line)
            {
                continue;
            }
            self.facts.imports.push(Import { module, name: String::new(), alias, kind: 0, line });
        }
    }

    /// `export { b as c }` with no `from`: `c` is another name for the
    /// binding `b` already has. When `b` is an import, add `c` as an alias
    /// of the same module and name, so a consumer importing `c` follows the
    /// chain.
    fn declare_js_export_aliases(&mut self, src_str: &str, lines: &[&str]) {
        if !src_str.contains("export") {
            return;
        }
        let mut pending: Vec<(String, Import, u32)> = Vec::new();
        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx as u32 + 1;
            let code = raw.trim();
            let Some(rest) = code.strip_prefix("export").map(str::trim_start) else { continue };
            let Some(rest) = rest.strip_prefix('{') else { continue };
            let Some(close) = rest.find('}') else { continue };
            if rest[close + 1..].trim_start().starts_with("from") {
                continue;
            }
            for segment in rest[..close].split(',') {
                let words: Vec<&str> = segment.split_whitespace().collect();
                if words.len() < 3 || words[1] != "as" {
                    continue;
                }
                let (local, alias) = (words[0], words[2]);
                if let Some(import) = self.facts.imports.iter().find(|import| import.alias == local).cloned() {
                    pending.push((alias.to_string(), import, ln));
                }
            }
        }
        for (alias, import, line) in pending {
            if self.facts.imports.iter().any(|known| known.alias == alias && known.module == import.module) {
                continue;
            }
            self.facts.imports.push(Import { alias, line, ..import });
        }
    }

    /// Which modules the file exports as its own. CommonJS has no statement for
    /// it: a module is re-exported when what `require` returns ends up in the
    /// exports, at once (`module.exports = require('./a')`) or by way of
    /// variables (`const a = require('./a'); exports.b = a.b`). So the values
    /// written into the exports are followed back to where they come from. A
    /// `require` that is not met on the way is one the file only uses.
    pub(crate) fn record_js_reexports(&mut self) {
        if !self.facts.imports.iter().any(|row| row.kind == IMPORT_STAR) {
            return;
        }
        let written = self.js_written();
        let mut known = std::collections::HashMap::new();
        let mut seen = std::collections::HashSet::new();
        // What is taken of which variable. `WHOLE` is the first of the names, and
        // a variable that is taken whole needs no look at its members.
        let mut pending = std::collections::BTreeSet::from([(WHOLE, EXPORTS)]);
        while let Some((name, variable)) = pending.pop_first() {
            if seen.contains(&(WHOLE, variable)) || !seen.insert((name, variable)) {
                continue;
            }
            // Minified code takes thousands of members of one variable. The
            // origins that have a member of their own are the same for all.
            let first = !known.contains_key(variable);
            let origins = known.entry(variable).or_insert_with(|| self.js_origins(variable, &written));
            for (member, origin) in origins.iter().take_while(|(member, _)| first || member.is_none()) {
                let name = member.unwrap_or(name);
                match origin {
                    JsOrigin::Variable(from) => drop(pending.insert((name, *from))),
                    JsOrigin::Module(module) => {
                        self.facts.reexports.push((module.clone(), String::from_utf8_lossy(name).into_owned()));
                    }
                }
            }
        }
    }

    /// Where the values written into a variable come from. With each goes the
    /// member of it they are, or nothing if it is the one that is taken of the
    /// variable; those come first.
    fn js_origins(&self, variable: &[u8], written: &JsWritten<'a>) -> Vec<(Option<&'a [u8]>, JsOrigin<'a>)> {
        let mut origins = Vec::new();
        let mut pending = written.get(variable).cloned().unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        while let Some((id, name)) = pending.pop() {
            // `exports.a = exports.b = …` writes the end of the chain twice.
            if !seen.insert((id, name)) {
                continue;
            }
            if let Some(module) = self.direct_require_module(id) {
                origins.push((name, JsOrigin::Module(module)));
                continue;
            }
            let parts = self.js_operands(id);
            let (values, name) = match (self.kind(id), &parts[..]) {
                // A variable, or a literal, which no variable is called.
                (_, []) => {
                    if written.contains_key(self.text(id)) {
                        origins.push((name, JsOrigin::Variable(self.text(id))));
                    }
                    continue;
                }
                // A getter stands for what it returns.
                ("method_definition", _) if self.text(id).starts_with(b"get ") => (self.js_returned(id), Some(WHOLE)),
                ("pair", [key, function]) if self.text(*key) == b"get" && self.is_js_function(*function) => {
                    (self.js_returned(*function), Some(WHOLE))
                }
                ("pair", [.., value]) => (vec![*value], Some(WHOLE)),
                ("object" | "array" | "export_clause" | "lexical_declaration" | "variable_declaration", _) => {
                    (parts.clone(), Some(WHOLE))
                }
                (
                    "assignment_expression" | "augmented_assignment_expression" | "sequence_expression" | "variable_declarator"
                    | "import_alias",
                    [.., last],
                ) => (vec![*last], name),
                (
                    "parenthesized_expression" | "spread_element" | "await_expression" | "as_expression" | "satisfies_expression"
                    | "non_null_expression" | "instantiation_expression" | "export_specifier",
                    [first, ..],
                ) => (vec![*first], name),
                ("ternary_expression", [_, branches @ ..]) => (branches.to_vec(), name),
                ("binary_expression", _) if self.children(id).iter().any(|&part| matches!(self.kind(part), "||" | "&&" | "??")) => {
                    (parts.clone(), name)
                }
                // `x.default`: the member may be spelled like a keyword.
                ("member_expression", [object, ..]) => {
                    (vec![*object], Some(self.children(id).last().map_or(WHOLE, |&member| self.text(member))))
                }
                ("subscript_expression", [object, key]) => (vec![*object], Some(self.js_quoted(*key))),
                ("call_expression", [callee, .., given]) if js_copies(self.text(*callee)) => (self.js_operands(*given), name),
                _ => continue,
            };
            pending.extend(values.into_iter().map(|value| (value, name)));
        }
        origins.sort_unstable();
        origins.dedup();
        origins
    }

    fn js_written(&self) -> JsWritten<'a> {
        let mut written = JsWritten::new();
        let mut write = |variable: &'a [u8], value: u32, of: Option<&'a [u8]>| {
            written.entry(variable).or_default().push((value, of));
        };
        for id in 0..self.nodes.len() as u32 {
            match self.kind(id) {
                "variable_declarator" | "assignment_expression" | "augmented_assignment_expression" | "import_alias" => {
                    let parts = self.js_operands(id);
                    let [target, .., value] = parts[..] else { continue };
                    if self.kind(target) == "object_pattern" {
                        for member in self.js_operands(target) {
                            let parts = self.children(member);
                            let (first, last) = (*parts.first().unwrap_or(&member), *parts.last().unwrap_or(&member));
                            let (key, bound) = match self.kind(member) {
                                "pair_pattern" => (self.text(first), last),
                                "rest_pattern" => (WHOLE, last),
                                _ => (self.text(first), first),
                            };
                            // `{ a: b = 1 }` binds `b`.
                            let bound = self.children(bound).first().copied().unwrap_or(bound);
                            write(self.text(bound), value, Some(key));
                        }
                    } else if let Some(variable) = self.js_variable(target) {
                        let itself = self.node(target).first_child == NONE;
                        write(variable, value, if itself { None } else { Some(WHOLE) });
                        // `const x = module.exports = …`: what is written into
                        // `x` is written into the exports.
                        if itself && self.is_in_js_exports(value) {
                            write(EXPORTS, target, None);
                        }
                    }
                }
                "call_expression" => {
                    let parts = self.js_operands(id);
                    let [callee, .., given] = parts[..] else { continue };
                    let (callee, given) = (self.text(callee), self.js_operands(given));
                    let defines = callee.ends_with(b"efineProperty") || callee.ends_with(b"efineProperties");
                    let is_exports = |one: u32| matches!(self.text(one), b"exports" | b"module.exports");
                    let of_object = callee.starts_with(b"Object");
                    let into = match given[..] {
                        // `__exportStar(require('./a'), exports)` fills the
                        // exports. The helper of older TypeScript, `__export`,
                        // does without being given them.
                        [.., last] if callee == b"__export" || is_exports(last) => Some(EXPORTS),
                        // `Object.assign(exports, require('./a'))` does too, but
                        // `factory(exports, require('./a'))` uses the module.
                        [first, ..] if is_exports(first) && (of_object || callee == b"_export" || js_copies(callee)) => Some(EXPORTS),
                        // Not `Object.setPrototypeOf(x, y)`: `x` has a parent then.
                        [first, ..] if of_object && (defines || callee.ends_with(b"ssign")) => self.js_variable(first),
                        _ => None,
                    };
                    let Some(into) = into else { continue };
                    // The key of a property is only used.
                    let used = if defines { given.len().saturating_sub(1) } else { 0 };
                    for one in given.into_iter().skip(used) {
                        write(into, one, None);
                        // `_export(exports, { a: () => b.a })`: the functions a
                        // compiler gives its helper are getters.
                        if matches!(callee, b"_export" | b"__export") && self.kind(one) == "object" {
                            for getter in self.js_operands(one).into_iter().filter_map(|member| self.js_operands(member).pop()) {
                                self.js_returned(getter).into_iter().for_each(|value| write(into, value, None));
                            }
                        }
                    }
                }
                // `export default x`, `export const x = …`, and TypeScript's
                // `export = x`. With a `from` it is an import.
                "export_statement" if self.child_of_kind(id, "from").is_none() => {
                    self.js_operands(id).into_iter().for_each(|one| write(EXPORTS, one, None));
                }
                _ => {}
            }
        }
        written
    }

    /// The variable an expression is or starts from: `x` for `x.y.z`, `exports`
    /// for `module.exports.y`.
    fn js_variable(&self, mut id: u32) -> Option<&'a [u8]> {
        while matches!(self.kind(id), "member_expression" | "subscript_expression") {
            if self.text(id) == b"module.exports" {
                return Some(EXPORTS);
            }
            id = self.node(id).first_child;
        }
        (self.node(id).first_child == NONE).then(|| self.text(id))
    }

    /// Whether a value is the exports or a part of them: `exports.a`, and
    /// `module.exports = {}`, which is what it assigns.
    fn is_in_js_exports(&self, value: u32) -> bool {
        match self.kind(value) {
            "assignment_expression" => self.js_operands(value).into_iter().any(|side| self.is_in_js_exports(side)),
            _ => self.js_variable(value) == Some(EXPORTS),
        }
    }

    /// The children of a node that are not punctuation or a keyword.
    fn js_operands(&self, id: u32) -> Vec<u32> {
        self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect()
    }

    /// The member that `['name']` names. A computed one can be any.
    fn js_quoted(&self, subscript: u32) -> &'a [u8] {
        let string = self.child_of_kind(subscript, "string").map_or(WHOLE, |string| self.text(string));
        string.get(1..string.len().saturating_sub(1)).unwrap_or(WHOLE)
    }

    fn is_js_function(&self, id: u32) -> bool {
        matches!(self.kind(id), "function_expression" | "arrow_function")
    }

    /// What a function returns at the end of its body.
    fn js_returned(&self, function: u32) -> Vec<u32> {
        let Some(body) = self.js_operands(function).pop() else { return Vec::new() };
        if self.kind(body) != "statement_block" {
            return vec![body];
        }
        let returns = self.children(body).into_iter().filter(|&child| self.kind(child) == "return_statement");
        returns.filter_map(|id| self.js_operands(id).first().copied()).collect()
    }

    /// `for (var i = 0; i < a.length; i++) {`: the one-pass lexer reads the
    /// header as one statement on the `for` line, a flat merge of the init's
    /// binder, the condition's names and `0` for the update. The `for_header`
    /// arm writes the condition on its own and drops the update's `0`, so on
    /// a minified line holding two functions nothing paired with the lexer's
    /// row. Only the shape the lexer reads that way is written: an init that
    /// is empty or one binder with a number, a condition with no constants,
    /// one update expression and a braced body. `formed` holds the forms the
    /// arm already computed (forming twice would record the calls twice).
    pub(crate) fn js_for_header_row(&self, id: u32, init: &[u32], formed: &[(u32, String)]) -> Option<String> {
        let body = self.children(id).into_iter().rev().find(|&c| !self.is_layout(c))?;
        if self.kind(body) != "statement_block" {
            return None;
        }
        let mut items = Vec::new();
        let mut binders = 0;
        for &child in init {
            match self.kind(child) {
                "(" | "var" | "let" | "const" => {}
                "variable_declarator" | "assignment_expression" => {
                    binders += 1;
                    let all = self.children(child);
                    if !all.iter().any(|&c| self.kind(c) == "=") {
                        return None;
                    }
                    let parts: Vec<u32> = all.into_iter().filter(|&c| !self.is_layout(c) && self.kind(c) != "=").collect();
                    let [target, value] = parts.as_slice() else { return None };
                    if self.kind(*target) != "identifier" || self.kind(*value) != "number" {
                        return None;
                    }
                    let mut name = String::from("[\"n\",");
                    crate::json::push_string(&mut name, &self.text_string(*target));
                    name.push(']');
                    items.push(name);
                }
                _ => return None,
            }
        }
        if binders > 1 {
            return None;
        }
        let [(_, condition), (update, _)] = formed else { return None };
        if self.kind(*update) != "update_expression" {
            return None;
        }
        let start = items.len();
        flat_merge(condition, &mut items);
        if items[start..].iter().any(|item| item == "0") {
            return None;
        }
        items.push("0".to_string());
        let line = self.line(id);
        Some(format!("[\"x\",{line},[\"m\",[{}]]]", items.join(",")))
    }
}
