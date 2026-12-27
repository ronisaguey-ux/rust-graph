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
                        .and_then(|g| self.children(g).into_iter().rfind(|&part| self.kind(part) == "identifier"))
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
                let word = self.children(id).first().map_or_else(|| "typeof".to_string(), |&word| self.text_string(word));
                let idx = self.push_call(word, line);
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

    /// Opens the symbol of `- (id)initWithName:(NSString *)name age:(int)age`,
    /// named by the first part of the selector, with the names behind the
    /// colons as its parameters.
    pub(crate) fn objc_method(&mut self, id: u32) {
        let mut parts: Vec<u32> = Vec::new();
        for child in self.children(id) {
            if self.kind(child) == "method_selector" {
                parts.extend(self.children(child));
            } else {
                parts.push(child);
            }
        }
        let mut name = String::new();
        let mut params: Vec<String> = Vec::new();
        let mut behind_colon = false;
        for part in parts {
            match self.kind(part) {
                "-" | "+" | "method_type" | "__unused" => {}
                ":" => behind_colon = true,
                "," | "..." | ";" | "macro_attribute" | "compound_statement" => behind_colon = false,
                _ if behind_colon => {
                    params.push(self.text_string(part));
                    behind_colon = false;
                }
                _ if name.is_empty() => name = self.text_string(part),
                _ => {}
            }
        }
        let line = self.line(id);
        let index = self.add_symbol(name, String::new(), KIND_FUNCTION, line, params);
        self.stack.push(Frame { node: id, symbol: index, class: String::new(), receiver: String::new(), container: false, defines: Some(index) });
    }

    /// `X(int a) : b(a) { … }` in the body of `X` defines, `X(int a);` does not.
    pub(crate) fn objc_constructor(&mut self, id: u32) {
        if self.child_of_kind(id, "compound_statement").is_none() {
            return;
        }
        let children = self.children(id);
        let Some(list) = children.iter().position(|&child| self.kind(child) == "parameter_list") else { return };
        let Some(name) = children[..list].last().map(|&name| self.text_string(name)) else { return };
        let destroys = children[..list].iter().any(|&child| self.kind(child) == "~");
        let name = if destroys { format!("~{name}") } else { name };
        let (class, params) = (self.frame().class.clone(), self.c_params(children[list]));
        let index = self.add_symbol(name, class.clone(), KIND_FUNCTION, self.line(id), params);
        self.stack.push(Frame { node: id, symbol: index, class, receiver: String::new(), container: false, defines: Some(index) });
        for member in children {
            if self.kind(member) != "member_initializer" {
                continue;
            }
            if let Some(name) = self.first_identifier(member) {
                self.push_call(name, self.line(member));
            }
        }
    }

    /// `static void f(a, b) float a[4], b; { … }`: the types of the parameters.
    pub(crate) fn objc_parameter_declarations(&mut self, id: u32) {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "direct_declarator") else { return };
        let declarations: Vec<&[u32]> = children[at + 1..].split_inclusive(|&child| self.kind(child) == ";").collect();
        for declaration in declarations {
            if !declaration.last().is_some_and(|&last| self.kind(last) == ";") {
                continue;
            }
            let words: Vec<String> = declaration.iter().flat_map(|&part| self.c_words_of(part)).collect();
            let (line, value) = (self.line(declaration[0]), self.c_param_form(&words));
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }

    /// `struct A { int n = 0; T *p = nil; }`: a member with a value.
    pub(crate) fn objc_member_values(&mut self, body: u32) {
        let children = self.children(body);
        let ends = |&child: &u32| matches!(self.kind(child), ";" | "{" | "}" | "access_label");
        let members: Vec<&[u32]> = children.split(ends).collect();
        for member in members {
            if member.iter().any(|&part| self.kind(part) == "=") && !member.iter().any(|&part| self.c_has_kind(part, "parameter_list")) {
                self.objc_declarators(member);
            }
        }
    }

    /// The owner and the name in `A::f(int x)`.
    pub(crate) fn objc_scoped_function(&self, declarator: u32) -> Option<(String, String)> {
        let head = self.children(declarator).into_iter().take_while(|&child| self.kind(child) != "parameter_list");
        let head: Vec<u32> = head.flat_map(|child| if self.kind(child) == "scoped_identifier" { self.children(child) } else { vec![child] }).collect();
        let [.., owner, colons, name] = head.as_slice() else { return None };
        (self.kind(*colons) == "::").then(|| (self.text_string(*owner), self.text_string(*name)))
    }

    /// `_Pragma("…")` on a line of its own behind `@interface A : B` is a
    /// statement to the lexer.
    pub(crate) fn objc_head_macros(&mut self, id: u32) {
        let head = self.line(id);
        for child in self.children(id) {
            let line = self.line(child);
            if self.kind(child) == "macro_attribute" && line > head && self.child_of_kind(child, "macro_attribute_arguments").is_some() {
                let value = mixed(self.c_objc_decl_parts(child));
                self.lexer_event(b'x', line, &[], &value, false);
            }
        }
    }

    /// The name a declarator declares: `x[4]`, `(^done)(int)`, `self`.
    fn objc_declared(&self, id: u32) -> Option<u32> {
        let mut names = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "identifier" | "self" | "scoped_identifier" => names.push(child),
                "block_direct_declarator" | "parenthesized_declarator" | "direct_declarator" => names.extend(self.objc_declared(child)),
                _ => {}
            }
        }
        // `(__MACRO ^done)`: the name stands last.
        if self.kind(id) == "block_direct_declarator" { names.pop() } else { names.first().copied() }
    }

    /// Writes one assignment for each declarator among `parts` that has a
    /// value: `T *a = x, *b = y`. Returns whether there was any.
    fn objc_declarators(&mut self, parts: &[u32]) -> bool {
        let (mut declared, mut assigned) = (None, false);
        for (at, &part) in parts.iter().enumerate() {
            match self.kind(part) {
                "direct_declarator" => {
                    declared = self.objc_declared(part);
                    if let Some(name) = declared {
                        self.note_local(&self.text_string(name));
                    }
                }
                "=" => {
                    let (Some(name), Some(&value)) = (declared.take(), parts.get(at + 1)) else { continue };
                    assigned = true;
                    // `uintptr_t swift::mask = 1;`
                    let (line, name) = (self.line(name), self.c_path(name).unwrap_or_else(|| self.text_string(name)));
                    if self.kind(value) == "initializer_list" {
                        let elements = self.c_initializer_elements(value);
                        self.lexer_event(b'a', line, &[name], &format!("[\"m\",[{}]]", elements.join(",")), false);
                    } else {
                        self.assignment_parts(vec![name], value, line, false);
                    }
                }
                _ => {}
            }
        }
        assigned
    }

    /// `NSString *a = nil, *b = [x y];`. Whether the declaration is read here:
    /// a type with a body, and variables without a value, are not.
    pub(crate) fn objc_declaration(&mut self, id: u32) -> bool {
        if self.c_has_kind(id, "struct_body") || self.c_has_kind(id, "enum_body") {
            return false;
        }
        let parts = self.children(id);
        if self.objc_declarators(&parts) {
            return true;
        }
        // `NSUInteger busy:1;`: the width of a bit-field is not its value.
        if parts.iter().any(|&part| self.kind(part) == ":") {
            let names = self.c_words_of(id);
            let value = self.c_param_form(&names);
            self.lexer_event(b'x', self.line(id), &[], &value, false);
            return true;
        }
        // `CGFloat parts[[color count]];`: the message is a call.
        let mut sizes: Vec<u32> = parts.iter().copied().filter(|&part| self.kind(part) == "direct_declarator").collect();
        for kind in ["array_suffix", "message"] {
            sizes = sizes.iter().flat_map(|&part| self.children(part)).filter(|&child| self.kind(child) == kind).collect();
        }
        for size in sizes {
            self.form(size);
        }
        // `typedef int T;`, `id f(int x);`, `void (^done)(int);`
        let specifiers = parts.first().copied().filter(|&first| self.kind(first) == "declaration_specifiers");
        specifiers.is_some_and(|first| self.child_of_kind(first, "typedef").is_some())
            || parts.iter().any(|&part| self.kind(part) == "direct_declarator" && self.child_of_kind(part, "parameter_list").is_some())
    }

    /// `for (int i = 0; i < n; i++)`, `for (id each in list)`.
    pub(crate) fn objc_for(&mut self, id: u32) {
        self.event("[\"b\"]");
        if let Some(header) = self.child_of_kind(id, "for_in_header") {
            let parts = self.children(header);
            let Some(at) = parts.iter().position(|&part| self.kind(part) == "in") else { return };
            let name = parts[..at].iter().rev().find_map(|&part| match self.kind(part) {
                "identifier" => Some(part),
                "direct_declarator" => self.objc_declared(part),
                _ => None,
            });
            if let (Some(name), Some(&list)) = (name, parts.get(at + 1)) {
                self.assignment_parts(vec![self.text_string(name)], list, self.line(id), false);
            }
            return;
        }
        let Some(header) = self.child_of_kind(id, "for_header") else { return };
        let parts = self.children(header);
        let mut clauses = parts.split(|&part| self.kind(part) == ";");
        let init = clauses.next().unwrap_or_default().to_vec();
        let rest: Vec<u32> = clauses.flatten().copied().filter(|&part| !self.is_layout(part)).collect();
        if !self.objc_declarators(&init) {
            for part in init {
                self.for_init(part);
            }
        }
        for part in rest {
            self.objc_value_event(part);
        }
    }

    /// `@synchronized (self.lock) { … }` reads its lock.
    pub(crate) fn objc_synchronized(&mut self, id: u32) {
        let Some(group) = self.child_of_kind(id, "synchronized_arguments") else { return };
        if let Some(lock) = self.children(group).into_iter().find(|&part| !matches!(self.kind(part), "(" | ")")) {
            self.objc_value_event(lock);
        }
    }

    /// `@catch (NSException *e)`: the words between the brackets.
    pub(crate) fn objc_catch(&mut self, id: u32) {
        let words: Vec<String> = self.children(id).into_iter().filter(|&part| self.kind(part) != "compound_statement").flat_map(|part| self.objc_type_words(part)).collect();
        if !words.is_empty() {
            let (line, value) = (self.line(id), self.c_param_form(&words));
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
