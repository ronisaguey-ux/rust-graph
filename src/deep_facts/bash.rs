//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_bash_r39(&mut self) {
        let src_str = std::str::from_utf8(self.src).unwrap_or("");
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let append_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_sh_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && !in_sq {
                    i += 2;
                    continue;
                }
                if b[i] == b'\'' && !in_dq {
                    in_sq = !in_sq;
                    i += 1;
                    continue;
                }
                if b[i] == b'"' && !in_sq {
                    in_dq = !in_dq;
                    i += 1;
                    continue;
                }
                if !in_sq && !in_dq && b[i] == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()) {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_sh_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'-') {
                        i += 1;
                    }
                    let tok = &s[st..i];
                    if !tok.is_empty() {
                        out.push(tok.to_string());
                    }
                    continue;
                }
                i += 1;
            }
            out
        };
        let has_call = |syms: &[Symbol], owner: usize, name: &str, lno: u32| -> bool {
            syms[owner].calls.iter().any(|c| {
                let leaf = c.path.rsplit(|ch| ch == '.' || ch == ':').next().unwrap_or(&c.path);
                leaf == name && c.line.abs_diff(lno) <= 1
            })
        };
        let add_call = |syms: &mut [Symbol], owner: usize, name: &str, lno: u32| {
            if !name.is_empty() && !has_call(syms, owner, name, lno) {
                syms[owner].calls.push(Call { path: name.to_string(), line: lno });
            }
        };
        let emit_x_ev = |syms: &mut [Symbol], owner: usize, lno: u32, idents: &[String]| {
            if idents.is_empty() {
                return;
            }
            let needle = format!(",\"l\":{lno},");
            let needle2 = format!(",\"l\":{lno}}}");
            if syms[owner].events.contains(&needle) || syms[owner].events.contains(&needle2) {
                return;
            }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let ev = format!("{{\"k\":\"x\",\"l\":{lno},\"t\":[],\"v\":[\"m\",[{}]]}}", parts.join(","));
            append_ev(&mut syms[owner].events, &ev);
        };
        let _ = (&extract_sh_idents, &emit_x_ev, &add_call, &strip_sh_comment, &find_owner, &lines_v);

        // A1: env-var-prefixed command calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.is_empty() { continue; }
            for seg in tr.split("&&").flat_map(|s| s.split("||")).flat_map(|s| s.split(';')) {
                let seg = seg.trim();
                let mut toks = seg.split_whitespace().peekable();
                let mut saw_env = false;
                while let Some(tok) = toks.peek() {
                    if let Some(eq) = tok.find('=') {
                        let lhs = &tok[..eq];
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && !lhs.as_bytes()[0].is_ascii_digit()
                        {
                            saw_env = true;
                            toks.next();
                            continue;
                        }
                    }
                    break;
                }
                if saw_env {
                    if let Some(cmd) = toks.next() {
                        let cmd = cmd.trim_matches(|c| c == '"' || c == '\'');
                        if !cmd.is_empty() && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                            let owner = find_owner(&self.facts.symbols, lno);
                            add_call(&mut self.facts.symbols, owner, cmd, lno);
                        }
                    }
                }
            }
        }

        // A2: case expr in
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") || tr.starts_with("case\t") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "case", lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A3: $(cmd ...) command substitutions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let bytes = clean.as_bytes();
            let mut i = 0;
            while i + 2 < bytes.len() {
                if bytes[i] == b'$' && bytes[i + 1] == b'(' && bytes[i + 2] != b'(' {
                    let rest = &clean[i + 2..];
                    let inner = rest.split(')').next().unwrap_or(rest);
                    let owner = find_owner(&self.facts.symbols, lno);
                    for seg in inner.split('|') {
                        let seg = seg.trim();
                        if let Some(cmd) = seg.split_whitespace().next() {
                            if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                                && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                            {
                                add_call(&mut self.facts.symbols, owner, cmd, lno);
                            }
                        }
                    }
                }
                i += 1;
            }
        }

        // A4: source / . file imports
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            let target = if let Some(rest) = tr.strip_prefix("source ") {
                Some(rest.trim())
            } else if let Some(rest) = tr.strip_prefix(". ") {
                Some(rest.trim())
            } else {
                None
            };
            if let Some(t) = target {
                let path = t.split_whitespace().next().unwrap_or("")
                    .trim_matches(|c| c == '"' || c == '\'' || c == ';');
                if !self.facts.imports.iter().any(|imp| imp.module == path) {
                    self.facts.imports.push(Import {
                        line: lno,
                        module: path.to_string(),
                        name: String::new(),
                        alias: String::new(),
                        kind: 0,
                    });
                }
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A5: local/declare/typeset/export/readonly declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            let kw = ["local ", "declare ", "typeset ", "export ", "readonly "]
                .iter().find(|k| tr.starts_with(**k));
            if let Some(k) = kw {
                let rest = tr[k.len()..].trim();
                let owner = find_owner(&self.facts.symbols, lno);
                for tok in rest.split_whitespace() {
                    if tok.starts_with('-') { continue; }
                    let vname = tok.split('=').next().unwrap_or("");
                    if !vname.is_empty() && (vname.as_bytes()[0].is_ascii_alphabetic() || vname.as_bytes()[0] == b'_')
                        && vname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        add_call(&mut self.facts.symbols, owner, vname, lno);
                    }
                }
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A6: pipeline and &&/|| chained commands
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.contains('|') || tr.contains("&&") {
                let owner = find_owner(&self.facts.symbols, lno);
                for seg in tr.split("&&").flat_map(|s| s.split("||")).flat_map(|s| s.split('|')) {
                    let seg = seg.trim();
                    if let Some(cmd) = seg.split_whitespace().next() {
                        if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                            && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            add_call(&mut self.facts.symbols, owner, cmd, lno);
                        }
                    }
                }
            }
        }

        // A7: printf/echo/builtin calls. Only the command word is a call:
        // `echo helper` prints the word `helper`, it does not run it, and
        // reading the first three words as calls made every argument of an
        // echo a reference. `builtin helper` does run helper, so the wrapped
        // word is read too.
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            let mut words = tr.split_whitespace();
            let Some(head) = words.next() else { continue };
            if !matches!(head, "printf" | "echo" | "builtin") {
                continue;
            }
            let owner = find_owner(&self.facts.symbols, lno);
            add_call(&mut self.facts.symbols, owner, head, lno);
            if head == "builtin" {
                if let Some(next) = words.find(|word| !word.starts_with('-')) {
                    let next = next.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'));
                    if !next.is_empty() && next.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                        add_call(&mut self.facts.symbols, owner, next, lno);
                    }
                }
            }
            let ids = extract_sh_idents(tr);
            emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
        }

        // A8: if/elif/while/until conditions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("if ") || tr.starts_with("elif ") || tr.starts_with("while ") || tr.starts_with("until ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A9: for loop headers
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A10: return / exit statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("return ") || tr == "return" || tr.starts_with("exit ") || tr == "exit" {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A11: array declarations and indexed assignments
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("=(") || tr.contains("]+=") || tr.contains("]=") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A12: parameter expansions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("${") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A13: arithmetic expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("((") || tr.starts_with("let ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A14: heredocs and herestrings
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("<<") {
                let owner = find_owner(&self.facts.symbols, lno);
                if let Some(cmd) = tr.split_whitespace().next() {
                    if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                        && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    {
                        add_call(&mut self.facts.symbols, owner, cmd, lno);
                    }
                }
            }
        }

        // A15: process substitutions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            for pat in ["<(", ">("] {
                if let Some(pos) = clean.find(pat) {
                    let inner = &clean[pos + 2..];
                    if let Some(cmd) = inner.split_whitespace().next() {
                        let cmd = cmd.trim_end_matches(')');
                        if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                            && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            let owner = find_owner(&self.facts.symbols, lno);
                            add_call(&mut self.facts.symbols, owner, cmd, lno);
                        }
                    }
                }
            }
        }

        // A16: trap signal handlers
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("trap ") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "trap", lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A17: eval / exec / command wrappers
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            for kw in ["eval ", "exec ", "command "] {
                if let Some(rest) = tr.strip_prefix(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim(), lno);
                    for tok in rest.split_whitespace() {
                        if tok.starts_with('-') { continue; }
                        let cmd = tok.trim_matches(|c| c == '"' || c == '\'');
                        if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                            && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            add_call(&mut self.facts.symbols, owner, cmd, lno);
                        }
                        break;
                    }
                }
            }
        }

        // A18: shift / set / shopt / unset
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            for kw in ["shift", "set ", "shopt ", "unset "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim(), lno);
                }
            }
        }

        // A19: read / mapfile / readarray
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            for kw in ["read ", "mapfile ", "readarray "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim(), lno);
                    let ids = extract_sh_idents(tr);
                    emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
                }
            }
        }

        // A20: select loops
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("select ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_sh_idents(tr);
                emit_x_ev(&mut self.facts.symbols, owner, lno, &ids);
            }
        }

        // A21: coproc and subshell command groups
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("coproc ") || (tr.starts_with('(') && !tr.starts_with("((")) {
                let inner = tr.trim_start_matches("coproc ").trim_start_matches('(').trim();
                if let Some(cmd) = inner.split_whitespace().next() {
                    if !cmd.is_empty() && (cmd.as_bytes()[0].is_ascii_alphabetic() || cmd.as_bytes()[0] == b'_')
                        && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    {
                        let owner = find_owner(&self.facts.symbols, lno);
                        add_call(&mut self.facts.symbols, owner, cmd, lno);
                    }
                }
            }
        }

        // A22: getopts
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            if clean.contains("getopts ") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "getopts", lno);
            }
        }

        // A23: alias / unalias / type / hash
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            for kw in ["alias ", "unalias ", "type ", "hash "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim(), lno);
                }
            }
        }

        // A24: cd / pushd / popd / umask / ulimit
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let tr = clean.trim();
            for kw in ["cd ", "pushd ", "popd", "umask ", "ulimit "] {
                if tr.starts_with(kw) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, kw.trim(), lno);
                }
            }
        }

        // A25: quoted $VAR references in commands
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_sh_comment(raw_line);
            let bytes = clean.as_bytes();
            let mut i = 0;
            while i + 1 < bytes.len() {
                if bytes[i] == b'$' && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_') {
                    let st = i + 1;
                    let mut j = st;
                    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                        j += 1;
                    }
                    let vname = &clean[st..j];
                    if !vname.is_empty() {
                        let owner = find_owner(&self.facts.symbols, lno);
                        add_call(&mut self.facts.symbols, owner, vname, lno);
                    }
                    i = j;
                    continue;
                }
                i += 1;
            }
        }
    }
}
