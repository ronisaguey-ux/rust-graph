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
    }
}
