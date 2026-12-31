//! C and C++ items that a macro is a part of. The grammar says which words are
//! macros, so an item is read here as its names and the calls among them.

use super::c_family::mixed;
use super::*;

/// A name of an item, or a call: a name and what follows it in parentheses.
struct Part {
    line: u32,
    name: Option<String>,
    form: String,
}

/// The names between two bodies of an item.
#[derive(Default)]
struct Segment {
    parts: Vec<Part>,
    called: bool,
}

impl Segment {
    fn form(&self) -> String {
        mixed(self.parts.iter().map(|part| part.form.clone()).collect())
    }

    fn lines(&self) -> bool {
        self.parts.first().zip(self.parts.last()).is_some_and(|(first, last)| first.line < last.line)
    }
}

/// What an item holds, but does not name.
fn is_body(kind: &str) -> bool {
    matches!(kind, "struct_body" | "class_body" | "enum_body" | "compound_statement" | "requirement_body" | "initializer_list")
}

fn is_macro_part(kind: &str) -> bool {
    matches!(kind, "macro_specifier" | "trailing_macro" | "attribute" | "macro_name")
}

impl<'a> Walker<'a> {
    /// The index of the call of `path` on `line`, which may be filed already.
    fn c_called(&mut self, path: &str, line: u32) -> usize {
        let calls = &self.facts.symbols[self.frame().symbol].calls;
        let known = calls.iter().rev().take(64).position(|call| call.line == line && call.path == path);
        match known {
            Some(back) => calls.len() - 1 - back,
            None => self.push_call(path.to_string(), line),
        }
    }

    fn c_segments(&mut self, nodes: &[u32]) -> Vec<Segment> {
        let mut out = vec![Segment::default()];
        for &node in nodes {
            self.c_segment(node, &mut out);
        }
        out.retain(|segment| !segment.parts.is_empty());
        out
    }

    fn c_segment(&mut self, id: u32, out: &mut Vec<Segment>) {
        let (kind, line) = (self.kind(id), self.line(id));
        if is_body(kind) {
            return out.push(Segment::default());
        }
        let Some(segment) = out.last_mut() else { return };
        match kind {
            "attribute" => {
                self.call_texts.insert(id, String::new());
                let index = self.c_called("__attribute__", line);
                let words = self.c_words_of(id);
                let args = words.iter().filter(|word| !word.starts_with("__attribute")).map(|word| self.c_param_form(std::slice::from_ref(word)));
                let form = format!("[\"c\",{index},0,[{}]]", mixed(args.collect()));
                segment.parts.push(Part { line, name: None, form });
                segment.called = true;
            }
            "arguments" | "parameter_list" => {
                let args = match kind {
                    "arguments" => self.arguments(id),
                    _ => format!("[{}]", self.c_parameter_forms(id).join(",")),
                };
                // `RUN(a)(b)` calls what `RUN(a)` returns.
                let (path, receiver, line) = match segment.parts.pop() {
                    Some(Part { name: Some(name), line, .. }) => (name, String::from("0"), line),
                    Some(Part { form, line, .. }) => (String::from(".call"), form, line),
                    // `requires(T first, U last) { … }`
                    None => {
                        let forms = self.c_parameter_forms(id);
                        segment.parts.extend(forms.into_iter().map(|form| Part { line, name: None, form }));
                        return;
                    }
                };
                let index = self.c_called(&path, line);
                segment.parts.push(Part { line, name: None, form: format!("[\"c\",{index},{receiver},{args}]") });
                segment.called = true;
            }
            "scoped_type_name" | "scoped_name" if !self.c_has_kind(id, "template_arguments") => {
                let name = self.c_words_of(id).join(".");
                segment.parts.push(Part { line, form: self.c_param_form(std::slice::from_ref(&name)), name: Some(name) });
            }
            _ if self.node(id).first_child == NONE => {
                if let Some(name) = self.leaf_name(id) {
                    segment.parts.push(Part { line, form: self.c_param_form(std::slice::from_ref(&name)), name: Some(name) });
                }
            }
            _ => {
                for child in self.children(id) {
                    self.c_segment(child, out);
                }
            }
        }
    }

