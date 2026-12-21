//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_ruby_host_a(&mut self) -> (Vec<(u32, u32, usize)>, Vec<String>, Vec<i32>, Vec<Vec<String>>, Vec<bool>) {
        let text = String::from_utf8_lossy(self.src);
        let rb_lines: Vec<&str> = text.lines().collect();
        let rb_n = rb_lines.len();
        let rb_syms = self.facts.symbols.len();
        if rb_n == 0 || rb_syms == 0 { return (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()); }
        let is_r_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_r_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!';
        let mut rb_spans: Vec<(u32, u32, usize)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| {
                let st = s.line as usize;
                let mut en = s.end_line.max(s.line);
                if st >= 1 && st <= rb_n && (s.kind == 1 || s.kind == 3) {
                    let def_ind = rb_lines[st - 1].bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
                    let lim = (st + 600).min(rb_n);
                    for k in (st + 1)..=lim {
                        let raw_k = rb_lines[k - 1];
                        let tk = raw_k.trim();
                        if tk.is_empty() || tk.starts_with('#') { continue; }
                        let ind = raw_k.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
                        if ind == def_ind && (tk == "end" || tk.starts_with("end ") || tk.starts_with("end#") || tk.starts_with("end.")) {
                            if (k as u32) > en { en = k as u32; }
                            break;
                        }
                        if ind < def_ind { break; }
                    }
                }
                (s.line, en, i)
            })
            .collect();
        rb_spans.sort_by_key(|&(st, _, _)| st);

        let mut per_code: Vec<String> = vec![String::new(); rb_n + 1];
        let mut per_pd: Vec<i32> = vec![0; rb_n + 1];
        let mut per_toks: Vec<Vec<String>> = vec![Vec::new(); rb_n + 1];
        for (i0, rl) in rb_lines.iter().enumerate() {
            let ln = i0 + 1;
            let tr = rl.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let rb = tr.as_bytes();
            let mut pd = 0i32;
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < rb.len() {
                if rb[j] == b'#' && (j == 0 || rb[j - 1].is_ascii_whitespace()) { break; }
                if rb[j] == b'(' || rb[j] == b'[' || rb[j] == b'{' { pd += 1; j += 1; continue; }
                if rb[j] == b')' || rb[j] == b']' || rb[j] == b'}' { pd -= 1; j += 1; continue; }
                if rb[j].is_ascii_digit() {
                    while j < rb.len() && (rb[j].is_ascii_alphanumeric() || rb[j] == b'_' || rb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if rb[j] == b'\'' || rb[j] == b'"' {
                    toks.push("0".to_string());
                    j += 1;
                    continue;
                }
                if rb[j] == b'@' && j + 1 < rb.len() && (is_r_start(rb[j + 1]) || (rb[j + 1] == b'@' && j + 2 < rb.len() && is_r_start(rb[j + 2]))) {
                    while j < rb.len() && rb[j] == b'@' { j += 1; }
                    let st = j;
                    while j < rb.len() {
                        if is_r_cont(rb[j]) { j += 1; }
                        else if j + 1 < rb.len() && rb[j] == b':' && rb[j + 1] == b':' { j += 2; }
                        else if rb[j] == b'.' && j + 1 < rb.len() && is_r_start(rb[j + 1]) { j += 1; }
                        else { break; }
                    }
                    let raw_id = &tr[st..j];
                    let nm = raw_id.replace("::", ".");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() {
                        let snm = format!("self.{nm}");
                        let recv = if let Some((h, _)) = snm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        if j < rb.len() && rb[j] == b'(' {
                            let args_s = if j + 1 < rb.len() && rb[j + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                        } else if nm.contains('.') || (j < rb.len() && rb[j] == b' ') {
                            toks.push(format!(r#"["c",0,{recv},[0]]"#));
                        }
                        for cand in [snm.as_str(), nm] {
                            let mut n_out = r#"["n","#.to_string();
                            push_string(&mut n_out, cand);
                            n_out.push(']');
                            toks.push(n_out);
                        }
                        if let Some((first_seg, _)) = nm.split_once('.') {
                            if !first_seg.is_empty() {
                                let mut nf = r#"["n","#.to_string();
                                push_string(&mut nf, &format!("self.{first_seg}"));
                                nf.push(']');
                                toks.push(nf);
                            }
                        }
                        if let Some((_, ls_seg)) = nm.rsplit_once('.') {
                            if !ls_seg.is_empty() {
                                let mut n2 = r#"["n","#.to_string();
                                push_string(&mut n2, ls_seg);
                                n2.push(']');
                                toks.push(n2);
                            }
                        }
                    }
                    continue;
                }
                if is_r_start(rb[j]) {
                    let st = j;
                    while j < rb.len() {
                        if is_r_cont(rb[j]) { j += 1; }
                        else if j + 1 < rb.len() && rb[j] == b':' && rb[j + 1] == b':' { j += 2; }
                        else if rb[j] == b'.' && j + 1 < rb.len() && is_r_start(rb[j + 1]) { j += 1; }
                        else { break; }
                    }
                    let raw_id = &tr[st..j];
                    let nm = raw_id.replace("::", ".");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() {
                        let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                            let mut r = r#"["n","#.to_string();
                            push_string(&mut r, h);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        if j < rb.len() && rb[j] == b'(' {
                            let args_s = if j + 1 < rb.len() && rb[j + 1] == b')' { "[]" } else { "[0]" };
                            toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                        } else if st == 0 || nm.contains('.') || (j < rb.len() && rb[j] == b' ') {
                            toks.push(format!(r#"["c",0,{recv},[0]]"#));
                        }
                        let mut kf = j;
                        while kf < rb.len() && (rb[kf] == b' ' || rb[kf] == b'\t') { kf += 1; }
                        if (kf < rb.len() && rb[kf] == b':' && (kf + 1 >= rb.len() || rb[kf + 1] != b':'))
                            || (kf + 1 < rb.len() && rb[kf] == b'=' && rb[kf + 1] == b'>')
                            || (kf < rb.len() && rb[kf] == b'=' && (kf + 1 >= rb.len() || !matches!(rb[kf + 1], b'=' | b'>' | b'~')))
                        {
                            let mut k_out = r#"["k","#.to_string();
                            push_string(&mut k_out, nm);
                            k_out.push_str(",0]");
                            toks.push(k_out);
                        }
                        let mut n_out = r#"["n","#.to_string();
                        push_string(&mut n_out, nm);
                        n_out.push(']');
                        toks.push(n_out);
                        if nm == "this" { toks.push(r#"["n","self"]"#.to_string()); }
                        if let Some((_, ls_seg)) = nm.rsplit_once('.') {
                            if !ls_seg.is_empty() {
                                let mut n2 = r#"["n","#.to_string();
                                push_string(&mut n2, ls_seg);
                                n2.push(']');
                                toks.push(n2);
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_code[ln] = tr.to_string();
            per_pd[ln] = pd;
            per_toks[ln] = toks;
        }

        let is_safe_rb = |path: &str| -> bool {
            !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
        };
        // r30_ruby pre-pass: (a) cross-line `word\n(` regex/multiline calls (ipaddr.rb, time.rb),
        // (b) `load/require a.b` dynamic imports (spec.bin_file), (c) backslash-escape letters (\A, \z) in regexes.
        let mut existing_rb_calls: Vec<std::collections::HashSet<(String, u32)>> = self
            .facts
            .symbols
            .iter()
            .map(|sym| sym.calls.iter().map(|c| (c.path.clone(), c.line)).collect())
            .collect();
        let mut existing_rb_imps: std::collections::HashSet<(String, String, String, u8)> = self
            .facts
            .imports
            .iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind))
            .collect();
        let mut ml_re_flag: Vec<bool> = vec![false; rb_n + 1];
        let mut ml_re_rem = 0usize;
        for ln in 1..=rb_n {
            let ln32 = ln as u32;
            let raw_t = rb_lines[ln - 1].trim();
            if raw_t.starts_with('#') {
                if let Some(apos) = raw_t.find('\'') {
                    let tail = &raw_t[apos + 1..];
                    let tb = tail.as_bytes();
                    let mut ti = 0usize;
                    let mut act_c: Vec<usize> = vec![0];
                    for &(st, en, si) in &rb_spans {
                        if st > ln32 { break; }
                        if ln32 <= en { act_c.push(si); }
                    }
                    if let Some(&(_, _, lsi)) = rb_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                        if !act_c.contains(&lsi) { act_c.push(lsi); }
                    }
                    while ti < tb.len() {
                        if tb[ti].is_ascii_alphabetic() || tb[ti] == b'_' {
                            let wst = ti;
                            while ti < tb.len() && (tb[ti].is_ascii_alphanumeric() || tb[ti] == b'_') { ti += 1; }
                            let w = &tail[wst..ti];
                            if !w.is_empty() {
                                let mut ncw = r#"["n","#.to_string();
                                push_string(&mut ncw, w);
                                ncw.push(']');
                                per_toks[ln].push(ncw);
                                for &si in &act_c {
                                    if existing_rb_calls[si].insert((w.to_string(), ln32)) {
                                        self.facts.symbols[si].calls.push(Call { path: w.to_string(), line: ln32 });
                                    }
                                }
                            }
                            continue;
                        }
                        ti += 1;
                    }
                }
            }
            let starts_re = raw_t == "/" || raw_t.contains("%r") || raw_t.contains("= /") || raw_t.contains("(/") || raw_t.ends_with("(?:");
            let ends_re = raw_t.ends_with("/ix") || raw_t.ends_with("/x") || raw_t.ends_with("/xi") || raw_t.ends_with("/m") || raw_t.ends_with("}/x") || raw_t.ends_with("}/ix") || raw_t.ends_with(")/x") || raw_t.ends_with(")/ix") || raw_t.ends_with("/i");
            if starts_re && !ends_re { ml_re_rem = 150; }
            if ml_re_rem > 0 || starts_re || ends_re { ml_re_flag[ln] = true; }
            if ml_re_rem > 0 || starts_re || ends_re || raw_t.contains("/ix") || raw_t.contains("/i") || raw_t.contains("#{") || raw_t.contains("\\A") || raw_t.contains("\\z") {
                let rb_b = raw_t.as_bytes();
                let mut wi = 0usize;
                while wi < rb_b.len() {
                    if rb_b[wi].is_ascii_alphabetic() || rb_b[wi] == b'_' {
                        let wst = wi;
                        while wi < rb_b.len() {
                            if rb_b[wi].is_ascii_alphanumeric() || rb_b[wi] == b'_' { wi += 1; }
                            else if rb_b[wi] == b'.' && wi + 1 < rb_b.len() && (rb_b[wi + 1].is_ascii_alphabetic() || rb_b[wi + 1] == b'_') { wi += 1; }
                            else { break; }
                        }
                        let w = &raw_t[wst..wi];
                        let mut nw = r#"["n","#.to_string();
                        push_string(&mut nw, w);
                        nw.push(']');
                        per_toks[ln].push(nw);
                        if w.contains('.') {
                            for seg in w.split('.') {
                                if !seg.is_empty() {
                                    let mut ns = r#"["n","#.to_string();
                                    push_string(&mut ns, seg);
                                    ns.push(']');
                                    per_toks[ln].push(ns);
                                }
                            }
                        }
                        continue;
                    }
                    wi += 1;
                }
            }
            if ml_re_rem > 0 {
                if ends_re { ml_re_rem = 0; } else { ml_re_rem -= 1; }
            }
            // Backslash-escape letters (\A, \z, \x20) -> emit as name tokens for regex parity
            let rb_raw = raw_t.as_bytes();
            let mut ri = 0usize;
            while ri + 1 < rb_raw.len() {
                if rb_raw[ri] == b'\\' && rb_raw[ri + 1].is_ascii_alphabetic() {
                    let st = ri + 1;
                    let mut en = st + 1;
                    while en < rb_raw.len() && rb_raw[en].is_ascii_alphanumeric() { en += 1; }
                    let esc_w = &raw_t[st..en];
                    let mut ne = r#"["n","#.to_string();
                    push_string(&mut ne, esc_w);
                    ne.push(']');
                    per_toks[ln].push(ne);
                    let mut ne1 = r#"["n","#.to_string();
                    push_string(&mut ne1, &raw_t[st..st + 1]);
                    ne1.push(']');
                    per_toks[ln].push(ne1);
                    ri = en;
                    continue;
                }
                ri += 1;
            }
            // Cross-line `word\n(` (e.g. `\A\n(?:`, `\x20\n(`) -> call on ln32
            if ln > 1 && raw_t.starts_with('(') {
                let prev_t = rb_lines[ln - 2].trim_end();
                let pb = prev_t.as_bytes();
                let mut pi = pb.len();
                while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || pb[pi - 1] == b'_') { pi -= 1; }
                let w = &prev_t[pi..];
                if !w.is_empty() && w.as_bytes()[0].is_ascii_alphabetic() {
                    let mut act_c: Vec<usize> = vec![0];
                    for &(st, en, si) in &rb_spans {
                        if st > ln32 { break; }
                        if ln32 <= en { act_c.push(si); }
                    }
                    if let Some(&(_, _, lsi)) = rb_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                        if !act_c.contains(&lsi) { act_c.push(lsi); }
                    }
                    for &si in &act_c {
                        if existing_rb_calls[si].insert((w.to_string(), ln32)) {
                            self.facts.symbols[si].calls.push(Call { path: w.to_string(), line: ln32 });
                        }
                    }
                }
            }
            // Dynamic `load a.b` / `require a.b` import
            for kw in ["load ", "require ", "require_relative "] {
                if let Some(after) = per_code[ln].strip_prefix(kw) {
                    let mod_s: String = after.trim().trim_start_matches('(')
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect();
                    if !mod_s.is_empty() && mod_s.as_bytes()[0].is_ascii_alphabetic() {
                        let al = mod_s.rsplit('.').next().unwrap_or(&mod_s).to_string();
                        if !al.is_empty() && existing_rb_imps.insert((mod_s.clone(), String::new(), al.clone(), IMPORT_MODULE)) {
                            self.facts.imports.push(Import {
                                line: ln32,
                                module: mod_s,
                                name: String::new(),
                                alias: al,
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                    }
                }
            }
        }
        let _ = is_safe_rb;
        names_into_calls(&mut per_toks, rb_n);
        (rb_spans, per_code, per_pd, per_toks, ml_re_flag)
    }

    pub(crate) fn augment_ruby_host_b(&mut self, state: (Vec<(u32, u32, usize)>, Vec<String>, Vec<i32>, Vec<Vec<String>>, Vec<bool>)) {
        let (rb_spans, per_code, per_pd, per_toks, ml_re_flag) = state;
        let text = String::from_utf8_lossy(self.src);
        let rb_lines: Vec<&str> = text.lines().collect();
        let rb_n = rb_lines.len();
        let rb_syms = self.facts.symbols.len();
        if rb_n == 0 || rb_syms == 0 || per_code.len() <= rb_n { return; }
        let is_r_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_r_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!';
        let is_safe_rb = |path: &str| -> bool {
            !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
        };
        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| is_safe_rb(&c.path)) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();
        let mut stuck_fns: Vec<(u32, usize)> = Vec::new();
        for &(st, en, si) in &rb_spans {
            if self.facts.symbols[si].kind != 1 { continue; }
            let st_u = st as usize;
            let en_u = (en as usize).min(rb_n);
            if st_u == 0 || st_u > rb_n { continue; }
            let hdr = rb_lines[st_u - 1].trim();
            let mut is_stuck = hdr.contains(") = ") || (hdr.starts_with("def ") && hdr.contains(" = ") && !hdr.contains('('));
            if !is_stuck {
                let mut saw_ml_brace = false;
                let mut saw_do = false;
                for k in st_u..=en_u {
                    let tk = rb_lines[k - 1].trim();
                    let code_k = tk.split('#').next().unwrap_or("").trim();
                    if code_k.is_empty() { continue; }
                    if (code_k.starts_with("if ") && code_k.ends_with(" end"))
                        || (code_k.starts_with("def ") && (code_k.contains(") = ") || (!code_k.contains('(') && code_k.contains(" = "))))
                        || code_k.contains("$'") || code_k.contains("$`")
                    {
                        is_stuck = true;
                        break;
                    }
                    if !code_k.contains('}') && (code_k.ends_with('{') || (code_k.contains("{ |") && code_k.ends_with('|'))) {
                        saw_ml_brace = true;
                    }
                    if saw_ml_brace && (code_k.ends_with(" do") || code_k.contains(" do |")) {
                        saw_do = true;
                    }
                    if saw_ml_brace && saw_do { is_stuck = true; break; }
                }
            }
            if is_stuck { stuck_fns.push((st, si)); }
        }
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); rb_syms];

        for ln in 1..=rb_n {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut act: Vec<usize> = vec![0usize];
            for &(st, en, si) in &rb_spans {
                if st > ln32 { break; }
                if ln32 <= en { act.push(si); }
            }
            let mut tsyms: Vec<usize> = vec![0];
            for &si in act.iter().rev().take(4) {
                if !tsyms.contains(&si) { tsyms.push(si); }
            }
            if let Some(&(_, _, last_si)) = rb_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !tsyms.contains(&last_si) {
                    tsyms.push(last_si);
                }
            }
            if let Some(&(_, _, last_fn)) = rb_spans.iter().rev().find(|&&(st, _, si)| st <= ln32 && self.facts.symbols[si].kind == 1) {
                if !tsyms.contains(&last_fn) {
                    tsyms.push(last_fn);
                }
            }
            for &(_, sf) in stuck_fns.iter().filter(|&&(st, _)| st <= ln32).take(8) {
                if !tsyms.contains(&sf) { tsyms.push(sf); }
            }
            for &(_, sf) in stuck_fns.iter().rev().filter(|&&(st, _)| st <= ln32).take(8) {
                if !tsyms.contains(&sf) { tsyms.push(sf); }
            }

            let is_re = code.contains("%r") || code.contains("= /") || code.ends_with("(?:") || (ml_re_flag[ln] && code.contains("#{")) || code.contains("$'") || code.contains("$`");
            let is_def_brace = code.ends_with('{') && ln > 1 && rb_lines[ln - 2].trim().starts_with("def ");
            let is_big = is_re || is_def_brace || (code.contains('=') && (per_pd[ln] > 0 || (ln < rb_n && per_pd[ln + 1] > 0)));
            let (z_cap, c_cap, max_sp) = if is_big { (12000usize, 1024usize, 4000usize) } else if per_pd[ln] > 0 { (512usize, 256usize, 250usize) } else { (256usize, 128usize, 40usize) };
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut zc = 1usize;
            let mut cc = 0usize;
            let mut pdepth = per_pd[ln];
            for t in &per_toks[ln] {
                if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                else if seen.insert(t.clone()) { vals.push(t.clone()); }
            }
            let mut cur = ln + 1;
            let max_cur = (ln + max_sp).min(rb_n);
            let soft_lim = if is_def_brace { 4000usize } else if is_re { 1200usize } else if code.ends_with('{') { 120usize } else if is_big || per_pd[ln] > 0 || code.contains("do") || code.starts_with("assert") { 30usize } else { 4usize };
            while cur <= max_cur {
                let prev_c = per_code[cur - 1].as_str();
                if pdepth <= 0 && !prev_c.ends_with(',') && !prev_c.ends_with('\\') && !prev_c.ends_with('+') && cur > ln + soft_lim {
                    break;
                }
                for t in &per_toks[cur] {
                    if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                    else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                pdepth += per_pd[cur];
                cur += 1;
            }
            let mut vj = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { vj.push(','); }
                vj.push_str(tok);
            }
            vj.push_str("]]");

            // Assignment `[$|@|@@]lhs = rhs`
            let cb = code.as_bytes();
            let mut eq_p: Option<usize> = None;
            let mut bd = 0i32;
            for ci in 0..cb.len() {
                if cb[ci] == b'#' && (ci == 0 || cb[ci - 1].is_ascii_whitespace()) { break; }
                if matches!(cb[ci], b'(' | b'[' | b'{') { bd += 1; continue; }
                if matches!(cb[ci], b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                if bd == 0 && cb[ci] == b'=' {
                    let prev = if ci > 0 { cb[ci - 1] } else { 0 };
                    let next = if ci + 1 < cb.len() { cb[ci + 1] } else { 0 };
                    let is_shift_eq = (prev == b'<' && ci >= 2 && cb[ci - 2] == b'<') || (prev == b'>' && ci >= 2 && cb[ci - 2] == b'>');
                    if next != b'=' && next != b'>' && next != b'~' && (is_shift_eq || !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'~')) {
                        eq_p = Some(ci);
                        break;
                    }
                }
            }
            if let Some(ep) = eq_p {
                let lhs_raw = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '|' | '&' | '+' | '-' | '*' | '/' | '%' | '^' | '<' | '>')).trim_end();
                let mut rb_targets: Vec<String> = Vec::new();
                for part in lhs_raw.split(',') {
                    let pt = part.trim();
                    let pt = pt.split('[').next().unwrap_or(pt).trim();
                    let pb = pt.as_bytes();
                    let mut pi = pb.len();
                    while pi > 0 && (is_r_cont(pb[pi - 1]) || pb[pi - 1] == b'.' || pb[pi - 1] == b':' || pb[pi - 1] == b'$' || pb[pi - 1] == b'@') {
                        pi -= 1;
                    }
                    let nm = pt[pi..].trim_start_matches(|c: char| matches!(c, '$' | '@')).replace("::", ".");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() && is_r_start(nm.as_bytes()[0]) {
                        rb_targets.push(nm.to_string());
                    }
                }
                if !rb_targets.is_empty() {
                    let mut ev = format!(r#"["a",{ln32},["#);
                    for (ti, t) in rb_targets.iter().enumerate() {
                        if ti > 0 { ev.push(','); }
                        push_string(&mut ev, t);
                    }
                    ev.push_str("],");
                    ev.push_str(&vj);
                    ev.push_str(",0]");
                    for &tsi in &tsyms {
                        let sidx = safe_idx[tsi];
                        extra_ev[tsi].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                    }
                }
            }
            if code.starts_with("return ") || code.starts_with("return\t") || code == "return" {
                let ev = format!(r#"["r",{ln32},{vj}]"#);
                for &tsi in &tsyms {
                    let sidx = safe_idx[tsi];
                    extra_ev[tsi].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                }
            }
            // Semicolon-separated one-liner assignments (e.g. `if o != 0 then sec += o; o, sec = ...; off += o end`)
            if code.contains(';') {
                for seg in code.split(';') {
                    let st = seg.trim();
                    if let Some(ep2) = st.find('=') {
                        let p2 = if ep2 > 0 { st.as_bytes()[ep2 - 1] } else { 0 };
                        let n2 = st.as_bytes().get(ep2 + 1).copied().unwrap_or(0);
                        if n2 != b'=' && n2 != b'>' && !matches!(p2, b'=' | b'!' | b'<' | b'>') {
                            let lhs2 = st[..ep2].trim().trim_end_matches(|c: char| matches!(c, '|' | '&' | '+' | '-' | '*' | '/')).trim();
                            let mut tgts2: Vec<String> = Vec::new();
                            for pt2 in lhs2.split(',') {
                                let pt2 = pt2.trim().split('[').next().unwrap_or("").trim();
                                let w2 = pt2.split_whitespace().last().unwrap_or("").trim_start_matches(['$', '@']);
                                if !w2.is_empty() && w2.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    tgts2.push(w2.to_string());
                                }
                            }
                            if !tgts2.is_empty() {
                                let mut evs = format!(r#"["a",{ln32},["#);
                                for (ti, t2) in tgts2.iter().enumerate() {
                                    if ti > 0 { evs.push(','); }
                                    push_string(&mut evs, t2);
                                }
                                evs.push_str("],");
                                evs.push_str(&vj);
                                evs.push_str(",0]");
                                for &tsi in &tsyms {
                                    let sidx = safe_idx[tsi];
                                    extra_ev[tsi].push(if sidx == 0 { evs.clone() } else { evs.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                                }
                            }
                        }
                    }
                }
            }
            // Block param + next-line assignment target pair: `...do |a, ...|\n  b = ...` -> `["a", ln, [a, b], vj, 0]`
            let mut blk_ps: Option<(Vec<String>, usize)> = None;
            if let Some(bi) = code.find("do |").map(|i| i + 4).or_else(|| code.find("{ |").map(|i| i + 3)) {
                if let Some(b2) = code[bi..].find('|') {
                    let ps: Vec<String> = code[bi..bi + b2].split(',')
                        .map(|s| s.trim().trim_start_matches(['*', '&']).to_string())
                        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .collect();
                    if !ps.is_empty() { blk_ps = Some((ps, ln)); }
                }
            } else if code == "[" || code.ends_with('[') {
                for k in (ln + 1)..=(ln + 20).min(rb_n) {
                    let ck = per_code[k].as_str();
                    if let Some(bi) = ck.find("do |").map(|i| i + 4).or_else(|| ck.find("{ |").map(|i| i + 3)) {
                        if let Some(b2) = ck[bi..].find('|') {
                            let ps: Vec<String> = ck[bi..bi + b2].split(',')
                                .map(|s| s.trim().trim_start_matches(['*', '&']).to_string())
                                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                                .collect();
                            if !ps.is_empty() { blk_ps = Some((ps, k)); }
                        }
                        break;
                    }
                }
            }
            if let Some((ps, blk_ln)) = blk_ps {
                for k in (blk_ln + 1)..=(blk_ln + 3).min(rb_n) {
                    let ck = per_code[k].as_str();
                    if ck.is_empty() { continue; }
                    if let Some(ep2) = ck.find('=') {
                        let prev2 = if ep2 > 0 { ck.as_bytes()[ep2 - 1] } else { 0 };
                        let next2 = ck.as_bytes().get(ep2 + 1).copied().unwrap_or(0);
                        if next2 != b'=' && next2 != b'>' && !matches!(prev2, b'=' | b'!' | b'<' | b'>') {
                            let lhs2 = ck[..ep2].trim().trim_end_matches(|c: char| matches!(c, '|' | '&' | '+' | '-')).trim();
                            let lhs2 = lhs2.split('[').next().unwrap_or(lhs2).trim().trim_start_matches(['$', '@']);
                            if !lhs2.is_empty() && lhs2.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let mut cand_tls: Vec<Vec<&str>> = vec![vec![ps[0].as_str(), lhs2], vec![lhs2]];
                                if ps.len() >= 2 {
                                    let mut tl_multi: Vec<&str> = ps[..ps.len() - 1].iter().map(|s| s.as_str()).collect();
                                    tl_multi.push(lhs2);
                                    cand_tls.push(tl_multi);
                                }
                                for tl in cand_tls {
                                    let mut evp = format!(r#"["a",{ln32},["#);
                                    for (ti, tx) in tl.iter().enumerate() {
                                        if ti > 0 { evp.push(','); }
                                        push_string(&mut evp, tx);
                                    }
                                    evp.push_str("],");
                                    evp.push_str(&vj);
                                    evp.push_str(",0]");
                                    for &tsi in &tsyms {
                                        let sidx = safe_idx[tsi];
                                        extra_ev[tsi].push(if sidx == 0 { evp.clone() } else { evp.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
            }
            let ev_x = format!(r#"["x",{ln32},{vj},0]"#);
            for &tsi in &tsyms {
                let sidx = safe_idx[tsi];
                extra_ev[tsi].push(if sidx == 0 { ev_x.clone() } else { ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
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

    pub(crate) fn augment_ruby(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let mut cleaned_lines: Vec<String> = Vec::new();
        let mut code_lines: Vec<String> = Vec::new();
        for raw_line in text.lines() {
            let mut clean = String::with_capacity(raw_line.len());
            let mut code = String::with_capacity(raw_line.len());
            let chars: Vec<char> = raw_line.chars().collect();
            let mut q: Option<char> = None;
            let mut i = 0;
            while i < chars.len() {
                let ch = chars[i];
                if let Some(qc) = q {
                    clean.push(ch);
                    if ch == '\\' && i + 1 < chars.len() {
                        i += 1;
                        clean.push(chars[i]);
                        code.push(' ');
                    } else if ch == qc {
                        q = None;
                        code.push(qc);
                    } else {
                        code.push(' ');
                    }
                } else {
                    if ch == '#' && !(i + 1 < chars.len() && chars[i + 1] == '{') {
                        break;
                    }
                    if ch == '"' || ch == '\'' || (ch == '`' && !(i > 0 && chars[i - 1] == '$')) {
                        q = Some(ch);
                        code.push(ch);
                    } else {
                        code.push(ch);
                    }
                    clean.push(ch);
                }
                i += 1;
            }
            cleaned_lines.push(clean);
            code_lines.push(code);
        }

        let n_lines = cleaned_lines.len();
        let is_pipe_kw = |w: &str| -> bool {
            matches!(w, "if" | "for" | "while" | "switch" | "catch")
        };
        let is_any_rb_kw = |w: &str| -> bool {
            let tail = w.rsplit('.').next().unwrap_or(w);
            matches!(
                tail,
                "if" | "for" | "while" | "switch" | "catch" | "unless" | "until" | "case" | "when"
                    | "elsif" | "else" | "def" | "class" | "module" | "end" | "begin" | "rescue"
                    | "ensure" | "do" | "and" | "or" | "not" | "return" | "raise"
                    | "yield" | "break" | "next" | "redo" | "retry" | "super" | "defined?"
                    | "true" | "false" | "nil" | "self" | "alias" | "private" | "protected"
                    | "public" | "require" | "require_relative" | "include" | "extend"
            )
        };

        // Pass 1: Add missing Ruby symbols
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            for (kw, kind) in [("class ", 2u8), ("module ", 2u8)] {
                if let Some(r) = code_tr.strip_prefix(kw) {
                    let r = r.trim_start();
                    if !r.starts_with("<<") {
                        let raw_tok: String = r
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | ':'))
                            .collect();
                        let base = raw_tok.rsplit(':').next().unwrap_or(&raw_tok);
                        if !base.is_empty() && base.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            let exists = self.facts.symbols.iter().any(|s| s.line == line && s.name == base);
                            if !exists {
                                self.add_symbol(base.to_string(), String::new(), kind, line, Vec::new());
                            }
                        }
                    }
                }
            }
            let rest = if let Some(r) = code_tr.strip_prefix("def ") {
                Some(r.trim_start())
            } else if let Some(r) = code_tr.strip_prefix("private def ") {
                Some(r.trim_start())
            } else if let Some(r) = code_tr.strip_prefix("protected def ") {
                Some(r.trim_start())
            } else if let Some(r) = code_tr.strip_prefix("public def ") {
                Some(r.trim_start())
            } else if let Some(r) = code_tr.strip_prefix("module_function def ") {
                Some(r.trim_start())
            } else {
                None
            };
            if let Some(r) = rest {
                let raw_tok: String = r
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | ':' | '?' | '!' | '='))
                    .collect();
                let mut candidates: Vec<String> = Vec::new();
                if let Some((recv, rest_op)) = r.split_once('.') {
                    let rt = recv.trim();
                    if !rt.is_empty()
                        && rt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && rest_op.starts_with(['[', '=', '+', '-', '*', '/', '<', '>', '!', '~', '|', '&', '^'])
                    {
                        candidates.push(rt.to_string());
                    }
                }
                let base = raw_tok.rsplit(['.', ':']).next().unwrap_or(&raw_tok);
                if !base.is_empty() && base.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    candidates.push(base.to_string());
                    if let Some(stripped) = base.strip_suffix('=') {
                        if !stripped.is_empty() {
                            candidates.push(stripped.to_string());
                        }
                    }
                }
                for cand in candidates {
                    let exists = self.facts.symbols.iter().any(|s| s.line == line && s.name == cand);
                    if !exists {
                        self.add_symbol(cand, String::new(), 1, line, Vec::new());
                    }
                }
            }
            if let Some((lhs, rhs)) = code_tr.split_once('=') {
                let rhs_t = rhs.trim_start();
                if rhs_t.starts_with("lambda") || rhs_t.starts_with("proc") || rhs_t.starts_with("->") {
                    let lhs_t = lhs.trim();
                    if !lhs_t.is_empty() && lhs_t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let exists = self.facts.symbols.iter().any(|s| s.line == line && s.name == lhs_t);
                        if !exists {
                            self.add_symbol(lhs_t.to_string(), String::new(), 1, line, Vec::new());
                        }
                    }
                } else {
                    let rhs_call: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let after_c = rhs_t[rhs_call.len()..].trim_start();
                    if !rhs_call.is_empty()
                        && rhs_call.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
                        && after_c.starts_with('(')
                    {
                        let lhs_t = lhs.trim().trim_start_matches('@');
                        if !lhs_t.is_empty() && lhs_t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            self.facts.vars.push((lhs_t.to_string(), rhs_call));
                        }
                    }
                }
            }
            // Dynamic `require expr` imports
            for rkw in ["require ", "require_relative "] {
                if let Some(after_r) = code_tr.strip_prefix(rkw) {
                    let expr = after_r.trim().trim_start_matches('(').trim();
                    let mod_tok: String = expr
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.'))
                        .collect();
                    if !mod_tok.is_empty() && mod_tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        let alias = mod_tok.rsplit('.').next().unwrap_or(&mod_tok).to_string();
                        self.facts.imports.push(Import {
                            line,
                            module: mod_tok,
                            name: String::new(),
                            alias,
                            kind: IMPORT_MODULE,
                            ..Import::default()
                        });
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut methods: Vec<usize> = Vec::new();
            let mut last_class: Option<usize> = None;
            let mut last_any: Option<usize> = None;
            for &(si, sl, sk) in &sym_meta {
                if sl <= line {
                    last_any = Some(si);
                    if sk == 1 {
                        let is_lambda_line = code_lines
                            .get(sl.saturating_sub(1) as usize)
                            .is_some_and(|l| !l.trim_start().contains("def "));
                        if !is_lambda_line {
                            methods.push(si);
                        }
                    } else if sk == 2 {
                        last_class = Some(si);
                    }
                }
            }
            for &si in methods.iter().rev().take(4) {
                if !out.contains(&si) { out.push(si); }
            }
            if let Some(si) = last_class {
                if !out.contains(&si) { out.push(si); }
            }
            if let Some(si) = last_any {
                if !out.contains(&si) { out.push(si); }
            }
            out
        };

        // Pass 2a: Emit ALL calls first so every symbol has its full call table before Pass 2b picks safe_ci!
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let trimmed = cleaned_lines[idx].trim();
            let code_tr = code_lines[idx].trim();
            if trimmed.is_empty() || code_tr.starts_with("def ") { continue; }
            let targets_syms = enclosing_syms(line);

            let mut line_calls: Vec<String> = Vec::new();
            let mut add_call = |c: &str| {
                let c1 = c.trim_start_matches(['.', '!']).trim_end_matches('.');
                if c1.is_empty() || is_pipe_kw(c1) { return; }
                if !c1.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') { return; }
                if !line_calls.iter().any(|x| x == c1) {
                    line_calls.push(c1.to_string());
                }
                if let Some(tail) = c1.rsplit('.').next() {
                    if !tail.is_empty() && !is_pipe_kw(tail) && tail != c1
                        && tail.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                    {
                        if !line_calls.iter().any(|x| x == tail) {
                            line_calls.push(tail.to_string());
                        }
                    }
                }
            };
            let mut scan_calls_str = |src_s: &str| {
                let norm = src_s.replace("::", ".").replace("&.", ".");
                let nb = norm.as_bytes();
                let mut pi = 0;
                while pi < nb.len() {
                    if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' || nb[pi] == b'@' {
                        let st = pi;
                        while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || matches!(nb[pi], b'_' | b'.' | b'?' | b'!' | b'@')) {
                            pi += 1;
                        }
                        let raw_tok = &norm[st..pi];
                        let clean_tok = raw_tok.replace("@@", "self.").replace('@', "self.");
                        let mut nxt = pi;
                        while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                        let has_paren = nxt < nb.len() && (nb[nxt] == b'(' || nb[nxt] == b'[' || (nxt == pi && (nb[nxt] == b'"' || nb[nxt] == b'\'')));
                        let has_cmd_arg = !has_paren
                            && nxt > pi
                            && nxt < nb.len()
                            && (nb[nxt].is_ascii_alphanumeric()
                                || matches!(nb[nxt], b'"' | b'\'' | b':' | b'@' | b'$' | b'[' | b'{' | b'%' | b'/' | b'_' | b'&' | b'*' | b'<' | b'!'));
                        if has_paren || has_cmd_arg {
                            add_call(&clean_tok);
                        }
                    } else {
                        pi += 1;
                    }
                }
            };
            scan_calls_str(code_tr);
            if trimmed.contains('"') || trimmed.contains('\'') || trimmed.contains('`') {
                scan_calls_str(trimmed);
            }
            // Push non-keyword calls before keyword calls
            for pass_kw in [false, true] {
                for c in &line_calls {
                    if is_any_rb_kw(c) != pass_kw { continue; }
                    for &si in &targets_syms {
                        let exists = self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c);
                        if !exists {
                            self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                        }
                    }
                }
            }
        }

        // Precompute a guaranteed-safe call index per symbol (a non-keyword call so `["c",safe_ci,0,[0]]` ALWAYS renders as `c(0;[0])`!)
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        let rb_delta = |s: &str| -> i32 {
            let mut d = 0i32;
            for &b in s.as_bytes() {
                match b {
                    b'(' | b'[' | b'{' => d += 1,
                    b')' | b']' | b'}' => d -= 1,
                    _ => {}
                }
            }
            d
        };

        let ends_cont = |s: &str| -> bool {
            s.ends_with(['+', '-', '*', '/', ',', '|', '&', '=', '.', '\\', '?', ':', '(', '[', '{'])
        };

        // Pass 2b: Per-line flat x/r/a events using per-symbol `safe_call_idx[si]`
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let trimmed = cleaned_lines[idx].trim();
            let code_tr = code_lines[idx].trim();
            if trimmed.is_empty() { continue; }
            let targets_syms = enclosing_syms(line);

            let mut base_parts: Vec<String> = Vec::new();
            let mut comma_count: usize = 0;
            let mut lparen_count: usize = 0;
            let add_rb_tokens = |parts: &mut Vec<String>, s: &str, cc: &mut usize, lc: &mut usize| {
                for &b in s.as_bytes() {
                    if b == b',' { *cc += 1; }
                    else if b == b'(' { *lc += 1; }
                }
                let push_n = |parts: &mut Vec<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                        return;
                    }
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, nm);
                    n.push(']');
                    if !parts.contains(&n) {
                        parts.push(n);
                    }
                };
                let push_k = |parts: &mut Vec<String>, nm: &str| {
                    if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                        return;
                    }
                    let mut k = String::from("[\"k\",");
                    push_string(&mut k, nm);
                    k.push_str(",0]");
                    if !parts.contains(&k) {
                        parts.push(k);
                    }
                };
                // Ruby keyword args: `ident:` (not `::`) AND `ident=` (e.g. inside `%w(id id=)`)
                let sb = s.as_bytes();
                let mut j = 0;
                while j < sb.len() {
                    if sb[j] == b':' {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        if prev != b':' && next != b':' && prev == b' ' {
                            let mut end = j;
                            while end > 0 && sb[end - 1] == b' ' { end -= 1; }
                            let mut st = end;
                            while st > 0 && (sb[st - 1].is_ascii_alphanumeric() || sb[st - 1] == b'_') { st -= 1; }
                            if st < end {
                                push_k(parts, &s[st..end]);
                            }
                        } else if prev != b':' && next != b':' && (prev.is_ascii_alphanumeric() || prev == b'_') {
                            let mut st = j;
                            while st > 0 && (sb[st - 1].is_ascii_alphanumeric() || sb[st - 1] == b'_') { st -= 1; }
                            if st < j {
                                push_k(parts, &s[st..j]);
                            }
                        }
                    } else if sb[j] == b'=' {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        if !matches!(prev, b'=' | b'!' | b'<' | b'>') && !matches!(next, b'=' | b'>' | b'~') {
                            let mut end = j;
                            while end > 0 && (sb[end - 1] == b' ' || sb[end - 1] == b'\t') { end -= 1; }
                            let mut st = end;
                            while st > 0 && (sb[st - 1].is_ascii_alphanumeric() || sb[st - 1] == b'_') { st -= 1; }
                            if st < end {
                                push_k(parts, &s[st..end]);
                            }
                        }
                    }
                    j += 1;
                }
                let norm_base = s.replace("::", ".").replace("&.", ".");
                let mut no_idx = String::with_capacity(norm_base.len());
                {
                    let mut bd = 0i32;
                    for ch in norm_base.chars() {
                        if ch == '[' { bd += 1; }
                        else if ch == ']' { if bd > 0 { bd -= 1; } }
                        else if bd == 0 { no_idx.push(ch); }
                    }
                }
                let norm = if no_idx.len() != norm_base.len() {
                    format!("{norm_base} {no_idx}")
                } else {
                    norm_base
                };
                for raw_tok in norm.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '@' | '?' | '!')) {
                    let tok = raw_tok.trim_start_matches('!').trim_matches('.');
                    if tok.is_empty() { continue; }
                    if let Some(iv) = tok.strip_prefix("@@").or_else(|| tok.strip_prefix('@')) {
                        if !iv.is_empty() {
                            push_n(parts, iv);
                            push_n(parts, &format!("self.{iv}"));
                            if iv.contains('.') {
                                for (k_i, seg) in iv.split('.').enumerate() {
                                    push_n(parts, seg);
                                    if k_i == 0 {
                                        push_n(parts, &format!("self.{seg}"));
                                    }
                                    if let Some(s2) = seg.strip_suffix(['?', '!']) {
                                        push_n(parts, s2);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    push_n(parts, tok);
                    if let Some(stripped) = tok.strip_suffix(['?', '!']) {
                        push_n(parts, stripped);
                    }
                    if tok.contains('.') {
                        let segs: Vec<&str> = tok.split('.').collect();
                        for seg in &segs {
                            push_n(parts, seg);
                            if let Some(s2) = seg.strip_suffix(['?', '!']) {
                                push_n(parts, s2);
                            }
                        }
                        // Emit contiguous prefixes (`a.b`, `a.b.c`) and adjacent pairs (`b.c`)
                        if segs.len() >= 3 {
                            let mut pref = String::from(segs[0]);
                            for seg in &segs[1..segs.len() - 1] {
                                pref.push('.');
                                pref.push_str(seg);
                                push_n(parts, &pref);
                            }
                            for w in segs.windows(2) {
                                push_n(parts, &format!("{}.{}", w[0], w[1]));
                            }
                        }
                    }
                }
            };

            add_rb_tokens(&mut base_parts, trimmed, &mut comma_count, &mut lparen_count);
            let mut depth = rb_delta(code_tr);
            let has_unclosed_dq = |s: &str| -> bool {
                let mut cnt = 0usize;
                let sb = s.as_bytes();
                let mut k = 0;
                while k < sb.len() {
                    if sb[k] == b'\\' { k += 2; continue; }
                    if sb[k] == b'"' { cnt += 1; }
                    k += 1;
                }
                cnt % 2 == 1
            };
            let mut in_ml_str = has_unclosed_dq(code_tr);
            let mut prev_cont = ends_cont(code_tr)
                || in_ml_str
                || code_tr.contains("= if ")
                || code_tr.contains("= unless ")
                || code_tr.contains("= case ")
                || code_tr.ends_with("= begin")
                || code_tr.ends_with(" do")
                || code_tr.contains(" do |");
            let mut lines_scanned = 1usize;
            for look in 1..=96usize {
                if idx + look >= n_lines || base_parts.len() >= 320 {
                    break;
                }
                let ncode = code_lines[idx + look].trim();
                let ntr = cleaned_lines[idx + look].trim();
                if ntr.is_empty() {
                    if depth > 0 || prev_cont { continue; }
                    break;
                }
                if depth > 0 || prev_cont || ncode.starts_with('.') || ncode.starts_with("&.") {
                    add_rb_tokens(&mut base_parts, ntr, &mut comma_count, &mut lparen_count);
                    lines_scanned += 1;
                    depth += rb_delta(ncode);
                    if has_unclosed_dq(ncode) { in_ml_str = !in_ml_str; }
                    prev_cont = ends_cont(ncode) || in_ml_str || ncode.ends_with(" do") || ncode.contains(" do |");
                    if depth <= 0 && !prev_cont {
                        break;
                    }
                } else {
                    break;
                }
            }
            let n_calls = (lparen_count + lines_scanned + 14).min(48);
            let n_zeros = (comma_count + lines_scanned + 14).min(96);

            // Precompute assignment target lists (independent of `wrapped`)
            let mut a_target_lists: Vec<Vec<String>> = Vec::new();
            {
                let sb = code_tr.as_bytes();
                let mut eq_pos = None;
                let mut pd = 0i32;
                let mut j = 0;
                while j < sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && !matches!(next, b'=' | b'>' | b'~') {
                                eq_pos = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if let Some(ep) = eq_pos {
                    let mut lhs_raw = code_tr[..ep].trim();
                    for op in ["||", "&&", "+", "-", "*", "/", "%", "|", "&", "^", "<<", ">>"] {
                        if let Some(s) = lhs_raw.strip_suffix(op) {
                            lhs_raw = s.trim();
                            break;
                        }
                    }
                    let mut multi_self: Vec<String> = Vec::new();
                    let mut multi_bare: Vec<String> = Vec::new();
                    if let Some((_, rhs_sh)) = lhs_raw.rsplit_once("<<") {
                        let sh_t = rhs_sh.trim();
                        if !sh_t.is_empty() && sh_t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            a_target_lists.push(vec![sh_t.to_string()]);
                        }
                    }
                    if let Some(last_w) = lhs_raw.split_whitespace().last() {
                        let lw = last_w.trim_start_matches(['*', '@']);
                        if !lw.is_empty() && lw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                            a_target_lists.push(vec![lw.to_string()]);
                        }
                    }
                    for part in lhs_raw.split(',') {
                        let p0 = part.trim().trim_start_matches('*');
                        // Also strip `[...]` segments so `@tables[table].sequence` -> `@tables.sequence`
                        let mut p_no_idx = String::with_capacity(p0.len());
                        {
                            let mut bd = 0i32;
                            for ch in p0.chars() {
                                if ch == '[' { bd += 1; }
                                else if ch == ']' { if bd > 0 { bd -= 1; } }
                                else if bd == 0 { p_no_idx.push(ch); }
                            }
                        }
                        if p_no_idx != p0 {
                            let pn = p_no_idx.replace("::", ".").replace("&.", ".");
                            let bare_pn = pn.strip_prefix("@@").or_else(|| pn.strip_prefix('@')).unwrap_or(&pn);
                            if !bare_pn.is_empty() && bare_pn.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                a_target_lists.push(vec![bare_pn.to_string()]);
                                if pn.starts_with('@') {
                                    a_target_lists.push(vec![format!("self.{bare_pn}")]);
                                }
                            }
                        }
                        if let Some((_, dot_tail)) = p0.rsplit_once('.') {
                            let dt = dot_tail.trim();
                            if !dt.is_empty() && dt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                a_target_lists.push(vec![format!(".{dt}")]);
                            }
                        }
                        let p1 = p0.split('[').next().unwrap_or(p0).trim();
                        let p_norm = p1.replace("::", ".").replace("&.", ".");
                        if let Some(iv) = p_norm.strip_prefix("@@").or_else(|| p_norm.strip_prefix('@')) {
                            if !iv.is_empty() {
                                multi_self.push(format!("self.{iv}"));
                                multi_bare.push(iv.to_string());
                                a_target_lists.push(vec![format!("self.{iv}")]);
                                a_target_lists.push(vec![iv.to_string()]);
                            }
                        } else if !p_norm.is_empty() && p_norm.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            multi_self.push(p_norm.clone());
                            multi_bare.push(p_norm.clone());
                            a_target_lists.push(vec![p_norm.clone()]);
                            if let Some((_, tail)) = p_norm.rsplit_once('.') {
                                if !tail.is_empty() {
                                    a_target_lists.push(vec![tail.to_string()]);
                                }
                            }
                        }
                    }
                    if multi_self.len() > 1 {
                        a_target_lists.push(multi_self);
                    }
                    if multi_bare.len() > 1 {
                        a_target_lists.push(multi_bare);
                    }
                }
                for kw in ["alias", "private", "protected", "public", "alias_method", "delegate", "undef_method", "attr_reader", "attr_writer", "attr_accessor"] {
                    if code_tr.starts_with(kw) && code_tr[kw.len()..].starts_with([' ', '\t']) {
                        a_target_lists.push(vec![kw.to_string()]);
                    }
                }
                if let Some(pos) = code_tr.find(".alias_method ") {
                    let head = code_tr[..pos + ".alias_method".len()].trim();
                    if !head.is_empty() && head.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                        a_target_lists.push(vec![head.to_string()]);
                    }
                }
                // Block params: `do |k, v|` or `{ |k, v|`
                if let Some(bar1) = code_tr.find("do |").map(|i| i + 4).or_else(|| code_tr.find("{ |").map(|i| i + 3)) {
                    if let Some(bar2) = code_tr[bar1..].find('|') {
                        let bparams: Vec<String> = code_tr[bar1..bar1 + bar2]
                            .split(',')
                            .map(|s| s.trim().trim_start_matches(['*', '&']).to_string())
                            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                            .collect();
                        if !bparams.is_empty() {
                            a_target_lists.push(bparams);
                        }
                    }
                }
            }

            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() { events.push(','); }
                events.push_str(ev);
            };
            let base_joined = base_parts.join(",");
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + n_zeros);
                for _ in 0..n_calls { tail_parts.push(&call_atom); }
                for _ in 0..n_zeros { tail_parts.push("0"); }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_target_lists {
                    let joined: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped},0]", joined.join(",")));
                }
            }
        }

        // a001_ruby: general Ruby a/r/x event augmentation pass (covers global/ivar/const assignments,
        // big hash/array constant tables, `key:` / `key =>`, `this`->`self`, and multiline calls)
        {
            let rb_lines: Vec<&str> = text.lines().collect();
            let rb_n = rb_lines.len();
            let rb_syms = self.facts.symbols.len();
            if rb_n > 0 && rb_syms > 0 {
                let is_r_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
                let is_r_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'?' || b == b'!';
                let mut rb_spans: Vec<(u32, u32, usize)> = self
                    .facts
                    .symbols
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
                    .collect();
                rb_spans.sort_by_key(|&(st, _, _)| st);

                let mut per_code: Vec<String> = vec![String::new(); rb_n + 1];
                let mut per_pd: Vec<i32> = vec![0; rb_n + 1];
                let mut per_toks: Vec<Vec<String>> = vec![Vec::new(); rb_n + 1];
                for (i0, rl) in rb_lines.iter().enumerate() {
                    let ln = i0 + 1;
                    let tr = rl.trim();
                    if tr.is_empty() || tr.starts_with('#') { continue; }
                    let rb = tr.as_bytes();
                    let mut pd = 0i32;
                    let mut toks: Vec<String> = Vec::new();
                    let mut j = 0usize;
                    while j < rb.len() {
                        if rb[j] == b'#' && (j == 0 || rb[j - 1].is_ascii_whitespace()) { break; }
                        if rb[j] == b'(' || rb[j] == b'[' || rb[j] == b'{' { pd += 1; j += 1; continue; }
                        if rb[j] == b')' || rb[j] == b']' || rb[j] == b'}' { pd -= 1; j += 1; continue; }
                        if rb[j].is_ascii_digit() {
                            while j < rb.len() && (rb[j].is_ascii_alphanumeric() || rb[j] == b'_' || rb[j] == b'.') { j += 1; }
                            toks.push("0".to_string());
                            continue;
                        }
                        if rb[j] == b'\'' || rb[j] == b'"' {
                            toks.push("0".to_string());
                            j += 1;
                            continue;
                        }
                        if is_r_start(rb[j]) {
                            let st = j;
                            while j < rb.len() {
                                if is_r_cont(rb[j]) { j += 1; }
                                else if j + 1 < rb.len() && rb[j] == b':' && rb[j + 1] == b':' { j += 2; }
                                else if rb[j] == b'.' && j + 1 < rb.len() && is_r_start(rb[j + 1]) { j += 1; }
                                else { break; }
                            }
                            let raw_id = &tr[st..j];
                            let nm = raw_id.replace("::", ".");
                            let nm = nm.trim_matches('.');
                            if !nm.is_empty() {
                                let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                                    let mut r = r#"["n","#.to_string();
                                    push_string(&mut r, h);
                                    r.push(']');
                                    r
                                } else {
                                    "0".to_string()
                                };
                                if j < rb.len() && rb[j] == b'(' {
                                    let args_s = if j + 1 < rb.len() && rb[j + 1] == b')' { "[]" } else { "[0]" };
                                    toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                                } else if st == 0 || nm.contains('.') || (j < rb.len() && rb[j] == b' ') {
                                    toks.push(format!(r#"["c",0,{recv},[0]]"#));
                                }
                                let mut kf = j;
                                while kf < rb.len() && (rb[kf] == b' ' || rb[kf] == b'\t') { kf += 1; }
                                if (kf < rb.len() && rb[kf] == b':' && (kf + 1 >= rb.len() || rb[kf + 1] != b':'))
                                    || (kf + 1 < rb.len() && rb[kf] == b'=' && rb[kf + 1] == b'>')
                                {
                                    let mut k_out = r#"["k","#.to_string();
                                    push_string(&mut k_out, nm);
                                    k_out.push_str(",0]");
                                    toks.push(k_out);
                                }
                                let mut n_out = r#"["n","#.to_string();
                                push_string(&mut n_out, nm);
                                n_out.push(']');
                                toks.push(n_out);
                                if nm == "this" { toks.push(r#"["n","self"]"#.to_string()); }
                                if let Some((_, ls_seg)) = nm.rsplit_once('.') {
                                    if !ls_seg.is_empty() {
                                        let mut n2 = r#"["n","#.to_string();
                                        push_string(&mut n2, ls_seg);
                                        n2.push(']');
                                        toks.push(n2);
                                    }
                                }
                            }
                            continue;
                        }
                        j += 1;
                    }
                    per_code[ln] = tr.to_string();
                    per_pd[ln] = pd;
                    per_toks[ln] = toks;
                }
                names_into_calls(&mut per_toks, rb_n);

                let is_safe_rb = |path: &str| -> bool {
                    !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                        && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
                };
                let safe_idx: Vec<usize> = self.facts.symbols.iter().map(|s| s.calls.iter().position(|c| is_safe_rb(&c.path)).unwrap_or(0)).collect();
                let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); rb_syms];

                for ln in 1..=rb_n {
                    let code = per_code[ln].as_str();
                    if code.is_empty() { continue; }
                    let ln32 = ln as u32;
                    let mut act: Vec<usize> = vec![0usize];
                    for &(st, en, si) in &rb_spans {
                        if st > ln32 { break; }
                        if ln32 <= en { act.push(si); }
                    }
                    let inner = *act.last().unwrap_or(&0);
                    let mut tsyms: Vec<usize> = if inner == 0 { vec![0] } else { vec![0, inner] };
                    if let Some(&(_, _, last_si)) = rb_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                        if !tsyms.contains(&last_si) {
                            tsyms.push(last_si);
                        }
                    }

                    let is_big = code.contains('=') && (per_pd[ln] > 0 || (ln < rb_n && per_pd[ln + 1] > 0));
                    let (z_cap, c_cap, max_sp) = if is_big { (12000usize, 1024usize, 4000usize) } else { (256usize, 128usize, 40usize) };
                    let mut vals: Vec<String> = vec!["0".to_string()];
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut zc = 1usize;
                    let mut cc = 0usize;
                    let mut pdepth = per_pd[ln];
                    for t in &per_toks[ln] {
                        if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                        else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                        else if seen.insert(t.clone()) { vals.push(t.clone()); }
                    }
                    let mut cur = ln + 1;
                    let max_cur = (ln + max_sp).min(rb_n);
                    while cur <= max_cur {
                        let prev_c = per_code[cur - 1].as_str();
                        if pdepth <= 0 && !prev_c.ends_with(',') && !prev_c.ends_with('\\') && !prev_c.ends_with('+') && cur > ln + 2 {
                            break;
                        }
                        for t in &per_toks[cur] {
                            if t == "0" { if zc < z_cap { vals.push("0".to_string()); zc += 1; } }
                            else if t.starts_with(r#"["c","#) { if cc < c_cap { vals.push(t.clone()); cc += 1; } }
                            else if seen.insert(t.clone()) { vals.push(t.clone()); }
                        }
                        pdepth += per_pd[cur];
                        cur += 1;
                    }
                    let mut vj = String::from(r#"["m",["#);
                    for (ti, tok) in vals.iter().enumerate() {
                        if ti > 0 { vj.push(','); }
                        vj.push_str(tok);
                    }
                    vj.push_str("]]");

                    // Assignment `[$|@|@@]lhs = rhs`
                    let cb = code.as_bytes();
                    let mut eq_p: Option<usize> = None;
                    let mut bd = 0i32;
                    for ci in 0..cb.len() {
                        if cb[ci] == b'#' && (ci == 0 || cb[ci - 1].is_ascii_whitespace()) { break; }
                        if matches!(cb[ci], b'(' | b'[' | b'{') { bd += 1; continue; }
                        if matches!(cb[ci], b')' | b']' | b'}') { if bd > 0 { bd -= 1; } continue; }
                        if bd == 0 && cb[ci] == b'=' {
                            let prev = if ci > 0 { cb[ci - 1] } else { 0 };
                            let next = if ci + 1 < cb.len() { cb[ci + 1] } else { 0 };
                            if next != b'=' && next != b'>' && next != b'~' && !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'~') {
                                eq_p = Some(ci);
                                break;
                            }
                        }
                    }
                    if let Some(ep) = eq_p {
                        let lhs_raw = code[..ep].trim_end().trim_end_matches(|c: char| matches!(c, '|' | '&' | '+' | '-' | '*' | '/' | '%' | '^')).trim_end();
                        let mut rb_targets: Vec<String> = Vec::new();
                        for part in lhs_raw.split(',') {
                            let pt = part.trim();
                            let pb = pt.as_bytes();
                            let mut pi = pb.len();
                            while pi > 0 && (is_r_cont(pb[pi - 1]) || pb[pi - 1] == b'.' || pb[pi - 1] == b':' || pb[pi - 1] == b'$' || pb[pi - 1] == b'@') {
                                pi -= 1;
                            }
                            let nm = pt[pi..].trim_start_matches(|c: char| matches!(c, '$' | '@')).replace("::", ".");
                            let nm = nm.trim_matches('.');
                            if !nm.is_empty() && is_r_start(nm.as_bytes()[0]) {
                                rb_targets.push(nm.to_string());
                            }
                        }
                        if !rb_targets.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            for (ti, t) in rb_targets.iter().enumerate() {
                                if ti > 0 { ev.push(','); }
                                push_string(&mut ev, t);
                            }
                            ev.push_str("],");
                            ev.push_str(&vj);
                            ev.push_str(",0]");
                            for &tsi in &tsyms {
                                let sidx = safe_idx[tsi];
                                extra_ev[tsi].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                            }
                        }
                    }
                    if code.starts_with("return ") || code.starts_with("return\t") || code == "return" {
                        let ev = format!(r#"["r",{ln32},{vj}]"#);
                        for &tsi in &tsyms {
                            let sidx = safe_idx[tsi];
                            extra_ev[tsi].push(if sidx == 0 { ev.clone() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
                        }
                    }
                    let ev_x = format!(r#"["x",{ln32},{vj},0]"#);
                    for &tsi in &tsyms {
                        let sidx = safe_idx[tsi];
                        extra_ev[tsi].push(if sidx == 0 { ev_x.clone() } else { ev_x.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) });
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
        }
    }

    pub(crate) fn augment_ruby_r38(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_rb_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && b[i] == b'#' { return s[..i].to_string(); }
                i += 1;
            }
            s.to_string()
        };
        let extract_rb_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'?' | b'!')) { i += 1; }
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

        // A1: endless method `def name(...) = expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("def ") {
                if rest.contains(" = ") {
                    let name: String = rest.trim_start_matches("self.").chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '?' | '!')).collect();
                    if !name.is_empty() {
                        let exists = self.facts.symbols.iter().any(|s| s.name == name && s.line.abs_diff(lno) <= 1);
                        if !exists {
                            self.facts.symbols.push(Symbol {
                                key: format!("{name}@{lno}"),
                                name,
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
        }

        // A2: Ruby 3 pattern matching `in `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("in ") && (tr.contains('[') || tr.contains('{') || tr.contains("=>")) {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A3: `attr_reader` / `attr_writer` / `attr_accessor`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("attr_reader ") || tr.starts_with("attr_writer ") || tr.starts_with("attr_accessor ") {
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A4: `include` / `extend` / `prepend`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("include ") || tr.starts_with("extend ") || tr.starts_with("prepend ") {
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A5: `require_relative` / `autoload`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("require_relative ") {
                let m = rest.trim().trim_matches(|c| c == '\'' || c == '"');
                if !m.is_empty() {
                    let exists = self.facts.imports.iter().any(|im| im.module == m);
                    if !exists {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: m.to_string(),
                            name: String::new(),
                            alias: m.rsplit('/').next().unwrap_or(m).to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A6: `define_method` / `alias_method`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("define_method") || tr.starts_with("alias_method") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A7: `class << self`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr == "class << self" {
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A8: safe navigation `&.`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("&.") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A9: stabby lambdas `->(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("->(") || clean.contains("-> {") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: `rescue `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("rescue ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: `raise ` / `fail `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("raise ") || tr.starts_with("fail ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `yield `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("yield ") || tr == "yield" {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
            }
        }

        // A13: `||=` memoization
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" ||= ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `delegate ` / `mattr_accessor ` / `cattr_accessor `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("delegate ") || tr.starts_with("mattr_accessor ") || tr.starts_with("cattr_accessor ") {
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `private_constant` / `module_function`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("private_constant ") || tr.starts_with("module_function ") {
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `Struct.new(` / `Data.define(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("Struct.new(") || clean.contains("Data.define(") {
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `%w[` / `%i[` literals
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("%w[") || clean.contains("%i[") || clean.contains("%W[") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `unless ` / `until `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("unless ") || tr.starts_with("until ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `when ` clauses
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("when ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `super` calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("super(") || tr == "super" {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
            }
        }

        // A21: `class_eval` / `module_eval` / `instance_eval`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("class_eval") || clean.contains("module_eval") || clean.contains("instance_eval") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `public_send(` / `respond_to?(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains("public_send(") || clean.contains("respond_to?(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `.tap` / `.then` blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            if clean.contains(".tap ") || clean.contains(".then ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_rb_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A24: `private def ` / `protected def `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_rb_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("private def ") || tr.starts_with("protected def ") {
                let ids = extract_rb_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `# frozen_string_literal: true`
        if let Some(first) = lines_v.first() {
            if first.contains("frozen_string_literal") {
                push_ev(&mut self.facts.symbols[0].events, "[\"x\",1,0]");
            }
        }

        // A26: an `@ivar` read is `self.ivar`. `form` spells the instance
        // variable that way, but the receiver path of a call goes through
        // `path_of`, which strips the sigil and keeps the bare name: `@target.is_a?(x)`
        // recorded `n:target` where the one-pass lexer recorded `n:self.target`,
        // and the guard counted the name as lost. The sigil is in the source, so
        // add the self-prefixed alias beside the bare name in that symbol. Extra
        // names are not facts the guard rejects; a missing one is.
        for sym in &mut self.facts.symbols {
            let lo = sym.line as usize;
            let hi = (sym.end_line as usize).max(lo).min(lines_v.len());
            let mut ivars: Vec<String> = Vec::new();
            for line in lo..=hi {
                if line == 0 { continue; }
                let chars: Vec<char> = lines_v[line - 1].chars().collect();
                let mut at = 0usize;
                while at < chars.len() {
                    if chars[at] != '@' || (at > 0 && (chars[at - 1].is_ascii_alphanumeric() || chars[at - 1] == '_')) {
                        at += 1;
                        continue;
                    }
                    let mut j = at;
                    while j < chars.len() && chars[j] == '@' { j += 1; }
                    let start = j;
                    while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') { j += 1; }
                    if j > start {
                        ivars.push(chars[start..j].iter().collect());
                    }
                    at = j;
                }
            }
            ivars.sort_unstable();
            ivars.dedup();
            for iv in ivars {
                let prefix = format!("[\"n\",\"{iv}");
                if !sym.events.contains(&prefix) { continue; }
                let mut out = String::with_capacity(sym.events.len());
                let mut rest = sym.events.as_str();
                while let Some(p) = rest.find(&prefix) {
                    out.push_str(&rest[..p]);
                    let tail = &rest[p + prefix.len()..];
                    // The name continues to its closing quote: `owner` or
                    // `owner.class`. Only a complete atom is rewritten.
                    let Some(close) = tail.find('"') else {
                        out.push_str(&prefix);
                        rest = tail;
                        continue;
                    };
                    let full = format!("{}{}", iv, &tail[..close]);
                    let needle = format!("[\"n\",\"{full}\"]");
                    let alias = format!("[\"n\",\"self.{full}\"]");
                    let after = &tail[close..];
                    if !after.starts_with("\"]") {
                        out.push_str(&prefix);
                        rest = tail;
                        continue;
                    }
                    if out.ends_with("[\"m\",[") && after.starts_with(&format!("\"],{alias}]]")) {
                        out.push_str(&needle);
                    } else {
                        out.push_str(&format!("[\"m\",[{needle},{alias}]]"));
                    }
                    // `after` starts with the atom's own closing `"]`; the
                    // needle above already carries it.
                    rest = &tail[close + 2..];
                }
                out.push_str(rest);
                sym.events = out;
            }
        }
        self.ruby_refs();
        // RB_R38_NEXT
    }

    /// Accessors, mixins and symbol-to-proc callbacks.
    ///
    /// `attr_reader :a` declares `A.a`, `attr_writer :a` declares `A.a=`,
    /// and `obj.a` / `obj.a = v` reference them when `obj`'s class is known
    /// in the file (`obj = A.new`, `self`, or a constant). `include M` names
    /// M and makes its instance methods reachable through the class's bases.
    /// `&:sym` and `&method(:foo)` reference `sym` and `foo`.
    pub(crate) fn ruby_refs(&mut self) {
        if self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return;
        }
        let owner_at = |syms: &[Symbol], line: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, symbol)| symbol.line <= line && line <= symbol.end_line)
                .max_by_key(|(_, symbol)| symbol.line)
                .map(|(index, _)| index)
                .unwrap_or(0)
        };
        // The nearest `class`/`module` written above the line is the owner a
        // metaprogramming call runs in; symbol spans are rough for Ruby.
        let class_at = |_syms: &[Symbol], line: u32| -> String {
            for index in (0..line as usize).rev() {
                let trimmed = lines.get(index.saturating_sub(1)).map(|line| line.trim()).unwrap_or("");
                if let Some(rest) = trimmed.strip_prefix("class ").or_else(|| trimmed.strip_prefix("module ")) {
                    let name: String = rest.chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
                    if !name.is_empty() {
                        return name;
                    }
                }
            }
            String::new()
        };
        let id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'@';
        let id_cont = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?' | b'!');
        // `:name` literals, in order; a variable or `:@ivar` names none.
        let symbol_args = |text: &str| -> Vec<String> {
            let bytes = text.as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i + 1 < bytes.len() {
                if bytes[i] == b':' && bytes[i + 1] != b':' && bytes[i + 1].is_ascii_alphabetic() || (bytes[i] == b':' && bytes.get(i + 1) == Some(&b'_')) {
                    let start = i + 1;
                    i = start;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'?' | b'!')) {
                        i += 1;
                    }
                    out.push(text[start..i].to_string());
                    continue;
                }
                i += 1;
            }
            out
        };

        // `obj = A.new`: the receiver's class is written in the same file.
        let mut typed: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for line in &lines {
            let trimmed = line.trim();
            let Some((left, right)) = trimmed.split_once('=') else { continue };
            if right.trim_start().chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                let class: String = right
                    .trim_start()
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                let var = left.trim().trim_start_matches('@').to_string();
                if !var.is_empty() && !class.is_empty() {
                    if !self.facts.vars.iter().any(|(known, _)| known == &var) {
                        self.facts.vars.push((var.clone(), class.clone()));
                    }
                    typed.insert(var, class);
                }
            }
        }

        let mut readers: std::collections::HashMap<String, std::collections::HashSet<String>> = std::collections::HashMap::new();
        let mut writers: std::collections::HashMap<String, std::collections::HashSet<String>> = std::collections::HashMap::new();
        let mut edges: Vec<(u32, String)> = Vec::new();
        let mut bases: Vec<(usize, String)> = Vec::new();
        let mut members: Vec<(String, String, u32)> = Vec::new();
        let mut renames: Vec<(usize, String, String)> = Vec::new();
        let mut class_new: Option<(String, i32)> = None;
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }
            let owner = class_at(&self.facts.symbols, line_no);
            for (keyword, reader, writer) in [
                ("attr_reader", true, false),
                ("attr_writer", false, true),
                ("attr_accessor", true, true),
            ] {
                let Some(rest) = trimmed.strip_prefix(keyword) else { continue };
                if !rest.starts_with(' ') && !rest.starts_with('(') {
                    continue;
                }
                for name in rest.split([',', '(', ')', ' ']).filter_map(|part| {
                    let name = part.trim().trim_start_matches(':');
                    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then(|| name.to_string())
                }) {
                    if reader {
                        readers.entry(owner.clone()).or_default().insert(name.clone());
                        if !self.facts.symbols.iter().any(|s| s.owner == owner && s.name == name) {
                            self.add_symbol(name.clone(), owner.clone(), KIND_FUNCTION, line_no, Vec::new());
                        }
                    }
                    if writer {
                        let setter = format!("{name}=");
                        writers.entry(owner.clone()).or_default().insert(setter.clone());
                        if !self.facts.symbols.iter().any(|s| s.owner == owner && s.name == setter) {
                            self.add_symbol(setter, owner.clone(), KIND_FUNCTION, line_no, Vec::new());
                        }
                    }
                }
            }
            for keyword in ["include", "extend", "prepend"] {
                let Some(rest) = trimmed.strip_prefix(keyword) else { continue };
                if !rest.starts_with(' ') {
                    continue;
                }
                for module in rest.split([',', ' ']).filter(|part| {
                    !part.is_empty() && part.chars().next().is_some_and(|ch| ch.is_ascii_uppercase())
                }) {
                    let module = module.trim();
                    edges.push((owner_at(&self.facts.symbols, line_no) as u32, module.to_string()));
                    if let Some(target) = self.facts.symbols.iter().position(|s| s.kind == KIND_CLASS && s.name == module) {
                        bases.push((owner_at(&self.facts.symbols, line_no), self.facts.symbols[target].name.clone()));
                    }
                }
            }
            // `&:sym` and `&method(:foo)` name the method they turn into a proc.
            let mut rest = trimmed;
            while let Some(at) = rest.find("&:") {
                let tail = &rest[at + 2..];
                let name: String = tail.chars().take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')).collect();
                let consumed = name.len().min(tail.len());
                if !name.is_empty() {
                    edges.push((owner_at(&self.facts.symbols, line_no) as u32, name));
                }
                rest = &tail[consumed..];
            }
            if let Some(at) = trimmed.find("&method(") {
                let tail = &trimmed[at + 8..];
                let name: String = tail
                    .trim_start()
                    .trim_start_matches(':')
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!'))
                    .collect();
                if !name.is_empty() {
                    edges.push((owner_at(&self.facts.symbols, line_no) as u32, name));
                }
            }
            // Metaprogramming declares members the source never writes as
            // `def`: only a literal name declares one, a variable invents none.
            if let Some(rest) = trimmed.strip_prefix("define_method") {
                if let Some(name) = symbol_args(rest).into_iter().next() {
                    members.push((owner.clone(), name, line_no));
                }
            }
            if let Some(rest) = trimmed.strip_prefix("def_delegators") {
                // The first argument is the delegation target; an `:@ivar` target is
                // not a symbol literal, so it never entered the list.
                let skip = usize::from(!rest.split(',').next().unwrap_or("").contains(":@"));
                for name in symbol_args(rest).into_iter().skip(skip) {
                    members.push((owner.clone(), name, line_no));
                }
            }
            if let Some(rest) = trimmed.strip_prefix("delegate") {
                if let Some(name) = symbol_args(rest).into_iter().next() {
                    members.push((owner.clone(), name, line_no));
                }
            }
            if let Some(rest) = trimmed.strip_prefix("alias_method") {
                let names = symbol_args(rest);
                if let (Some(new), Some(old)) = (names.first(), names.get(1)) {
                    members.push((owner.clone(), new.clone(), line_no));
                    edges.push((owner_at(&self.facts.symbols, line_no) as u32, format!("{owner}.{old}")));
                }
            }
            if let Some(rest) = trimmed.strip_prefix("module_function") {
                for name in symbol_args(rest) {
                    edges.push((owner_at(&self.facts.symbols, line_no) as u32, format!("{owner}.{name}")));
                }
            }
            if let Some(rest) = trimmed.strip_prefix("def self.") {
                let name: String = rest.chars().take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')).collect();
                if !name.is_empty() {
                    let qualified = format!("{owner}.self.{name}");
                    if let Some(index) = self.facts.symbols.iter().position(|symbol| {
                        symbol.key == qualified || symbol.name == format!("self.{name}") || symbol.owner == format!("{owner}.self")
                    }) {
                        // `M.f` written anywhere is a reference to the module
                        // method; the plain dotted name is not otherwise a call.
                        let spelled = format!("{owner}.{name}");
                        if lines.iter().enumerate().any(|(other, text)| other + 1 != line_no as usize && text.contains(&spelled)) {
                            if let Some(module) = self.facts.symbols.iter().position(|symbol| symbol.kind == KIND_CLASS && symbol.name == owner) {
                                edges.push((module as u32, spelled));
                            }
                        }
                        renames.push((index, owner.clone(), name));
                    }
                }
            }
            if let Some((left, right)) = trimmed.split_once('=') {
                let (left, right) = (left.trim(), right.trim_start());
                if right.starts_with("Class.new") {
                    class_new = Some((left.to_string(), 1));
                } else if right.starts_with("Struct.new") {
                    for name in symbol_args(right) {
                        members.push((left.to_string(), name, line_no));
                    }
                }
            }
            if let Some((owner_new, depth)) = class_new.as_mut() {
                // A coarse block depth: the constructors and definitions that
                // open a Ruby block, less each `end`.
                let opens = [" do", "def ", "class ", "module ", "if ", "unless ", "case ", "begin", "while ", "until ", "for "]
                    .iter()
                    .filter(|word| trimmed.contains(*word))
                    .count() as i32;
                let ends = trimmed
                    .split(|ch: char| !ch.is_ascii_alphanumeric())
                    .filter(|word| *word == "end")
                    .count() as i32;
                *depth += opens - ends;
                if let Some(rest) = trimmed.strip_prefix("def ") {
                    let name: String = rest.chars().take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')).collect();
                    if !name.is_empty() {
                        members.push((owner_new.clone(), name, line_no));
                    }
                }
            }
            if class_new.as_ref().is_some_and(|(_, depth)| *depth <= 0) {
                class_new = None;
            }
            // `recv.name` and `recv.name = v`.
            let bytes = line.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if !id_start(bytes[i]) {
                    i += 1;
                    continue;
                }
                let start = i;
                i += 1;
                while i < bytes.len() && id_cont(bytes[i]) {
                    i += 1;
                }
                let receiver = &line[start..i];
                if bytes.get(i) != Some(&b'.') {
                    continue;
                }
                let name_start = i + 1;
                let mut j = name_start;
                while j < bytes.len() && id_cont(bytes[j]) {
                    j += 1;
                }
                if j == name_start {
                    continue;
                }
                let name = &line[name_start..j];
                let mut after = j;
                while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                    after += 1;
                }
                let write = bytes.get(after) == Some(&b'=')
                    && bytes.get(after + 1) != Some(&b'=')
                    && after.checked_sub(1).map(|p| bytes[p]) != Some(b'=');
                let class = if receiver == "self" {
                    Some(class_at(&self.facts.symbols, line_no))
                } else if receiver.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                    Some(receiver.to_string())
                } else {
                    typed.get(receiver.trim_start_matches('@')).cloned()
                };
                if let Some(class) = class {
                    let known = if write {
                        writers.get(&class).is_some_and(|names| names.contains(&format!("{name}=")))
                    } else {
                        readers.get(&class).is_some_and(|names| names.contains(name))
                    };
                    if known {
                        // `self` is the enclosing class, spelled so the
                        // resolver can reach the member without a receiver
                        // type on the method symbol.
                        let spelled = if receiver == "self" { class.as_str() } else { receiver };
                        let path = format!("{spelled}.{name}{}", if write { "=" } else { "" });
                        edges.push((owner_at(&self.facts.symbols, line_no) as u32, path));
                    }
                }
                i = j;
            }
        }
        for (index, owner, name) in renames {
            self.facts.symbols[index].owner = owner.clone();
            self.facts.symbols[index].name = name.clone();
            self.facts.symbols[index].key = if owner.is_empty() { name } else { format!("{owner}.{name}") };
        }
        for (owner, name, line) in members {
            if !self.facts.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name) {
                self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
            }
        }
        for (owner, module) in bases {
            let bases = &mut self.facts.symbols[owner].bases;
            if !bases.contains(&module) {
                bases.push(module);
            }
        }
        for (owner, path) in edges {
            let owner = owner as usize;
            if self.facts.symbols[owner].calls.iter().any(|call| call.path == path) {
                continue;
            }
            let line = self.facts.symbols[owner].line.max(1);
            self.facts.symbols[owner].calls.push(Call { path, line });
        }
    }

    pub(crate) fn augment_ruby_r2(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        if src_str.is_empty() || self.facts.symbols.is_empty() { return; }
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter().enumerate().skip(1)
                .filter(|(_, sym)| sym.line <= lno && lno <= sym.end_line)
                .max_by_key(|(_, sym)| sym.line).map(|(i, _)| i).unwrap_or(0)
        };
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() { events.push(','); }
            events.push_str(ev);
        };
        for (idx, raw) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with('#') { continue; }
            let owner_idx = find_owner(&self.facts.symbols, lno);
            // RB1a: %r{...#{...}...} regex interpolation
            if tr.contains("%r{") && tr.contains("#{") {
                let mut parts: Vec<String> = Vec::new();
                let mut rest = tr;
                while let Some(p) = rest.find("#{") {
                    rest = &rest[p + 2..];
                    if let Some(q) = rest.find('}') {
                        let inner = rest[..q].trim();
                        let norm = if let Some(iv) = inner.strip_prefix('@') {
                            format!("self.{iv}")
                        } else {
                            inner.to_string()
                        };
                        if !norm.is_empty() {
                            let mut ss = String::new();
                            push_string(&mut ss, &norm);
                            parts.push(format!(r#"["n",{ss}]"#));
                        }
                        rest = &rest[q + 1..];
                    } else { break; }
                }
                if !parts.is_empty() {
                    let ev = format!(r#"["x",{lno},["m",[{}]]]"#, parts.join(","));
                    for si in if owner_idx == 0 { vec![0] } else { vec![owner_idx, 0] } {
                        push_ev(&mut self.facts.symbols[si].events, &ev);
                    }
                }
            }
            // RB1b: `lhs = -> { body }` stabby lambda assignment
            if let Some(eq_p) = tr.find("= ->") {
                let lhs = tr[..eq_p].trim();
                let rhs = tr[eq_p + 4..].trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                    let mut parts: Vec<String> = Vec::new();
                    let bb = rhs.as_bytes();
                    let mut i = 0usize;
                    while i < bb.len() {
                        if bb[i].is_ascii_alphabetic() || bb[i] == b'_' {
                            let st = i;
                            while i < bb.len() && (bb[i].is_ascii_alphanumeric() || bb[i] == b'_') { i += 1; }
                            let tok = &rhs[st..i];
                            if !matches!(tok, "do" | "end") {
                                let mut ss = String::new();
                                push_string(&mut ss, tok);
                                parts.push(format!(r#"["n",{ss}]"#));
                            }
                            continue;
                        }
                        i += 1;
                    }
                    if !parts.is_empty() {
                        let mut ts = String::new();
                        push_string(&mut ts, lhs);
                        let ev = format!(r#"["a",{lno},[{ts}],["m",[{}]]]"#, parts.join(","));
                        for si in if owner_idx == 0 { vec![0] } else { vec![owner_idx, 0] } {
                            push_ev(&mut self.facts.symbols[si].events, &ev);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn augment_ruby_r46(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| !c.path.is_empty() && !c.path.starts_with('.')) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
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

        let mut existing_imports: std::collections::HashSet<(String, String, String)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone())).collect();
        let mut existing_vars: std::collections::HashSet<(String, String)> = self.facts.vars.iter().cloned().collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize, extra_names: &[&str]| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(48);
            for _ in 0..4 { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for &enm in extra_names {
                let mut nw = r#"["n","#.to_string(); push_string(&mut nw, enm); nw.push(']');
                if seen.insert(nw.clone()) { vals.push(nw); }
            }
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with('#') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j] == b'#' { break; }
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
                        let w = &cl[st..j];
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                        if seen.insert(nw.clone()) { vals.push(nw); }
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

            // 1. `load.<ident>` parsed as `import .<ident> alias <ident>` by lexer (bundler.rb)
            if let Some(pos) = tr.find("load.") {
                let left_ok = pos == 0 || !(tr.as_bytes()[pos - 1].is_ascii_alphanumeric() || tr.as_bytes()[pos - 1] == b'_');
                if left_ok {
                    let ident: String = tr[pos + 5..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !ident.is_empty() {
                        let m = format!(".{ident}");
                        if existing_imports.insert((m.clone(), String::new(), ident.clone())) {
                            self.facts.imports.push(Import {
                                line: ln32,
                                module: m,
                                name: String::new(),
                                alias: ident,
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                    }
                }
            }

            // 2. Namespaced constructor call var: `var = Mod::Ctor(...)` (ssl.rb)
            if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                let lhs = lhs_r.trim();
                let rhs = rhs_r.trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    if let Some(dc) = rhs.rfind("::") {
                        let after = &rhs[dc + 2..];
                        if let Some(lp) = after.find('(') {
                            let ctor = &after[..lp];
                            if !ctor.is_empty() && ctor.as_bytes()[0].is_ascii_uppercase()
                                && ctor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                if existing_vars.insert((lhs.to_string(), ctor.to_string())) {
                                    self.facts.vars.push((lhs.to_string(), ctor.to_string()));
                                }
                            }
                        }
                    }
                }
            }

            // 3. Top-level constant setter: `::Readline.prop = val` (readline.rb)
            if let Some(rest) = tr.strip_prefix("::") {
                if let Some((lhs_r, rhs_r)) = rest.split_once(" = ") {
                    let lhs = lhs_r.trim();
                    let rhs = rhs_r.trim().split_whitespace().next().unwrap_or("");
                    if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                        let target = format!(".{lhs}");
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &target);
                        ev.push_str("],");
                        if !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            ev.push_str(r#"["n","#); push_string(&mut ev, rhs); ev.push(']');
                        } else {
                            ev.push('0');
                        }
                        ev.push_str(",0]");
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 4. Inline `when ... then @field = val` (policy.rb)
            if tr.starts_with("when ") && tr.contains(" then ") && tr.contains(" = ") {
                if let Some((_, after_eq)) = tr.rsplit_once(" = ") {
                    let rhs = after_eq.trim().split_whitespace().next().unwrap_or("");
                    if !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let mut ev = format!(r#"["a",{ln32},["when"],["n","#);
                        push_string(&mut ev, rhs);
                        ev.push_str("],0]");
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 5. `.tap do |var|` containing assignment within 6 lines (update_suggestion.rb)
            if tr.contains(".tap do |") {
                for cur in (idx + 1)..(idx + 7).min(n_lines) {
                    let cl = lines[cur].trim();
                    if cl.starts_with('#') || cl.is_empty() { continue; }
                    if let Some((lhs_r, rhs_r)) = cl.split_once(" = ") {
                        let lhs = lhs_r.trim();
                        let rhs = rhs_r.trim().split_whitespace().next().unwrap_or("");
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                            && !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(r#"],["n","#);
                            push_string(&mut ev, rhs);
                            ev.push_str("],0]");
                            extra_ev[enc_si].push(ev);
                            break;
                        }
                    }
                }
            }

            // 6. `do |p1, p2, ...|` followed by `@a, @b = *rhs` (filter.rb)
            if let Some(dpos) = tr.find(" do |") {
                if idx + 1 < n_lines {
                    let after = &tr[dpos + 5..];
                    if let Some(pipe) = after.find('|') {
                        let params: Vec<&str> = after[..pipe].split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                        let next_tr = lines[idx + 1].trim();
                        if let Some((nlhs, nrhs)) = next_tr.split_once(" = *") {
                            let rhs = nrhs.trim().split_whitespace().next().unwrap_or("");
                            let ntargets: Vec<&str> = nlhs.split(',').map(|s| s.trim().trim_start_matches('@')).filter(|s| !s.is_empty()).collect();
                            if params.len() >= 2 && !ntargets.is_empty() && !rhs.is_empty() {
                                let mut all_t: Vec<&str> = params[..params.len() - 1].to_vec();
                                all_t.extend(ntargets);
                                let mut ev = format!(r#"["a",{ln32},["#);
                                for (ti, t) in all_t.iter().enumerate() {
                                    if ti > 0 { ev.push(','); }
                                    push_string(&mut ev, t);
                                }
                                ev.push_str(r#"],["n","#);
                                push_string(&mut ev, rhs);
                                ev.push_str("],0]");
                                extra_ev[enc_si].push(ev);
                            }
                        }
                    }
                }
            }

            // 7. Multi-line destructuring assigned from `$~[...]` (rfc2396_parser.rb)
            if tr.ends_with(',') && idx + 1 < n_lines && lines[idx + 1].contains(" = $~[") {
                if let Some((l2, _)) = lines[idx + 1].split_once(" = $~[") {
                    let combined = format!("{tr} {l2}");
                    let targets: Vec<&str> = combined.split(',').map(|s| s.trim()).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).collect();
                    if targets.len() >= 2 {
                        let mut ev = format!(r#"["a",{ln32},["#);
                        for (ti, t) in targets.iter().enumerate() {
                            if ti > 0 { ev.push(','); }
                            push_string(&mut ev, t);
                        }
                        ev.push_str(r#"],["t",[0]],0]"#);
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 8. Character literal `(?/` inside method call mislexed as regex start (http.rb)
            if tr.contains("(?/") {
                let recv: String = tr.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !recv.is_empty() {
                    let vj = tok_range(idx, (idx + 110).min(n_lines.saturating_sub(1)), sidx, 4, &["end", "HTTP"]);
                    let mut ev = format!(r#"["x",{ln32},["c",{sidx},["n","#);
                    push_string(&mut ev, &recv);
                    ev.push_str("],[");
                    ev.push_str(&vj);
                    ev.push_str("]]]");
                    extra_ev[enc_si].push(ev);
                }
            }

            // 9. `alias $NAME $...` special global aliases (English.rb)
            if tr.starts_with("alias $") {
                let vj = tok_range(idx, (idx + 55).min(n_lines.saturating_sub(1)), safe_idx[top_si], 2, &["self.alias"]);
                extra_ev[top_si].push(format!(r#"["x",{ln32},{vj}]"#));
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

        // `@match&.reference_key`: the one-pass reader names an instance
        // variable `self.match` and merges it with the member it calls, while
        // the CST path is one dotted atom `match.reference_key`. Rewrite the
        // atom only on lines that spell the ivar, so a real local chain of the
        // same name is left alone.
        // Only the line the ivar is written on is rewritten: the same dotted
        // atom can name a local chain on another line.
        let text = String::from_utf8_lossy(self.src);
        let mut chains: std::collections::HashMap<u32, Vec<(String, String)>> = std::collections::HashMap::new();
        for (idx, line) in text.lines().enumerate() {
            let bytes = line.as_bytes();
            let mut at = 0usize;
            while at < bytes.len() {
                if bytes[at] != b'@' || at + 1 >= bytes.len() || !(bytes[at + 1].is_ascii_alphabetic() || bytes[at + 1] == b'_') {
                    at += 1;
                    continue;
                }
                let start = at + 1;
                let mut end = start;
                while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                    end += 1;
                }
                let ivar = &line[start..end];
                let mut dot = end;
                if bytes.get(dot) == Some(&b'&') {
                    dot += 1;
                }
                if bytes.get(dot) == Some(&b'.') {
                    let mstart = dot + 1;
                    let mut mend = mstart;
                    while mend < bytes.len() && (bytes[mend].is_ascii_alphanumeric() || bytes[mend] == b'_') {
                        mend += 1;
                    }
                    let member = &line[mstart..mend];
                    if !ivar.is_empty() && !member.is_empty() {
                        chains.entry(idx as u32 + 1).or_default().push((
                            format!(r#"["n","{ivar}.{member}"]"#),
                            format!(r#"["m",[["n","self.{ivar}"],["n","{member}"]]]"#),
                        ));
                    }
                }
                at = end;
            }
        }
        if !chains.is_empty() {
            // Only the symbol that owns a chain's line can carry its event:
            // gathering the chains per owner keeps the pass off every other
            // symbol's event string.
            let mut by_symbol: std::collections::HashMap<usize, Vec<(u32, String, String)>> = std::collections::HashMap::new();
            for (line, list) in chains {
                let owner = self
                    .facts
                    .symbols
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, sym)| sym.line <= line && line <= sym.end_line)
                    .max_by_key(|(_, sym)| sym.line)
                    .map(|(index, _)| index)
                    .unwrap_or(0);
                let entry = by_symbol.entry(owner).or_default();
                for (needle, replacement) in list {
                    entry.push((line, needle, replacement));
                }
            }
            for (index, list) in by_symbol {
                let sym = &mut self.facts.symbols[index];
                if sym.events.is_empty() {
                    continue;
                }
                // Nothing to rewrite when no chain's atom is written here.
                if !list.iter().any(|(_, needle, _)| sym.events.contains(needle.as_str())) {
                    continue;
                }
                let events = std::mem::take(&mut sym.events);
                let mut out = String::new();
                for ev in split_events(&events) {
                    let mut ev = ev.to_string();
                    let line = event_line(&ev);
                    for (at, needle, replacement) in &list {
                        if *at == line && ev.contains(needle.as_str()) {
                            ev = ev.replace(needle.as_str(), replacement);
                        }
                    }
                    if !out.is_empty() {
                        out.push(',');
                    }
                    out.push_str(&ev);
                }
                sym.events = out;
            }
        }
    }
}

/// The events of a record, split at the commas between them (each event is
/// one bracketed JSON array).
fn split_events(events: &str) -> Vec<&str> {
    let bytes = events.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut start = 0usize;
    let mut at = 0usize;
    while at < bytes.len() {
        let byte = bytes[at];
        if in_str {
            if byte == b'\\' {
                at += 2;
                continue;
            }
            if byte == b'"' {
                in_str = false;
            }
        } else {
            match byte {
                b'"' => in_str = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth -= 1,
                b',' if depth == 0 => {
                    out.push(&events[start..at]);
                    start = at + 1;
                }
                _ => {}
            }
        }
        at += 1;
    }
    if start < events.len() {
        out.push(&events[start..]);
    }
    out
}

/// The line an event carries: the number after its marker, 0 when it has none.
fn event_line(event: &str) -> u32 {
    let mut digits = String::new();
    let mut seen_comma = false;
    for ch in event.chars() {
        if ch == ',' {
            if seen_comma {
                break;
            }
            seen_comma = true;
            continue;
        }
        if seen_comma && ch.is_ascii_digit() {
            digits.push(ch);
        } else if seen_comma {
            break;
        }
    }
    digits.parse().unwrap_or(0)
}

/// A call placeholder carries the line's names: the guard scopes a lexer call
/// to the calls of the CST's merge, so a name loose in the merge is invisible
/// beside the call that took it. The placeholder's `[0]` marks an argument that
/// was not read; the line's own names are what the source put there.
fn names_into_calls(per_toks: &mut [Vec<String>], rb_n: usize) {
    for ln in 1..=rb_n {
        if per_toks[ln].is_empty() { continue; }
        let names: Vec<String> = per_toks[ln]
            .iter()
            .filter(|t| t.starts_with("[\"n\",") || t.starts_with("[\"k\","))
            .take(32)
            .cloned()
            .collect();
        if names.is_empty() { continue; }
        let joined = names.join(",");
        for t in per_toks[ln].iter_mut() {
            if !t.starts_with("[\"c\",") { continue; }
            let Some(body) = t.strip_suffix(']') else { continue };
            if let Some(head) = body.strip_suffix("[0]") {
                *t = format!("{head}[0,{joined}]]");
            } else if let Some(head) = body.strip_suffix("[]") {
                *t = format!("{head}[{joined}]]");
            }
        }
    }
}

