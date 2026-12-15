//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_php_host(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }

        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts.symbols.iter().map(|s| (s.name.clone(), s.line)).collect();
        let mut existing_imps: std::collections::HashSet<(String, String, String, u8)> = self
            .facts.imports.iter().map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts.symbols.iter().map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)).collect()).collect();
        let mut added_closures: Vec<(u32, u32, usize)> = Vec::new();
        let mut per_code: Vec<String> = vec![String::new(); n_lines + 1];

        let is_id_st = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_ct = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

        // Pass 1: clean lines + detect closure/arrow-function variable assignments (`$name = fn(...) =>` / `function(...)`)
        for (i0, raw) in lines.iter().enumerate() {
            let ln = i0 + 1;
            let ln32 = ln as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let code = if let Some(p) = tr.find(" //") { tr[..p].trim() } else { tr };
            per_code[ln] = code.to_string();

            if let Some(eq_p) = code.find('=') {
                let nb = code.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                let pb = if eq_p > 0 { code.as_bytes()[eq_p - 1] } else { 0 };
                if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                    let rhs = code[eq_p + 1..].trim_start();
                    let rhs2 = rhs.strip_prefix("static ").map(|s| s.trim_start()).unwrap_or(rhs);
                    if rhs2.starts_with("function(") || rhs2.starts_with("function (") || rhs2.starts_with("fn(") || rhs2.starts_with("fn (") {
                        let lhs = code[..eq_p].trim();
                        if let Some(dollar) = lhs.rfind('$') {
                            let nm: String = lhs[dollar + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !nm.is_empty() && existing_syms.insert((nm.clone(), ln32)) {
                                // Estimate closure end line by brace depth (or `;` for arrow fn)
                                let mut bd = 0i32;
                                let mut saw_b = false;
                                let mut end_ln = (ln + 15).min(n_lines);
                                for k in ln..=(ln + 120).min(n_lines) {
                                    let lk = lines[k - 1];
                                    for b in lk.bytes() {
                                        if b == b'{' { bd += 1; saw_b = true; }
                                        else if b == b'}' && bd > 0 { bd -= 1; }
                                    }
                                    if (saw_b && bd == 0) || (!saw_b && lk.trim_end().ends_with(';')) {
                                        end_ln = k;
                                        break;
                                    }
                                }
                                let si = self.facts.symbols.len();
                                self.facts.symbols.push(Symbol {
                                    key: format!("{nm}@{ln32}"),
                                    name: nm,
                                    owner: String::new(),
                                    kind: KIND_FUNCTION,
                                    line: ln32,
                                    end_line: end_ln as u32,
                                    ..Symbol::default()
                                });
                                existing_calls.push(std::collections::HashSet::new());
                                added_closures.push((ln32, end_ln as u32, si));
                            }
                        }
                    }
                }
            }
        }

        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        // Pass 2: emit PHP calls + build per_toks for closure lines & `const` lines
        let mut per_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        for ln in 1..=n_lines {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut act: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !act.contains(&si) { act.push(si); }
            }
            if let Some(&(_, _, lsi)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !act.contains(&lsi) { act.push(lsi); }
            }

            let mut add_call = |path: String| {
                if path.is_empty() { return; }
                for &si in &act {
                    if existing_calls[si].insert((path.clone(), ln32)) {
                        self.facts.symbols[si].calls.push(Call { path: path.clone(), line: ln32 });
                    }
                }
            };

            // Dynamic `require $path` / `require_once $path` / `include $path` / `include_once $path`
            for kw in ["require_once ", "require ", "include_once ", "include "] {
                if let Some(rest) = code.strip_prefix(kw) {
                    let arg = rest.trim().trim_end_matches(';').trim_matches(|c: char| matches!(c, '(' | ')' | ' '));
                    let var = arg.trim_start_matches('$').chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>();
                    if !var.is_empty() {
                        for knd in [IMPORT_MODULE, IMPORT_STAR] {
                            if existing_imps.insert((var.clone(), String::new(), var.clone(), knd)) {
                                self.facts.imports.push(Import { line: ln32, module: var.clone(), name: String::new(), alias: var.clone(), kind: knd });
                            }
                        }
                    }
                }
            }
            // Dynamic `$obj->{$var}(` / `$a->b->{$var}(` / `$obj->$var(` -> `obj.var` / `self.store.method`
            let mut pos = 0usize;
            while let Some(rel) = code[pos..].find("->") {
                let arrow = pos + rel;
                let st = arrow + 2; pos = st;
                let rest = &code[st..];
                if let Some(r2) = rest.strip_prefix("{$").or_else(|| rest.strip_prefix('$')) {
                    let var: String = r2.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !var.is_empty() {
                        let pre = code[..arrow].trim_end();
                        let pb = pre.as_bytes();
                        let mut pi = pb.len();
                        while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || matches!(pb[pi - 1], b'_' | b'$' | b'-' | b'>')) { pi -= 1; }
                        let recv = pre[pi..].replace("$this", "self").replace("->", ".").replace('$', "");
                        let recv = recv.trim_matches('.');
                        if !recv.is_empty() { add_call(format!("{recv}.{var}")); }
                    }
                }
            }
            pos = 0;
            while let Some(rel) = code[pos..].find("::$") {
                let col = pos + rel;
                let st = col + 3; pos = st;
                let var: String = code[st..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !var.is_empty() {
                    let pre = code[..col].trim_end();
                    let pb = pre.as_bytes();
                    let mut pi = pb.len();
                    while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || matches!(pb[pi - 1], b'_' | b'$' | b'\\')) { pi -= 1; }
                    let cls = pre[pi..].trim_start_matches('$').rsplit('\\').next().unwrap_or("");
                    if !cls.is_empty() { add_call(format!("{cls}.{var}")); }
                }
            }
            pos = 0;
            while let Some(rel) = code[pos..].find("new ") {
                let st = pos + rel + 4; pos = st;
                let rest = code[st..].trim_start().trim_start_matches('\\');
                let cls: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\\').collect();
                let short = cls.rsplit('\\').next().unwrap_or(&cls);
                if !short.is_empty() && is_id_st(short.as_bytes()[0]) { add_call(short.to_string()); }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let q = cb[j]; j += 1;
                    while j < cb.len() && cb[j] != q {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'$' || is_id_st(cb[j]) {
                    let st = j;
                    if cb[j] == b'$' { j += 1; }
                    while j < cb.len() {
                        if is_id_ct(cb[j]) { j += 1; }
                        else if j + 1 < cb.len() && ((cb[j] == b'-' && cb[j + 1] == b'>') || (cb[j] == b':' && cb[j + 1] == b':')) { j += 2; if j < cb.len() && cb[j] == b'$' { j += 1; } }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let nm = raw_id.replace("$this->", "self.").replace("->", ".").replace("::", ".").replace('$', "");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() {
                        if j < cb.len() && cb[j] == b'(' {
                            let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                                let mut r = r#"["n","#.to_string(); push_string(&mut r, h); r.push(']'); r
                            } else { "0".to_string() };
                            let args_s = if j + 1 < cb.len() && cb[j + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                            if !nm.contains('.') && !matches!(nm, "if"|"elseif"|"for"|"foreach"|"while"|"switch"|"catch"|"match"|"function"|"fn"|"array"|"list"|"isset"|"empty"|"unset"|"return"|"echo"|"print"|"throw") {
                                add_call(nm.to_string());
                            }
                        }
                        let mut no = r#"["n","#.to_string(); push_string(&mut no, nm); no.push(']'); toks.push(no);
                        if let Some((h, ls)) = nm.rsplit_once('.') {
                            for seg in [h, ls] {
                                if !seg.is_empty() {
                                    let mut ns = r#"["n","#.to_string(); push_string(&mut ns, seg); ns.push(']'); toks.push(ns);
                                }
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_toks[ln] = toks;
        }

        // Pass 3: emit a/r/x events for added closure symbols & `const NAME = ...` declarations
        let is_safe_php = |path: &str| -> bool {
            !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
        };
        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| is_safe_php(&c.path)) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();

        let push_ev = |sym: &mut Symbol, sidx: usize, ev: &str| {
            let e = if sidx == 0 { ev.to_string() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) };
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(&e);
        };

        let build_vj = |start_ln: usize, span: usize| -> String {
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for k in start_ln..=(start_ln + span).min(n_lines) {
                for t in &per_toks[k] {
                    if t == "0" || t.starts_with(r#"["c","#) { vals.push(t.clone()); }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                if k > start_ln && per_code[k].ends_with(';') { break; }
            }
            let mut vj = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { vj.push(','); }
                vj.push_str(tok);
            }
            vj.push_str("]]");
            vj
        };

        for &(st, en, si) in &added_closures {
            let sidx = safe_idx[si];
            for ln in (st as usize)..=(en as usize).min(n_lines) {
                let code = per_code[ln].as_str();
                if code.is_empty() { continue; }
                let ln32 = ln as u32;
                let vj = build_vj(ln, 10);
                if let Some(ep) = code.find('=') {
                    let pb = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                    let nb = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                    if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                        let lhs = code[..ep].trim().trim_end_matches(|c: char| matches!(c, '.' | '+' | '-' | '*' | '/' | '?')).trim();
                        let lhs_nb = lhs.split('[').next().unwrap_or(lhs).trim();
                        let nm = lhs_nb.replace("$this->", "self.").replace("->", ".").replace('$', "");
                        let nm = nm.split_whitespace().last().unwrap_or("").trim_matches('.');
                        if !nm.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, nm);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            push_ev(&mut self.facts.symbols[si], sidx, &ev);
                        }
                    }
                }
                push_ev(&mut self.facts.symbols[si], sidx, &format!(r#"["r",{ln32},{vj}]"#));
                push_ev(&mut self.facts.symbols[si], sidx, &format!(r#"["x",{ln32},{vj}]"#));
            }
        }

        // Also emit `const NAME = expr` and top-level/property `$var = expr` on module symbol
        for ln in 1..=n_lines {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let c_rest = code.strip_prefix("const ").or_else(|| code.strip_prefix("public const ")).or_else(|| code.strip_prefix("protected const ")).or_else(|| code.strip_prefix("private const "));
            if let Some(rest) = c_rest {
                if let Some((lhs, _)) = rest.split_once('=') {
                    let nm = lhs.trim().split_whitespace().last().unwrap_or("");
                    if !nm.is_empty() && nm.bytes().all(|b| is_id_ct(b)) {
                        let vj = build_vj(ln, 6);
                        let mut ev = format!(r#"["a",{},["#, ln as u32);
                        push_string(&mut ev, nm);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        push_ev(&mut self.facts.symbols[0], safe_idx[0], &ev);
                    }
                }
                continue;
            }
            if code.starts_with('$') || code.starts_with("protected $") || code.starts_with("public $") || code.starts_with("private $") || code.starts_with("protected array $") || code.starts_with("public array $") || code.starts_with("private array $") {
                if let Some(ep) = code.find('=') {
                    let nb = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                    let pb = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                    if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                        let lhs = code[..ep].trim().split('[').next().unwrap_or("").trim();
                        if let Some(dollar) = lhs.rfind('$') {
                            let nm: String = lhs[dollar + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !nm.is_empty() {
                                let span = if code.ends_with('[') || code.contains("= [") { 80 } else { 6 };
                                let vj = build_vj(ln, span);
                                let mut ev = format!(r#"["a",{},["#, ln as u32);
                                push_string(&mut ev, &nm);
                                ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                                push_ev(&mut self.facts.symbols[0], safe_idx[0], &ev);
                            }
                        }
                    }
                }
            }
