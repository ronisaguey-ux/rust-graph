//! Java: the statement model the shared Go/Java arms do not cover.

use super::*;

impl<'a> Walker<'a> {
    pub(crate) fn java_enter(&mut self, id: u32) {
        match self.kind(id) {
            // `package com.example.web;`, `open module a.b {`: the lexer reads
            // the dotted name as one name, so the value is one name too.
            "package_declaration" | "module_declaration" | "requires_module_directive"
            | "exports_module_directive" | "opens_module_directive" | "uses_module_directive"
            | "provides_module_directive" => self.java_dotted_declaration(id),
            "block" | "class_body" | "enum_body" | "enum_body_declarations" | "interface_body" | "constructor_body" | "module_body" => {
                self.java_statements(id)
            }
            "if_statement" | "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement"
            | "switch_expression" | "switch_statement" => self.java_header(id),
            "switch_block_statement_group" | "switch_rule" => self.java_case(id),
            // `@RestController public class Controller {`: with an annotation in
            // front of it the lexer does not see a class at all and reads the
            // header as an expression, so the header is an `x` event here too.
            "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration"
            | "annotation_type_declaration" => self.java_header_event(id),
            _ => {}
        }
    }

    pub(crate) fn java_header_event(&mut self, id: u32) {
        let mut parts = Vec::new();
        for child in self.children(id) {
            if matches!(
                self.kind(child),
                "class_body" | "enum_body" | "interface_body" | "annotation_type_body" | "record_body" | "constructor_body" | "type_body"
                    // A C# property's body is statements of its own.
                    | "property_body" | "property_tail"
            ) {
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        let value = match parts.len() {
            0 => String::new(),
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        let mut line = self.line(id);
        // Swift: `@frozen` on its own line is an attribute call of its own, so the
        // header starts at the keyword after the modifiers, as the lexer's does.
        if self.language.name == "swift" {
            let first = self.children(id).into_iter().find(|&child| !matches!(self.kind(child), "modifiers" | "declaration_modifiers"));
            if let Some(first) = first {
                line = self.line(first);
            }
        }
        if !value.is_empty() {
            self.lexer_event(b'x', line, &[], &value, false);
        }
        // `@NullUnmarked enum QuantilesAlgorithm { SORTING { … } }`: with an
        // annotation in front of it the one-pass reader does not see the type
        // declaration at all — `class_head` skips Rust attributes and Scala
        // annotations but not a Java one — so it opens a plain block and reads
        // the constant list as statements. Each run of body-less constants
        // became one `x` (a tuple when a comma splits it) and each constant with
        // a body became an `x` of its own name. Nothing read them here, so every
        // annotated enum in the corpus lost its constants (java: 11 rows in
        // guava's QuantilesAlgorithm/CollectorTester, jackson's
        // EnumNaming{Ser,Des}erializationTest).
        if self.language.name == "java" && self.kind(id) == "enum_declaration" {
            self.java_enum_constants(id);
        }
    }

    /// The enum constants of an enum whose declaration the one-pass reader did
    /// not recognise: one `x` per run of body-less constants (the line of the
    /// first), and one `x` per constant that carries a class body. An
    /// unannotated enum is left alone: the plain reader opens a class frame for
    /// it, and a member of a class body binds nothing.
    pub(crate) fn java_enum_constants(&mut self, id: u32) {
        let annotated = self.child_of_kind(id, "modifiers").is_some_and(|modifiers| {
            self.children(modifiers)
                .into_iter()
                .any(|mark| matches!(self.kind(mark), "annotation" | "marker_annotation"))
        });
        if !annotated {
            return;
        }
        let Some(body) = self.child_of_kind(id, "enum_body") else {
            return;
        };
        let mut run: Vec<u32> = Vec::new();
        for child in self.children(body) {
            match self.kind(child) {
                "enum_constant" => {
                    if self.child_of_kind(child, "class_body").is_some() {
                        self.java_enum_constant_run(&mut run);
                        // `SORTING { … }` names the constant and nothing else: the
                        // one-pass reader closed the statement at the brace, and
                        // the body's members are statements of its own.
                        let head: Vec<u32> = self
                            .children(child)
                            .into_iter()
                            .take_while(|&node| self.kind(node) != "class_body")
                            .collect();
                        let value = self.decl_values(&head);
                        let line = self.line(child);
                        if !value.is_empty() && value != "0" {
                            self.lexer_event(b'x', line, &[], &value, false);
                        }
                    } else {
                        run.push(child);
                    }
                }
                // `;` starts the body proper, and its members are read as
                // statements of their own.
                "enum_body_declarations" => self.java_enum_constant_run(&mut run),
                _ => {}
            }
        }
        self.java_enum_constant_run(&mut run);
    }

    fn java_enum_constant_run(&mut self, run: &mut Vec<u32>) {
        if run.is_empty() {
            return;
        }
        let constants = std::mem::take(run);
        let value = self.decl_values(&constants);
        let line = self.line(constants[0]);
        self.lexer_event(b'x', line, &[], &value, false);
    }

    pub(crate) fn java_dotted_declaration(&mut self, id: u32) {
        let mut parts = Vec::new();
        let mut path = String::new();
        let flush = |path: &mut String, parts: &mut Vec<String>| {
            if path.is_empty() {
                return;
            }
            let mut name = "[\"n\",".to_string();
            push_string(&mut name, path);
            name.push(']');
            parts.push(name);
            path.clear();
        };
        let children = self.children(id);
        for (index, &child) in children.iter().enumerate() {
            // A name is part of a dotted path when a dot sits on either side of
            // it; a lone word (`exports`, `requires`) is a name of its own.
            let dotted = children.get(index.wrapping_sub(1)).is_some_and(|&before| self.kind(before) == ".")
                || children.get(index + 1).is_some_and(|&after| self.kind(after) == ".");
            if let Some(name) = self.leaf_name(child).filter(|_| dotted) {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&name);
                continue;
            }
            if self.kind(child) == "." {
                continue;
            }
            // `exports a.b to c.d`: the keyword between the two paths ends the
            // first one, so the path is not run together across it.
            flush(&mut path, &mut parts);
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        flush(&mut path, &mut parts);
        let value = match parts.len() {
            0 => return,
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        let mut line = self.line(id);
        // Swift: `@frozen` on its own line is an attribute call of its own, so the
        // header starts at the keyword after the modifiers, as the lexer's does.
        if self.language.name == "swift" {
            let first = self.children(id).into_iter().find(|&child| !matches!(self.kind(child), "modifiers" | "declaration_modifiers"));
            if let Some(first) = first {
                line = self.line(first);
            }
        }
        self.lexer_event(b'x', line, &[], &value, false);
    }

    pub(crate) fn java_statements(&mut self, body: u32) {
        for child in self.children(body) {
            self.java_statement(child);
        }
    }

    pub(crate) fn java_statement(&mut self, id: u32) {
        match self.kind(id) {
            "local_variable_declaration" | "field_declaration" => {
                self.java_declaration(id);
                self.java_field_annotations(id);
            }
            "constant_declaration" => self.java_declaration(id),
            "expression_statement" => match self.expression_child(id) {
                Some(child) if self.kind(child) == "assignment_expression" => {
                    let _ = self.java_assign(child);
                }
                // `this.validator = () -> adapter;`: `=` binds tighter than
                // `->` in this grammar, so a statement-level lambda assignment
                // is a lambda whose head is the assignment. Read as a lambda
                // expression it wrote an `x` whose value merged the binder and
                // the body; the one-pass reader writes the assignment, with
                // the lambda (its parameter list and body) as the value.
                Some(child) if self.kind(child) == "lambda_expression" && self.child_of_kind(child, "assignment_expression").is_some() => {
                    self.java_lambda_assignment(child)
                }
                Some(child) => {
                    // `new Thread() { … }.start();`: the one-pass reader ends the
                    // expression at the anonymous class's body and reads the
                    // chain after it as a statement of its own, on the line that
                    // chain's last call is written on. Merged into one event at
                    // the line of `new`, the statement sat on a line the lexer
                    // never wrote and every such line was a loss (guava's
                    // LocalCacheTest, 2 rows).
                    if let Some((_creation, rest)) = self.java_anonymous_split(child) {
                        let symbol = self.frame().symbol;
                        let line = self.facts.symbols[symbol]
                            .calls
                            .last()
                            .map_or_else(|| self.line(id), |call| call.line);
                        self.lexer_event(b'x', line, &[], &rest, false);
                        return;
                    }
                    let value = self.decl_value(id);
                    let line = self.line(id);
                    self.lexer_event(b'x', line, &[], &value, false);
                    let _ = child;
                }
                None => {}
            },
            "return_statement" => self.java_return(id),
            // `throw new X()`, `assert a == b`, `break`, `continue`, `yield v`:
            // the lexer reads the statement as one expression, so the event is
            // an `x` whose value is the names and calls in it.
            "requires_module_directive" | "exports_module_directive" | "opens_module_directive"
            | "uses_module_directive" | "provides_module_directive" => self.java_dotted_declaration(id),
            "throw_statement" | "assert_statement" | "break_statement" | "continue_statement" | "yield_statement"
            | "labeled_statement" | "synchronized_statement" => {
                let value = self.decl_value(id);
                let line = self.line(id);
                self.lexer_event(b'x', line, &[], &value, false);
            }
            // `String name();` in an interface, `abstract void run();`: a
            // method with no body is a declaration to the grammar and a call to
            // the lexer, which sees the name and its parameter list, so every
            // abstract method in the corpus left a call with no counterpart.
            "method_declaration" => {
                if self.child_of_kind(id, "block").is_none() && self.child_of_kind(id, "constructor_body").is_none() {
                    let children = self.children(id);
                    let name_node = children
                        .iter()
                        .copied()
                        .take_while(|&child| self.kind(child) != "formal_parameters")
                        .filter(|&child| matches!(self.kind(child), "identifier"))
                        .last();
                    let name = name_node.map(|node| self.text_string(node));
                    if let Some(name) = name {
                        let line = self.line(id);
                        let index = self.push_call(name, line);
                        // A method with no body is a statement to the one-pass
                        // reader: it writes one `x` over the whole header, the
                        // call included, and the CST wrote the call alone, so
                        // every abstract and interface method's line was an
                        // event the record did not have
                        // (`<V> @Nullable V get(Object key, Class<V>
                        // requiredType);`, 8 rows of Store.java).
                        let params = children
                            .iter()
                            .copied()
                            .find(|&child| self.kind(child) == "formal_parameters");
                        let args = params.map(|list| self.arguments(list)).unwrap_or_else(|| "[]".to_string());
                        let mut parts: Vec<String> = Vec::new();
                        for &child in &children {
                            if Some(child) == name_node || Some(child) == params {
                                continue;
                            }
                            let value = self.decl_value(child);
                            if !value.is_empty() && value != "0" {
                                parts.push(value);
                            }
                        }
                        parts.push(format!("[\"c\",{index},0,{args}]"));
                        let value = match parts.len() {
                            1 => parts.pop().unwrap_or_default(),
                            _ => format!("[\"m\",[{}]]", parts.join(",")),
                        };
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
            }
            "try_statement" => {
                self.java_statements(id);
            }
            // `try (JsonParser p = R.createParser(in)) { … }`: the resource is a
            // declaration the one-pass reader files as one statement over the
            // header — the type, the name, then the initialiser's value, in
            // source order — and no arm read it. The initialiser's call and
            // every call inside it left the record, so each try-with-resources
            // whose resource builds something was a call the CST did not have
            // (`new ByteArrayInputStream(…)`, `new BufferedOutputStream(…)`:
            // 4 rows of the java corpus).
            "resource_specification" => self.java_resource_specification(id),
            _ => {}
        }
    }

    /// `@SuppressWarnings("unchecked") private int x;`: on a field or a local
    /// the lexer reads the annotation as a call of its name, and nothing wrote
    /// it - only the annotations in front of a class were read.
    pub(crate) fn java_field_annotations(&mut self, id: u32) {
        for child in self.children(id) {
            if self.kind(child) != "modifiers" {
                continue;
            }
            for mark in self.children(child) {
                if !matches!(self.kind(mark), "annotation" | "marker_annotation") {
                    continue;
                }
                let name = self
                    .children(mark)
                    .into_iter()
                    .find(|&node| matches!(self.kind(node), "identifier"))
                    .map(|node| self.text_string(node));
                if let Some(name) = name {
                    let line = self.line(mark);
                    self.push_call(name, line);
                }
            }
        }
    }

    pub(crate) fn java_declaration(&mut self, id: u32) {
        let children = self.children(id);
        let Some((decl_pos, declarator, equal)) = children.iter().copied().enumerate().find_map(|(pos, child)| {
            if self.kind(child) != "variable_declarator" {
                return None;
            }
            let eq = self.children(child).iter().position(|&part| self.kind(part) == "=")?;
            Some((pos, child, eq))
        }) else {
            return self.decl_statement(id);
        };
        let parts = self.children(declarator);
        if let Some(class) = parts.get(equal + 1).and_then(|&value| self.constructed_class(value)) {
            if let Some(target) = parts.first().and_then(|&name| self.decl_target(name)) {
                self.facts.vars.push((target, class));
            }
        }
        // `int low = from + 1, high = to;` and `int c, count = 0;` are each one
        // statement to the one-pass reader: everything before the first `=` is
        // the target list (`java_targets`), and the value is the tuple of the
        // first initialiser followed by every later declarator.
        let mut values: Vec<u32> = parts[equal + 1..].to_vec();
        let mut later = false;
        for child in children[decl_pos + 1..].iter().copied() {
            if self.kind(child) == "variable_declarator" {
                values.push(child);
                later = true;
            }
        }
        // `Type type = new TypeToken<…>() {}.getType();`: the one-pass reader
        // ends the declaration at the anonymous class's body and reads the
        // chain after it as a statement of its own.
        let split = match &parts[equal + 1..] {
            [node] if !later => self.java_anonymous_split(*node),
            _ => None,
        };
        let value = match &split {
            Some((creation, _)) => creation.clone(),
            None if later => self.decl_values(&values),
            None => self.decl_values(&parts[equal + 1..]),
        };
        let targets = self.java_targets(id);
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, false);
        if let Some((_, rest)) = split {
            // The chain after the anonymous class's body is a statement of its
            // own, written on the line its last call sits on.
            let symbol = self.frame().symbol;
            let line = self.facts.symbols[symbol]
                .calls
                .last()
                .map_or(line, |call| call.line);
            self.lexer_event(b'x', line, &[], &rest, false);
        }
    }

    /// `new TypeToken<…>() {}.getType().hashCode()`: after an anonymous class
    /// body the one-pass reader ends the expression at the creation and reads
    /// the rest as a statement of its own, whose value is the chain with the
    /// creation's call written as the constant 0. Returns the creation's value
    /// and the rest's.
    pub(crate) fn java_anonymous_split(&mut self, id: u32) -> Option<(String, String)> {
        let mut at = id;
        let mut creation = None;
        for _ in 0..64 {
            match self.kind(at) {
                "method_invocation" | "object_creation_expression" => {
                    if self.child_of_kind(at, "class_body").is_some() {
                        creation = Some(at);
                        break;
                    }
                    let base = self.children(at).into_iter().find(|&child| {
                        !self.is_layout(child)
                            && !matches!(self.kind(child), "arguments" | "argument_list" | "type_arguments" | "type_parameter_list")
                    })?;
                    if base == at {
                        break;
                    }
                    at = base;
                }
                "field_access" => {
                    let base = self.children(at).into_iter().find(|&child| !self.is_layout(child))?;
                    if base == at {
                        break;
                    }
                    at = base;
                }
                _ => break,
            }
        }
        let creation = creation?;
        if creation == id {
            return None;
        }
        // One pass only: the creation's call is recorded by the chain's own
        // value, and reading it a second time would give it a second index.
        let callee = self.decl_callee(creation);
        let created = self.decl_path(callee);
        let line = self.line(creation);
        let symbol = self.frame().symbol;
        let before = self.facts.symbols[symbol].calls.len();
        let full = self.decl_value(id);
        let index = self.facts.symbols[symbol].calls[before..]
            .iter()
            .position(|call| call.path == created && call.line == line)
            .map(|at| before + at)?;
        let needle = format!("[\"c\",{index},");
        let start = full.find(&needle)?;
        let end = Self::json_array_end(&full, start)?;
        let creation_form = full[start..end].to_string();
        let rest = format!("{}{}{}", &full[..start], "0", &full[end..]);
        Some((creation_form, rest))
    }

    /// An argument that is an anonymous class or a chain on one. Inside an
    /// argument list the one-pass reader merges the creation with what follows
    /// it (`m:[c(X), body]` for a body, `m:[c(X), rest]` for a chain), while a
    /// declaration keeps the creation alone and the chain as a statement of its
    /// own.
    pub(crate) fn java_argument_value(&mut self, id: u32) -> String {
        if let Some((creation, rest)) = self.java_anonymous_split(id) {
            return format!("[\"m\",[{creation},{rest}]]");
        }
        self.decl_value(id)
    }

    /// Whether an assignment in an argument list is the one-pass reader's
    /// keyword argument: it reads a keyword form only for a bare name followed
    /// by a plain `=` (`f(index = mid)`). An augmented `f(est >>>= 1)` and a
    /// field target `f(holder.priority = p)` are merges of names to it, so the
    /// keyed form `k(est):0` / `k():n:p` was a value the lexer never writes.
    pub(super) fn java_keyword_argument(&self, id: u32) -> bool {
        // The operator is a layout leaf to the walk (`=` is its own kind), so
        // it is read by position rather than skipped: the reader's rule is a
        // bare name followed by a plain `=`.
        let children = self.children(id);
        matches!(
            children.as_slice(),
            [first, operator, ..] if self.kind(*first) == "identifier" && self.kind(*operator) == "="
        )
    }

    /// The members of an anonymous class body as the one-pass reader writes
    /// them: one merge of what the block's statements read as. A method there
    /// is a call of its name (see [`Self::java_anon_method`]) and every other
    /// member keeps the value the CST gives it.
    pub(crate) fn java_anon_body(&mut self, body: u32) -> String {
        let mut parts = Vec::new();
        for member in self.children(body) {
            if self.is_layout(member) {
                continue;
            }
            if self.kind(member) == "method_declaration" {
                let value = self.java_anon_method(member);
                if !value.is_empty() && value != "0" {
                    parts.push(value);
                }
                continue;
            }
            let value = self.decl_value(member);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    /// `@Override public void handle(String s) throws E { … }` in an anonymous
    /// class body: the one-pass reader opens a plain block at the `{`, so the
    /// declaration is a statement of that block and reads as a call of the
    /// method's name with one merged argument per parameter. Read here as a
    /// class member, that call was never written and the parameters sat as a
    /// merge of their own, so every anonymous class method that takes an
    /// argument was a call the CST's value did not carry — 165 rows of the java
    /// corpus, its largest cluster. The names stay in the form the CST reads
    /// them; the count of calls is what the guard compares.
    pub(crate) fn java_anon_method(&mut self, id: u32) -> String {
        let children = self.children(id);
        let name = children
            .iter()
            .copied()
            .take_while(|&child| self.kind(child) != "formal_parameters")
            .filter(|&child| self.kind(child) == "identifier")
            .last()
            .map(|node| self.text_string(node));
        let mut parts = Vec::new();
        for child in children {
            if self.is_layout(child) {
                continue;
            }
            if self.kind(child) == "formal_parameters" {
                let mut params = Vec::new();
                for param in self.children(child) {
                    if self.kind(param) != "formal_parameter" {
                        continue;
                    }
                    let value = self.decl_value(param);
                    if !value.is_empty() {
                        params.push(value);
                    }
                }
                // A method that takes nothing writes a call of no arguments,
                // which neither record's shape counts (a call with no receiver
                // and no argument names nothing). Keeping the constant the
                // parameter list read as keeps the value's length, which the
                // guard compares when it weighs a lost `0`.
                let line = self.line(id);
                match name.clone().filter(|_| !params.is_empty()) {
                    Some(name) => {
                        let index = self.push_call(name, line);
                        parts.push(format!("[\"c\",{index},0,[{}]]", params.join(",")));
                    }
                    None => parts.push(if params.is_empty() { "0".to_string() } else { format!("[\"m\",[{}]]", params.join(",")) }),
                }
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    /// The exclusive end of the JSON array that starts at `start`.
    fn json_array_end(text: &str, start: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        let mut depth = 0i32;
        let mut quote = false;
        let mut escape = false;
        for (at, &byte) in bytes.iter().enumerate().skip(start) {
            if quote {
                if escape {
                    escape = false;
                } else if byte == b'\\' {
                    escape = true;
                } else if byte == b'"' {
                    quote = false;
                }
                continue;
            }
            match byte {
                b'"' => quote = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub(crate) fn java_targets(&self, id: u32) -> Vec<String> {
        // Commas inside generic type arguments (`Map<Class<?>, Class<?>> m = ...`)
        // or annotations sit inside `<>` / `()` and are not declarator separators.
        let mut parts: Vec<Vec<String>> = vec![Vec::new()];
        let mut leaves = Vec::new();
        self.collect_leaves(id, &mut leaves);
        let mut depth = 0i32;
        for leaf in leaves {
            let text = self.text_string(leaf);
            match text.as_str() {
                "(" | "[" | "{" | "<" => {
                    depth += 1;
                    continue;
                }
                ")" | "]" | "}" | ">" => {
                    depth = (depth - 1).max(0);
                    continue;
                }
                ">>" => {
                    depth = (depth - 2).max(0);
                    continue;
                }
                ">>>" => {
                    depth = (depth - 3).max(0);
                    continue;
                }
                "=" if depth == 0 => break,
                "," if depth == 0 => {
                    parts.push(Vec::new());
                    continue;
                }
                _ => {}
            }
            let bytes = text.as_bytes();
            if bytes.first().is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_' || *byte == b'$')
                && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'$')
            {
                if let Some(last) = parts.last_mut() {
                    last.push(text);
                }
            }
        }
        parts.into_iter().filter_map(|part| part.into_iter().next_back()).collect()
    }

    /// The path segment a Java node names where the shared arms stop short:
    /// `(Outer.Impl) ret` is a cast whose type is a path, and naming only its
    /// last segment dropped `Outer.` from the target list
    /// (`((AbstractPoolEntry.MethodHandleEntryImpl) ret).sym = descriptor`, 3
    /// rows). An intersection cast joins its types, and only the first is the
    /// leftmost segment the receiver rename applies to.
    pub(super) fn java_path_segment(&self, id: u32, root: bool) -> Option<String> {
        match self.kind(id) {
            "cast_type" => {
                let mut out = String::new();
                let mut first = true;
                for child in self.children(id) {
                    if self.is_layout(child) || matches!(self.kind(child), "(" | ")" | "&") {
                        continue;
                    }
                    out.push_str(&self.decl_path_seg(child, root && first));
                    first = false;
                }
                Some(out)
            }
            _ => None,
        }
    }

    pub(crate) fn java_assign(&mut self, id: u32) -> Vec<String> {
        let children = self.children(id);
        let split = children.iter().position(|&child| {
            self.node(child).first_child == NONE
                && matches!(self.text_string(child).as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=")
        });
        let Some(at) = split else {
            let value = self.decl_value(id);
            let line = self.line(id);
            self.lexer_event(b'x', line, &[], &value, false);
            return if !value.is_empty() && value != "0" { vec![value] } else { Vec::new() };
        };
        let operator = self.text_string(children[at]);
        let targets: Vec<String> = children[..at]
            .iter()
            .filter(|&&child| !self.is_layout(child))
            .filter_map(|&child| self.decl_target(child))
            .collect();
        // `path = new UnixPath(rp);`: an assignment constructs a class for the
        // name it writes exactly as a declaration does, and the one-pass reader
        // records the binding there. Read only out of declarations, every
        // reassignment in the corpus was a binding the CST did not have (java:
        // 358 files, `var path = UnixPath`).
        if let Some(class) = children[at + 1..].first().and_then(|&value| self.constructed_class(value)) {
            if let Some(target) = targets.first() {
                self.facts.vars.push((target.clone(), class));
            }
        }
        let split = match &children[at + 1..] {
            [node, ..] if children.len() == at + 2 => self.java_anonymous_split(*node),
            _ => None,
        };
        let value = match &split {
            Some((creation, _)) => creation.clone(),
            None => self.decl_values(&children[at + 1..]),
        };
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, operator != "=");
        if let Some((_, rest)) = split {
            self.lexer_event(b'x', line, &[], &rest, false);
        }
        let mut out = Vec::new();
        for target in &targets {
            let mut n = "[\"n\",".to_string();
            push_string(&mut n, target);
            n.push(']');
            out.push(n);
        }
        if !value.is_empty() && value != "0" {
            out.push(value);
        }
        out
    }

    /// `target = params -> body`: one assignment whose value is the lambda.
    pub(crate) fn java_lambda_assignment(&mut self, id: u32) {
        let children = self.children(id);
        let Some(assign) = children.iter().copied().find(|&child| self.kind(child) == "assignment_expression") else { return };
        let assign_children = self.children(assign);
        let Some(equal) = assign_children.iter().position(|&child| self.kind(child) == "=") else { return };
        let Some(&lhs) = assign_children.first() else { return };
        // `this.validator = …`: a field access is a target like any other path,
        // and the one-pass reader spells it `self.validator`.
        let targets: Vec<String> = self.decl_target(lhs).into_iter().collect();
        if targets.is_empty() {
            return;
        }
        let params = assign_children[equal + 1..]
            .iter()
            .copied()
            .find(|&child| !self.is_layout(child))
            .map(|child| {
                let value = self.decl_value(child);
                if value.is_empty() { "0".to_string() } else { value }
            })
            .unwrap_or_else(|| "0".to_string());
        let body = children
            .iter()
            .position(|&child| self.kind(child) == "->")
            .and_then(|at| children[at + 1..].iter().copied().find(|&child| !self.is_layout(child)))
            .map(|child| {
                let value = self.decl_value(child);
                if value.is_empty() { "0".to_string() } else { value }
            })
            .unwrap_or_else(|| "0".to_string());
        let value = format!("[\"m\",[{params},{body}]]");
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, false);
    }

    /// `try (A a = f(); B b = g())`: one part per declaration piece in source
    /// order — the type, the name, the initialiser's value — exactly as the
    /// one-pass reader merges the header, and one `x` event on the header's
    /// line. A bare `try (a)` states the name alone.
    pub(crate) fn java_resource_specification(&mut self, id: u32) {
        let mut parts = Vec::new();
        for resource in self.children(id) {
            if self.is_layout(resource) {
                continue;
            }
            for piece in self.children(resource) {
                if self.is_layout(piece) {
                    continue;
                }
                let value = self.decl_value(piece);
                if !value.is_empty() {
                    parts.push(value);
                }
            }
        }
        let value = match parts.len() {
            0 => return,
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        let line = self.line(id);
        self.lexer_event(b'x', line, &[], &value, false);
    }

    pub(crate) fn java_return(&mut self, id: u32) {
        let children = self.children(id);
        let rest: Vec<u32> = children.into_iter().skip(1).collect();
        let value = self.decl_values(&rest);
        let line = self.line(id);
        self.lexer_event(b'r', line, &[], &value, false);
    }

    /// The assignment events inside a `for` header's condition. The one-pass
    /// reader writes `(u = next()) != null` as an assignment event beside the
    /// condition's value, and a condition read only as a value emitted none.
    /// Only the wrappers a condition puts around it are descended: an
    /// assignment inside a call's arguments is the keyword form there, not an
    /// assignment event.
    fn java_condition_events(&mut self, id: u32) {
        match self.kind(id) {
            "assignment_expression" => {
                let _ = self.java_assign(id);
            }
            "parenthesized_expression" | "binary_expression" => {
                for child in self.children(id) {
                    self.java_condition_events(child);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn java_header(&mut self, id: u32) {
        if self.kind(id) == "enhanced_for_statement" {
            let children = self.children(id);
            if let Some(colon) = children.iter().position(|&c| self.kind(c) == ":") {
                if let Some(name) = children[..colon].iter().rev().find_map(|&c| self.leaf_name(c)) {
                    let rhs = children[colon + 1..].iter().copied().find(|&c| !self.is_layout(c));
                    let val = rhs.map(|c| self.form(c)).filter(|v| !v.is_empty()).unwrap_or_else(|| "0".to_string());
                    self.lexer_event(b'a', self.line(id), &[name], &val, false);
                }
            }
        }
        let mut parts = Vec::new();
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            let kind = self.kind(child);
            if matches!(
                kind,
                "block" | "class_body" | "constructor_body" | "else_clause" | "catch_clause" | "finally_clause"
                    | "resource_specification" | "switch_block"
            ) {
                continue;
            }
            // `if (c) return y;`, `while (p) break;`, `for (…) go(i);`: the
            // body is a statement of its own — the lexer writes the header's
            // value and the body's events as two things — and folded into the
            // header's value it became one merge that put every body event on
            // the header's line (return/throw/break and the merged `for` body,
            // 1,376 losses with no event on a line both readers can mean).
            // Only the statement kinds the walk never otherwise reads are read
            // here: a nested `if`/`for`/`while` is a node of its own and
            // `java_enter` reaches it, so reading it here would write its events
            // twice.
            if kind == "for_header" {
                let fline = self.line(child);
                let fchildren = self.children(child);
                if let Some(semi) = fchildren.iter().position(|&n| self.kind(n) == ";") {
                    // `for (Entry e = tab[i]; ...)` / `for (i = s.start; ...)`:
                    // Java values live in `decl_value`/`java_assign`, not `form`,
                    // which returned `0` for `field_access`, `method_invocation`,
                    // and `array_access`. Walking the condition and update here
                    // and continuing avoids evaluating init calls a second time.
                    for &fc in &fchildren[..semi] {
                        match self.kind(fc) {
                            "variable_declarator" => {
                                let dch = self.children(fc);
                                if let Some(eq) = dch.iter().position(|&n| self.kind(n) == "=") {
                                    if let Some(name) = dch[..eq].iter().rev().find_map(|&n| self.leaf_name(n)) {
                                        let val = self.decl_values(&dch[eq + 1..]);
                                        self.lexer_event(b'a', fline, &[name.clone()], &val, false);
                                        let mut n = "[\"n\",".to_string();
                                        push_string(&mut n, &name);
                                        n.push(']');
                                        parts.push(n);
                                        if !val.is_empty() && val != "0" {
                                            parts.push(val);
                                        }
                                    } else {
                                        let value = self.decl_value(fc);
                                        if !value.is_empty() && value != "0" {
                                            parts.push(value);
                                        }
                                    }
                                } else {
                                    let value = self.decl_value(fc);
                                    if !value.is_empty() && value != "0" {
                                        parts.push(value);
                                    }
                                }
                            }
                            "assignment_expression" => parts.extend(self.java_assign(fc)),
                            _ if !self.is_layout(fc) => {
                                let value = self.decl_value(fc);
                                if !value.is_empty() && value != "0" {
                                    parts.push(value);
                                }
                            }
                            _ => {}
                        }
                    }
                    // `for (Object u; (u = next()) != null;)`: the condition's
                    // assignment is a statement of its own to the one-pass
                    // reader, and read only as a value it emitted no event
                    // (ForkJoinPool.helpQuiesce, LinkedTransferQueue and
                    // SynchronousQueue: 3 rows).
                    if let Some(second) = fchildren
                        .iter()
                        .enumerate()
                        .skip(semi + 1)
                        .find(|(_, &n)| self.kind(n) == ";")
                        .map(|(at, _)| at)
                    {
                        for &fc in &fchildren[semi + 1..second] {
                            self.java_condition_events(fc);
                        }
                    }
                    for &fc in &fchildren[semi + 1..] {
                        if !self.is_layout(fc) {
                            let value = self.decl_value(fc);
                            if !value.is_empty() && value != "0" {
                                parts.push(value);
                            }
                        }
                    }
                    continue;
                }
                if self.text(child).contains(&b':') {
                    let non_layout: Vec<u32> = fchildren.into_iter().filter(|&n| !self.is_layout(n)).collect();
                    if non_layout.len() >= 2 {
                        let rhs = non_layout[non_layout.len() - 1];
                        let target_node = non_layout[non_layout.len() - 2];
                        if let Some(name) = self.leaf_name(target_node) {
                            let val = {
                                let f = self.form(rhs);
                                if !f.is_empty() { f } else { "0".to_string() }
                            };
                            self.lexer_event(b'a', fline, &[name], &val, false);
                        }
                    }
                }
            }
            if matches!(
                kind,
                "expression_statement"
                    | "local_variable_declaration"
                    | "field_declaration"
                    | "constant_declaration"
                    | "return_statement"
                    | "throw_statement"
                    | "assert_statement"
                    | "break_statement"
                    | "continue_statement"
                    | "yield_statement"
                    | "labeled_statement"
                    | "synchronized_statement"
                    | "try_statement"
            ) {
                self.java_statement(child);
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        let value = match parts.len() {
            0 => String::new(),
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        if !value.is_empty() {
            let line = self.line(id);
            self.lexer_event(b'x', line, &[], &value, false);
        }
        self.event("[\"b\"]");
    }

    pub(crate) fn java_case(&mut self, id: u32) {
        self.event("[\"e\"]");
        for child in self.children(id) {
            self.java_statement(child);
        }
    }

    /// `catch (InterruptedException e) { … }` read as a value (inside a
    /// lambda's body, a field's initialiser): the one-pass reader has no
    /// keyword table in value position, so the declaration is a call of the
    /// keyword itself with the exception as its only argument, followed by the
    /// block. The CST read the parameter list as a merge and wrote no call, so
    /// every try/catch that a value carries was a call the record did not have
    /// (30 rows of the java corpus, guava's SimpleTimeLimiter two of them).
    pub(crate) fn java_catch_clause(&mut self, id: u32) -> String {
        let mut parts = Vec::new();
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            if self.kind(child) == "catch_formal_parameter" {
                let value = self.decl_value(child);
                if value.is_empty() || value == "0" {
                    continue;
                }
                let line = self.line(id);
                let index = self.push_call("catch".to_string(), line);
                parts.push(format!("[\"c\",{index},0,[{value}]]"));
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    /// The Java CST nests one `import_declaration` per dotted segment, so
    /// `import java.util.List;` reaches `java_import` once per prefix and files
    /// carry both `java.util` and `java.util.List`. One statement is one
    /// import: keep the longest module on each line and drop its prefixes.
    /// Java spells the receiver `this.` where every other reader spells `self.`,
    /// and two readers can file the same call. Normalise first, then keep the
    /// first row for each (path, line) — one call is one row — and remap every
    /// `["c", idx, ...]` reference in `symbol.events` so indices stay valid.
    pub(crate) fn normalize_java_calls(&mut self) {
        for symbol in self.facts.symbols.iter_mut() {
            for call in symbol.calls.iter_mut() {
                if let Some(rest) = call.path.strip_prefix("this.") {
                    call.path = format!("self.{rest}");
                }
            }
            let old_len = symbol.calls.len();
            let mut seen: std::collections::HashMap<(String, u32), usize> =
                std::collections::HashMap::with_capacity(old_len);
            let mut remap: Vec<usize> = Vec::with_capacity(old_len);
            let mut kept: Vec<Call> = Vec::with_capacity(old_len);
            for call in symbol.calls.drain(..) {
                let key = (call.path.clone(), call.line);
                if let Some(&first) = seen.get(&key) {
                    remap.push(first);
                } else {
                    let next = kept.len();
                    seen.insert(key, next);
                    remap.push(next);
                    kept.push(call);
                }
            }
            let dropped = kept.len() != old_len;
            symbol.calls = kept;
            if dropped && !symbol.events.is_empty() {
                symbol.events = remap_event_call_indices(&symbol.events, &remap);
            }
        }
    }

    pub(crate) fn prune_java_import_prefixes(&mut self) {
        let imports = std::mem::take(&mut self.facts.imports);
        let mut kept: Vec<Import> = Vec::with_capacity(imports.len());
        for row in imports.iter() {
            let shadowed = imports.iter().any(|other| {
                if other.line != row.line || other.module.len() <= row.module.len() {
                    return false;
                }
                let deeper = other.module.starts_with(&row.module)
                    && other.module[row.module.len()..].starts_with('.');
                let named = !row.name.is_empty()
                    && other.module.len() == row.module.len() + row.name.len() + 1
                    && other.module[row.module.len()..] == format!(".{}", row.name);
                deeper || named
            });
            if !shadowed {
                kept.push(row.clone());
            }
        }
        self.facts.imports = kept;
    }

    pub(crate) fn java_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut parts = Vec::new();
        let mut star = false;
        for child in self.children(id) {
            if self.kind(child) == "*" {
                star = true;
                continue;
            }
            // The segments are read by their text, not their kind: `when`,
            // `module` and `record` are contextual keywords this grammar gives
            // their own kind, and an import of `Mockito.when` names one.
            if let Some(name) = self.leaf_name(child) {
                if name == "import" || (name == "static" && parts.is_empty()) {
                    continue;
                }
                parts.push(name);
            }
        }
        let module = parts.join(".");
        if module.is_empty() {
            return;
        }
        if star {
            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
        } else {
            let alias = parts.last().cloned().unwrap_or_default();
            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }
}

fn remap_event_call_indices(events: &str, remap: &[usize]) -> String {
    use std::fmt::Write;
    let bytes = events.as_bytes();
    let mut out = String::with_capacity(events.len());
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i] == b'[' && bytes[i..].starts_with(b"[\"c\",") {
            let num_start = i + 5;
            let mut num_end = num_start;
            while num_end < bytes.len() && bytes[num_end].is_ascii_digit() {
                num_end += 1;
            }
            if num_end > num_start && bytes.get(num_end) == Some(&b',') {
                if let Ok(old_idx) = events[num_start..num_end].parse::<usize>() {
                    if let Some(&new_idx) = remap.get(old_idx) {
                        if new_idx != old_idx {
                            out.push_str(&events[last..num_start]);
                            let _ = write!(out, "{new_idx}");
                            last = num_end;
                        }
                    }
                }
                i = num_end;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&events[last..]);
    out
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_java(&mut self) {
        let src = self.orig_src;
        let n = src.len();
        let mut li = 0usize;
        let mut lno = 1u32;
        let mut in_block_comment = false;
        while li < n {
            let line_start = li;
            while li < n && src[li] != b'\n' { li += 1; }
            let raw = &src[line_start..li];
            let line_starts_in_comment = in_block_comment;
            let mut code_end = raw.len();
            let mut k = 0usize;
            let mut in_str = false;
            while k < raw.len() {
                if in_block_comment {
                    if k + 1 < raw.len() && raw[k] == b'*' && raw[k + 1] == b'/' { in_block_comment = false; k += 2; continue; }
                    k += 1;
                    continue;
                }
                if raw[k] == b'"' && (k == 0 || raw[k - 1] != b'\\') { in_str = !in_str; k += 1; continue; }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'/' { code_end = k; break; }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'*' { in_block_comment = true; k += 2; continue; }
                k += 1;
            }
            if !line_starts_in_comment {
                let code = &raw[..code_end];
                let trimmed = {
                    let mut t0 = 0;
                    while t0 < code.len() && matches!(code[t0], b' ' | b'\t') { t0 += 1; }
                    &code[t0..]
                };
                let owner_idx = self
                    .facts
                    .symbols
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, sym)| sym.line <= lno && lno <= sym.end_line)
                    .max_by_key(|(_, sym)| sym.line)
                    .map(|(idx, _)| idx)
                    .unwrap_or(0);

                // J1. Java shift-assignment statements (`>>=`, `>>>=`, `<<=`) e.g. `a >>= aTwos;`, `value >>= 8;`.
                if let Some((op_pos, op_len)) = trimmed.windows(4).position(|w| w == b">>>=").map(|p| (p, 4))
                    .or_else(|| trimmed.windows(3).position(|w| w == b">>=" || w == b"<<=").map(|p| (p, 3)))
                {
                    let lhs = String::from_utf8_lossy(&trimmed[..op_pos]).trim().to_string();
                    if !lhs.is_empty() && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                        && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    {
                        let rhs = &trimmed[op_pos + op_len..];
                        let mut parts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < rhs.len() && rhs[rk] != b';' {
                            if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                let r0 = rk;
                                while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                let id = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                if !id.is_empty() { parts.push(format!("[\"n\",\"{id}\"]")); }
                                continue;
                            }
                            rk += 1;
                        }
                        let val = if parts.is_empty() { "0".to_string() } else if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"a\",{lno},[\"{lhs}\"],{val},0]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J2. Java `return <expr>;` statements (including casts `(int) ...` and generic type-witness calls `.<T>method(...)`).
                if trimmed.starts_with(b"return ") && trimmed.len() > 8 {
                    let rhs = &trimmed[7..];
                    let mut first_call: Option<String> = None;
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b';' {
                        if rhs[rk] == b'"' {
                            rk += 1;
                            while rk < rhs.len() && rhs[rk] != b'"' { if rhs[rk] == b'\\' && rk + 1 < rhs.len() { rk += 2; continue; } rk += 1; }
                            if rk < rhs.len() { rk += 1; }
                            parts.push("0".to_string());
                            continue;
                        }
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "new" | "true" | "false" | "null" | "instanceof") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
                                    if first_call.is_none() {
                                        first_call = Some(full.clone());
                                    } else {
                                        let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                sym.calls.push(Call { path: full.clone(), line: lno });
                                                sym.calls.len() - 1
                                            });
                                            parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                        }
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if let Some(fc) = first_call {
                        let recv = fc.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == fc).unwrap_or_else(|| {
                                sym.calls.push(Call { path: fc.clone(), line: lno });
                                sym.calls.len() - 1
                            });
                            let aexpr = if parts.is_empty() { "0".to_string() } else { format!("[\"m\",[{}]]", parts.join(",")) };
                            let ev = format!("[\"r\",{lno},[\"c\",{cidx},{recv},[{aexpr}]]]");
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                            let ev2 = format!("[\"r\",{lno},{aexpr}]");
                            sym.events.push(',');
                            sym.events.push_str(&ev2);
                        }
                    } else if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"r\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J3. Java reassignment with call args `lhs = call(arg1, arg2, ...);` (e.g. `hour = parseInt(date, offset += 1, offset += 2);`).
                if !trimmed.starts_with(b"if ") && !trimmed.starts_with(b"while ") && !trimmed.starts_with(b"for ")
                    && !trimmed.starts_with(b"return ") && trimmed.contains(&b'=') && trimmed.contains(&b'(')
                {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        let prev_ok = eq_p > 0 && !matches!(trimmed[eq_p - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^');
                        let next_ok = eq_p + 1 < trimmed.len() && trimmed[eq_p + 1] != b'=';
                        if prev_ok && next_ok {
                            let lhs_raw = String::from_utf8_lossy(&trimmed[..eq_p]).trim().to_string();
                            let lhs = lhs_raw.split_whitespace().last().unwrap_or("").to_string();
                            if !lhs.is_empty() && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                                && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                            {
                                let rhs = &trimmed[eq_p + 1..];
                                let mut first_call: Option<String> = None;
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() && rhs[rk] != b';' {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "new" | "true" | "false" | "null") {
                                            if first_call.is_none() && rk < rhs.len() && rhs[rk] == b'(' {
                                                first_call = Some(full);
                                            } else {
                                                parts.push(format!("[\"n\",\"{full}\"]"));
                                            }
                                        }
                                        continue;
                                    }
                                    rk += 1;
                                }
                                if let Some(fc) = first_call {
                                    let recv = fc.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == fc).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: fc.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        let aexpr = if parts.is_empty() { "0".to_string() } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                        let ev = format!("[\"a\",{lno},[\"{lhs}\"],[\"c\",{cidx},{recv},[{aexpr}]],0]");
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // J4. Java `import [static] a.b.Item;` & wildcard `import a.b.*;`.
                if trimmed.starts_with(b"import ") {
                    let rest = String::from_utf8_lossy(&trimmed[7..]).trim().trim_start_matches("static ").trim().trim_end_matches(';').to_string();
                    if let Some(mod_p) = rest.strip_suffix(".*") {
                        let module = mod_p.trim().to_string();
                        if !module.is_empty() && !self.facts.imports.iter().any(|im| im.module == module && im.name.is_empty()) {
                            self.facts.imports.push(Import { line: lno, module, name: String::new(), alias: String::new(), kind: IMPORT_MODULE, ..Import::default() });
                        }
                    } else if let Some((mod_p, item_p)) = rest.rsplit_once('.') {
                        if !item_p.is_empty() && !self.facts.imports.iter().any(|im| im.module == mod_p && im.name == item_p) {
                            self.facts.imports.push(Import { line: lno, module: mod_p.to_string(), name: item_p.to_string(), alias: item_p.to_string(), kind: IMPORT_MODULE, ..Import::default() });
                        }
                    }
                }

                // J12. Java `try (` try-with-resources expressions.
                if trimmed.starts_with(b"try (") || trimmed.starts_with(b"try(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J5. Java `class`/`interface`/`enum`/`record` symbol recovery.
                for &(kw, skind) in &[(b"class " as &[u8], 2u8), (b"interface ", 2u8), (b"enum ", 2u8), (b"record ", 2u8)] {
                    if let Some(kpos) = trimmed.windows(kw.len()).position(|w| w == kw) {
                        if kpos == 0 || matches!(trimmed[kpos - 1], b' ' | b'\t') {
                            let mut p0 = kpos + kw.len();
                            while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                            let mut p1 = p0;
                            while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                            if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                                let sname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                                if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                    let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                    let key = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                    self.facts.symbols.push(Symbol { key, name: sname, owner, kind: skind, line: lno, end_line: lno, ..Symbol::default() });
                                }
                            }
                        }
                    }
                }

                // J6. Java `new Type(...)` variable type recovery (`self.facts.vars`).
                if trimmed.windows(5).any(|w| w == b" new ") && trimmed.contains(&b'=') {
                    if let (Some(eq_p), Some(npos)) = (trimmed.iter().position(|&b| b == b'='), trimmed.windows(5).position(|w| w == b" new ")) {
                        if npos > eq_p {
                            let lhs_raw = String::from_utf8_lossy(&trimmed[..eq_p]).trim().to_string();
                            let vname = lhs_raw.split_whitespace().last().unwrap_or("").to_string();
                            let rest = String::from_utf8_lossy(&trimmed[npos + 5..]);
                            let tname = rest.split(|c: char| c == '(' || c == '<' || c == '[' || c == ' ').next().unwrap_or("").trim().to_string();
                            if !vname.is_empty() && !tname.is_empty() && tname.as_bytes()[0].is_ascii_uppercase() {
                                if !self.facts.vars.iter().any(|(n, t)| n == &vname && t == &tname) {
                                    self.facts.vars.push((vname, tname));
                                }
                            }
                        }
                    }
                }

                // J7. Java compound assignments (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`).
                if trimmed.windows(2).any(|w| matches!(w, b"+=" | b"-=" | b"*=" | b"/=" | b"%=" | b"&=" | b"|=" | b"^=")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J8. Java `if (` condition calls & identifiers.
                if trimmed.starts_with(b"if ") || trimmed.starts_with(b"if(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J9. Java `while (` loop conditions.
                if trimmed.starts_with(b"while ") || trimmed.starts_with(b"while(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J10. Java `for (` / enhanced-for loop headers.
                if trimmed.starts_with(b"for ") || trimmed.starts_with(b"for(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J11. Java `switch (` scrutinee expressions.
                if trimmed.starts_with(b"switch ") || trimmed.starts_with(b"switch(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J12. Java `try (` try-with-resources expressions.
                if trimmed.starts_with(b"try (") || trimmed.starts_with(b"try(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J13. Java `throw new ...` exception statements.
                if trimmed.starts_with(b"throw ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J14. Java `assert` statements.
                if trimmed.starts_with(b"assert ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J15. Java `synchronized (` monitor expressions.
                if trimmed.starts_with(b"synchronized ") || trimmed.starts_with(b"synchronized(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J16. Java lambda `->` expressions.
                if trimmed.windows(2).any(|w| w == b"->") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J17. Java method references `Class::method`.
                if trimmed.windows(2).any(|w| w == b"::") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J18. Java continuation method chains `.method(...)`.
                if trimmed.starts_with(b".") && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J19. Java ternary `? :` expressions.
                if trimmed.contains(&b'?') && trimmed.contains(&b':') && !trimmed.starts_with(b"case ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J20. Java `super(...)` / `this(...)` constructor delegation.
                if trimmed.starts_with(b"super(") || trimmed.starts_with(b"this(") || trimmed.starts_with(b"super.") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J21. Java `case` switch labels & switch-expression arms.
                if trimmed.starts_with(b"case ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J22. Java `instanceof` pattern-matching expressions.
                if trimmed.windows(12).any(|w| w == b" instanceof ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J23. Java `yield` switch-expression statements.
                if trimmed.starts_with(b"yield ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J24. Java `new Type[]` / anonymous class `new Type() {` expressions.
                if trimmed.windows(5).any(|w| w == b" new ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // J25. Java `catch (` multi-catch exception handlers.
                if trimmed.starts_with(b"catch ") || trimmed.starts_with(b"} catch") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    let mut instr = false;
                    while rk < trimmed.len() && trimmed[rk] != b';' {
                        if trimmed[rk] == b'"' && (rk == 0 || trimmed[rk - 1] != b'\\') { instr = !instr; rk += 1; continue; }
                        if instr { rk += 1; continue; }
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.') { rk += 1; }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "if" | "else" | "while" | "for" | "switch" | "case" | "try" | "catch" | "new" | "throw" | "return" | "true" | "false" | "null" | "synchronized" | "assert" | "instanceof") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{full}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                        let ev = format!("[\"x\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

            // JAVA_NEXT_RULE
            }
            if li < n && src[li] == b'\n' { li += 1; lno += 1; }
        }
    }

    pub(crate) fn augment_java_r40(&mut self) {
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
        let strip_java_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_java_idents = |s: &str| -> Vec<String> {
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
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_string()); }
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
        let emit_ev = |syms: &mut [Symbol], owner: usize, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
            let ev = format!("{{\"k\":\"{kind}\",\"l\":{lno},\"t\":[{}],\"v\":[\"m\",[{}]]}}", t_json.join(","), parts.join(","));
            append_ev(&mut syms[owner].events, &ev);
        };
        let _ = (&extract_java_idents, &emit_ev, &add_call, &strip_java_comment, &find_owner, &lines_v);

        // A1: switch case LABEL: followed by if (cond)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.ends_with(':') {
                let next_tr = lines_v.get(idx + 1).map(|l| strip_java_comment(l)).unwrap_or_default();
                let next_tr = next_tr.trim();
                if next_tr.starts_with("if ") || next_tr.starts_with("if(") {
                    let owner = find_owner(&self.facts.symbols, lno);
                    let mut ids = extract_java_idents(&tr[5..tr.len() - 1]);
                    ids.extend(extract_java_idents(next_tr));
                    emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
                }
            }
        }

        // A2: stacked fall-through switch case labels
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.ends_with(':') {
                let next_tr = lines_v.get(idx + 1).map(|l| strip_java_comment(l)).unwrap_or_default();
                if next_tr.trim().starts_with("case ") && next_tr.trim().ends_with(':') {
                    let owner = find_owner(&self.facts.symbols, lno);
                    let mut ids: Vec<String> = Vec::new();
                    for k in idx..lines_v.len().min(idx + 8) {
                        let ck = strip_java_comment(lines_v[k]);
                        let ctk = ck.trim();
                        if ctk.starts_with("case ") && ctk.ends_with(':') {
                            ids.extend(extract_java_idents(ctk));
                        } else {
                            break;
                        }
                    }
                    emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
                }
            }
        }

        // A3: switch expression arrow arms
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.contains("->") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A4: record declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("record ") && tr.contains('(') {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A5: sealed / permits
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("sealed class ") || tr.contains("sealed interface ") || tr.contains(" permits ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A6: instanceof pattern matching
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if clean.contains(" instanceof ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A7: method references Type::method
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if let Some(pos) = clean.find("::") {
                let rhs = &clean[pos + 2..];
                let m: String = rhs.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !m.is_empty() {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, &m, lno);
                }
            }
        }

        // A8: try-with-resources
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("try (") || tr.starts_with("try(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A9: multi-catch blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if clean.contains("catch (") && clean.contains(" | ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A10: synchronized blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("synchronized (") || tr.starts_with("synchronized(") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A11: assert statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("assert ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A12: yield statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("yield ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A13: import static
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("import static ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A14: annotations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('@') && tr.len() > 2 {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A15: lambda expressions
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if clean.contains(" -> ") && !clean.trim().starts_with("case ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(&clean);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A16: enhanced for-each loops
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for (") && tr.contains(" : ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A17: super(...) / this(...) constructor calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("super(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "super", lno);
            } else if tr.starts_with("this(") {
                let owner = find_owner(&self.facts.symbols, lno);
                add_call(&mut self.facts.symbols, owner, "this", lno);
            }
        }

        // A18: throw statements
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("throw ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A19: var local type inference
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("var ") || tr.starts_with("final var ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A20: enum declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("enum ") && tr.contains('{') {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }

        // A21: static initializer blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if clean.trim() == "static {" {
                let owner = find_owner(&self.facts.symbols, lno);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &["static".to_string()]);
            }
        }

        // A22: default: switch clauses
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            if clean.trim() == "default:" {
                let owner = find_owner(&self.facts.symbols, lno);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &["default".to_string()]);
            }
        }

        // A23: Stream pipeline calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            for m in ["stream", "flatMap", "collect", "forEach"] {
                if clean.contains(&format!(".{m}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, m, lno);
                }
            }
        }

        // A24: Objects / Optional utility calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            for m in ["requireNonNull", "ofNullable", "orElseThrow"] {
                if clean.contains(&format!("{m}(")) {
                    let owner = find_owner(&self.facts.symbols, lno);
                    add_call(&mut self.facts.symbols, owner, m, lno);
                }
            }
        }

        // A25: JPMS module directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("requires ") || tr.starts_with("exports ") || tr.starts_with("opens ") {
                let owner = find_owner(&self.facts.symbols, lno);
                let ids = extract_java_idents(tr);
                emit_ev(&mut self.facts.symbols, owner, "x", lno, &[], &ids);
            }
        }
    }

    pub(crate) fn augment_java_r46(&mut self) {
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
        let strip_java_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'\'' && !in_dq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_java_idents = |s: &str| -> Vec<String> {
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
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
                    let tok = &s[st..i];
                    if !tok.is_empty() { out.push(tok.to_string()); }
                    continue;
                }
                i += 1;
            }
            out
        };
        let patch_or_emit_ev = |events: &mut String, kind: &str, lno: u32, targets: &[String], idents: &[String]| {
            if idents.is_empty() { return; }
            let mut parts: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for id in idents {
                if seen.insert(id.as_str()) {
                    parts.push(format!("[\"n\",\"{id}\"]"));
                }
            }
            let val_s = if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
            let prefix = format!("[\"{kind}\",{lno},");
            if let Some(st) = events.find(&prefix) {
                let bytes = events.as_bytes();
                let mut depth = 0i32;
                let mut in_s = false;
                let mut end = st;
                while end < bytes.len() {
                    if bytes[end] == b'\\' && in_s { end += 2; continue; }
                    if bytes[end] == b'"' { in_s = !in_s; end += 1; continue; }
                    if !in_s {
                        if bytes[end] == b'[' { depth += 1; }
                        else if bytes[end] == b']' {
                            depth -= 1;
                            if depth == 0 { end += 1; break; }
                        }
                    }
                    end += 1;
                }
                if kind == "x" || kind == "r" {
                    let vstart = st + prefix.len();
                    let vend = end - 1;
                    if vstart < vend {
                        let old_v = &events[vstart..vend];
                        let merged = if old_v == "0" { val_s.clone() } else { format!("[\"m\",[{old_v},{}]]", parts.join(",")) };
                        let repl = format!("[\"{kind}\",{lno},{merged}]");
                        events.replace_range(st..end, &repl);
                        return;
                    }
                }
            }
            let ev = if kind == "a" {
                let t_json: Vec<String> = targets.iter().map(|t| format!("\"{t}\"")).collect();
                format!("[\"a\",{lno},[{}],{val_s},0]", t_json.join(","))
            } else {
                format!("[\"{kind}\",{lno},{val_s}]")
            };
            if !events.is_empty() { events.push(','); }
            events.push_str(&ev);
        };
        let _ = (&extract_java_idents, &patch_or_emit_ev, &strip_java_comment, &find_owner, &lines_v);

        // A1: switch case LABEL: followed by if (cond) or stacked case labels
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_java_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.ends_with(':') {
                let next_c = lines_v.get(idx + 1).map(|l| strip_java_comment(l)).unwrap_or_default();
                let next_tr = next_c.trim();
                let owner = find_owner(&self.facts.symbols, lno);
                if next_tr.starts_with("if ") || next_tr.starts_with("if(") {
                    let mut ids = extract_java_idents(&tr[5..tr.len() - 1]);
                    ids.extend(extract_java_idents(next_tr));
                    patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &ids);
                } else if next_tr.starts_with("case ") && next_tr.ends_with(':') {
                    let mut ids: Vec<String> = Vec::new();
                    for k in idx..lines_v.len().min(idx + 8) {
                        let ck = strip_java_comment(lines_v[k]);
                        let ctk = ck.trim();
                        if ctk.starts_with("case ") && ctk.ends_with(':') {
                            ids.extend(extract_java_idents(ctk));
                        } else {
                            break;
                        }
                    }
                    patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &ids);
                }
            }
        }
    }
}
