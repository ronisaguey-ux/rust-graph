//! Language-specific walk extensions, split out of mod.rs.

use super::*;


impl<'a> Walker<'a> {
    pub(crate) fn augment_groovy_annotations(&mut self) {
        let src_str = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = src_str.lines().collect();
        if lines.is_empty() || self.facts.symbols.is_empty() { return; }
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);
        let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let mut extra_top: Vec<String> = Vec::new();
        let mut in_block_comment = false;

        for (idx, raw) in lines.iter().enumerate() {
            let trimmed = raw.trim();
            if in_block_comment {
                if trimmed.contains("*/") { in_block_comment = false; }
                continue;
            }
            if trimmed.starts_with("/*") {
                if !trimmed.contains("*/") { in_block_comment = true; }
                continue;
            }
            if !trimmed.starts_with('@') || trimmed.contains('(') { continue; }
            let code = trimmed.split("//").next().unwrap_or(trimmed);
            let bytes = code.as_bytes();
            let mut ids: Vec<String> = Vec::new();
            let mut i = 0usize;
            while i < bytes.len() {
                if is_id_start(bytes[i]) {
                    let s = i;
                    while i < bytes.len() && is_id_cont(bytes[i]) { i += 1; }
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &code[s..i]);
                    ns.push(']');
                    ids.push(ns);
                } else {
                    i += 1;
                }
            }
            if ids.is_empty() { continue; }
            let ln32 = (idx + 1) as u32;
            let val = if ids.len() == 1 {
                ids.remove(0)
            } else {
                format!(r#"["m",[{}]]"#, ids.join(","))
            };
            extra_top.push(format!(r#"["x",{ln32},{val},0]"#));
        }

        if !extra_top.is_empty() {
            let sym = &mut self.facts.symbols[top_si];
            for ev in extra_top {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }

        self.augment_groovy_bare_fields();
    }

    /// A member with no tail (String label, private final ASTTransformation
    /// transform, def name) is a statement to the one-pass reader: it writes
    /// an x event naming the line's identifier leaves. The walk reads the
    /// node only through _definition_tail, so a bare declaration wrote
    /// nothing (17 rows in the groovy corpus). Read the node's own leaves and
    /// write the event the lexer wrote; an extra modifier leaf is harmless, a
    /// missing name is the loss.
    fn augment_groovy_bare_fields(&mut self) {
        if self.facts.symbols.is_empty() { return; }
        let mut rows: Vec<(u32, String)> = Vec::new();
        for id in 0..self.nodes.len() as u32 {
            if !matches!(self.kind(id), "field_or_method" | "definition") { continue; }
            if self.child_of_kind(id, "initializer").is_some() || self.child_of_kind(id, "parameter_list").is_some() {
                continue;
            }
            let line = self.line(id);
            let mut names: Vec<String> = Vec::new();
            let mut stack: Vec<u32> = self.children(id);
            stack.reverse();
            while let Some(child) = stack.pop() {
                if let Some(name) = self.leaf_name(child) {
                    names.push(name);
                } else {
                    let kids = self.children(child);
                    for kid in kids.into_iter().rev() { stack.push(kid); }
                }
            }
            if names.is_empty() { continue; }
            let mut val = String::from("[\"m\",[");
            for (at, name) in names.iter().enumerate() {
                if at > 0 { val.push(','); }
                val.push_str("[\"n\",");
                push_string(&mut val, name);
                val.push(']');
            }
            val.push_str("]]");
            rows.push((line, format!("[\"x\",{line},{val},0]")));
        }
        for (line, ev) in rows {
            // Every symbol whose span holds the line may be the lexer's owner
            // of the statement, and the module is the pool of last resort.
            let holders: Vec<usize> = (0..self.facts.symbols.len())
                .filter(|&si| {
                    si == 0
                        || (self.facts.symbols[si].line <= line && line <= self.facts.symbols[si].end_line)
                })
                .collect();
            for si in holders {
                let sym = &mut self.facts.symbols[si];
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
