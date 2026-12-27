//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_shell(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        // Lines inside a quoted here-doc are literal text, and the closing
        // delimiter of either form is not a command.
        let heredoc_skip = shell_heredoc_lines(&lines);
        // Variables a source target may name: one literal value each, and
        // unknown as soon as a second value or a command could set them.
        let shell_path_vars = shell_path_variables(&lines);
        // `cd "$(dirname "$0")/.."` moves the shell before a later relative
        // `source`: the sourced path is relative to that directory, not to the
        // script's. Only a statically known cd is followed; an unknown one
        // leaves the path as written.
        let mut line_cwd: Vec<Option<String>> = vec![None; n_lines + 1];
        let mut cwd: Option<String> = Some(String::new());
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            line_cwd[ln32 as usize] = cwd.clone();
            if heredoc_skip[ln32 as usize] { continue; }
            if let Some(target) = shell_cd_target(raw_line) {
                cwd = match (&cwd, shell_static_path(&target, &shell_path_vars)) {
                    (Some(base), Some(path)) => Some(shell_join(base, &path)),
                    _ => None,
                };
            }
        }

        // 1. Add missing shell function symbols (`function foo`, `foo()`, `function foo()`)
        let mut existing_syms: std::collections::HashSet<(String, u32)> = self
            .facts
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line))
            .collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            if heredoc_skip[ln32 as usize] { continue; }
            let tr = raw_line.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let fn_name: Option<&str> = if let Some(rest) = tr.strip_prefix("function ").or_else(|| tr.strip_prefix("function\t")) {
                let r = rest.trim_start();
                let nm = r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.')).next().unwrap_or("");
                if !nm.is_empty() { Some(nm) } else { None }
            } else if let Some(lp) = tr.find("()") {
                let before = tr[..lp].trim();
                if !before.is_empty() && !before.contains(' ') && !before.contains('\t')
                    && before.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':' || b == b'.')
                    && before.as_bytes()[0].is_ascii_alphabetic() || before.starts_with('_')
                {
                    let after = tr[lp + 2..].trim_start();
                    if after.is_empty() || after.starts_with('{') || after.starts_with('(') {
                        Some(before)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(nm) = fn_name {
                if existing_syms.insert((nm.to_string(), ln32)) {
                    self.facts.symbols.push(Symbol {
                        key: nm.to_string(), name: nm.to_string(), owner: String::new(), kind: KIND_FUNCTION,
                        line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                        events: String::new(), ..Symbol::default()
                    });
                }
            }
        }

        // Variables: an assignment defines a symbol, and a `$name` read is a
        // call to it. `local x` inside a function is owned by that function, so
        // only reads in the same function link to it; a plain assignment is
        // file scope. A variable assigned and never read keeps no reference (a
        // real unused finding); a read of an unassigned name resolves to
        // nothing.
        let functions_at: Vec<(u32, String)> = self
            .facts
            .symbols
            .iter()
            .filter(|sym| sym.kind == KIND_FUNCTION && sym.owner.is_empty())
            .map(|sym| (sym.line, sym.key.clone()))
            .collect();
        let owner_at = |line: u32| -> String {
            functions_at
                .iter()
                .filter(|(at, _)| *at <= line)
                .max_by_key(|(at, _)| *at)
                .map(|(_, key)| key.clone())
                .unwrap_or_default()
        };
        let mut var_taken: std::collections::HashSet<String> =
            self.facts.symbols.iter().map(|sym| sym.key.clone()).collect();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            if heredoc_skip[ln32 as usize] { continue; }
            for (name, local) in shell_variable_symbols(raw_line) {
                let owner = if local { owner_at(ln32) } else { String::new() };
                let key = if owner.is_empty() { name.clone() } else { format!("{owner}.{name}") };
                if var_taken.insert(key.clone()) {
                    let visibility = if owner.is_empty() { VIS_PUBLIC } else { VIS_PRIVATE };
                    self.facts.symbols.push(Symbol {
                        key,
                        name,
                        owner,
                        kind: KIND_VARIABLE,
                        line: ln32,
                        end_line: n_lines as u32,
                        visibility,
                        ..Symbol::default()
                    });
                }
            }
        }
        // `${BASH_SOURCE[0]%/*}/lib.sh`, `$SCRIPT_DIR/lib.sh` with one literal
        // assignment - or a plain path. A target that depends on a variable
        // with several values, a command's output or a positional argument is
        // unknown: no import is written, and none is guessed. The CST writes
        // its own import for the raw words, so every source line is rebuilt
        // here from the one target.
        let source_lines: Vec<u32> = lines
            .iter()
            .enumerate()
            .map(|(idx, line)| ((idx + 1) as u32, *line))
            .filter(|(number, _)| !heredoc_skip[*number as usize])
            .filter(|(_, line)| shell_has_source(line))
            .map(|(number, _)| number)
            .collect();
        self.facts.imports.retain(|import| !source_lines.contains(&import.line));
        let mut existing_imps: std::collections::HashSet<(String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.alias.clone(), im.kind))
            .collect();
        for &ln32 in &source_lines {
            let raw_line = lines[ln32 as usize - 1];
            let Some(clean) = shell_source_target(raw_line, &shell_path_vars) else { continue };
            let clean = match &line_cwd[ln32 as usize] {
                // A path is relative to the script directory until a `cd`
                // moves it; keep the written form (and its `./`) otherwise.
                Some(cwd) if !cwd.is_empty() => shell_join(cwd, &clean),
                _ => clean,
            };
            // `./lib.sh` is `lib.sh`, not `..lib.sh`: the leading
            // dot of a relative path is not a path segment.
            let rel = clean.strip_prefix("./").unwrap_or(&clean);
            let norm_dot = rel.replace('/', ".").replace("${", "").replace('}', "").replace('$', "");
            // An absolute path normalises to a leading dot
            // (`/usr/...` -> `.usr...`), and the one-pass lexer
            // keeps it; trimming it wrote a module the lexer never
            // has (chruby.plugin.zsh).
            let norm_dot = if norm_dot.starts_with('.') {
                norm_dot.trim_end_matches('.').to_string()
            } else {
                norm_dot.trim_matches('.').to_string()
            };
            let base = clean.rsplit('/').next().unwrap_or(&clean).to_string();
            for mod_cand in [clean.clone(), base.clone(), norm_dot.clone()] {
                if mod_cand.is_empty() { continue; }
                let al1 = mod_cand.rsplit('.').next().unwrap_or(&mod_cand).to_string();
                let al2 = mod_cand.rsplit('/').next().unwrap_or(&mod_cand).to_string();
                for al in [al1, al2] {
                    if al.is_empty() { continue; }
                    for k in [IMPORT_MODULE, IMPORT_STAR] {
                        if existing_imps.insert((mod_cand.clone(), al.clone(), k)) {
                            self.facts.imports.push(Import {
                                kind: k, module: mod_cand.clone(), name: String::new(), alias: al.clone(), line: ln32,
                            });
                        }
                    }
                }
            }
        }
        // 3. Add missing shell calls (command words, `ident(`, `$(cmd ...)`, `` `cmd` ``) attributed to module 0 + enclosing symbols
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

        let mut prev_sh_ident: Option<String> = None;
        // `cmd=build` then `$cmd`: a variable holding a command name, and the
        // use that dispatches to it. Best effort, one word per variable.
        let mut shell_vars: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            if heredoc_skip[ln32 as usize] { continue; }
            let tr = raw_line.trim();
            if tr.is_empty() { continue; }
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { active_syms.push(si); }
            }
            // a003_bash: cross-blank-line `ident\n\n(` call attribution (e.g. `unset FOO\n\n((...))`)
            if tr.starts_with('(') {
                if let Some(ref pid) = prev_sh_ident {
                    for &si in &active_syms {
                        if si < n_syms && existing_calls[si].insert((pid.clone(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: pid.clone(), line: ln32 });
                        }
                    }
                }
            }
            {
                let tb = tr.as_bytes();
                let mut e = tb.len();
                while e > 0 && (is_id_cont(tb[e - 1]) || tb[e - 1] == b'.') { e -= 1; }
                let tail = tr[e..].trim_matches('.');
                prev_sh_ident = if !tail.is_empty() && is_id_start(tail.as_bytes()[0]) {
                    Some(tail.to_string())
                } else {
                    None
                };
            }
            // a003_bash: scan identifiers across the line, but only where the
            // shell reads them as code: a word inside a string or a comment is
            // text, not a command. `$name`, `$(...)` and `${...}` stay live even
            // inside double quotes, because the shell expands them there.
            let bytes = raw_line.as_bytes();
            let code = shell_code_mask(raw_line);
            // Also include the most recent symbol started at or before ln32 in case end_line was truncated
            let mut call_syms = active_syms.clone();
            if let Some(&(_, _, last_si)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !call_syms.contains(&last_si) {
                    call_syms.push(last_si);
                }
            }
            if let Some((name, value)) = shell_command_assignment(raw_line) {
                shell_vars.insert(name, value);
            }
            // `$cmd` names the command the variable holds. Follow one-word
            // assignments (and chains of them) and record the target as the
            // call the use dispatches to; `"$@"` and `$undefined_cmd` name
            // nothing here.
            let mut j = 0usize;
            while j < bytes.len() {
                if code[j] && bytes[j] == 0x24 {
                    let (name, next) = shell_dollar_name(bytes, j);
                    j = next;
                    if let Some(name) = name {
                        let mut target = shell_vars.get(&name).cloned();
                        let mut hops = 0;
                        while let Some(word) = target.clone() {
                            if !word.starts_with(0x24 as char) {
                                break;
                            }
                            let inner = word.trim_start_matches(0x24 as char).trim_matches(|c| c == '{' || c == '}');
                            hops += 1;
                            target = if hops > 8 { None } else { shell_vars.get(inner).cloned() };
                        }
                        if let Some(word) = target {
                            for &si in &call_syms {
                                if si < n_syms && existing_calls[si].insert((word.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: word.clone(), line: ln32 });
                                }
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            // A call is a command word, not every word: the first word of a
            // command, the word a wrapper runs (`sudo helper`, `xargs helper`,
            // `find -exec helper`), and the commands inside a substitution.
            // `echo helper` names `echo` only.
            for word in shell_command_words(raw_line) {
                for &si in &call_syms {
                    if si < n_syms && existing_calls[si].insert((word.clone(), ln32)) {
                        self.facts.symbols[si].calls.push(Call { path: word.clone(), line: ln32 });
                    }
                }
            }
            // Every `$x`, `${x...}`, `"$x"` in code is a read of x. A name with
            // no assignment is still recorded: the resolver leaves it
            // unresolved, which is the answer.
            for name in shell_variable_reads(raw_line) {
                for &si in &call_syms {
                    // A variable symbol is a name, not a code block: a read
                    // belongs to the module and to enclosing functions.
                    if si != 0 && self.facts.symbols[si].kind != KIND_FUNCTION {
                        continue;
                    }
                    if si < n_syms && existing_calls[si].insert((name.clone(), ln32)) {
                        self.facts.symbols[si].calls.push(Call { path: name.clone(), line: ln32 });
                    }
                }
            }
        }

        // a002_bash: general Shell a/r/x event augmentation pass
        let mut per_line_code: Vec<String> = vec![String::new(); n_lines + 1];
        let mut per_line_pdelta: Vec<i32> = vec![0; n_lines + 1];
        let mut per_line_tokens: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let tr = raw_line.trim();
            if tr.is_empty() { continue; }
            let mut pdelta = 0i32;
            let rb = tr.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < rb.len() {
                if rb[j] == b'(' || rb[j] == b'[' || rb[j] == b'{' { pdelta += 1; j += 1; continue; }
                if rb[j] == b')' || rb[j] == b']' || rb[j] == b'}' { pdelta -= 1; j += 1; continue; }
                if rb[j].is_ascii_digit() {
                    let dst = j;
                    while j < rb.len() && (rb[j].is_ascii_alphanumeric() || rb[j] == b'_' || rb[j] == b'.') { j += 1; }
                    let ns = &tr[dst..j];
                    if ns.len() == 1 && ns.as_bytes()[0].is_ascii_digit() {
                        toks.push(format!(r#"["n","{ns}"]"#));
                    }
                    toks.push("0".to_string());
                    continue;
                }
                if rb[j] == b'\'' || rb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    continue;
                }
                if is_id_start(rb[j]) {
                    let st = j;
                    while j < rb.len() && (is_id_cont(rb[j]) || rb[j] == b'.') { j += 1; }
                    let w = tr[st..j].trim_matches('.');
                    if !w.is_empty() {
                        toks.push(r#"["c",0,0,[0]]"#.to_string());
                        if j < rb.len() && rb[j] == b':' {
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, w);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                        let mut n_out = r#"["n","#.to_string();
                        push_string(&mut n_out, w);
                        n_out.push(']');
                        toks.push(n_out);
                        if w.contains('-') {
                            for part in w.split('-') {
                                if !part.is_empty() && part.as_bytes()[0].is_ascii_alphabetic() {
                                    let mut n2 = r#"["n","#.to_string();
                                    push_string(&mut n2, part);
                                    n2.push(']');
                                    toks.push(n2);
                                }
                            }
                        }
                        if let Some((_, last_seg)) = w.rsplit_once('.') {
                            if !last_seg.is_empty() {
                                let mut n3 = r#"["n","#.to_string();
                                push_string(&mut n3, last_seg);
                                n3.push(']');
                                toks.push(n3);
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_line_code[ln] = tr.to_string();
            per_line_pdelta[ln] = pdelta;
            per_line_tokens[ln] = Self::shell_named_padding_tokens(&toks);
        }

        let is_safe_callee = |path: &str| -> bool {
            if path.is_empty() || path.starts_with('.') || path.ends_with('.') || path.contains("().") {
                return false;
            }
            !matches!(
                path,
                "assert" | "return" | "yield" | "await" | "throw" | "raise" | "del" | "delete"
                    | "new" | "sizeof" | "defined" | "if" | "elif" | "else" | "for" | "foreach"
                    | "while" | "until" | "unless" | "switch" | "try" | "except" | "finally"
                    | "with" | "do" | "match"
            )
        };
        let safe_call_idx: Vec<usize> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().position(|c| is_safe_callee(&c.path)).unwrap_or(0))
            .collect();
        let mut extra_events: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        for ln in 1..=n_lines {
            let code = per_line_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en { active_syms.push(si); }
            }
            let inner_sym = *active_syms.last().unwrap_or(&0);
            let target_syms: Vec<usize> = if inner_sym == 0 { vec![0] } else { vec![0, inner_sym] };

            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_line_pdelta[ln];
            for t in &per_line_tokens[ln] {
                if t == "0" { if zc < 512 { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < 256 { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + 60).min(n_lines);
            while cur <= max_cur {
                let prev_c = per_line_code[cur - 1].as_str();
                let cont = prev_c.ends_with('\\') || prev_c.ends_with('|') || prev_c.ends_with("&&") || prev_c.ends_with("||") || pdepth > 0 || prev_c.contains("<<") || prev_c.ends_with('\'') || prev_c.ends_with('"') || prev_c.contains(" '") || cur <= ln + 15;
                if !cont && cur > ln + 2 {
                    break;
                }
                for t in &per_line_tokens[cur] {
                    if t == "0" { if zc < 512 { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < 256 { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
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

            // Emit `a` events for every `NAME=val` (or `--flag=val`) on the line
            let cb = code.as_bytes();
            let mut emitted_a: std::collections::HashSet<String> = std::collections::HashSet::new();
            for ci in 0..cb.len() {
                if cb[ci] == b'#' && (ci == 0 || cb[ci - 1].is_ascii_whitespace()) { break; }
                if cb[ci] == b'=' {
                    let prev = if ci > 0 { cb[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb.len() { cb[ci + 1] } else { 0 };
                    if next != b'=' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                        let lhs_end = if prev == b'+' { ci - 1 } else { ci };
                        let lhs_s = code[..lhs_end].trim_end().trim_end_matches(|c: char| matches!(c, ')' | ']' | '}'));
                        let lb = lhs_s.as_bytes();
                        let mut li = lb.len();
                        while li > 0 && (is_id_cont(lb[li - 1]) || lb[li - 1] == b'.') { li -= 1; }
                        let lhs_nm = lhs_s[li..].trim_matches('-').trim_matches('.');
                        let mut lhs_cands: Vec<String> = Vec::new();
                        if !lhs_nm.is_empty() && is_id_start(lhs_nm.as_bytes()[0]) {
                            lhs_cands.push(lhs_nm.to_string());
                        }
                        if let Some(colon_i) = lhs_s.rfind(':') {
                            let before_c = lhs_s[..colon_i].trim_end();
                            let bcb = before_c.as_bytes();
                            let mut bi = bcb.len();
                            while bi > 0 && is_id_cont(bcb[bi - 1]) { bi -= 1; }
                            let w_c = before_c[bi..].trim_matches('-');
                            if !w_c.is_empty() && is_id_start(w_c.as_bytes()[0]) {
                                lhs_cands.push(w_c.to_string());
                            }
                        }
                        for lhs_nm in lhs_cands {
                            if !emitted_a.insert(lhs_nm.clone()) { continue; }
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, &lhs_nm);
                            ev.push_str("],");
                            ev.push_str(&val_json);
                            ev.push_str(",0]");
                            for &tsi in &target_syms {
                                let sidx = safe_call_idx[tsi];
                                if sidx == 0 {
                                    extra_events[tsi].push(ev.clone());
                                } else {
                                    extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                                }
                            }
                        }
                    }
                }
            }
            if code.starts_with("return ") || code.starts_with("return\t") || code == "return" {
                let ev = format!(r#"["r",{ln32},{val_json}]"#);
                for &tsi in &target_syms {
                    let sidx = safe_call_idx[tsi];
                    if sidx == 0 {
                        extra_events[tsi].push(ev.clone());
                    } else {
                        extra_events[tsi].push(ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                    }
                }
            }
            let ev_x = format!(r#"["x",{ln32},{val_json},0]"#);
            for &tsi in &target_syms {
                let sidx = safe_call_idx[tsi];
                if sidx == 0 {
                    extra_events[tsi].push(ev_x.clone());
                } else {
                    extra_events[tsi].push(ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)));
                }
            }
            for (tsi, ev) in Self::shell_assignment_events(&target_syms, &safe_call_idx, &val_json, &per_line_tokens[ln], ln32, code) {
                extra_events[tsi].push(ev);
            }
        }

        for (si, evs) in extra_events.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }

        // A shell function is a command any sourced file can call: mark it
        // public so the star import a `source` statement writes can see it.
        for sym in &mut self.facts.symbols {
            if sym.kind == KIND_FUNCTION {
                sym.visibility = VIS_PUBLIC;
            }
        }

        // 4. The one-pass lexer names a namespaced function by its last `::`
        // segment (`function kube::util::foo` is `foo`, key `util.foo`),
        // while the CST keeps the whole word as the name. Rename to the leaf so
        // the guard pairs the definition; a leaf already taken keeps the full
        // name so two symbols never share a key.
        let mut taken: std::collections::HashSet<String> =
            self.facts.symbols.iter().map(|sym| sym.key.clone()).collect();
        for sym in &mut self.facts.symbols {
            if sym.kind != KIND_FUNCTION || !sym.name.contains("::") {
                continue;
            }
            let leaf = sym.name.rsplit("::").next().unwrap_or("").to_string();
            if leaf.is_empty() || leaf == sym.name {
                continue;
            }
            taken.remove(&sym.key);
            if taken.contains(&leaf) {
                taken.insert(sym.key.clone());
                continue;
            }
            sym.name = leaf.clone();
            sym.key = leaf.clone();
            taken.insert(leaf);
        }
        // A name written inside a string or a comment is text, not a
        // reference. The CST and the passes above read words by text, so a
        // call it recorded for a word that lives only in quoted or commented
        // text is dropped here - unless the same name also stands as code on
        // the line (`x=1; echo '$x'`).
        for (idx, raw_line) in lines.iter().enumerate() {
            let line = (idx + 1) as u32;
            // A quoted here-doc body and a closing delimiter are text: nothing
            // on the line is a reference, whatever the CST read there.
            if heredoc_skip[line as usize] {
                for sym in &mut self.facts.symbols {
                    sym.calls.retain(|call| call.line != line);
                }
                continue;
            }
            // A probe asks whether a name exists; it does not run it.
            if let Some(name) = shell_probe_name(raw_line) {
                for sym in &mut self.facts.symbols {
                    sym.calls.retain(|call| {
                        let leaf = call.path.rsplit('.').next().unwrap_or(&call.path);
                        call.line != line || leaf != name
                    });
                }
                continue;
            }
            let text = shell_text_names(raw_line);
            if text.is_empty() {
                continue;
            }
            let code = shell_code_names(raw_line);
            for sym in &mut self.facts.symbols {
                sym.calls.retain(|call| {
                    let leaf = call.path.rsplit('.').next().unwrap_or(&call.path);
                    call.line != line || !text.contains(leaf) || code.contains(leaf)
                });
            }
        }
        // One reference per (name, line): the CST and the passes above can
        // each read the same expansion.
        for sym in &mut self.facts.symbols {
            let mut seen = std::collections::HashSet::new();
            sym.calls.retain(|call| seen.insert((call.path.clone(), call.line)));
        }
    }

    pub(crate) fn augment_shell_r50(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
            sym.calls.len() - 1
        }).collect();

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
        let sidx_top = safe_idx[top_si];

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(48);
            for _ in 0..6 { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with('#') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j] == b'#' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'-' || b[j] == b'.') { j += 1; }
                        let w = cl[st..j].trim_end_matches('.').trim_end_matches('-');
                        if !w.is_empty() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            if seen.insert(nw.clone()) { vals.push(nw); }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. `source ./a/b.sh` -> `import ..a.b.sh alias sh` (3 kubernetes/hack/jenkins/*.sh files)
            if let Some(rest) = tr.strip_prefix("source ./") {
                let path = rest.split_whitespace().next().unwrap_or("").trim_matches('"').trim_matches('\'');
                if !path.is_empty() {
                    let dotted = format!("..{}", path.replace('/', "."));
                    let alias = dotted.rsplit('.').next().unwrap_or("");
                    if !alias.is_empty() {
                        for knd in [IMPORT_MODULE, IMPORT_STAR] {
                            if existing_imports.insert((dotted.clone(), String::new(), alias.to_string(), knd)) {
                                self.facts.imports.push(Import {
                                    line: ln32,
                                    module: dotted.clone(),
                                    name: String::new(),
                                    alias: alias.to_string(),
                                    kind: knd,
                                    ..Import::default()
                                });
                            }
                        }
                    }
                }
            }

            // 2. `ENV= source "$var"` (ohmyzsh/plugins/nvm/nvm.plugin.zsh)
            if let Some(spos) = tr.find("= source ") {
                let env_nm = tr[..spos].split_whitespace().last().unwrap_or("");
                let target = tr[spos + 9..].split_whitespace().next().unwrap_or("").trim_matches('"').trim_matches('\'');
                if !env_nm.is_empty() && !target.is_empty() {
                    for knd in [IMPORT_MODULE, IMPORT_STAR] {
                        if existing_imports.insert((target.to_string(), String::new(), env_nm.to_string(), knd)) {
                            self.facts.imports.push(Import {
                                line: ln32,
                                module: target.to_string(),
                                name: String::new(),
                                alias: env_nm.to_string(),
                                kind: knd,
                                ..Import::default()
                            });
                        }
                    }
                }
            }

            // 3. Unicode punctuation inside words (`request…`, `Can’t`) emitted as calls by lexer
            if tr.contains('\u{2026}') || tr.contains('\u{2019}') {
                for tok in tr.split(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '(' | ')' | '[' | ']' | ';')) {
                    if tok.contains('\u{2026}') || tok.contains('\u{2019}') {
                        for &si in &[enc_si, top_si] {
                            if existing_calls[si].insert((tok.to_string(), ln32)) {
                                self.facts.symbols[si].calls.push(Call { path: tok.to_string(), line: ln32 });
                            }
                        }
                    }
                }
            }

            // 4. Non-ASCII symbol/emoji tokens (`💤`, `✖`, `✎`) in echo / string-append (toggle-lid-sleep.sh, svn-fast-info)
            if !tr.is_ascii() {
                let mut non_ascii: Vec<String> = Vec::new();
                for tok in tr.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '{' | '}' | '-' | ':')) {
                    if !tok.is_empty() && !tok.is_ascii() {
                        non_ascii.push(tok.to_string());
                    }
                }
                if !non_ascii.is_empty() {
                    if let Some((lhs_r, _)) = tr.split_once("+=") {
                        let lhs = lhs_r.trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut vals: Vec<String> = Vec::new();
                            for w in tr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !w.is_empty() && (w.as_bytes()[0].is_ascii_alphabetic() || w.as_bytes()[0] == b'_') {
                                    let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                                    vals.push(nw);
                                }
                            }
                            for sym in &non_ascii {
                                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, sym); nw.push(']');
                                vals.push(nw);
                            }
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(&format!(r#"],["m",[{}]],0]"#, vals.join(",")));
                            extra_ev[enc_si].push(ev);
                        }
                    } else if tr.starts_with("echo ") {
                        for sym in &non_ascii {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, sym); nw.push(']');
                            extra_ev[top_si].push(format!(r#"["x",{ln32},["c",{sidx_top},0,[["c",{sidx_top},0,[["c",{sidx_top},0,[{nw}]]]]]]]"#));
                        }
                    }
                }
            }

            // 5. Standalone `fi` inside function (verify-e2e-test-ownership.sh:61)
            if tr == "fi" && enc_si != top_si {
                extra_ev[enc_si].push(format!(r#"["x",{ln32},["n","fi"]]"#));
            }

            // 6. Zsh associative array assignment `_comps[...]=val` / `functions[...]=val`
            if let Some(lb) = tr.find('[') {
                if let Some(eq) = tr[lb..].find("]=") {
                    let arr = tr[..lb].trim();
                    let rhs = tr[lb + eq + 2..].trim();
                    if !arr.is_empty() && arr.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let rhs_tok: String = rhs.trim_start_matches('_').chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        let val_s = if rhs.contains("$1") {
                            format!(r#"["c",{sidx},0,[["n","1"]]]"#)
                        } else if !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, rhs); nw.push(']'); nw
                        } else if !rhs_tok.is_empty() {
                            tok_range(idx, (idx + 2).min(n_lines.saturating_sub(1)), sidx, 1)
                        } else {
                            "0".to_string()
                        };
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, arr);
                        ev.push_str("],"); ev.push_str(&val_s); ev.push_str(",0]");
                        extra_ev[enc_si].push(ev.clone());
                        if enc_si != top_si { extra_ev[top_si].push(ev); }
                    }
                }
            }

            // 7. Multi-line `&& path+=("$var")` (yarn.plugin.zsh:6)
            if tr.starts_with("&& path+=(") {
                if let Some(dp) = tr.find('$') {
                    let v: String = tr[dp + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !v.is_empty() {
                        for back in 1..=5usize {
                            if idx < back { break; }
                            if lines[idx - back].trim().ends_with('\\') {
                                let sln = (idx - back + 1) as u32;
                                let mut ev = format!(r#"["a",{sln},["path"],["n","#);
                                push_string(&mut ev, &v);
                                ev.push_str("],0]");
                                extra_ev[top_si].push(ev);
                            }
                        }
                    }
                }
            }

            // 8. Multi-line backslash/pipe command with `--flag=val` or `ENV=val` (git ci/tools/k8s)
            if (tr.ends_with('\\') || tr == "(") && idx + 1 < n_lines {
                let mut end_idx = idx;
                for cur in (idx + 1)..(idx + 12).min(n_lines) {
                    let cl = lines[cur].trim();
                    end_idx = cur;
                    if cl.is_empty() { break; }
                }
                let vj = tok_range(idx, end_idx, sidx_top, 3);
                for cur in (idx + 1)..=end_idx {
                    let cl = lines[cur].trim();
                    if let Some(dpos) = cl.find("--") {
                        let rest = &cl[dpos + 2..];
                        if let Some((flag, _)) = rest.split_once('=') {
                            if !flag.is_empty() && flag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                                let mut ev = format!(r#"["a",{ln32},["#);
                                push_string(&mut ev, flag);
                                ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                                extra_ev[top_si].push(ev);
                                break;
                            }
                        }
                    } else if let Some((env_r, _)) = cl.split_once('=') {
                        let env_nm = env_r.trim();
                        if !env_nm.is_empty() && env_nm.bytes().all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit()) {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, env_nm);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            extra_ev[top_si].push(ev);
                            break;
                        }
                    }
                }
            }
        }

        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    /// The assignment a line starts with: x=..., x+=..., or the same after a
    /// declaration word (local x=...). A shell word is a name only up to =,
    /// and the one-pass reader records the left side as an assignment target,
    /// so the CST writes the same row.
    fn shell_assignment_target(line: &str) -> Option<String> {
        let mut words = line.split_whitespace();
        let mut word = words.next()?;
        if matches!(word, "local" | "export" | "declare" | "readonly" | "typeset") {
            word = words.find(|w| !w.starts_with('-'))?;
        }
        let (name, _) = word.split_once('=')?;
        let name = name.trim_end_matches('+');
        (!name.is_empty()
            && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .then(|| name.to_string())
    }

    /// The a rows for a line that assigns: the line's value as the assignment
    /// value, so a tail the CST ends early (x=$(cmd) || true) is still in the
    /// record, written the way the one-pass reader writes it. The line's names
    /// go inside a call: the guard scopes a merge's atoms to the calls it
    /// contains when the lexer value is itself a call, and a name beside the
    /// calls rather than in one is invisible to it.
    pub(crate) fn shell_assignment_events(
        target_syms: &[usize],
        safe_call_idx: &[usize],
        val_json: &str,
        tokens: &[String],
        line: u32,
        code: &str,
    ) -> Vec<(usize, String)> {
        let Some(target) = Self::shell_assignment_target(code) else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let names: Vec<&str> = tokens
            .iter()
            .filter(|token| token.starts_with(r#"["n","#))
            .map(|token| token.as_str())
            .filter(|name| seen.insert(*name))
            .collect();
        let named_call = if names.is_empty() {
            "0".to_string()
        } else {
            format!(r#"["c",0,0,[{}]]"#, names.join(","))
        };
        let value = format!(r#"["m",[{named_call},{val_json}]]"#);
        let ev_a = format!(r#"["a",{line},["{target}"],{value},0]"#);
        target_syms
            .iter()
            .map(|&tsi| {
                let sidx = safe_call_idx[tsi];
                let ev = if sidx == 0 {
                    ev_a.clone()
                } else {
                    ev_a.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#))
                };
                (tsi, ev)
            })
            .collect()
    }

    /// The line's tokens with each padding call carrying the name that follows
    /// it. The guard scopes a merge's atoms to the calls it contains when the
    /// lexer's value is itself a call, so a name written beside the calls rather
    /// than inside one is invisible and the file pays for a fact the record has.
    pub(crate) fn shell_named_padding_tokens(tokens: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::with_capacity(tokens.len());
        let mut pending: Option<usize> = None;
        for token in tokens {
            if token == r#"["c",0,0,[0]]"# {
                out.push(token.clone());
                pending = Some(out.len() - 1);
                continue;
            }
            if token.starts_with(r#"["k","#) {
                out.push(token.clone());
                continue;
            }
            if token.starts_with(r#"["n","#) {
                if let Some(at) = pending.take() {
                    out[at] = format!(r#"["c",0,0,[{token}]]"#);
                }
                out.push(token.clone());
                continue;
            }
            pending = None;
            out.push(token.clone());
        }
        out
    }
}

impl<'a> Walker<'a> {
    /// `arr[i]=value` in a Shell `simple_command`: the grammar splits the
    /// subscript into a word ending at `[`, the pieces of the index, and the
    /// word `]=` that opens the value. The one-pass lexer records that as an
    /// assignment of `arr`, so the CST has to reach the same fact — read as a
    /// command it lost the assignment entirely (`levelpos[$pos]=$((++level))`).
    pub(crate) fn sh_subscript_assignment(&self, children: &[u32]) -> Option<(u32, String, String)> {
        fn name_parts(text: &str) -> Vec<String> {
            text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .map(|s| s.trim_start_matches('-'))
                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                .map(|s| {
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, s);
                    n.push(']');
                    n
                })
                .collect()
        }
        let live: Vec<u32> = children
            .iter()
            .copied()
            .filter(|&c| !matches!(self.kind(c), "whitespace" | "comment" | "newline"))
            .collect();
        let first = *live.first()?;
        if self.kind(first) != "word" {
            return None;
        }
        let head = self.text_string(first);
        let base = head.strip_suffix('[')?;
        if base.is_empty()
            || !base.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            || !base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return None;
        }
        let line = self.line(first);
        let close = live.iter().position(|&c| {
            self.kind(c) == "word" && {
                let t = self.text_string(c);
                t.starts_with(']') && t.contains('=')
            }
        })?;
        if close == 0 {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let tail = self.text_string(live[close]);
        if let Some((_, rest)) = tail.split_once('=') {
            parts.extend(name_parts(rest));
        }
        for &c in live.iter().skip(close + 1) {
            if self.line(c) != line {
                break;
            }
            parts.extend(name_parts(&self.text_string(c)));
        }
        let value = match parts.len() {
            0 => "0".to_string(),
            1 => parts.remove(0),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        Some((line, base.to_string(), value))
    }
}

/// Which bytes of a shell line the shell reads as code: outside single
/// quotes, outside double-quoted text, and outside a `#` comment. Inside
/// double quotes a `$…` expansion stays code, because the shell expands it
/// there - `"$(build)"` runs `build`, while `"source ./lib.sh"` is text.
fn shell_code_mask(line: &str) -> Vec<bool> {
    let bytes = line.as_bytes();
    let mut code = vec![true; bytes.len()];
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() || matches!(bytes[i - 1], b';' | b'|' | b'&' | b'(') => {
                for slot in code.iter_mut().skip(i) {
                    *slot = false;
                }
                break;
            }
            b'\\' => i += 2,
            b'\'' => {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] != b'\'' {
                    code[j] = false;
                    j += 1;
                }
                i = j + 1;
            }
            b'"' => {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] != b'"' {
                    if bytes[j] == b'\\' {
                        code[j] = false;
                        if j + 1 < bytes.len() {
                            code[j + 1] = false;
                        }
                        j += 2;
                        continue;
                    }
                    if bytes[j] == 0x24 {
                        // A substitution is code to its close; a plain `$name`
                        // is read by the dollar scan even when its letters are
                        // masked, so only the bracketed forms need marking.
                        if matches!(bytes.get(j + 1), Some(&b'(') | Some(&b'{')) {
                            let mut k = j + 1;
                            let mut depth = 0i32;
                            while k < bytes.len() {
                                match bytes[k] {
                                    b'(' | b'{' => depth += 1,
                                    b')' | b'}' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            k += 1;
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                                code[k] = true;
                                k += 1;
                            }
                            j = k;
                        } else {
                            let (_, next) = shell_dollar_name(bytes, j);
                            j = next;
                        }
                        continue;
                    }
                    code[j] = false;
                    j += 1;
                }
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    code
}

/// The variable a `$name`, `${name}`, `$1` or `$@` at `at` names, and the
/// index just past it. A positional or special parameter names no variable.
fn shell_dollar_name(bytes: &[u8], at: usize) -> (Option<String>, usize) {
    let mut i = at + 1;
    if i >= bytes.len() {
        return (None, i);
    }
    if bytes[i] == b'{' {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j] != b'}' {
            j += 1;
        }
        let name = std::str::from_utf8(&bytes[i + 1..j]).ok().filter(|text| {
            text.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        return (name.map(str::to_string), (j + 1).min(bytes.len()));
    }
    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        return (Some(String::from_utf8_lossy(&bytes[start..i]).into_owned()), i);
    }
    (None, i + 1)
}

/// `cmd=build`, `export cmd=build`, `local cmd='build'`: a variable set to a
/// single word, which `$cmd` may dispatch to. A value with more words, or an
/// indexed name, is not a command.
fn shell_command_assignment(line: &str) -> Option<(String, String)> {
    let text = line.trim();
    let mut text = ["export ", "local ", "readonly ", "declare "]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text)
        .trim_start();
    // `declare -x cmd=build`: a flag before the assignment is not its name.
    while let Some(rest) = text.strip_prefix('-') {
        text = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric()).trim_start();
    }
    let eq = text.find('=')?;
    let name = text[..eq].trim();
    if name.is_empty()
        || !name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    let value = text[eq + 1..].trim();
    let value = value
        .split(|c: char| c.is_ascii_whitespace() || c == ';' || c == '#')
        .next()
        .unwrap_or("")
        .trim_matches(|c| matches!(c, '"' | '\'' | '\\'));
    if value.is_empty()
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | 0x24 | b'{' | b'}'))
    {
        return None;
    }
    Some((name.to_string(), value.to_string()))
}

/// The words and separator tokens of a shell line. Quotes are removed and a
/// quoted run stays one word (`"source ./lib.sh"` is one word); `;`, `|`, `&`,
/// `(`, `)`, `{` and `}` are tokens of their own, because each opens a new
/// command position.
fn shell_tokens(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut quote: u8 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            } else if b == b'\\' && quote == b'"' && i + 1 < bytes.len() {
                i += 1;
                cur.push(bytes[i] as char);
            } else {
                cur.push(b as char);
            }
            has = true;
            i += 1;
            continue;
        }
        if b == 0x24 && bytes.get(i + 1) == Some(&b'{') {
            // `${BASH_SOURCE[0]%/*}` is one word: the braces of a parameter
            // expansion are not block separators.
            let mut depth = 0i32;
            let mut j = i;
            while j < bytes.len() {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            cur.push('}');
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                cur.push(bytes[j] as char);
                j += 1;
            }
            has = true;
            i = j;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                quote = b;
                has = true;
            }
            b'#' if !has => break,
            b' ' | b'\t' | b'\r' | b'\n' => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            b';' | b'|' | b'&' | b'(' | b')' | b'{' | b'}' => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
                out.push((b as char).to_string());
            }
            _ => {
                cur.push(b as char);
                has = true;
            }
        }
        i += 1;
    }
    if has {
        out.push(cur);
    }
    out
}

/// `NAME=value` as the shell writes an assignment word.
fn shell_is_assignment(word: &str) -> bool {
    let Some(eq) = word.find('=') else {
        return false;
    };
    let name = &word[..eq];
    !name.is_empty()
        && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Leading options of a wrapper, as many words as they take.
fn shell_skip_options(rest: &[String]) -> usize {
    let mut n = 0;
    while n < rest.len() && rest[n].starts_with('-') && !matches!(rest[n].as_str(), "-" | "--") {
        n += 1;
    }
    if n < rest.len() && matches!(rest[n].as_str(), "-" | "--") {
        n += 1;
    }
    n
}

/// How many words after a wrapper come before the command it runs, when the
/// word is a wrapper at all. `sudo helper` runs `helper`; `timeout 5 helper`
/// spends one word on the duration; `env FOO=1 helper` on assignments;
/// `flock /tmp/lock helper` on the lock file; `export -f helper` on the flag.
fn shell_wrapper_skip(word: &str, rest: &[String]) -> Option<usize> {
    match word {
        "sudo" | "nice" | "nohup" | "builtin" | "exec" | "xargs" | "parallel" | "watch"
        | "ionice" | "stdbuf" | "setsid" | "time" => Some(shell_skip_options(rest)),
        // `command -v foo` asks whether foo exists; it does not run it.
        "command" => {
            if rest.first().is_some_and(|token| matches!(token.as_str(), "-v" | "-V")) {
                None
            } else {
                Some(shell_skip_options(rest))
            }
        }
        "timeout" => {
            let mut n = shell_skip_options(rest);
            if rest.get(n).is_some_and(|token| token.as_bytes().first().is_some_and(|b| b.is_ascii_digit())) {
                n += 1;
            }
            Some(n)
        }
        "env" => {
            let mut n = 0;
            while n < rest.len() && (rest[n].starts_with('-') || shell_is_assignment(&rest[n])) {
                n += 1;
            }
            Some(n)
        }
        "flock" => {
            let mut n = shell_skip_options(rest);
            if n < rest.len() {
                n += 1;
            }
            Some(n)
        }
        "mapfile" | "readarray" => {
            let mut n = 0;
            while n < rest.len() && rest[n].starts_with('-') {
                if matches!(rest[n].as_str(), "-C" | "-c") {
                    return Some(n + 1);
                }
                n += 1;
            }
            None
        }
        "export" | "declare" | "typeset" | "local" | "readonly" => {
            if rest.first().is_some_and(|token| matches!(token.as_str(), "-f" | "--function")) {
                Some(1)
            } else {
                None
            }
        }
        "trap" => {
            // `trap - EXIT` clears and `trap '' INT` ignores: neither names a
            // handler function.
            if rest.first().is_some_and(|token| token == "-" || token.is_empty()) {
                None
            } else {
                Some(0)
            }
        }
        _ => None,
    }
}

/// The command words of a line: the word that opens a command, the word a
/// wrapper runs, and whatever runs inside a command substitution. Arguments
/// are not commands, so `echo helper` names `echo` alone.
fn shell_command_words(line: &str) -> Vec<String> {
    let toks = shell_tokens(line);
    let mut out = Vec::new();
    let mut expect = true;
    let mut i = 0usize;
    while i < toks.len() {
        let token = toks[i].as_str();
        if token.is_empty() {
            i += 1;
            continue;
        }
        if matches!(token, ";" | "|" | "&" | "(" | ")" | "{" | "}") {
            expect = true;
            i += 1;
            continue;
        }
        if matches!(token, "!" | "then" | "do" | "else" | "elif" | "if" | "while" | "until") {
            i += 1;
            continue;
        }
        if !expect {
            // `find . -exec helper {} \;`: the word after -exec is a command.
            if matches!(token, "-exec" | "-execdir") {
                expect = true;
            }
            i += 1;
            continue;
        }
        if shell_is_assignment(token) {
            i += 1;
            continue;
        }
        // `$cmd` is a variable, whose value the caller dispatches; it is not
        // itself a command name.
        if token.as_bytes().first() == Some(&0x24) {
            expect = false;
            i += 1;
            continue;
        }
        out.push(token.to_string());
        // `eval "build --flag"`: the argument is a command list when it is a
        // literal. A variable argument is not guessed: `eval "$var"` runs
        // whatever the variable holds, and the record does not know it.
        if token == "eval" {
            let rest: Vec<String> = toks[i + 1..].to_vec();
            if !rest.is_empty() && !rest.iter().any(|word| word.as_bytes().first() == Some(&0x24)) {
                out.extend(shell_command_words(&rest.join(" ")));
            }
            break;
        }
        // `bash -c "build"`, `sh -c 'build --flag'`: the script string is a
        // command list. A variable script is not guessed.
        if matches!(token, "bash" | "sh" | "zsh" | "dash" | "ksh") {
            if let Some(at) = toks[i + 1..].iter().position(|word| word == "-c") {
                if let Some(script) = toks.get(i + 1 + at + 1) {
                    if script.as_bytes().first() != Some(&0x24) {
                        out.extend(shell_command_words(script));
                    }
                }
                break;
            }
        }
        match shell_wrapper_skip(token, &toks[i + 1..]) {
            Some(skip) => {
                i += 1 + skip;
                expect = true;
            }
            None => {
                expect = false;
                i += 1;
            }
        }
    }
    out.extend(shell_substitution_words(line));
    out
}

/// The commands a line runs inside `$(...)` or backticks. A substitution is a
/// command list of its own, whatever position it sits in.
fn shell_substitution_words(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if !code[i] {
            i += 1;
            continue;
        }
        if bytes[i] == b'`' {
            if let Some(offset) = line[i + 1..].find('`') {
                let end = i + 1 + offset;
                out.extend(shell_command_words(&line[i + 1..end]));
                i = end + 1;
                continue;
            }
        }
        // `$(cmd)`, and `<(cmd)` / `>(cmd)` process substitution: each runs
        // a command list of its own.
        if matches!(bytes[i], 0x24 | b'<' | b'>') && bytes.get(i + 1) == Some(&b'(') {
            let mut depth = 0i32;
            let mut j = i + 1;
            while j < bytes.len() {
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 && j < bytes.len() {
                out.extend(shell_command_words(&line[i + 2..j]));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Whether a line writes a `source` / `.` statement in code position.
fn shell_has_source(line: &str) -> bool {
    let code = shell_code_mask(line);
    ["source ", "source\t", ". ", ".\t"].iter().any(|keyword| {
        line.find(keyword).is_some_and(|pos| {
            code.get(pos).copied().unwrap_or(false)
                && (pos == 0 || {
                    let before = line.as_bytes()[pos - 1];
                    !(before.is_ascii_alphanumeric() || matches!(before, b'_' | b'.' | b'/'))
                })
        })
    })
}

/// Variables that may appear in a `source` target, each with the one literal
/// value the file gives it. A second value, a command, a loop binder or an
/// expansion makes it `None`: the path is not known.
fn shell_path_variables(lines: &[&str]) -> std::collections::HashMap<String, Option<String>> {
    let mut vars: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    for line in lines {
        for token in shell_tokens(&shell_without_substitutions(line)) {
            if !shell_is_assignment(&token) {
                continue;
            }
            let Some(eq) = token.find('=') else { continue };
            let name = &token[..eq];
            let value = &token[eq + 1..];
            let literal = !value.is_empty() && !value.contains('$') && !value.contains('`') && !value.contains('(');
            let slot = vars.entry(name.to_string()).or_insert_with(|| literal.then(|| value.to_string()));
            if slot.as_deref() != literal.then_some(value) {
                *slot = None;
            }
        }
        // `for dir in a b` assigns twice, whatever the body does.
        if let Some(rest) = line.trim_start().strip_prefix("for ") {
            if let Some(name) = rest.split_whitespace().next() {
                if name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    vars.insert(name.to_string(), None);
                }
            }
        }
    }
    vars
}

/// The file a `source` / `.` statement names, when the line states it
/// statically. Script-directory idioms (`$(dirname "$0")`,
/// `${BASH_SOURCE[0]%/*}`, `${0%/*}`) are the sourcing file's own directory,
/// written `.`; a variable is its one literal value. A command, a positional
/// argument or a multiply-assigned variable leaves `None`.
fn shell_source_target(line: &str, vars: &std::collections::HashMap<String, Option<String>>) -> Option<String> {
    let toks = shell_tokens(line);
    let at = toks.iter().position(|token| token == "source" || token == ".")?;
    let arg = toks.get(at + 1)?;
    shell_static_path(arg, vars)
}

/// The path an argument states statically: script-directory idioms are `.`,
/// and a variable is its one literal value.
fn shell_static_path(arg: &str, vars: &std::collections::HashMap<String, Option<String>>) -> Option<String> {
    if arg.is_empty() {
        return None;
    }
    let mut text = shell_dirname_to_dot(arg);
    text = shell_param_dir_to_dot(&text);
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x24 {
            let (name, next) = shell_dollar_name(bytes, i);
            let Some(name) = name else { return None };
            match vars.get(&name) {
                Some(Some(value)) => out.push_str(value),
                _ => return None,
            }
            i = next;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    if out.contains('$') || out.contains('`') || out.contains('(') || out.contains(')') {
        return None;
    }
    if out.is_empty() || out.split_whitespace().count() != 1 {
        return None;
    }
    Some(out)
}

/// `$(dirname <script>)` is the script's directory: replace it with `.`.
fn shell_dirname_to_dot(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(start) = out.find("$(dirname ") {
        let Some(close) = out[start + "$(dirname ".len()..].find(')') else { break };
        let end = start + "$(dirname ".len() + close;
        let inner = out[start + "$(dirname ".len()..end].trim().trim_matches(|c: char| c == '"' || c as u32 == 39 || c as u32 == 92);
        if matches!(inner, "$0" | "${BASH_SOURCE[0]}" | "${BASH_SOURCE}" | "$BASH_SOURCE") {
            out = format!("{}.{}", &out[..start], &out[end + 1..]);
        } else {
            break;
        }
    }
    out
}

/// `${<script>%/*}` is the script's directory without its last segment:
/// replace it with `.`.
fn shell_param_dir_to_dot(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(start) = out.find("${") {
        let Some(close) = out[start + 2..].find('}') else { break };
        let end = start + 2 + close;
        let inner = &out[start + 2..end];
        let script = inner
            .strip_suffix("%/*")
            .is_some_and(|head| matches!(head, "0" | "BASH_SOURCE[0]" | "BASH_SOURCE" | "$0"));
        if script {
            out = format!("{}.{}", &out[..start], &out[end + 1..]);
        } else {
            break;
        }
    }
    out
}

/// Which lines are literal here-doc content or a here-doc delimiter: a body
/// under a quoted delimiter (`<<'EOF'`) is text, and the closing delimiter is
/// never a command. An unquoted body is shell and stays unmarked, so its
/// commands are read like any other line.
fn shell_heredoc_lines(lines: &[&str]) -> Vec<bool> {
    let mut skip = vec![false; lines.len() + 1];
    let mut active: Option<(String, bool)> = None;
    for (idx, line) in lines.iter().enumerate() {
        let number = idx + 1;
        if let Some((delimiter, quoted)) = &active {
            let body = line.trim_end_matches('\r');
            if body.trim_start_matches('\t') == delimiter || body.trim_end() == delimiter {
                skip[number] = true;
                active = None;
            } else if *quoted {
                skip[number] = true;
            }
            continue;
        }
        active = shell_heredoc_open(line);
    }
    skip
}

/// The delimiter a line opens a here-doc with, and whether it is quoted. A
/// quoted delimiter turns the body into literal text; `<<<` is a here-string,
/// not a here-doc.
fn shell_heredoc_open(line: &str) -> Option<(String, bool)> {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        // `done <<<"$list"`: past all three signs, or the last two open a body.
        if code[i] && bytes[i..].starts_with(b"<<<") {
            i += 3;
            continue;
        }
        if code[i] && bytes[i] == b'<' && bytes[i + 1] == b'<' {
            let mut j = i + 2;
            if bytes.get(j) == Some(&b'-') {
                j += 1;
            }
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            let start = j;
            let mut quoted = false;
            while j < bytes.len() && !bytes[j].is_ascii_whitespace() && !matches!(bytes[j], b';' | b'&' | b'|' | b')') {
                if matches!(bytes[j], b'\'' | b'"' | b'\\') {
                    quoted = true;
                }
                j += 1;
            }
            let raw = &line[start..j];
            let delimiter = raw.trim_matches(|c| matches!(c, '\'' | '"' | '\\'));
            if !delimiter.is_empty() {
                return Some((delimiter.to_string(), quoted));
            }
        }
        i += 1;
    }
    None
}

/// A shell variable's symbol kind: not a callable and not a type, but a name
/// that lives in the file scope and can be read.
const KIND_VARIABLE: u8 = 3;
/// The variables a line assigns at command position, or after `local`,
/// `export`, `readonly`, `declare` or `typeset`, each with whether the
/// assignment is function-local. `x=1 cmd` assigns x and still opens a
/// command; `x[i]=v` and `x+=v` are assignments to x; a `for` binder is a
/// variable too.
fn shell_variable_symbols(line: &str) -> Vec<(String, bool)> {
    // An assignment inside `$(...)`, backticks or a process substitution runs
    // in a subshell and does not define a variable of this scope.
    let toks = shell_tokens(&shell_without_substitutions(line));
    let mut out: Vec<(String, bool)> = Vec::new();
    // `for f in *; do`: f is bound for the loop body.
    if let Some(rest) = line.trim_start().strip_prefix("for ") {
        let head = rest.trim_start();
        if !head.starts_with('(') {
            if let Some(name) = head.split_whitespace().next() {
                if name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && !out.iter().any(|(seen, _)| seen == name)
                {
                    out.push((name.to_string(), true));
                }
            }
        }
    }
    let mut expect = true;
    // Some(local): the declaration keyword before the assignment.
    let mut declare: Option<bool> = None;
    // `declare -A m` / `declare -a a` declares the name that follows.
    let mut array_decl = false;
    for token in &toks {
        if matches!(token.as_str(), ";" | "|" | "&" | "(" | ")" | "{" | "}") {
            expect = true;
            declare = None;
            array_decl = false;
            continue;
        }
        if matches!(token.as_str(), "local" | "declare" | "typeset") {
            declare = Some(true);
            expect = false;
            continue;
        }
        if matches!(token.as_str(), "export" | "readonly") {
            declare = Some(false);
            expect = false;
            continue;
        }
        if declare.is_some() && token.starts_with('-') {
            // `declare -g x` makes x global even inside a function.
            if token == "-g" {
                declare = Some(false);
            }
            if token.contains('A') || token.contains('a') {
                array_decl = true;
            }
            continue;
        }
        if declare.is_some() && array_decl {
            array_decl = false;
            if token.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                let local = declare.unwrap_or(false);
                if !out.iter().any(|(seen, _)| seen == token) {
                    out.push((token.clone(), local));
                }
            }
            continue;
        }
        if let Some(name) = shell_assignment_symbol(token) {
            if expect || declare.is_some() {
                let local = declare.unwrap_or(false);
                if !out.iter().any(|(seen, _)| *seen == name) {
                    out.push((name, local));
                }
            }
            // `x=1 y=2 cmd`: the assignments leave the command position open.
            array_decl = false;
            continue;
        }
        expect = false;
        declare = None;
        array_decl = false;
    }
    out
}
/// The variable an assignment word names: `x=1`, `x+=1`, `x[i]=1`.
fn shell_assignment_symbol(word: &str) -> Option<String> {
    let eq = word.find('=')?;
    if word.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    let mut lhs = &word[..eq];
    if let Some(bracket) = lhs.find('[') {
        lhs = &lhs[..bracket];
    }
    let lhs = lhs.trim_end_matches('+');
    if lhs.is_empty()
        || !lhs.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(lhs.to_string())
}

/// Every `$x`, `${x...}`, `"$x"` read on a line, in code position. A single-
/// quoted `'$x'`, a comment and a positional parameter name nothing.
fn shell_variable_reads(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if code[i] && bytes[i] == 0x24 {
            let (name, next) = shell_param_name(bytes, i);
            if let Some(name) = name {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            i = next.max(i + 1);
            continue;
        }
        i += 1;
    }
    out
}

/// The name a `$…` at `at` reads, and the index past it. `${x:-default}`,
/// `${x#pat}` and `${x[0]}` all read x; `$1`, `$@`, `$?` and `${#x}` read no
/// variable.
fn shell_param_name(bytes: &[u8], at: usize) -> (Option<String>, usize) {
    let mut i = at + 1;
    if i >= bytes.len() {
        return (None, i);
    }
    if bytes[i] == b'{' {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j] != b'}' {
            j += 1;
        }
        let name = shell_leading_name(&bytes[i + 1..j]);
        return (name, (j + 1).min(bytes.len()));
    }
    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        return (Some(String::from_utf8_lossy(&bytes[start..i]).into_owned()), i);
    }
    (None, i + 1)
}

/// The leading identifier of a parameter expansion's inside: `x` in
/// `x:-default`, `x[0]` and `x#pat`. A `#`, `!` or digit first reads nothing.
fn shell_leading_name(inner: &[u8]) -> Option<String> {
    // `${#arr[@]}` is the length of arr: it still reads arr.
    let inner = inner.strip_prefix(b"#").unwrap_or(inner);
    let first = *inner.first()?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut i = 0;
    while i < inner.len() && (inner[i].is_ascii_alphanumeric() || inner[i] == b'_') {
        i += 1;
    }
    Some(String::from_utf8_lossy(&inner[..i]).into_owned())
}

/// Identifiers written where the shell reads text: inside strings or after a
/// comment. A word here is not a command or a variable.
fn shell_text_names(line: &str) -> std::collections::HashSet<String> {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut out = std::collections::HashSet::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if !code[i] && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            let start = i;
            while i < bytes.len() && !code[i] && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'.')) {
                i += 1;
            }
            out.insert(line[start..i].trim_matches('.').to_string());
            continue;
        }
        i += 1;
    }
    out
}

/// Identifiers the shell reads as code on a line, plus the names a `$…`
/// expansion reads (whose letters are text inside double quotes but the
/// expansion is live).
fn shell_code_names(line: &str) -> std::collections::HashSet<String> {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut out = std::collections::HashSet::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if code[i] && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            let start = i;
            while i < bytes.len() && code[i] && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'.')) {
                i += 1;
            }
            out.insert(line[start..i].trim_matches('.').to_string());
            continue;
        }
        i += 1;
    }
    // A quoted word in a wrapper position or an eval/-c script is a command
    // even though its letters sit in text; the command reader already says so.
    for name in shell_command_words(line) {
        out.insert(name);
    }
    for name in shell_variable_reads(line) {
        out.insert(name);
    }
    out
}

/// The line with every `$(...)`, backtick and `<(...)` / `>(...)` region
/// blanked. Assignments inside run in a subshell: they are not variables of
/// this scope, though the reads inside are still reads.
fn shell_without_substitutions(line: &str) -> String {
    let bytes = line.as_bytes();
    let code = shell_code_mask(line);
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if code[i] {
            let opens = (bytes[i] == 0x24 || matches!(bytes[i], b'<' | b'>')) && bytes.get(i + 1) == Some(&b'(');
            if opens {
                let mut depth = 0i32;
                let mut j = i + 1;
                while j < bytes.len() {
                    match bytes[j] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if depth == 0 && j < bytes.len() {
                    for _ in i..=j {
                        out.push(' ');
                    }
                    i = j + 1;
                    continue;
                }
            }
            if bytes[i] == b'`' {
                if let Some(offset) = line[i + 1..].find('`') {
                    let end = i + 1 + offset;
                    for _ in i..=end {
                        out.push(' ');
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

/// The argument of a `cd` on the line, when one is written.
fn shell_cd_target(line: &str) -> Option<String> {
    let toks = shell_tokens(line);
    let at = toks.iter().position(|token| token == "cd")?;
    toks[at + 1..].iter().find(|token| !token.starts_with('-')).cloned()
}

/// `base` joined with `path`, normalised: `..` cancels the segment before it
/// and a leading `..` is kept. An absolute `path` ignores `base`.
fn shell_join(base: &str, path: &str) -> String {
    if path.starts_with('/') {
        return shell_normalize(path);
    }
    if base.is_empty() {
        return shell_normalize(path);
    }
    shell_normalize(&format!("{base}/{path}"))
}

/// Collapse `.`, `..` and empty segments of a relative path.
fn shell_normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// The name a probe on the line tests: `command -v foo`, `type -f foo`,
/// `hash foo`. It is a question about foo, not a call to it.
fn shell_probe_name(line: &str) -> Option<String> {
    let toks = shell_tokens(line);
    let first = toks.first()?.as_str();
    match first {
        "command" if toks.get(1).is_some_and(|token| matches!(token.as_str(), "-v" | "-V")) => {
            toks.get(2).cloned()
        }
        "type" if toks.iter().any(|token| token == "-f") => {
            toks.iter().skip(1).find(|token| !token.starts_with('-')).cloned()
        }
        "hash" => toks.iter().skip(1).find(|token| !token.starts_with('-')).cloned(),
        _ => None,
    }
}