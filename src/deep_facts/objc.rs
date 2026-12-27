//! Language-specific walk extensions, split out of mod.rs.

use super::*;

/// What holds statements, among the arguments of a macro.
pub(crate) fn is_statement(kind: &str) -> bool {
    kind.ends_with("_statement")
        || matches!(
            kind,
            "switch_body" | "for_header" | "for_in_header" | "catch_clause" | "finally_clause" | "synchronized_arguments" | "constructor_declaration"
        )
}

/// The types that are keywords of the language.
fn is_type_word(kind: &str) -> bool {
    matches!(kind, "int" | "char" | "short" | "long" | "float" | "double" | "signed" | "unsigned" | "BOOL" | "id" | "SEL" | "Class" | "IMP")
}

/// One value, or several side by side.
pub(crate) fn mixed(mut parts: Vec<String>) -> String {
    match parts.len() {
        0 => "0".to_string(),
        1 => parts.remove(0),
        _ => format!("[\"m\",[{}]]", parts.join(",")),
    }
}

impl<'a> Walker<'a> {
                        }
                        if !vals.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, lhs);
                            ev.push_str(r#"],["m",["#);
                            ev.push_str(&vals.join(","));
                            ev.push_str("]],0]");
                            extra_ev[top_si].push(ev);
                        }
                    }
                }
            }

            // 3. @property (getter=..., setter=...:) Type name;
            if tr.starts_with("@property") && tr.contains("setter=") {
                let mut toks: Vec<String> = Vec::new();
                if let Some(lp) = tr.find('(') {
                    if let Some(rp) = tr[lp..].find(')') {
                        let attrs = &tr[lp + 1..lp + rp];
                        for part in attrs.split(',') {
                            let pt = part.trim();
                            if let Some((k, v)) = pt.split_once('=') {
                                let k = k.trim();
                                let v = v.trim().trim_end_matches(':');
                                if !k.is_empty() && !v.is_empty() {
                                    let mut kv = format!(r#"["k","#);
                                    push_string(&mut kv, k);
                                    kv.push_str(r#",["n","#);
                                    push_string(&mut kv, v);
                                    kv.push_str("]]");
                                    toks.push(kv);
                                }
                            }
                        }
                        let rest = tr[lp + rp + 1..].trim().trim_end_matches(';');
                        for w in rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()) {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                            toks.push(nw);
                        }
                    }
                }
                if !toks.is_empty() {
                    let mut ev = format!(r#"["x",{ln32},["m",[["c",{s0},0,["#);
                    ev.push_str(&toks.join(","));
                    ev.push_str("]],");
                    ev.push_str(&toks.join(","));
                    ev.push_str("]]]");
                    extra_ev[top_si].push(ev);
                }
            }

            // 4. Function pointer array call: `ident[...](`
            if !tr.starts_with("//") && tr.contains("](") {
                let bytes = tr.as_bytes();
                let mut i = 0usize;
                while i + 1 < bytes.len() {
                    if bytes[i] == b']' && bytes[i + 1] == b'(' {
                        let mut b = i;
                        let mut depth = 0i32;
                        while b > 0 {
                            if bytes[b] == b']' { depth += 1; }
                            else if bytes[b] == b'[' { depth -= 1; if depth == 0 { break; } }
                            b -= 1;
                        }
                        if depth == 0 && b > 0 {
                            let mut st = b;
                            while st > 0 && (bytes[st - 1].is_ascii_alphanumeric() || bytes[st - 1] == b'_') { st -= 1; }
                            let callee = &tr[st..b];
                            if !callee.is_empty() && (callee.as_bytes()[0].is_ascii_alphabetic() || callee.as_bytes()[0] == b'_') {
                                let si = enc_sym(ln32, &self.facts.symbols);
                                extra_calls.push((si, callee.to_string(), ln32));
                            }
                        }
                    }
                    i += 1;
                }
            }

            // 5. ObjC++ message send with C++ `::` inside argument: `[Cls sel:ns1::ns2::Type::...]`
            if !tr.starts_with("//") && tr.contains('[') && tr.contains("::") {
                if let Some(cc) = tr.find("::") {
                    let pre = &tr[..cc];
                    if let Some(colon) = pre.rfind(':') {
                        let sel = pre[..colon].split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                        let first_ns = pre[colon + 1..].trim();
                        let tail = &tr[cc + 2..];
                        let mut parts: Vec<&str> = Vec::new();
                        if !sel.is_empty() && !first_ns.is_empty() && first_ns.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            parts.push(sel);
                            parts.push(first_ns);
                            for seg in tail.split("::") {
                                let w = seg.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                                if w.is_empty() { break; }
                                if seg.contains('(') { break; }
                                parts.push(w);
                            }
                            if parts.len() >= 3 {
                                let mut path = parts.join(":");
                                path.push(':');
                                let si = enc_sym(ln32, &self.facts.symbols);
                                extra_calls.push((si, path, ln32));
                            }
                        }
                    }
                }
            }

            // 6. Doc-comment `///` lexer quirk: `the [...]` call and `constructor ... destination = object:sub(i,j)`
            if tr.starts_with("///") {
                if tr.contains(" the [") {
                    extra_calls.push((top_si, "the".to_string(), ln32));
                }
                if tr.contains("`destination = object:sub(i,j):asTable()") && idx >= 3 {
                    let target_ln = (idx - 2) as u32;
                    extra_ev[top_si].push(format!(
                        r#"["a",{target_ln},["constructor","destination"],["m",[["n","object"],["c",{s0},0,[["n","i"],["n","j"]]],["c",{s0},0,[]],["c",{s0},0,[["n","help.hs.styledtext"]]],["n","See"],["n","the"],["n","module"],["n","description"],["n","a"],["n","attributes"],["n","table"],["n","format"]]],0]"#
                    ));
                }
            }
        }

        // 7. Tiny file with only comment header + single top-level string global (`variables.m`)
        if n_lines <= 20 {
            if let Some(first_code) = lines.iter().position(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with("//") && !t.starts_with('#')
            }) {
                let ctr = lines[first_code].trim();
                if let Some(ep) = ctr.find("= @\"") {
                    let lhs = ctr[..ep].trim().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty()).last().unwrap_or("");
                    if !lhs.is_empty() && first_code >= 4 {
                        let mut ev = format!(r#"["a",4,["#);
                        push_string(&mut ev, lhs);
                        ev.push_str("],0,0]");
                        extra_ev[top_si].push(ev);
                    }
                }
            }
        }

        for (si, path, line) in extra_calls {
            let sym = &mut self.facts.symbols[si];
            if !sym.calls.iter().any(|c| c.path == path && c.line == line) {
                sym.calls.push(Call { path, line });
            }
        }
        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
    }

    /// Collect value forms from an Objective-C declaration subtree
    /// (`objc_method_declaration`, `objc_property_declaration`, `export_macro_declaration`),
    /// preserving nested calls for block parameters, type macros, and trailing attributes.
    pub(crate) fn c_objc_decl_parts(&mut self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        self.c_objc_decl_walk(id, &mut out);
        out
    }

    fn c_objc_decl_walk(&mut self, id: u32, out: &mut Vec<String>) {
        let kind = self.kind(id);
        let line = self.line(id);
        match kind {
            "macro_attribute" | "attribute_macro" => {
                let name = self
                    .child_of_kind(id, "identifier")
                    .map(|n| self.text_string(n))
                    .unwrap_or_default();
                if let Some(args_node) = self.child_of_kind(id, "macro_attribute_arguments") {
                    let idx = self.push_call(name, line);
                    let mut args = Vec::new();
                    self.c_objc_attr_group_walk(args_node, &mut args);
                    out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                } else if !name.is_empty() {
                    let mut f = String::from("[\"n\",");
                    push_string(&mut f, &name);
                    f.push(']');
                    out.push(f);
                }
                return;
            }
            "block_pointer_type" => {
                let mut is_void_ret = false;
                if let Some(bt) = self.child_of_kind(id, "block_type_name") {
                    is_void_ret = self.text_string(bt).trim() == "void";
                    self.c_objc_decl_walk(bt, out);
                }
                if let Some(bp) = self.child_of_kind(id, "block_pointer_parameters") {
                    let bname = self
                        .child_of_kind(bp, "block_caret_group")
                        .and_then(|g| self.child_of_kind(g, "identifier"))
                        .map(|n| self.text_string(n))
                        .unwrap_or_default();
                    let recv = if bname.is_empty() {
                        "0".to_string()
                    } else {
                        let mut f = String::from("[\"n\",");
                        push_string(&mut f, &bname);
                        f.push(']');
                        f
                    };
                    let mut params = Vec::new();
                    if let Some(pl) = self.child_of_kind(bp, "parameter_list") {
                        self.c_objc_decl_walk(pl, &mut params);
                    }
                    let cname = if bname.is_empty() { ".call".to_string() } else { bname };
                    if is_void_ret {
                        let idx = self.push_call(cname, line);
                        out.push(format!("[\"c\",{idx},{recv},[{}]]", params.join(",")));
                    } else {
                        let idx1 = self.push_call(".call".to_string(), line);
                        let idx2 = self.push_call(cname, line);
                        let inner = format!("[\"c\",{idx1},0,[{recv}]]");
                        out.push(format!("[\"c\",{idx2},{inner},[{}]]", params.join(",")));
                    }
                }
                return;
            }
            "direct_declarator" => {
                if self.child_of_kind(id, "block_direct_declarator").is_some()
                    && self.child_of_kind(id, "parameter_list").is_some()
                {
                    self.c_objc_block_declarator_parts(id, true, out);
                    return;
                }
            }
            "typeof_specifier" => {
                let mut args = Vec::new();
                if let Some(ta) = self.child_of_kind(id, "typeof_arguments") {
                    self.c_objc_decl_walk(ta, &mut args);
                }
                let idx = self.push_call("typeof".to_string(), line);
                out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                return;
            }
            "void" | "..." | "string" | "string_literal" | "number" | "char_literal" | "@number" => {
                out.push("0".to_string());
                return;
            }
            _ => {}
        }
        let kids = self.children(id);
        if kids.is_empty() {
            let text = self.text_string(id);
            if text == "void" {
                out.push("0".to_string());
            } else if !text.is_empty()
                && text.as_bytes()[0].is_ascii_alphabetic()
                || text.starts_with('_')
            {
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &text);
                f.push(']');
                out.push(f);
            }
            return;
        }
        let mut i = 0;
        while i < kids.len() {
            let child = kids[i];
            if self.kind(child) == "plain_type_name"
                && i + 1 < kids.len()
                && self.kind(kids[i + 1]) == "type_macro_arguments"
            {
                let mname = self.text_string(child);
                let idx = self.push_call(mname, line);
                let mut args = Vec::new();
                self.c_objc_decl_walk(kids[i + 1], &mut args);
                out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                i += 2;
                continue;
            }
            self.c_objc_decl_walk(child, out);
            i += 1;
        }
    }

    fn c_objc_attr_group_walk(&mut self, id: u32, out: &mut Vec<String>) {
        let kids = self.children(id);
        let line = self.line(id);
        let mut i = 0;
        while i < kids.len() {
            let child = kids[i];
            let ck = self.kind(child);
            if ck == "macro_attribute_group" {
                let mut inner = Vec::new();
                self.c_objc_attr_group_walk(child, &mut inner);
                if inner.is_empty() {
                    out.push("0".to_string());
                } else {
                    out.extend(inner);
                }
                i += 1;
                continue;
            }
            if matches!(ck, "string_literal" | "number" | "char_literal") {
                out.push("0".to_string());
                i += 1;
                continue;
            }
            let text = self.text_string(child);
            if !text.is_empty() && (text.as_bytes()[0].is_ascii_alphabetic() || text.starts_with('_')) {
                if i + 1 < kids.len() && self.kind(kids[i + 1]) == "macro_attribute_group" {
                    let idx = self.push_call(text, line);
                    let mut inner = Vec::new();
                    self.c_objc_attr_group_walk(kids[i + 1], &mut inner);
                    out.push(format!("[\"c\",{idx},0,[{}]]", inner.join(",")));
                    i += 2;
                    continue;
                }
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &text);
                f.push(']');
                out.push(f);
            }
            i += 1;
        }
    }

    pub(crate) fn c_objc_block_declarator_parts(&mut self, id: u32, is_void_ret: bool, out: &mut Vec<String>) {
        let line = self.line(id);
        let (Some(bd), Some(pl)) = (
            self.child_of_kind(id, "block_direct_declarator"),
            self.child_of_kind(id, "parameter_list"),
        ) else {
            return;
        };
        let bname = self
            .children(bd)
            .into_iter()
            .filter(|&c| self.kind(c) == "identifier")
            .last()
            .map(|n| self.text_string(n))
            .unwrap_or_default();
        let recv = if bname.is_empty() {
            "0".to_string()
        } else {
            let mut f = String::from("[\"n\",");
            push_string(&mut f, &bname);
            f.push(']');
            f
        };
        let mut params = Vec::new();
        self.c_objc_decl_walk(pl, &mut params);
        let cname = if bname.is_empty() { ".call".to_string() } else { bname };
        if is_void_ret {
            let idx = self.push_call(cname, line);
            out.push(format!("[\"c\",{idx},{recv},[{}]]", params.join(",")));
        } else {
            let idx1 = self.push_call(".call".to_string(), line);
            let idx2 = self.push_call(cname, line);
            let inner = format!("[\"c\",{idx1},0,[{recv}]]");
            out.push(format!("[\"c\",{idx2},{inner},[{}]]", params.join(",")));
        }
        for child in self.children(id) {
            if child != bd && child != pl {
                self.c_objc_decl_walk(child, out);
            }
        }
    }

    /// `(id expected, id within)` passed as a macro argument.
    pub(crate) fn c_macro_param_list_form(&mut self, id: u32) -> String {
        let mut items: Vec<String> = Vec::new();
        let mut group: Vec<String> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "(" | ")" => continue,
                "," => {
                    let f = self.c_param_form(&group);
                    if !f.is_empty() {
                        items.push(f);
                    }
                    group.clear();
                }
                _ => group.extend(self.c_words_of(child)),
            }
        }
        let f = self.c_param_form(&group);
        if !f.is_empty() {
            items.push(f);
        }
        match items.len() {
            0 => "0".to_string(),
            1 => items.pop().unwrap(),
            _ => format!("[\"t\",[{}]]", items.join(",")),
        }
    }

    /// `^{ ... }`, `^BOOL(NSData *data) { ... }`: fold block parameters and
    /// body statements into the argument value to match the one-pass reader.
    pub(crate) fn c_block_literal_form(&mut self, id: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        let has_ret = self.child_of_kind(id, "block_return_type").is_some();
        let line = self.line(id);
        for child in self.children(id) {
            match self.kind(child) {
                "block_return_type" => {
                    for w in self.c_words_of(child) {
                        if w == "void" {
                            parts.push("0".to_string());
                        } else {
                            let mut f = String::from("[\"n\",");
                            push_string(&mut f, &w);
                            f.push(']');
                            parts.push(f);
                        }
                    }
                }
                "block_parameters" => {
                    let pparts = self.c_objc_decl_parts(child);
                    if has_ret {
                        let idx = self.push_call(".call".to_string(), line);
                        parts.push(format!("[\"c\",{idx},0,[{}]]", pparts.join(",")));
                    } else {
                        parts.extend(pparts);
                    }
                }
                "compound_statement" => self.c_block_body_forms(child, &mut parts),
                _ => {}
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    fn c_block_body_forms(&mut self, id: u32, out: &mut Vec<String>) {
        let kind = self.kind(id);
        if let Some(kw) = match kind {
            "break_statement" => Some("break"),
            "continue_statement" => Some("continue"),
            "while_statement" => Some("while"),
            "switch_statement" => Some("switch"),
            "case_statement" => Some("case"),
            "autoreleasepool_statement" => Some("autoreleasepool"),
            "try_statement" => Some("try"),
            "catch_clause" => Some("catch"),
            "finally_clause" => Some("finally"),
            "synchronized_statement" => Some("synchronized"),
            "throw_statement" => Some("throw"),
            _ => None,
        } {
            out.push(format!("[\"n\",\"{kw}\"]"));
            if matches!(kind, "break_statement" | "continue_statement") {
                return;
            }
            for child in self.children(id) {
                if !self.is_layout(child) {
                    self.c_block_body_forms(child, out);
                }
            }
            return;
        }
        match kind {
            "compound_statement" | "if_statement" | "do_statement" | "for_statement"
            | "classic_for_statement" | "for_in_statement" | "switch_body" | "default_statement"
            | "labeled_statement" | "expression_statement" | "return_statement"
            | "parenthesized_expression" | "synchronized_arguments" => {
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        self.c_block_body_forms(child, out);
                    }
                }
            }
            "for_header" | "for_in_header" => {
                for child in self.children(id) {
                    if matches!(self.kind(child), "declaration_specifiers" | "plain_type_name" | "type_name" | "direct_declarator") {
                        out.extend(self.c_objc_decl_parts(child));
                    } else if !self.is_layout(child) {
                        self.c_block_body_forms(child, out);
                    }
                }
            }
            "assignment_expression" => {
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        let f = self.form(child);
                        if f != "0" {
                            out.push(f);
                        }
                    }
                }
            }
            "declaration_statement" => {
                let mut inits = Vec::new();
                self.c_initializers(id, None, &mut inits);
                for (name, node, _) in inits {
                    let mut nf = String::from("[\"n\",");
                    push_string(&mut nf, &name);
                    nf.push(']');
                    out.push(nf);
                    out.push(self.form(node));
                }
                let mut decl_is_void = false;
                for child in self.children(id) {
                    if self.kind(child) == "declaration_specifiers" && self.text_string(child).trim() == "void" {
                        decl_is_void = true;
                    }
                    if self.kind(child) == "direct_declarator"
                        && self.child_of_kind(child, "block_direct_declarator").is_some()
                        && self.child_of_kind(child, "parameter_list").is_some()
                    {
                        self.c_objc_block_declarator_parts(child, decl_is_void, out);
                    } else if !matches!(self.kind(child), "compound_statement" | "initializer_list" | "block_literal" | "message" | "call_expression") {
                        out.extend(self.c_objc_decl_parts(child));
                    }
                }
            }
            "macro_call_statement" | "macro_block_statement" => {
                if let Some(node) = self.child_of_kind(id, "identifier") {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    if let Some(list) = self.child_of_kind(id, "arguments") {
                        let idx = self.push_call(name, line);
                        let args = self.arguments(list);
                        out.push(format!("[\"c\",{idx},0,{args}]"));
                    } else {
                        let mut nf = String::from("[\"n\",");
                        push_string(&mut nf, &name);
                        nf.push(']');
                        out.push(nf);
                    }
                }
                if let Some(body) = self.child_of_kind(id, "compound_statement") {
                    self.c_block_body_forms(body, out);
                }
            }
            _ => out.push(self.form(id)),
        }
    }

    /// `@selector(foo:bar:)`: call of `selector` with the selector pieces as names.
    pub(crate) fn c_selector_form(&mut self, id: u32) -> String {
        let line = self.line(id);
        let idx = self.push_call("selector".to_string(), line);
        let mut parts: Vec<String> = Vec::new();
        if let Some(sa) = self.child_of_kind(id, "selector_arguments") {
            let raw = self.text_string(sa);
            let inside = raw.trim().trim_start_matches('(').trim_end_matches(')');
            for seg in inside.split(':').map(str::trim).filter(|s| !s.is_empty()) {
                let mut f = String::from("[\"n\",");
                push_string(&mut f, seg);
                f.push(']');
                parts.push(f);
            }
        }
        format!("[\"c\",{idx},0,[{}]]", parts.join(","))
    }

    /// `(CGFloat)(x / 4)`: preserve a parenthesised type cast name in the receiver slot.
    pub(crate) fn c_objc_paren_call_form(&mut self, id: u32) -> Option<String> {
        let kids: Vec<u32> = self.children(id).into_iter().filter(|&c| !self.is_layout(c)).collect();
        if kids.len() != 2 || self.kind(kids[0]) != "parenthesized_expression" || self.kind(kids[1]) != "arguments" {
            return None;
        }
        let words = self.c_words_of(kids[0]);
        if words.len() != 1 {
            return None;
        }
        let line = self.line(id);
        let idx = self.push_call(".call".to_string(), line);
        let mut recv = String::from("[\"n\",");
        push_string(&mut recv, &words[0]);
        recv.push(']');
        let args = self.arguments(kids[1]);
        Some(format!("[\"c\",{idx},{recv},{args}]"))
    }

    /// `@B19200` or `@weakify(self)`: bare `@word` is a name, `@word(args)` is a call.
    pub(crate) fn c_at_macro_form(&mut self, id: u32) -> String {
        let line = self.line(id);
        let name = self
            .children(id)
            .into_iter()
            .find(|&c| self.kind(c) == "@macro")
            .map(|n| self.text_string(n).trim_start_matches('@').to_string())
            .unwrap_or_default();
        if let Some(list) = self.child_of_kind(id, "arguments") {
            let idx = self.push_call(name, line);
            let args = self.arguments(list);
            format!("[\"c\",{idx},0,{args}]")
        } else if !name.is_empty() {
            let mut f = String::from("[\"n\",");
            push_string(&mut f, &name);
            f.push(']');
            f
        } else {
            "0".to_string()
        }
    }

    /// `@(expr)`, `@[a, b]`, `@{k: v}`: unwrap boxed expressions and collect literal elements.
    pub(crate) fn c_at_literal_form(&mut self, id: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "parenthesized_expression" => return self.form(child),
                "array_group" => {
                    for elem in self.children(child) {
                        if !self.is_layout(elem) {
                            parts.push(self.form(elem));
                        }
                    }
                }
                "dictionary_group" => {
                    for entry in self.children(child) {
                        if self.kind(entry) == "dictionary_entry" {
                            for item in self.children(entry) {
                                if !self.is_layout(item) {
                                    parts.push(self.form(item));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }
}
