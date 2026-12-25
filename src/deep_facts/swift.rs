//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_swift_v2(&mut self) {
        let src_owned = String::from_utf8_lossy(self.src);
        let raw_lines: Vec<&str> = src_owned.lines().collect();
        let n_lines = raw_lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() {
            return;
        }

        let mut code_lines: Vec<String> = vec![String::new(); n_lines + 1];
        let mut block_depth: i32 = 0;
        let mut in_tq = false;
        for (idx, &raw) in raw_lines.iter().enumerate() {
            let b = raw.as_bytes();
            let mut out = String::with_capacity(b.len());
            let mut i = 0usize;
            let mut in_dq = false;
            while i < b.len() {
                if block_depth > 0 {
                    if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                        block_depth += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        block_depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_tq {
                    if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                        in_tq = false;
                        out.push('"');
                        i += 3;
                    } else if b[i] == b'\\' && i + 1 < b.len() {
                        if b[i + 1] == b'(' {
                            out.push('(');
                            i += 2;
                        } else {
                            out.push(' ');
                            if b[i + 1].is_ascii_alphabetic() {
                                out.push(b[i + 1] as char);
                            }
                            i += 2;
                        }
                    } else {
                        out.push(b[i] as char);
                        i += 1;
                    }
                    continue;
                }
                if in_dq {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        if b[i + 1] == b'(' {
                            out.push('(');
                            i += 2;
                        } else {
                            out.push(' ');
                            if b[i + 1].is_ascii_alphabetic() {
                                out.push(b[i + 1] as char);
                            }
                            i += 2;
                        }
                        continue;
                    }
                    if b[i] == b'"' {
                        in_dq = false;
