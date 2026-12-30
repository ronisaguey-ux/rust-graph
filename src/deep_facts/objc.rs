//! Language-specific walk extensions, split out of mod.rs.

use super::c_family::mixed;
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
                    is_void_ret = self.text(bt).trim_ascii() == b"void";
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
        if self.node(id).first_child == NONE {
            let raw = self.text(id);
            if raw == b"void" {
                out.push("0".to_string());
            } else if let Some(&first) = raw.first() {
                if first.is_ascii_alphabetic() || first == b'_' {
                    let text = String::from_utf8_lossy(raw);
                    let mut f = String::with_capacity(text.len() + 8);
                    f.push_str("[\"n\",");
                    push_string(&mut f, &text);
                    f.push(']');
                    out.push(f);
                }
            }
            return;
        }
        let kids = self.children(id);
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
            let raw = self.text(child);
            if raw.first().is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_') {
                let text = String::from_utf8_lossy(raw);
                if i + 1 < kids.len() && self.kind(kids[i + 1]) == "macro_attribute_group" {
                    let idx = self.push_call(text.into_owned(), line);
                    let mut inner = Vec::new();
                    self.c_objc_attr_group_walk(kids[i + 1], &mut inner);
                    out.push(format!("[\"c\",{idx},0,[{}]]", inner.join(",")));
                    i += 2;
                    continue;
                }
                let mut f = String::with_capacity(text.len() + 8);
                f.push_str("[\"n\",");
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

    /// Zero-allocation check for whether a subtree contains a `struct_body` or `enum_body`.
    fn objc_has_type_body(&self, id: u32) -> bool {
        let mut child = self.node(id).first_child;
        while child != NONE {
            let kind = self.kind(child);
            if matches!(kind, "struct_body" | "enum_body") {
                return true;
            }
            if matches!(kind, "type_specifier" | "struct_or_union_specifier" | "enum_specifier")
                && self.objc_has_type_body(child)
            {
                return true;
            }
            child = self.node(child).next_sibling;
        }
        false
    }

    /// `NSString *a = nil, *b = [x y];`. Whether the declaration is read here:
    /// a type with a body, and variables without a value, are not.
    pub(crate) fn objc_declaration(&mut self, id: u32) -> bool {
        if let Some(specs) = self.child_of_kind(id, "declaration_specifiers") {
            if self.objc_has_type_body(specs) {
                return false;
            }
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
        for &part in &parts {
            if self.kind(part) != "direct_declarator" {
                continue;
            }
            let mut suffix = self.node(part).first_child;
            while suffix != NONE {
                if self.kind(suffix) == "array_suffix" {
                    let mut inner = self.node(suffix).first_child;
                    while inner != NONE {
                        if self.kind(inner) == "message" {
                            self.form(inner);
                        }
                        inner = self.node(inner).next_sibling;
                    }
                }
                suffix = self.node(suffix).next_sibling;
            }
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
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }

    /// The words of a type or a declaration, a scoped name as one path.
    fn objc_type_words(&self, id: u32) -> Vec<String> {
        if self.kind(id) == "plain_type_name" && self.child_of_kind(id, "::").is_some() {
            return vec![self.c_words_of(id).join(".")];
        }
        let children = self.children(id);
        if children.is_empty() { self.c_words_of(id) } else { children.into_iter().flat_map(|child| self.objc_type_words(child)).collect() }
    }

    fn objc_name(&self, name: &str) -> String {
        self.c_param_form(&[name.to_string()])
    }

    /// `f(…)`, for a macro whose name and arguments are children of `id`.
    fn objc_named_call(&mut self, id: u32) -> String {
        let name = self.child_of_kind(id, "identifier").map(|name| self.text_string(name)).unwrap_or_default();
        let index = self.push_call(name, self.line(id));
        let arguments = self.child_of_kind(id, "arguments").map_or_else(|| "[]".to_string(), |list| self.arguments(list));
        format!("[\"c\",{index},0,{arguments}]")
    }

    /// What a macro takes that is no expression, and the C++ an Objective-C++
    /// file holds.
    pub(crate) fn objc_macro_form(&mut self, id: u32) -> Option<String> {
        let kind = self.kind(id);
        let children = self.children(id);
        let mut parts = Vec::new();
        match kind {
            "macro_operator" => {}
            "macro_text" => self.objc_text_values(&children, &mut parts),
            "string_macro" | "macro_condition" => return Some(self.objc_named_call(id)),
            // `@"a" NAME "b"`: a name between the pieces is read.
            "string" => {
                if !children.iter().any(|&child| matches!(self.kind(child), "identifier" | "string_macro" | "@macro")) {
                    return None;
                }
                for child in children {
                    parts.push(match self.kind(child) {
                        "@macro" => self.objc_name(self.text_string(child).trim_start_matches('@')),
                        "string_literal" => "0".to_string(),
                        _ => self.form(child),
                    });
                }
            }
            // `CASE(SEL, run)`: a type is a name there, `void` is none.
            "declaration_specifiers" => {
                if self.c_has_kind(id, "typeof_specifier") {
                    return Some(mixed(self.c_objc_decl_parts(id)));
                }
                let words: Vec<String> = self.objc_type_words(id).into_iter().filter(|word| word != "void" && word != "const").collect();
                parts.extend(words.iter().map(|word| self.objc_name(word)));
            }
            // `va_arg(args, NSString *)`
            "macro_type_argument" => parts.extend(self.objc_type_words(id).iter().map(|word| self.objc_name(word))),
            // `M(id each = [list next])`
            "argument_declaration" => {
                let value = children.iter().position(|&child| self.kind(child) == "=").map_or(children.len(), |at| at + 1);
                for &child in &children[..value.saturating_sub(1)] {
                    parts.extend(self.objc_type_words(child).iter().map(|word| self.objc_name(word)));
                }
                if let Some(&value) = children.get(value) {
                    parts.push(self.form(value));
                }
            }
            // `new Foo<int>(x)`, `make<int>(x)`: the names, and the call.
            "new_expression" | "template_call" => {
                let mut words: Vec<String> = Vec::new();
                if let Some(place) = self.child_of_kind(id, "new_placement") {
                    for value in self.children(place) {
                        if !matches!(self.kind(value), "(" | ")" | ",") {
                            parts.push(self.form(value));
                        }
                    }
                }
                for &child in children.iter().filter(|&&child| !matches!(self.kind(child), "arguments" | "new_placement")) {
                    words.extend(self.objc_type_words(child));
                }
                let words: Vec<String> = words.into_iter().filter(|word| word != "new").collect();
                parts.extend(words.iter().map(|word| self.objc_name(word)));
                let index = self.push_call(words.first().cloned().unwrap_or_default(), self.line(id));
                let arguments = self.child_of_kind(id, "arguments").map_or_else(|| "[]".to_string(), |list| self.arguments(list));
                parts.push(format!("[\"c\",{index},0,{arguments}]"));
            }
            "delete_expression" => {
                if let Some(&value) = children.last() {
                    parts.push(self.form(value));
                }
            }
            "lambda_expression" => {
                for child in children {
                    match self.kind(child) {
                        "compound_statement" => parts.push(self.objc_statement_form(child)),
                        _ => parts.extend(self.objc_type_words(child).iter().map(|word| self.objc_name(word))),
                    }
                }
            }
            // `f:BLOCK { … }`
            "macro_block" => {
                for child in children {
                    parts.push(if self.kind(child) == "compound_statement" { self.objc_statement_form(child) } else { self.form(child) });
                }
            }
            // `M(__bridge T, x)`, `M(compare:options:)`, `CGRect{…}`, `f(y) "tail"`
            _ => {
                for child in children {
                    if self.kind(child) == "bridge_qualifier" {
                        parts.push(self.objc_name(&self.text_string(child)));
                    } else if !self.is_layout(child) {
                        parts.push(self.form(child));
                    }
                }
            }
        }
        Some(mixed(parts))
    }

    /// `SHADER(varying vec2 at; void main() { … })`: the names and the calls
    /// in a text of another language.
    fn objc_text_values(&mut self, items: &[u32], parts: &mut Vec<String>) {
        let mut at = 0;
        while at < items.len() {
            let item = items[at];
            at += 1;
            match self.kind(item) {
                kind if matches!(kind, "identifier" | "self" | "super") || is_type_word(kind) && items.get(at).is_some_and(|&next| self.kind(next) == "macro_text_parens") => {
                    let mut path = self.text_string(item);
                    while at + 1 < items.len() && matches!(self.kind(items[at]), "." | "->") && self.kind(items[at + 1]) == "identifier" {
                        path = format!("{path}.{}", self.text_string(items[at + 1]));
                        at += 2;
                    }
                    if items.get(at).is_some_and(|&next| self.kind(next) == "macro_text_parens") {
                        let index = self.push_call(path, self.line(item));
                        let arguments = self.objc_text_arguments(items[at]);
                        parts.push(format!("[\"c\",{index},0,[{arguments}]]"));
                        at = self.objc_text_members(items, at + 1);
                    } else {
                        parts.push(self.objc_name(&path));
                    }
                }
                "macro_text_parens" | "macro_text_brackets" | "macro_text_braces" => {
                    let mut inner = Vec::new();
                    let inside = self.children(item);
                    self.objc_text_values(&inside, &mut inner);
                    // `(0.5)` is a value as well, `()` is none.
                    if !inner.is_empty() || inside.len() > 2 {
                        parts.push(mixed(inner));
                    }
                    at = self.objc_text_members(items, at);
                }
                kind if is_type_word(kind) || matches!(kind, "nil" | "YES" | "NO") => parts.push(self.objc_name(&self.text_string(item))),
                _ => {}
            }
        }
    }

    /// The arguments of a call in a text: each is one value.
    fn objc_text_arguments(&mut self, group: u32) -> String {
        let items = self.children(group);
        let inner = items.get(1..items.len().saturating_sub(1)).unwrap_or_default();
        if inner.is_empty() {
            return String::new();
        }
        let mut arguments = Vec::new();
        for item in inner.split(|&item| self.kind(item) == ",").map(<[u32]>::to_vec).collect::<Vec<_>>() {
            let mut parts = Vec::new();
            self.objc_text_values(&item, &mut parts);
            arguments.push(mixed(parts));
        }
        arguments.join(",")
    }

    /// `texture(a, b).rgb`: a member of a value that has no name is not read.
    fn objc_text_members(&self, items: &[u32], mut at: usize) -> usize {
        while at + 1 < items.len() && self.kind(items[at]) == "." && self.kind(items[at + 1]) == "identifier" {
            at += 2;
        }
        at
    }

    /// `LOCK(a = b; run(c);)`: the values of the statements a macro takes. They
    /// belong to the call, so the walk does not read the statements again.
    pub(crate) fn objc_statement_form(&mut self, id: u32) -> String {
        let mut parts = Vec::new();
        self.objc_statement_values(id, &mut parts);
        mixed(parts)
    }

    fn objc_statement_values(&mut self, id: u32, parts: &mut Vec<String>) {
        self.read.insert(id);
        if self.kind(id) == "macro_call_statement" {
            parts.push(self.objc_named_call(id));
            return;
        }
        let mut declared = None;
        for child in self.children(id) {
            match self.kind(child) {
                kind if is_statement(kind) => self.objc_statement_values(child, parts),
                "direct_declarator" | "declaration_specifiers" | "plain_type_name" | "catch_parameter" => {
                    if let Some(name) = self.objc_declared(child) {
                        let name = self.text_string(name);
                        self.note_local(&name);
                        declared = Some(name);
                    }
                    parts.extend(self.objc_type_words(child).iter().map(|word| self.objc_name(word)));
                }
                _ if self.is_layout(child) => {}
                _ => {
                    if let Some((name, value)) = self.objc_assigned(child) {
                        self.objc_bind(name, value);
                    } else if let Some(name) = declared.take() {
                        self.objc_bind(name, child);
                    }
                    parts.push(self.form(child));
                }
            }
        }
    }

    /// `x = [Lock new]` binds nothing, `x = Lock()` and `x = new Lock()` bind
    /// a `Lock`; a member is bound to whatever is called.
    fn objc_bind(&mut self, name: String, value: u32) {
        let class = self.constructed(value).or_else(|| {
            let called = (name.contains('.') && self.kind(value) == "call_expression").then(|| self.decl_path(value))?;
            called.rsplit('.').next().filter(|last| !last.is_empty()).map(str::to_string)
        });
        if let Some(class) = class {
            self.facts.vars.push((name, class));
        }
    }

    /// Whether the names `id` holds are no references, or were noted here.
    pub(crate) fn objc_scope_refs(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "macro_text" | "selector_text" | "string" | "macro_type_argument" | "lambda_expression" | "cast_type" | "user_cast_head" => true,
            "argument_declaration" => {
                for child in self.children(id) {
                    if self.kind(child) == "direct_declarator" {
                        if let Some(name) = self.objc_declared(child) {
                            self.note_local(&self.text_string(name));
                        }
                    }
                }
                if let Some(&value) = self.children(id).last() {
                    self.note_value_refs(value);
                }
                true
            }
            "type_initializer" => {
                if let Some(&list) = self.children(id).last() {
                    self.note_value_refs(list);
                }
                true
            }
            "designated_field" => {
                if let Some(&value) = self.children(id).last() {
                    self.note_value_refs(value);
                }
                true
            }
            kind => is_statement(kind),
        }
    }

    /// `a = b, c = go();`: the values after the comma belong to the first
    /// target as well, and each assignment among them has its own.
    pub(crate) fn objc_comma_statement(&mut self, id: u32) {
        let mut items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
        if items.is_empty() {
            return;
        }
        let first = items.remove(0);
        let line = self.line(first);
        let target = self.objc_assigned(first);
        let mut values = vec![match &target {
            Some((name, value)) => {
                self.note_local(name);
                self.note_value_refs(*value);
                self.form(*value)
            }
            None => self.form(first),
        }];
        let mut rows = Vec::new();
        for item in items {
            match self.objc_assigned(item) {
                Some((name, value)) => {
                    self.note_local(&name);
                    self.note_value_refs(value);
                    let value = self.form(value);
                    values.push(format!("[\"m\",[{},{value}]]", self.objc_name(&name)));
                    rows.push((self.line(item), name, value));
                }
                None => values.push(self.form(item)),
            }
        }
        let value = format!("[\"t\",[{}]]", values.join(","));
        match target {
            Some((name, _)) => self.lexer_event(b'a', line, &[name], &value, false),
            None => self.lexer_event(b'x', line, &[], &value, false),
        }
        for (line, name, value) in rows {
            self.lexer_event(b'a', line, &[name], &value, false);
        }
    }

    /// `self.a = b;`, `a[i] = b;`: one target and its value. Whether the
    /// statement is one.
    pub(crate) fn objc_assignment(&mut self, id: u32) -> bool {
        let mut item = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !self.is_layout(child) {
                if item.is_some() {
                    return false;
                }
                item = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        let Some(item) = item else { return false };
        if self.kind(item) != "assignment_expression" {
            return false;
        }
        let Some((name, value)) = self.objc_assigned(item) else { return false };
        let target = self.node(item).first_child;
        if target == NONE || self.kind(target) == "identifier" || self.kind(value) == "assignment_expression" {
            return false;
        }
        self.read.insert(item);
        self.form(target);
        let bound = self.facts.vars.len();
        let element = self.kind(target) == "subscript_expression";
        self.assignment_parts(vec![name.clone()], value, self.line(item), element);
        if self.facts.vars.len() == bound {
            self.objc_bind(name, value);
        }
        true
    }

    /// The target and the value of `a = b`, `a.b = c`.
    fn objc_assigned(&self, id: u32) -> Option<(String, u32)> {
        if self.kind(id) != "assignment_expression" {
            return None;
        }
        let target = self.node(id).first_child;
        if target == NONE {
            return None;
        }
        let equals = self.node(target).next_sibling;
        if equals == NONE || self.kind(equals) != "=" {
            return None;
        }
        let value = self.node(equals).next_sibling;
        if value == NONE || self.node(value).next_sibling != NONE {
            return None;
        }
        self.c_receiver_path(target).filter(|path| !path.is_empty() && !path.starts_with('.')).map(|path| (path, value))
    }

    /// `@onExit { … }`, `MutexLocker lock(mutex);`, `try { … } catch (…) { … }`
    pub(crate) fn objc_macro_statement(&mut self, id: u32) {
        let line = self.line(id);
        match self.kind(id) {
            "cpp_try_statement" => self.event("[\"b\"]"),
            "cpp_catch_clause" => {
                self.objc_catch(id);
                self.event("[\"e\"]");
            }
            "constructor_declaration" => {
                let children = self.children(id);
                let (Some(&class), Some(name)) = (children.first(), self.child_of_kind(id, "identifier")) else { return };
                let index = self.push_call(self.objc_type_words(class).join("."), line);
                let arguments = self.child_of_kind(id, "arguments").map_or_else(|| "[]".to_string(), |list| self.arguments(list));
                let (at, name) = (self.line(name), self.text_string(name));
                // `FAIL` and, on the next line, `f(x);`: a macro, then a call.
                if at > line {
                    let called = self.push_call(name, at);
                    self.lexer_event(b'x', line, &[], &format!("[\"c\",{called},0,{arguments}]"), false);
                    return;
                }
                self.note_local(&name);
                self.lexer_event(b'a', line, &[name], &format!("[\"c\",{index},0,{arguments}]"), false);
            }
            "using_declaration" => {}
            _ => {
                let value = self.c_at_macro_form(id);
                self.lexer_event(b'x', line, &[], &value, false);
            }
        }
    }

    fn objc_value_event(&mut self, id: u32) {
        let value = self.form(id);
        if value != "0" {
            let line = self.line(id);
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }

    /// `@available(iOS 13.0, *)`: a call with the names of the platforms.
    pub(crate) fn objc_available_form(&mut self, id: u32) -> String {
        let index = self.push_call("available".to_string(), self.line(id));
        let entries = self.child_of_kind(id, "availability_arguments").map(|list| self.children(list)).unwrap_or_default();
        let names: Vec<String> = entries
            .into_iter()
            .filter(|&entry| self.kind(entry) == "identifier")
            .map(|entry| self.c_param_form(&[self.text_string(entry)]))
            .collect();
        format!("[\"c\",{index},0,[{}]]", names.join(","))
    }

    /// `[a b].c.d`, `[a b][i]`: what is read of a value that has no name.
    /// `None` when the base has one, which makes the whole a path.
    pub(crate) fn objc_access_form(&mut self, id: u32) -> Option<String> {
        let (mut base, mut member_nodes, mut index) = (id, Vec::new(), None);
        loop {
            let first = self.node(base).first_child;
            match self.kind(base) {
                "field_expression" => {
                    if first == NONE {
                        return None;
                    }
                    let mut last = first;
                    let mut next = self.node(last).next_sibling;
                    while next != NONE {
                        last = next;
                        next = self.node(last).next_sibling;
                    }
                    member_nodes.push(last);
                    base = first;
                }
                "subscript_expression" => {
                    if first == NONE {
                        return None;
                    }
                    let second = self.node(first).next_sibling;
                    index = (second != NONE).then_some(second);
                    base = first;
                }
                _ => break,
            }
        }
        if self.c_receiver_path(base).is_some_and(|path| !path.is_empty()) {
            return None;
        }
        let mut items = vec![self.form(base)];
        // Only an index of the value itself is read, one of a member is not.
        if let Some(index) = index {
            let mut part = self.node(index).first_child;
            while part != NONE {
                if !matches!(self.kind(part), "[" | "]") {
                    items.push(self.form(part));
                }
                part = self.node(part).next_sibling;
            }
        }
        let mut members: Vec<String> = member_nodes.into_iter().map(|n| self.text_string(n)).collect();
        if !members.is_empty() {
            members.reverse();
            items.push(self.c_param_form(&[members.join(".")]));
        }
        Some(mixed(items))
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

    /// `@protocol(NSCopying)`: a call of `protocol` with the name in it.
    pub(crate) fn objc_protocol_form(&mut self, id: u32) -> String {
        let index = self.push_call("protocol".to_string(), self.line(id));
        let name = self.child_of_kind(id, "protocol_arguments").and_then(|group| self.child_of_kind(group, "identifier"));
        let name = name.map(|name| self.c_param_form(&[self.text_string(name)])).unwrap_or_default();
        format!("[\"c\",{index},0,[{name}]]")
    }

    /// `@synthesize window = _window, view, size = _size;`: a binding for each
    /// name with a value. The names in front of one that have none are bound
    /// with it.
    pub(crate) fn objc_synthesized_pairs(&mut self, id: u32) {
        let parts = self.children(id);
        let mut targets: Vec<(u32, String)> = Vec::new();
        for (at, &part) in parts.iter().enumerate() {
            match self.kind(part) {
                "=" => {
                    let Some(&value) = parts.get(at + 1) else { return };
                    let line = targets.last().map_or(self.line(id), |target| target.0);
                    let names: Vec<String> = std::mem::take(&mut targets).into_iter().map(|target| target.1).collect();
                    let value = self.c_param_form(&[self.text_string(value)]);
                    self.lexer_event(b'a', line, &names, &value, false);
                }
                "identifier" if at == 0 || self.kind(parts[at - 1]) != "=" => targets.push((self.line(part), self.text_string(part))),
                _ => {}
            }
        }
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