    /// The names and calls of the item that `nodes` make up, without what is in
    /// its bodies.
    pub(crate) fn c_item_form(&mut self, nodes: &[u32]) -> String {
        let parts = self.c_segments(nodes).into_iter().flat_map(|segment| segment.parts);
        mixed(parts.map(|part| part.form).collect())
    }

    /// Writes the lines of a member that macros or a list of names are a part
    /// of, and adds each to `taken`: `ALIGNED(8) node_t first;`,
    /// `struct { … } ALIGNED(8) first, second;`.
    pub(crate) fn c_member_events(&mut self, members: &[Vec<u32>], taken: &mut Vec<u32>) {
        let (mut segments, mut lines) = (Vec::new(), Vec::new());
        for member in members {
            for (at, segment) in self.c_segments(member).into_iter().enumerate() {
                let line = segment.parts[0].line;
                if (segment.called || at > 0 && segment.lines()) && !taken.contains(&line) {
                    lines.push(line);
                }
                segments.push((line, segment.form()));
            }
        }
        // The other members on such a line are written with it.
        for (line, form) in segments.iter().filter(|(line, _)| lines.contains(line)) {
            self.lexer_event(b'x', *line, &[], form, false);
        }
        taken.extend(lines);
    }

    /// `GROUP(, addrs, , int from; int to;);`: a macro takes whole members.
    pub(crate) fn c_member_group(&mut self, id: u32) -> String {
        let children = self.children(id);
        let words: Vec<String> = children.iter().skip(1).flat_map(|&child| self.c_words_of(child)).collect();
        let name = children.first().map(|&name| self.text_string(name)).unwrap_or_default();
        let index = self.c_called(&name, self.line(id));
        format!("[\"c\",{index},0,[{}]]", mixed(words.iter().map(|word| self.c_param_form(std::slice::from_ref(word))).collect()))
    }

    /// A declaration outside of a body that a macro is a part of. What it
    /// declares may stand on a later line than the macro.
    pub(crate) fn c_macro_item(&mut self, id: u32) {
        let item = matches!(self.kind(id), "declaration_statement" | "macro_call_statement" | "macro_qualified_item");
        if !item || !self.c_names_macro(id) && !self.c_names_macro_below(id) {
            return;
        }
        let nodes = self.children(id);
        let nodes: Vec<u32> = nodes.iter().copied().take_while(|&node| self.kind(node) != "=").collect();
        for segment in self.c_segments(&nodes) {
            let first = segment.parts[0].line;
            self.lexer_event(b'x', first, &[], &segment.form(), false);
            for part in segment.parts.iter().filter(|part| part.name.is_none() && part.line > first) {
                self.lexer_event(b'x', part.line, &[], &part.form, false);
            }
        }
    }

    fn c_names_macro(&self, id: u32) -> bool {
        self.children(id).into_iter().any(|child| {
            let kind = self.kind(child);
            is_macro_part(kind) || !is_body(kind) && kind != "parameter_list" && self.c_names_macro(child)
        })
    }

    /// Whether a function whose name is on a line below its type has a macro among
    /// its parameters.
    fn c_names_macro_below(&self, id: u32) -> bool {
        let Some(list) = self.c_descendant(id, "parameter_list") else { return false };
        self.line(list) > self.line(id) && self.children(list).into_iter().any(|child| self.c_names_macro(child))
    }

