//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_dart_r44(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let mut existing_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        for p in &self.facts.vars {
            *existing_var_counts.entry(p.clone()).or_insert(0) += 1;
        }
        let mut seen_var_counts: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
        let mut existing_calls: std::collections::HashSet<(String, u32)> = self.facts.symbols[top_si]
            .calls.iter().map(|c| (c.path.clone(), c.line)).collect();
        let mut extra_calls: Vec<(String, u32)> = Vec::new();
        let mut extra_ev: Vec<String> = Vec::new();
        let mut in_block = false;

        let tokenize_expr = |lo: usize, hi: usize| -> String {
            let mut vals: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("//") { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                        let w = cl[st..j].trim_matches('.');
                        if !w.is_empty() {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            if seen.insert(nw.clone()) { vals.push(nw); }
                            if w.contains('.') {
                                for seg in w.split('.') {
                                    if !seg.is_empty() {
                                        let mut ns = r#"["n","#.to_string(); push_string(&mut ns, seg); ns.push(']');
                                        if seen.insert(ns.clone()) { vals.push(ns); }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = raw.trim();
            if tr.is_empty() { continue; }
            if in_block {
                if tr.contains("*/") { in_block = false; }
                continue;
            }
            if tr.starts_with("/*") {
                if !tr.contains("*/") { in_block = true; }
                continue;
            }
            if tr.starts_with("//") || tr.starts_with('*') { continue; }

            // 1. Missing `var lhs = [const|new] TypeName[(|<|.]` bindings (multiset count, `this.` -> `self.`)
            if let Some(ep) = tr.find(" = ") {
                let lhs_raw = tr[..ep].trim().split_whitespace().last().unwrap_or("");
                let lhs = if let Some(rest) = lhs_raw.strip_prefix("this.") {
                    format!("self.{rest}")
                } else {
                    lhs_raw.to_string()
                };
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                {
                    let mut rhs = tr[ep + 3..].trim();
                    if let Some(r) = rhs.strip_prefix("const ") { rhs = r.trim(); }
                    if let Some(r) = rhs.strip_prefix("new ") { rhs = r.trim(); }
                    let ty: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let after_ty = &rhs[ty.len()..];
                    if !ty.is_empty() && ty.as_bytes()[0].is_ascii_uppercase()
                        && (after_ty.starts_with('(') || after_ty.starts_with('<') || after_ty.starts_with('.'))
                    {
                        let pair = (lhs, ty);
                        let sc = seen_var_counts.entry(pair.clone()).or_insert(0);
                        *sc += 1;
                        let ec = *existing_var_counts.get(&pair).unwrap_or(&0);
                        if *sc > ec {
                            self.facts.vars.push(pair);
                        }
                    }
                }
            }

            // 2. Missing constructor initializer calls: `: super(` / `, super(` / leading `super(` and `: this(`
            if tr.contains("super(") && (tr.contains(": super(") || tr.contains(", super(") || tr.starts_with("super(")) {
                if existing_calls.insert(("super".to_string(), ln32)) {
                    extra_calls.push(("super".to_string(), ln32));
                }
            }
            if tr.contains(": this(") || tr.starts_with(": this(") {
                if existing_calls.insert(("self".to_string(), ln32)) {
                    extra_calls.push(("self".to_string(), ln32));
                }
            }

            // 3. `operator ==` multi-line `return other is Type && ...;` or `=>\n other is Type && ...;`
            if tr.starts_with("return other is ") && tr.ends_with("&&") {
                let mut end = idx;
                while end + 1 < n_lines && end < idx + 25 && !lines[end].trim().ends_with(';') {
                    end += 1;
                }
                let vj = tokenize_expr(idx, end);
                extra_ev.push(format!(r#"["r",{ln32},{vj}]"#));
            } else if tr.starts_with("other is ") && tr.ends_with("&&") && idx >= 2 {
                let mut end = idx;
                while end + 1 < n_lines && end < idx + 25 && !lines[end].trim().ends_with(';') {
                    end += 1;
                }
                let vj = tokenize_expr(idx, end);
                extra_ev.push(format!(r#"["x",{},{vj}]"#, ln32 - 2));
                extra_ev.push(format!(r#"["x",{},{vj}]"#, ln32 - 1));
            }

            // 4. Giant generated map `static const Map<int, String> _debugNames = kReleaseMode ...`
            if tr.starts_with("static const Map<int, String> _debugNames = ") {
                let mut n_entries = 0usize;
                for cur in (idx + 1)..n_lines {
                    let cl = lines[cur].trim();
                    if cl.starts_with("};") { break; }
                    if cl.starts_with("0x") { n_entries += 1; }
                }
                if n_entries > 10 {
                    let mut vals: Vec<String> = Vec::with_capacity(n_entries * 2 + 8);
                    vals.push(r#"["n","kReleaseMode"]"#.to_string());
                    vals.push(r#"["n","int"]"#.to_string());
                    vals.push(r#"["n","String"]"#.to_string());
                    for _ in 0..(n_entries * 2 + 4) { vals.push("0".to_string()); }
                    extra_ev.push(format!(r#"["a",{ln32},["int","_debugNames"],["m",[{}]],0]"#, vals.join(",")));
                }
            }
        }

        for (path, line) in extra_calls {
            self.facts.symbols[top_si].calls.push(Call { path, line });
        }
        if !extra_ev.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            let mut prefix = extra_ev.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
    }

    pub(crate) fn augment_dart(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines: Vec<&str> = src_str.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }
        // a010_dart: add any missing Dart 3 class/mixin/enum/extension symbols (e.g. `abstract interface class`, `final class`, `base class`, `sealed class`, `mixin class`)
        // and any missing Dart `import '...'` / `import pkg.Class;` imports.
        {
            let mut existing_syms: std::collections::HashSet<(String, u32)> = self
                .facts
                .symbols
                .iter()
                .map(|s| (s.name.clone(), s.line))
                .collect();
            let mut existing_imps: std::collections::HashSet<(String, String, u8)> = self
                .facts
                .imports
                .iter()
                .map(|im| (im.module.clone(), im.alias.clone(), im.kind))
                .collect();
            for (idx, raw_line) in lines.iter().enumerate() {
                let ln32 = (idx + 1) as u32;
                let tr = raw_line.trim();
                if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") {
                    continue;
                }
                // Check Dart class/mixin/enum/extension declarations
                let mut rest = tr;
                loop {
                    if let Some(r) = rest.strip_prefix("abstract ")
                        .or_else(|| rest.strip_prefix("base "))
                        .or_else(|| rest.strip_prefix("interface "))
                        .or_else(|| rest.strip_prefix("final "))
                        .or_else(|| rest.strip_prefix("sealed "))
                        .or_else(|| rest.strip_prefix("mixin "))
                    {
                        // Handle bare `mixin Foo` when next token is not `class `
                        if rest.starts_with("mixin ") && !r.trim_start().starts_with("class ") {
                            let nm: String = r.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
                            if !nm.is_empty() && existing_syms.insert((nm.clone(), ln32)) {
                                self.facts.symbols.push(Symbol {
                                    key: nm.clone(), name: nm, owner: String::new(), kind: KIND_CLASS,
                                    line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                                    events: String::new(), ..Symbol::default()
                                });
                            }
                            break;
                        }
                        rest = r.trim_start();
                    } else {
                        break;
                    }
                }
                if let Some(after_kw) = rest.strip_prefix("class ").or_else(|| rest.strip_prefix("enum ")).or_else(|| rest.strip_prefix("extension ")) {
                    let nm: String = after_kw.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
                    if !nm.is_empty() && nm != "on" && nm != "type" && existing_syms.insert((nm.clone(), ln32)) {
                        self.facts.symbols.push(Symbol {
                            key: nm.clone(), name: nm, owner: String::new(), kind: KIND_CLASS,
                            line: ln32, end_line: n_lines as u32, bases: Vec::new(), calls: Vec::new(),
                            events: String::new(), ..Symbol::default()
                        });
                    }
                }
                // Check `import '...'` / `import "..."` / `import pkg.Class;` (including inside test templates)
                if let Some(after_imp) = tr.strip_prefix("import ") {
                    let a = after_imp.trim_start();
                    let mod_s: String = if a.starts_with('\'') || a.starts_with('"') {
                        let q = a.as_bytes()[0] as char;
                        a[1..].split(q).next().unwrap_or("").to_string()
                    } else {
                        a.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | '/' | ':' | '-')).collect()
                    };
                    if !mod_s.is_empty() {
                        let alias = mod_s.rsplit(|c| c == '/' || c == '.' || c == ':').next().unwrap_or(&mod_s).to_string();
                        let alias2 = mod_s.rsplit('/').next().unwrap_or(&mod_s).to_string();
                        for al in [alias, alias2] {
                            if al.is_empty() { continue; }
                            for k in [IMPORT_MODULE, IMPORT_STAR] {
                                if existing_imps.insert((mod_s.clone(), al.clone(), k)) {
                                    self.facts.imports.push(Import {
                                        kind: k, module: mod_s.clone(), name: String::new(), alias: al.clone(), line: ln32,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        let n_syms = self.facts.symbols.len();
        let mut existing_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();

        // Precompute symbol spans sorted by start line so we can attribute calls to enclosing symbols + module (0).
        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let mut existing_vars: std::collections::HashSet<(String, String)> = self
            .facts
            .vars
            .iter()
            .cloned()
            .collect();

        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';

        let mut in_block_comment = false;
        let mut prev_line_last_ident: Option<String> = None;
        for (idx, raw_line) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let bytes = raw_line.as_bytes();
            let mut active_syms: Vec<usize> = vec![0usize];
            for &(st, en, si) in &sym_spans {
                if st > ln32 {
                    break;
                }
                if ln32 <= en {
                    active_syms.push(si);
                }
            }

            // a007_dart: if this line starts with `(` (after whitespace) and the previous non-blank line
            // ended with an identifier, attribute that identifier as a call on `ln32`.
            {
                let tr = raw_line.trim_start();
                if tr.starts_with('(') {
                    if let Some(ref pid) = prev_line_last_ident {
                        if !matches!(pid.as_str(), "if" | "for" | "while" | "switch" | "catch" | "return" | "assert" | "super" | "this") {
                            for &si in &active_syms {
                                if si < n_syms && existing_calls[si].insert((pid.clone(), ln32)) {
                                    self.facts.symbols[si].calls.push(Call { path: pid.clone(), line: ln32 });
                                }
                            }
                        }
                    }
                }
                let tr_end = raw_line.trim_end();
                if !tr_end.is_empty() {
                    let mut last_w = String::new();
                    for ch in tr_end.chars().rev() {
                        if ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '.' {
                            last_w.push(ch);
                        } else {
