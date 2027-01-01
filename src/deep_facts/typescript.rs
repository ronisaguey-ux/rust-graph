//! Language-specific walk extensions, split out of mod.rs.

use super::*;


#[inline]
fn bytes_contain(haystack: &[u8], needle: &[u8]) -> bool {
    let Some(&first) = needle.first() else { return true; };
    let n = needle.len();
    if haystack.len() < n { return false; }
    let mut i = 0;
    let limit = haystack.len() - n;
    while i <= limit {
        let Some(off) = haystack[i..=limit].iter().position(|&b| b == first) else { return false; };
        let at = i + off;
        if &haystack[at..at + n] == needle { return true; }
        i = at + 1;
    }
    false
}

/// Fast byte pre-check for `callee.method!(` so `if (!(x))` does not trigger
/// the slow line-scan path.
#[inline]
fn has_non_null_call(haystack: &[u8]) -> bool {
    let mut i = 1;
    while i + 1 < haystack.len() {
        let Some(off) = haystack[i..haystack.len() - 1].iter().position(|&b| b == b'!') else { return false; };
        let at = i + off;
        if haystack[at + 1] == b'(' {
            let prev = haystack[at - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' {
                return true;
            }
        }
        i = at + 1;
    }
    false
}

/// Append a comma-separated list of argument value forms directly into `out`.
fn push_arg_vals(out: &mut String, args_str: &str, normalize_this: bool) {
    let mut first = true;
    for part in args_str.split(',') {
        let p = part.trim();
        if p.is_empty() { continue; }
        if !first { out.push(','); }
        first = false;
        let b0 = p.as_bytes()[0];
        if b0.is_ascii_alphabetic() || b0 == b'_' {
            out.push_str(r#"["n","#);
            if normalize_this {
                if let Some(rest) = p.strip_prefix("this.") {
                    out.push('"');
                    out.push_str("self.");
                    for ch in rest.chars() {
                        match ch {
                            '"' => out.push_str(r#"\""#),
                            '\\' => out.push_str(r#"\\"#),
                            '\n' => out.push_str(r#"\n"#),
                            '\r' => out.push_str(r#"\r"#),
                            '\t' => out.push_str(r#"\t"#),
                            c if (c as u32) < 0x20 => {
                                let _ = std::fmt::Write::write_fmt(out, format_args!("\\u{:04x}", c as u32));
                            }
                            c => out.push(c),
                        }
                    }
                    out.push('"');
                } else {
                    push_string(out, p);
                }
            } else {
                push_string(out, p);
            }
            out.push(']');
        } else {
            out.push('0');
        }
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_typescript_r45(&mut self) {
        if self.src.is_empty() || self.facts.symbols.is_empty() { return; }
        let has_anon_impl = bytes_contain(self.src, b"= class implements ");
        let has_new_anon_ext = bytes_contain(self.src, b"new (class extends ");
        let has_typeof_arrow = bytes_contain(self.src, b": typeof ");
        let has_non_null = has_non_null_call(self.src);
        if !has_anon_impl && !has_new_anon_ext && !has_typeof_arrow && !has_non_null {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let sym_spans: Vec<(u32, u32, usize)> = if has_new_anon_ext || has_non_null {
            let mut spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
                .filter(|(_, s)| !s.name.is_empty())
                .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
                .collect();
            spans.sort_unstable_by_key(|&(st, _, _)| st);
            spans
        } else {
            Vec::new()
        };

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_syms: std::collections::HashSet<(String, u32)> =
            if has_anon_impl || has_typeof_arrow {
                self.facts.symbols.iter().map(|s| (s.name.clone(), s.line)).collect()
            } else {
                std::collections::HashSet::new()
            };
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> =
            if has_new_anon_ext {
                self.facts.symbols.iter()
                    .map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
                    .collect()
            } else {
                Vec::new()
            };
        let mut extra_ev: Vec<Vec<String>> = if has_anon_impl || has_non_null {
            vec![Vec::new(); n_syms]
        } else {
            Vec::new()
        };
        let mut new_syms: Vec<Symbol> = Vec::new();

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }

            // 1. Anonymous class expression with implements: `... = class implements Foo {`
            if has_anon_impl && tr.contains("= class implements ") && existing_syms.insert(("implements".to_string(), ln32)) {
                new_syms.push(Symbol {
                    key: format!("TS:implements:{ln32}"),
                    name: "implements".to_string(),
                    kind: 2,
                    owner: String::new(),
                    line: ln32,
                    end_line: ln32,
                    bases: Vec::new(),
                    params: Vec::new(),
                    calls: Vec::new(),
                    events: String::new(),
                    visibility: 0,
                    annotations: Vec::new(),
                });
                // Emit top-level assign events for immediate class field initializers inside this anonymous class
                for cur in (idx + 1)..(idx + 15).min(n_lines) {
                    let cl = lines[cur].trim();
                    if cl.starts_with("constructor") || cl == "}" { break; }
                    let mut rest = cl;
                    for kw in ["private ", "public ", "protected ", "static ", "readonly "] {
                        if let Some(r) = rest.strip_prefix(kw) { rest = r.trim_start(); }
                    }
                    if let Some((lhs_part, _rhs_part)) = rest.split_once(" = ") {
                        let trimmed_lhs = lhs_part.trim();
                        let field_len = trimmed_lhs.bytes()
                            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                            .count();
                        let field = &trimmed_lhs[..field_len];
                        if !field.is_empty() && field.as_bytes()[0].is_ascii_alphabetic() {
                            let cur_ln32 = (cur + 1) as u32;
                            let mut ev = format!(r#"["a",{cur_ln32},["#);
                            push_string(&mut ev, field);
                            ev.push_str("],0,0]");
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 2. Immediately-instantiated anonymous subclass: `new (class extends Base { ... })()`
            if has_new_anon_ext {
                if let Some(pos) = tr.find("new (class extends ") {
                    let after = &tr[pos + "new (class extends ".len()..];
                    let base_len = after.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
                    let base = &after[..base_len];
                    if !base.is_empty() {
                        let mut depth: i32 = 0;
                        let mut saw_open = false;
                        for cur in idx..(idx + 60).min(n_lines) {
                            for &ch in lines[cur].as_bytes() {
                                if ch == b'{' { depth += 1; saw_open = true; }
                                else if ch == b'}' { depth -= 1; }
                            }
                            if saw_open && depth <= 0 {
                                let close_ln32 = (cur + 1) as u32;
                                if lines[cur].contains("})(") {
                                    let target_si = find_enc(close_ln32);
                                    if existing_calls[target_si].insert((base.to_string(), close_ln32)) {
                                        self.facts.symbols[target_si].calls.push(Call { path: base.to_string(), line: close_ln32 });
                                    }
                                }
                                break;
                            }
                        }
                    }
                }
            }

            // 3. Arrow function with `typeof <ident>` type annotation: `const f: typeof callback = (...) => { ... }`
            if has_typeof_arrow {
                if let Some(pos) = tr.find(": typeof ") {
                    if tr.contains("=>") {
                        let after = &tr[pos + ": typeof ".len()..];
                        let ident_len = after.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
                        let ident = &after[..ident_len];
                        if !ident.is_empty() && existing_syms.insert((ident.to_string(), ln32)) {
                            let mut depth: i32 = 0;
                            let mut saw_open = false;
                            let mut end_idx = idx;
                            for cur in idx..(idx + 40).min(n_lines) {
                                for &ch in lines[cur].as_bytes() {
                                    if ch == b'{' { depth += 1; saw_open = true; }
                                    else if ch == b'}' { depth -= 1; }
                                }
                                end_idx = cur;
                                if saw_open && depth <= 0 { break; }
                            }
                            let mut sym_calls: Vec<Call> = Vec::new();
                            let mut sym_events = String::new();
                            for cur in (idx + 1)..=end_idx {
                                let cl = lines[cur].trim();
                                let cur_ln32 = (cur + 1) as u32;
                                if cl.is_empty() || cl.starts_with("//") { continue; }
                                if let Some((lhs_r, rhs_r)) = cl.split_once(" = ") {
                                    let lhs = lhs_r.trim();
                                    let rhs = rhs_r.trim().trim_end_matches(';').trim();
                                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        if !sym_events.is_empty() { sym_events.push(','); }
                                        let _ = std::fmt::Write::write_fmt(&mut sym_events, format_args!(r#"["a",{cur_ln32},["#));
                                        push_string(&mut sym_events, lhs);
                                        sym_events.push_str("],");
                                        if !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                            sym_events.push_str(r#"["n","#);
                                            push_string(&mut sym_events, rhs);
                                            sym_events.push(']');
                                        } else {
                                            sym_events.push('0');
                                        }
                                        sym_events.push_str(",0]");
                                    }
                                } else if let Some(lp) = cl.find('(') {
                                    let callee = cl[..lp].trim();
                                    if !callee.is_empty() && callee != "if" && callee != "for" && callee != "while"
                                        && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                                    {
                                        if let Some(rp) = cl[lp + 1..].find(')') {
                                            let args_str = &cl[lp + 1..lp + 1 + rp];
                                            let cidx = sym_calls.len();
                                            sym_calls.push(Call { path: callee.to_string(), line: cur_ln32 });
                                            if !sym_events.is_empty() { sym_events.push(','); }
                                            let _ = std::fmt::Write::write_fmt(&mut sym_events, format_args!(r#"["x",{cur_ln32},["c",{cidx},0,["#));
                                            push_arg_vals(&mut sym_events, args_str, false);
                                            sym_events.push_str("]]]");
                                        }
                                    }
                                }
                            }
                            new_syms.push(Symbol {
                                key: format!("TS:{ident}:{ln32}"),
                                name: ident.to_string(),
                                kind: 1,
                                owner: String::new(),
                                line: ln32,
                                end_line: (end_idx + 1) as u32,
                                bases: Vec::new(),
                                params: Vec::new(),
                                calls: sym_calls,
                                events: sym_events,
                                visibility: 0,
                                annotations: Vec::new(),
                            });
                        }
                    }
                }
            }

            // 4. Non-null assertion call assignment: `lhs = this.options.causeFactory!(a.b, c.d);`
            if has_non_null {
                if let Some((lhs_raw, rhs_raw)) = tr.split_once(" = ") {
                    let lhs = lhs_raw.trim();
                    let rhs = rhs_raw.trim();
                    if let Some(bang_pos) = rhs.find("!(") {
                        let callee = rhs[..bang_pos].trim();
                        if let Some(dot_pos) = callee.rfind('.') {
                            let recv_raw = &callee[..dot_pos];
                            let args_part = &rhs[bang_pos + 2..];
                            if let Some(close_pos) = args_part.find(')') {
                                if !lhs.is_empty() && !recv_raw.is_empty() {
                                    let args_str = &args_part[..close_pos];
                                    let enc_si = find_enc(ln32);
                                    let mut args_buf = String::new();
                                    push_arg_vals(&mut args_buf, args_str, true);
                                    for &si in &[enc_si, top_si] {
                                        let sidx = self.facts.symbols[si]
                                            .calls
                                            .iter()
                                            .position(|c| !c.path.is_empty() && !c.path.starts_with('.'))
                                            .unwrap_or(999_999);
                                        let mut ev = String::with_capacity(lhs.len() + recv_raw.len() + args_buf.len() + 32);
                                        let _ = std::fmt::Write::write_fmt(&mut ev, format_args!(r#"["a",{ln32},["#));
                                        push_string(&mut ev, lhs);
                                        let _ = std::fmt::Write::write_fmt(&mut ev, format_args!(r#"],["c",{sidx},["n","#));
                                        if let Some(rest) = recv_raw.strip_prefix("this.") {
                                            push_string(&mut ev, &format!("self.{rest}"));
                                        } else if recv_raw == "this" {
                                            push_string(&mut ev, "self");
                                        } else {
                                            push_string(&mut ev, recv_raw);
                                        }
                                        ev.push_str(r#"],["#);
                                        ev.push_str(&args_buf);
                                        ev.push_str("]],0]");
                                        extra_ev[si].push(ev);
                                    }
                                }
                            }
                        }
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
        self.facts.symbols.extend(new_syms);
    }
}