    /// `interface node : public base { … }`: a macro stands for the `struct`.
    pub(crate) fn c_macro_aggregate(&mut self, id: u32) {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "struct_body") else { return };
        let (line, head) = (self.line(id), &children[..at]);
        let form = self.c_item_form(head);
        self.lexer_event(b'x', line, &[], &form, false);
        let colon = head.iter().position(|&child| self.kind(child) == ":");
        let named = |nodes: &[u32]| -> Vec<String> {
            nodes.iter().filter(|&&node| self.kind(node) == "identifier").map(|&node| self.text_string(node)).collect()
        };
        let names = named(&head[..colon.unwrap_or(at)]);
        let mut bases = colon.map_or_else(Vec::new, |colon| named(&head[colon..]));
        bases.retain(|base| !matches!(base.as_str(), "public" | "private" | "protected" | "virtual"));
        // `_STRUCT_NODE { … }` leaves the name to the macro.
        if let Some(name) = names.last().filter(|_| names.len() > 1 || colon.is_some()).cloned() {
            let index = self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
            self.facts.symbols[index].bases = bases;
            self.facts.symbols[index].end_line = self.end_line(id);
            let symbol = self.frame().symbol;
            self.stack.push(Frame { node: id, symbol, class: name, receiver: String::new(), container: true, defines: Some(index) });
        }
        self.c_field_events(children[at]);
    }

    /// What `template <…> requires …` asks for, with the class it is about.
    pub(crate) fn cpp_constraint(&mut self, id: u32) {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "requires_clause") else { return };
        let class = children[at + 1..].iter().any(|&child| self.c_has_kind(child, "class_specifier"));
        let slice = &children[at..if class { children.len() } else { at + 1 }];
        let segments = self.c_segments(slice);
        let form = self.c_item_form(slice);
        self.lexer_event(b'x', self.line(children[at]), &[], &form, false);
        for segment in segments.iter().skip(1) {
            if let Some(first) = segment.parts.first() {
                self.lexer_event(b'x', first.line, &[], &segment.form(), false);
            }
        }
    }

    /// Names and calls inside a C++20 `requirement_body`, preserving compound
    /// requirements (`{ expr } -> constraint;`) and call receivers (`T::f()`).
    fn cpp_requirement_collect(&mut self, id: u32, out: &mut Vec<String>) {
        match self.kind(id) {
            "call_expression" => {
                let form = self.form(id);
                if form != "0" {
                    out.push(form);
                }
            }
            // `bool_constant<T::flag()>::value`: a call inside template
            // arguments parses as a type followed by a parameter list.
            "template_arguments" => {
                let parts = self.children(id);
                let mut i = 0;
                while i < parts.len() {
                    let typed = matches!(self.kind(parts[i]), "plain_type_name" | "user_type_name" | "scoped_type_name");
                    if typed && i + 1 < parts.len() && self.kind(parts[i + 1]) == "parameter_list" {
                        if let Some(path) = self.c_path(parts[i]) {
                            let line = self.line(parts[i]);
                            let index = self.c_called(&path, line);
                            let receiver = match path.rsplit_once('.') {
                                Some((base, _)) if !base.is_empty() => self.c_param_form(&[base.to_string()]),
                                _ => String::from("0"),
                            };
                            let args = self.c_parameter_forms(parts[i + 1]).join(",");
                            out.push(format!("[\"c\",{index},{receiver},[{args}]]"));
                            i += 2;
                            continue;
                        }
                    }
                    self.cpp_requirement_collect(parts[i], out);
                    i += 1;
                }
            }
            "scoped_type_name" | "scoped_name" if !self.c_has_kind(id, "template_arguments") => {
                let name = self.c_words_of(id).join(".");
                if !name.is_empty() {
                    out.push(self.c_param_form(std::slice::from_ref(&name)));
                }
            }
            _ if self.node(id).first_child == NONE => {
                if let Some(name) = self.leaf_name(id) {
                    out.push(self.c_param_form(std::slice::from_ref(&name)));
                }
            }
            _ => {
                for child in self.children(id) {
                    self.cpp_requirement_collect(child, out);
                }
            }
        }
    }

    /// The values that only C++ writes.
    pub(crate) fn cpp_value(&mut self, id: u32) -> Option<String> {
        let children = self.children(id);
        match self.kind(id) {
            // `Range{first, last}`
            "braced_init_expression" => {
                let (&list, class) = children.split_last()?;
                let mut parts: Vec<String> = class.iter().map(|&part| self.form(part)).collect();
                parts.extend(self.c_initializer_elements(list));
                Some(mixed(parts))
            }
            // `requires(T value) { value.size(); }`
            "requires_expression" => {
                let mut parts = Vec::new();
                for &part in &children {
                    if self.kind(part) == "requirement_body" {
                        let mut body_parts = Vec::new();
                        for req in self.children(part) {
                            self.cpp_requirement_collect(req, &mut body_parts);
                        }
                        if !body_parts.is_empty() {
                            parts.push(mixed(body_parts));
                        }
                    } else {
                        parts.push(self.c_item_form(&[part]));
                    }
                }
                parts.retain(|part| part != "0");
                Some(mixed(parts))
            }
            "nullptr" => Some(String::from("[\"n\",\"nullptr\"]")),
            // `sizeof(TYPE(node))` calls the macro; `sizeof(Box<T, 0>)` keeps
            // constant template arguments alongside the type words.
            "sizeof_expression" => {
                let operand = self.child_of_kind(id, "sizeof_operand")?;
                if let Some(group) = self.child_of_kind(operand, "parenthesized_expression") {
                    if let Some(call) = self.child_of_kind(group, "call_expression") {
                        return Some(self.form(call));
                    }
                }
                if self.c_has_kind(operand, "template_arguments") {
                    let mut parts: Vec<String> = self
                        .c_words_of(operand)
                        .into_iter()
                        .map(|word| {
                            let mut part = String::from("[\"n\",");
                            push_string(&mut part, &word);
                            part.push(']');
                            part
                        })
                        .collect();
                    if self.c_has_kind(operand, "number") || self.c_has_kind(operand, "char_literal") {
                        parts.push(String::from("0"));
                    }
                    if !parts.is_empty() {
                        return Some(mixed(parts));
                    }
                }
                None
            }
            // `[&] { value = x.load(); return f(value); }`: a lambda passed as
            // an expression evaluates to the names, calls, and constants inside.
            "lambda_expression" => {
                let parts = self.cpp_lambda_parts(id);
                (!parts.is_empty()).then(|| mixed(parts))
            }
            // `[] { ... }()`: an immediately-invoked lambda evaluates to the
            // names in its body and any call arguments rather than `0`.
            "call_expression" => {
                let callee = children.iter().copied().find(|&child| !self.is_layout(child))?;
                if self.kind(callee) != "lambda_expression" {
                    return None;
                }
                let mut parts = self.cpp_lambda_parts(callee);
                if let Some(list) = self.child_of_kind(id, "arguments") {
                    let args = self.c_item_form(&[list]);
                    if args != "0" {
                        parts.push(args);
                    }
                }
                (!parts.is_empty()).then(|| mixed(parts))
            }
            _ => None,
        }
    }

    fn cpp_lambda_parts(&mut self, lambda: u32) -> Vec<String> {
        let mut parts = Vec::new();
        let mut stack = vec![lambda];
        while let Some(node) = stack.pop() {
            match self.kind(node) {
                "call_expression" | "new_expression" => {
                    parts.push(self.form(node));
                }
                "lambda_capture" => {
                    parts.push(String::from("0"));
                    for child in self.children(node).into_iter().rev() {
                        stack.push(child);
                    }
                }
                "identifier" | "true" | "false" | "nullptr" | "int" | "bool" | "char" | "short" | "long" | "float" | "double" | "void" | "signed" | "unsigned" => {
                    let name = self.text_string(node);
                    if !name.is_empty() {
                        let mut part = String::from("[\"n\",");
                        push_string(&mut part, &name);
                        part.push(']');
                        parts.push(part);
                    }
                }
                "number" | "string_literal" | "char_literal" => parts.push(String::from("0")),
                "scoped_type_name" | "qualified_expression" => {
                    if let Some(path) = self.c_path(node) {
                        let mut part = String::from("[\"n\",");
                        push_string(&mut part, &path);
                        part.push(']');
                        parts.push(part);
                    }
                    if let Some(args) = self.child_of_kind(node, "template_arguments") {
                        stack.push(args);
                    }
                }
                _ => {
                    for child in self.children(node).into_iter().rev() {
                        stack.push(child);
                    }
                }
            }
        }
        parts
    }
}
