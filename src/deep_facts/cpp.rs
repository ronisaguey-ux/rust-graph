//! C++ declarations. Their grammar tells apart what the words of a C
//! declaration leave open, so nothing here reads the text again.

use super::*;

/// A type name referenced in C++ source; borrows a byte span from `self.src`
/// on the hot path to avoid per-identifier heap allocations.
pub(crate) enum TypeName {
    Span(u32, u32),
    Owned(String),
}

/// A type name in the source.
pub(crate) struct TypeUse {
    symbol: usize,
    line: u32,
    name: TypeName,
    made_with: Option<usize>,
}

/// Files the path that was read as a name, if there is one.
fn cpp_end_name(path: &mut String, parts: &mut Vec<String>) {
    if !path.is_empty() {
        let mut part = String::from("[\"n\",");
        push_string(&mut part, path);
        part.push(']');
        parts.push(part);
        path.clear();
    }
}

impl<'a> Walker<'a> {
    /// The nodes C++ reads in its own way. `false` leaves the node to the arms
    /// it shares with C.
    pub(crate) fn enter_cpp(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "declaration_statement" if self.c_enum_body(id).is_none() => self.cpp_declaration(id),
            // `TEST(Suite, Name) { … }` defines a function outside of any other.
            "macro_block" if !self.cpp_in_function() => {
                let Some(name) = self.first_identifier(id) else { return false };
                let index = self.add_symbol(name, String::new(), KIND_FUNCTION, self.line(id), Vec::new());
                self.stack.push(Frame { node: id, symbol: index, class: String::new(), receiver: String::new(), container: false, defines: Some(index) });
            }
            "macro_block" | "macro_line" => {
                if let (Some(name), Some(list)) = (self.first_identifier(id), self.child_of_kind(id, "arguments")) {
                    let line = self.line(id);
                    let index = self.push_call(name, line);
                    let args = self.arguments(list);
                    self.event(&format!("[\"x\",{line},[\"c\",{index},0,{args}]]"));
                }
            }
            // `Flag<fits()>`: a call as a template argument reads like the type
            // of a function that returns `fits`. The name is used in both.
            "template_arguments" => {
                let mut prev = NONE;
                let mut part = self.node(id).first_child;
                while part != NONE {
                    if prev != NONE
                        && self.kind(part) == "parameter_list"
                        && matches!(self.kind(prev), "plain_type_name" | "user_type_name" | "scoped_type_name")
                    {
                        if let Some(path) = self.c_path(prev) {
                            self.push_call(path, self.line(prev));
                        }
                    }
                    prev = part;
                    part = self.node(part).next_sibling;
                }
            }
            // `CHECK(<, operator<(a, b))`: arguments that are no expressions.
            "arguments" | "raw_group" => {
                let mut part = self.node(id).first_child;
                while part != NONE {
                    if self.kind(part) == "operator" {
                        let mut signs = [NONE; 3];
                        let mut count = 0usize;
                        let mut cursor = self.node(part).next_sibling;
                        while cursor != NONE && count < 3 && self.kind(cursor) != "raw_group" {
                            signs[count] = cursor;
                            count += 1;
                            cursor = self.node(cursor).next_sibling;
                        }
                        if cursor != NONE && self.kind(cursor) == "raw_group" {
                            let mut name = String::from("operator");
                            for &sign in &signs[..count] {
                                name.push_str(&String::from_utf8_lossy(self.text(sign)));
                            }
                            self.push_call(name, self.line(part));
                        }
                    }
                    part = self.node(part).next_sibling;
                }
                return false;
            }
            "plain_type_name" | "user_type_name" | "scoped_type_name" | "qualified_expression" | "template_id_expression" => {
                // The name of a function that is defined is written outside it.
                let symbol = if self.stack.len() > 1 {
                    let frame_node = self.frame().node;
                    let id_start = self.node(id).start;
                    let mut is_direct = false;
                    let mut has_direct_decl = false;
                    let mut child = self.node(frame_node).first_child;
                    while child != NONE {
                        if child == id {
                            is_direct = true;
                        }
                        if self.kind(child) == "direct_declarator" {
                            has_direct_decl = true;
                            break;
                        }
                        if !is_direct && self.node(child).start > id_start {
                            break;
                        }
                        child = self.node(child).next_sibling;
                    }
                    if is_direct && !has_direct_decl {
                        self.stack[self.stack.len() - 2].symbol
                    } else {
                        self.frame().symbol
                    }
                } else {
                    self.frame().symbol
                };
                let mut part = self.node(id).first_child;
                while part != NONE {
                    if self.kind(part) == "identifier" {
                        let node = self.node(part);
                        self.type_uses.push(TypeUse {
                            symbol,
                            line: self.line(part),
                            name: TypeName::Span(node.start, node.end),
                            made_with: None,
                        });
                    }
                    part = self.node(part).next_sibling;
                }
                return false;
            }
            "binary_expression" | "assignment_expression" | "subscript_expression" | "unary_expression" | "update_expression" => {
                self.cpp_operator_use(id);
                return false;
            }
            // A call that no value around it was read for.
            "new_expression" => {
                let mut part = self.node(id).first_child;
                while part != NONE {
                    if self.kind(part).ends_with("type_name") {
                        if let Some(class) = self.c_path(part) {
                            let arguments = self.child_of_kind(id, "arguments").map_or(0, |list| self.cpp_count(list));
                            self.cpp_made(&class, self.line(id), arguments);
                            break;
                        }
                    }
                    part = self.node(part).next_sibling;
                }
                return false;
            }
            "call_expression" => {
                if let (Some(callee), Some(list)) = (self.child_of_kind(id, "identifier"), self.child_of_kind(id, "arguments")) {
                    let node = self.node(callee);
                    let args = self.cpp_count(list);
                    self.type_uses.push(TypeUse {
                        symbol: self.frame().symbol,
                        line: self.line(id),
                        name: TypeName::Span(node.start, node.end),
                        made_with: Some(args),
                    });
                    self.cpp_operator_use(id);
                }
                if !self.call_texts.contains_key(&id) {
                    self.form(id);
                }
            }
            "template_declaration" => {
                self.cpp_constraint(id);
                return false;
            }
            "requirement_body" => {
                self.cpp_requirement_events(id);
                return false;
            }
            "for_statement" => {
                self.cpp_range(id);
                return false;
            }
            _ => return false,
        }
        true
    }

    fn cpp_count(&self, arguments: u32) -> usize {
        let mut commas = 0usize;
        let mut has_arg = false;
        let mut part = self.node(arguments).first_child;
        while part != NONE {
            if self.kind(part) == "," {
                commas += 1;
            } else if !self.is_layout(part) {
                has_arg = true;
            }
            part = self.node(part).next_sibling;
        }
        if has_arg { commas + 1 } else { 0 }
    }

    /// An object of the type `class` is made, which calls its constructor.
    fn cpp_made(&mut self, class: &str, line: u32, arguments: usize) {
        let name = class.rsplit('.').next().unwrap_or_default().to_string();
        self.type_uses.push(TypeUse { symbol: self.frame().symbol, line, name: TypeName::Owned(name), made_with: Some(arguments) });
    }

    /// Syncs declared C++ `operator*` symbols into `self.cpp_operators` in O(1) amortized.
    fn sync_cpp_operators(&mut self) {
        while self.cpp_operators_upto < self.facts.symbols.len() {
            let symbol = &self.facts.symbols[self.cpp_operators_upto];
            if symbol.name.starts_with("operator") {
                self.cpp_operators.insert((symbol.owner.clone(), symbol.name.clone()));
            }
            self.cpp_operators_upto += 1;
        }
    }

    /// `a + b`, `a[0]`, `a(1)`: a use of the operator that this file declares
    /// for the type of an operand.
    fn cpp_operator_use(&mut self, id: u32) {
        if self.facts.vars.is_empty() {
            return;
        }
        self.sync_cpp_operators();
        if self.cpp_operators.is_empty() {
            return;
        }
        if self.var_index_upto > self.facts.vars.len() {
            self.var_index.clear();
            self.var_index_upto = 0;
        }
        while self.var_index_upto < self.facts.vars.len() {
            let (var, class) = &self.facts.vars[self.var_index_upto];
            self.var_index.insert(var.clone(), class.clone());
            self.var_index_upto += 1;
        }
        let mut sign_owned: Option<String> = None;
        let mut part = self.node(id).first_child;
        while part != NONE {
            if self.kind(part) == "identifier" {
                if let Ok(ident) = std::str::from_utf8(self.text(part)) {
                    if let Some(class) = self.var_index.get(ident) {
                        let sign: &str = match self.kind(id) {
                            "subscript_expression" => "operator[]",
                            "call_expression" => "operator()",
                            _ => {
                                if sign_owned.is_none() {
                                    let mut op = self.node(id).first_child;
                                    while op != NONE {
                                        if self.is_layout(op) && !self.text(op).is_empty() {
                                            sign_owned = Some(format!("operator{}", self.text_string(op).trim()));
                                            break;
                                        }
                                        op = self.node(op).next_sibling;
                                    }
                                }
                                match sign_owned.as_deref() {
                                    Some(s) => s,
                                    None => return,
                                }
                            }
                        };
                        let sign_key = sign.to_string();
                        let path = if self.cpp_operators.contains(&(class.clone(), sign_key.clone())) {
                            format!("{class}.{sign}")
                        } else if self.cpp_operators.contains(&(String::new(), sign_key)) {
                            sign.to_string()
                        } else {
                            part = self.node(part).next_sibling;
                            continue;
                        };
                        let line = self.line(id);
                        self.push_call(path, line);
                        return;
                    }
                }
            }
            part = self.node(part).next_sibling;
        }
    }

    /// Files the uses of the types this file declares: a type is referenced
    /// where it is named, as a function is where it is called. The runtime calls
    /// a constructor that takes the arguments, and the destructor of any object.
    pub(crate) fn cpp_type_uses(&mut self) {
        let mut class_indices: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut ctor_arities: std::collections::HashSet<(String, usize)> = std::collections::HashSet::new();
        for (idx, symbol) in self.facts.symbols.iter().enumerate() {
            if symbol.kind == KIND_CLASS {
                class_indices.entry(symbol.name.clone()).or_insert(idx);
            }
            if !symbol.owner.is_empty() && symbol.name == symbol.owner {
                ctor_arities.insert((symbol.name.clone(), symbol.params.len()));
            }
        }
        if class_indices.is_empty() {
            self.type_uses.clear();
            return;
        }
        let mut filed: std::collections::HashSet<(usize, u32, usize)> = std::collections::HashSet::new();
        let type_uses = std::mem::take(&mut self.type_uses);
        for TypeUse { symbol, line, name, made_with } in type_uses {
            let name_cow: std::borrow::Cow<'_, str> = match &name {
                TypeName::Span(s, e) => String::from_utf8_lossy(&self.src[*s as usize..*e as usize]),
                TypeName::Owned(s) => std::borrow::Cow::Borrowed(s.as_str()),
            };
            let Some(&class_idx) = class_indices.get(name_cow.as_ref()) else {
                continue;
            };
            let target_symbol = match made_with {
                None => symbol,
                Some(count) if ctor_arities.contains(&(name_cow.as_ref().to_string(), count)) => class_idx,
                Some(_) => continue,
            };
            if filed.insert((target_symbol, line, class_idx)) {
                let path = match name {
                    TypeName::Owned(s) => s,
                    TypeName::Span(_, _) => name_cow.into_owned(),
                };
                self.facts.symbols[target_symbol].calls.push(Call { path, line });
            }
        }
        for at in 0..self.facts.symbols.len() {
            let (name, owner, line) = {
                let Symbol { name, owner, line, .. } = &self.facts.symbols[at];
                if !name.strip_prefix('~').is_some_and(|class| class == owner) {
                    continue;
                }
                (name.clone(), owner.clone(), *line)
            };
            if let Some(&class_idx) = class_indices.get(&owner) {
                self.facts.symbols[class_idx].calls.push(Call { path: name, line });
            }
        }
    }

    /// The parameters whose types this file names, each with its type.
    pub(crate) fn cpp_param_types(&mut self, list: u32) -> Vec<(String, String)> {
        let (mut out, mut class) = (Vec::new(), None);
        let mut part = self.node(list).first_child;
        while part != NONE {
            match self.kind(part) {
                "," => class = None,
                "plain_type_name" | "user_type_name" | "scoped_type_name" => {
                    class = self.c_path(part).and_then(|path| path.rsplit('.').next().map(str::to_string));
                }
                "direct_declarator" | "identifier" => {
                    if let (Some(name), Some(class)) = (self.cpp_declared(part), class.take()) {
                        out.push((name, class));
                    }
                }
                _ => {}
            }
            part = self.node(part).next_sibling;
        }
        out.retain(|(_, class)| self.type_is_known(class));
        out
    }

    fn cpp_in_function(&self) -> bool {
        self.stack.iter().skip(1).any(|frame| !frame.container)
    }

    /// `for (const auto& item : items())`: what the loop runs over.
    fn cpp_range(&mut self, id: u32) {
        let Some(header) = self.c_descendant(id, "range_for_header") else { return };
        let mut last_range = None;
        let mut part = self.node(header).first_child;
        while part != NONE {
            if !self.is_layout(part) {
                last_range = Some(part);
            }
            part = self.node(part).next_sibling;
        }
        let (Some(name), Some(range)) = (self.declarator_name(header), last_range) else {
            return;
        };
        let (line, mut value) = (self.line(id), String::from("[\"m\",[[\"n\","));
        push_string(&mut value, &name);
        let range = self.form(range);
        self.event(&format!("[\"x\",{line},{value}],{range}]]]"));
    }

    /// `std::is_same<T, U>::value` is each name in it, for it holds more than one
    /// path. A name without template arguments is left to its own reader.
    pub(crate) fn cpp_form(&mut self, id: u32) -> Option<String> {
        let named = matches!(self.kind(id), "qualified_expression" | "template_id_expression");
        if !named || !(self.c_has_kind(id, "template_arguments") || self.c_has_kind(id, "decltype_arguments")) {
            return None;
        }
        let (mut path, mut parts) = (String::new(), Vec::new());
        self.cpp_names(id, &mut path, &mut parts);
        cpp_end_name(&mut path, &mut parts);
        Some(format!("[\"m\",[{}]]", parts.join(",")))
    }

    /// The names under `id`: those joined by `::` make up one path, which ends
    /// where template arguments start.
    fn cpp_names(&mut self, id: u32, path: &mut String, parts: &mut Vec<String>) {
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "identifier" => {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(&String::from_utf8_lossy(self.text(child)));
                }
                "template_arguments" => {
                    cpp_end_name(path, parts);
                    let mut argument = self.node(child).first_child;
                    while argument != NONE {
                        match self.kind(argument) {
                            "identifier" | "nullptr" => path.push_str(&String::from_utf8_lossy(self.text(argument))),
                            "type_specifier" | "declaration_specifiers"
                                if self.c_has_kind(argument, "decltype_arguments")
                                    || self.c_has_kind(argument, "template_arguments") =>
                            {
                                self.cpp_names(argument, path, parts);
                            }
                            "type_specifier" | "declaration_specifiers" => path.push_str(String::from_utf8_lossy(self.text(argument)).trim()),
                            kind if kind.ends_with("expression") => parts.push(self.form(argument)),
                            _ => self.cpp_names(argument, path, parts),
                        }
                        cpp_end_name(path, parts);
                        argument = self.node(argument).next_sibling;
                    }
                }
                // `decltype(make<T>(0))::value`, `decltype(Box<T>::Val)::N`
                "decltype_arguments" => {
                    if let Some(call) = self.child_of_kind(child, "call_expression") {
                        parts.push(self.form(call));
                    } else {
                        self.cpp_names(child, path, parts);
                    }
                }
                _ => self.cpp_names(child, path, parts),
            }
            child = self.node(child).next_sibling;
        }
    }

    /// Each declarator of a declaration with a value is an assignment, and
    /// `Parser parser(input);` assigns what the constructor of its type returns.
    fn cpp_declaration(&mut self, id: u32) {
        let mut parts = self.children(id);
        if let Some(at) = parts.iter().position(|&part| matches!(self.kind(part), "specified_user_declaration" | "constructor_declaration")) {
            let inner = self.children(parts[at]);
            parts.splice(at..=at, inner);
        }
        let class = parts
            .iter()
            .find(|&&part| matches!(self.kind(part), "plain_type_name" | "user_type_name" | "scoped_type_name"))
            .and_then(|&part| self.c_path(part));
        let mut declared = None;
        for (at, &part) in parts.iter().enumerate() {
            match self.kind(part) {
                "direct_declarator" | "identifier" => {
                    declared = Some(part);
                    let last = class.as_ref().and_then(|class| class.rsplit('.').next()).filter(|last| self.type_is_known(last));
                    if let (Some(last), Some(name), None) = (last, self.cpp_declared(part), self.c_descendant(part, "parameter_list")) {
                        self.facts.vars.push((name, last.to_string()));
                    }
                }
                "=" => {
                    // A mark of the grammar has no text, and `::global` precedes
                    // a global-qualified expression such as `::new (p) T(x)`.
                    let value = parts[at + 1..]
                        .iter()
                        .find(|&&value| !self.text(value).is_empty() && self.kind(value) != "::global");
                    if let (Some(name), Some(&value)) = (declared.take(), value) {
                        self.cpp_initialiser(name, value);
                    }
                }
                // `Foo foo{1, 2};`
                "initializer_list" => {
                    if let Some(name) = declared.take() {
                        self.cpp_initialiser(name, part);
                        let form = self.c_item_form(&parts[..at]);
                        self.lexer_event(b'x', self.line(id), &[], &form, false);
                    }
                }
                _ => {}
            }
            let list = match self.kind(part) {
                "arguments" => Some(part),
                _ if parts.get(at + 1).is_none_or(|&next| self.kind(next) != "=") => self.child_of_kind(part, "arguments"),
                _ => None,
            };
            if let (Some(class), Some(name), Some(list)) = (&class, declared, list) {
                self.cpp_construction(name, class.clone(), list);
                declared = None;
            }
        }
        if let Some(list) = self.c_descendant(id, "parameter_list") {
            self.cpp_prototype(id, list);
        }
    }

    /// `Parser parser(input);`: a call of the type, whose result has the name.
    fn cpp_construction(&mut self, declarator: u32, class: String, list: u32) {
        let Some(name) = self.cpp_declared(declarator) else { return };
        let line = self.line(declarator);
        let index = self.push_call(class.clone(), line);
        let args = self.arguments(list);
        self.cpp_made(&class, line, self.cpp_count(list));
        self.lexer_event(b'a', line, &[name.clone()], &format!("[\"c\",{index},0,{args}]"), false);
        let last = class.rsplit('.').next().unwrap_or_default().to_string();
        self.facts.vars.push((name, last));
    }

    fn cpp_declared(&self, declarator: u32) -> Option<String> {
        if self.kind(declarator) == "identifier" {
            return Some(self.text_string(declarator));
        }
        self.declarator_of(declarator)
    }

    fn cpp_initialiser(&mut self, declarator: u32, value: u32) {
        let Some(name) = self.cpp_declared(declarator).filter(|_| !matches!(self.kind(value), "default" | "delete")) else { return };
        let line = self.line(declarator);
        if self.kind(value) == "initializer_list" {
            let elements = self.c_initializer_elements(value);
            let rhs = format!("[\"m\",[{}]]", elements.join(","));
            if self.child_of_kind(declarator, "arguments").is_some() {
                self.lexer_event(b'x', self.line(value), &[], &rhs, false);
            }
            self.lexer_event(b'a', line, &[name], &rhs, false);
            return;
        }
        // `auto twice = [](int n) { return 2 * n; };`
        if let ("lambda_expression", Some(list)) = (self.kind(value), self.child_of_kind(value, "parameter_list")) {
            let index = self.push_call(".call".to_string(), line);
            let form = format!("[\"c\",{index},0,[{}]]", self.c_parameter_forms(list).join(","));
            return self.lexer_event(b'a', line, &[name], &form, false);
        }
        if self.kind(value) == "call_expression" {
            let path = self.decl_path(value);
            if let Some(last) = path.rsplit('.').next().filter(|last| !last.is_empty()) {
                self.facts.vars.push((name.clone(), last.to_string()));
            }
        }
        self.assignment_parts(vec![name], value, line, false);
    }

    /// Assignment and compound-assignment requirements inside a C++20
    /// `requires(...) { ... }` body, including `{ lhs = rhs } -> constraint;`.
    fn cpp_requirement_events(&mut self, body: u32) {
        for req in self.children(body) {
            let expr = if self.kind(req) == "compound_requirement" {
                let Some(list) = self.child_of_kind(req, "initializer_list") else { continue };
                let Some(inner) = self.children(list).into_iter().find(|&c| !self.is_layout(c)) else { continue };
                inner
            } else {
                req
            };
            if self.kind(expr) != "assignment_expression" {
                continue;
            }
            let children = self.children(expr);
            let Some(op) = children.iter().position(|&c| {
                matches!(self.kind(c), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">=")
            }) else { continue };
            let shifted = op > 0 && self.kind(children[op - 1]) == ">joined";
            let weak = self.kind(children[op]) != "=";
            let Some(&target) = children[..op - usize::from(shifted)].iter().rev().find(|&&c| !self.is_layout(c)) else { continue };
            let Some(&value) = children.get(op + 1) else { continue };
            // `mod.rs` already emits an `a` event when `c_path(target)` is Some.
            if self.c_path(target).is_some() {
                continue;
            }
            let name = match self.kind(target) {
                "identifier" => Some(self.text_string(target)),
                "unary_expression" => self
                    .children(target)
                    .into_iter()
                    .find(|&c| !self.is_layout(c))
                    .filter(|&c| self.kind(c) == "identifier")
                    .map(|c| self.text_string(c)),
                _ => None,
            };
            let form = self.form(value);
            let line = self.line(expr);
            match name.filter(|n| !n.is_empty()) {
                Some(name) => self.lexer_event(b'a', line, &[name], &form, weak),
                None => self.lexer_event(b'x', line, &[], &form, false),
            }
        }
    }

    /// A function that is only declared has no body to open a symbol. A name
    /// for a function type is a type, and a pure virtual function is a method
    /// that an override links to.
    fn cpp_prototype(&mut self, id: u32, list: u32) {
        let Some(name) = self.declarator_name(id) else { return };
        let line = self.line(id);
        let raw = self.text(id);
        if raw.trim_ascii_start().starts_with(b"typedef") {
            let known = self.facts.symbols.iter().any(|symbol| symbol.name == name && symbol.owner.is_empty());
            if self.c_has_kind(id, "parenthesized_declarator") && !known {
                self.add_symbol(name, String::new(), KIND_CLASS, line, Vec::new());
            }
        } else if raw.windows(3).any(|w| w == b"= 0") && self.frame().container && !self.frame().class.is_empty() {
            let owner = self.frame().class.clone();
            let params = self.c_params(list);
            let index = self.add_symbol(name, owner, KIND_FUNCTION, line, params);
            let signature = format!("signature:{}", self.c_signature(list));
            self.facts.symbols[index].annotations = vec!["virtual".to_string(), "pure".to_string(), signature];
        }
    }
}
