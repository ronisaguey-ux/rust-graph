//! Java: the statement model the shared Go/Java arms do not cover.

use super::*;

/// Build `["m",[p0,p1,...]]` in one pre-sized allocation instead of `parts.join(",")` + `format!`.
fn java_join_merge(mut parts: Vec<String>, empty: &str) -> String {
    match parts.len() {
        0 => empty.to_string(),
        1 => parts.pop().unwrap_or_else(|| empty.to_string()),
        len => {
            let cap = 7 + (len - 1) + parts.iter().map(String::len).sum::<usize>();
            let mut out = String::with_capacity(cap);
            out.push_str("[\"m\",[");
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(part);
            }
            out.push_str("]]");
            out
        }
    }
}

impl<'a> Walker<'a> {
    /// True when `id` is a pure dotted/method-reference chain of identifiers,
    /// `this`, `super`, `class`, or `new` (no cast, call, subscript, or parens).
    /// Checked in one zero-allocation pass so `this.x`, `this::m`, `Outer.this.x`,
    /// and multi-segment `a.b.c` emit `["n", path]` instead of duplicating every
    /// segment in a merge.
    pub(crate) fn java_is_pure_dotted(&self, id: u32) -> bool {
        let mut seen = false;
        let mut child = self.node(id).first_child;
        while child != NONE {
            let kind = self.kind(child);
            if matches!(kind, "." | "::" | "whitespace" | "comment") {
                child = self.node(child).next_sibling;
                continue;
            }
            if self.node(child).first_child == NONE {
                let text = self.text(child);
                let ok = text
                    .first()
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'$')
                    && text
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$');
                if !ok {
                    return false;
                }
                seen = true;
            } else if matches!(
                kind,
                "field_access"
                    | "scoped_identifier"
                    | "qualified_type"
                    | "dotted_name"
                    | "scoped_type_identifier"
                    | "nested_type_identifier"
                    | "qualified_this"
                    | "qualified_super"
            ) {
                if !self.java_is_pure_dotted(child) {
                    return false;
                }
                seen = true;
            } else {
                return false;
            }
            child = self.node(child).next_sibling;
        }
        seen
    }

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
            "if_statement" | "for_statement" | "while_statement" | "do_statement"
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
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !matches!(
                self.kind(child),
                "class_body" | "enum_body" | "enum_class_body" | "interface_body" | "annotation_type_body" | "record_body" | "constructor_body" | "type_body"
                    // A C# property's body is statements of its own.
                    | "property_body" | "property_tail"
            ) {
                let value = self.decl_value(child);
                if !value.is_empty() && value != "0" {
                    parts.push(value);
                }
            }
            child = self.node(child).next_sibling;
        }
        let value = java_join_merge(parts, "");
        // The header line: the keyword after the modifiers where a language
        // writes attributes on their own line, the declaration's own line
        // everywhere else.
        let line = self.line(id);
        if !value.is_empty() {
            self.lexer_event(b'x', line, &[], &value, false);
        }
        if self.language.name == "java" && self.kind(id) == "enum_declaration" {
            self.java_enum_constants(id);
        }
    }

    /// `RED(hue(0)), BLUE(new Hue(240));`: a constant is made with the values it
    /// lists, and the calls among them are calls of the file.
    pub(crate) fn java_enum_constants(&mut self, id: u32) {
        let Some(body) = self.child_of_kind(id, "enum_body") else {
            return;
        };
        let mut values = Vec::new();
        let mut constant = self.node(body).first_child;
        while constant != NONE {
            if self.kind(constant) == "enum_constant" {
                if let Some(list) = self.child_of_kind(constant, "arguments") {
                    values.clear();
                    let mut child = self.node(list).first_child;
                    while child != NONE {
                        if !self.is_layout(child) {
                            values.push(child);
                        }
                        child = self.node(child).next_sibling;
                    }
                    let value = self.decl_values(&values);
                    if value.contains("[\"c\",") {
                        let line = self.line(constant);
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
            }
            constant = self.node(constant).next_sibling;
        }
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
        if parts.is_empty() {
            return;
        }
        let value = java_join_merge(parts, "");
        let line = self.line(id);
        self.lexer_event(b'x', line, &[], &value, false);
    }

    pub(crate) fn java_statements(&mut self, body: u32) {
        let mut child = self.node(body).first_child;
        while child != NONE {
            self.java_statement(child);
            child = self.node(child).next_sibling;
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
                    self.java_assign(child, None);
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
            "throw_statement" | "assert_statement" | "yield_statement" => {
                let mut parts = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let kind = self.kind(child);
                    if !self.is_layout(child) && !matches!(kind, "throw" | "assert" | "yield") {
                        let v = self.decl_value(child);
                        if !v.is_empty() {
                            parts.push(v);
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                let value = java_join_merge(parts, "0");
                let line = self.line(id);
                self.lexer_event(b'x', line, &[], &value, false);
            }
            "break_statement" | "continue_statement" => {
                let value = self.decl_value(id);
                let line = self.line(id);
                self.lexer_event(b'x', line, &[], &value, false);
            }
            // `outer: for (…) …`: the label names the statement behind it.
            "labeled_statement" => self.java_statements(id),
            // `synchronized (lock) { … }` reads the lock; its block is walked.
            "synchronized_statement" => {
                let mut lock = Vec::with_capacity(1);
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) == "parenthesized_expression" {
                        lock.push(child);
                    }
                    child = self.node(child).next_sibling;
                }
                let value = self.decl_values(&lock);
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
                        .position(|&child| self.kind(child) == "formal_parameters")
                        .and_then(|at| children[..at].last().copied());
                    let name = name_node.map(|node| self.text_string(node));
                    if let Some(name) = name {
                        let line = self.line(id);
                        let index = self.java_push_call(id, name, line);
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
                        let value = java_join_merge(parts, "");
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
            }
            "try_statement" => {
                self.java_statements(id);
            }
            "resource_specification" => self.java_resource_specification(id),
            _ => {}
        }
    }

    /// `@SuppressWarnings("unchecked") private int x;`: on a field or a local
    /// the lexer reads the annotation as a call of its name, and nothing wrote
    /// it - only the annotations in front of a class were read.
    pub(crate) fn java_field_annotations(&mut self, id: u32) {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == "modifiers" {
                let mut mark = self.node(child).first_child;
                while mark != NONE {
                    if matches!(self.kind(mark), "annotation" | "marker_annotation") {
                        let mut node = self.node(mark).first_child;
                        while node != NONE {
                            if self.kind(node) == "identifier" {
                                let name = self.text_string(node);
                                let line = self.line(mark);
                                self.java_push_call(mark, name, line);
                                break;
                            }
                            node = self.node(node).next_sibling;
                        }
                    }
                    mark = self.node(mark).next_sibling;
                }
            }
            child = self.node(child).next_sibling;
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
            [node] if !later => self.java_statement_split(*node),
            _ => None,
        };
        let value = match &split {
            Some((creation, _)) => creation.clone(),
            None if later => self.decl_values(&values),
            None => self.decl_values(&parts[equal + 1..]),
        };
        let targets = self.java_targets(id);
        // From here on the names are the method's locals; a field is a member.
        if self.kind(id) == "local_variable_declaration" {
            for target in &targets {
                self.note_local(target);
            }
        }
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, false);
        if let Some((_, rest)) = split {
            self.java_chain_statement(line, &rest);
        }
    }

    /// The chain after an anonymous class's body is a statement of its own,
    /// written on the line its last call sits on.
    fn java_chain_statement(&mut self, line: u32, rest: &str) {
        let symbol = self.frame().symbol;
        let line = self.facts.symbols[symbol].calls.last().map_or(line, |call| call.line);
        self.lexer_event(b'x', line, &[], rest, false);
    }

    /// [`Self::java_anonymous_split`] of a statement's whole value. `x -> new
    /// T() { … }.go()` ends at the same brace, so the statement keeps the
    /// parameters with the creation.
    fn java_statement_split(&mut self, id: u32) -> Option<(String, String)> {
        if self.kind(id) != "lambda_expression" {
            return self.java_anonymous_split(id);
        }
        let children = self.children(id);
        let (&body, head) = children.split_last()?;
        let (creation, rest) = self.java_statement_split(body)?;
        let head = self.decl_values(head);
        let kept = if head.is_empty() { creation } else { format!("[\"m\",[{head},{creation}]]") };
        Some((kept, rest))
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
                    let mut base = NONE;
                    let mut child = self.node(at).first_child;
                    while child != NONE {
                        let ck = self.kind(child);
                        if ck == "class_body" {
                            creation = Some(at);
                            break;
                        }
                        if base == NONE
                            && !self.is_layout(child)
                            && !matches!(ck, "arguments" | "argument_list" | "type_arguments" | "type_parameter_list")
                        {
                            base = child;
                        }
                        child = self.node(child).next_sibling;
                    }
                    if creation.is_some() {
                        break;
                    }
                    if base == NONE || base == at {
                        return None;
                    }
                    at = base;
                }
                "field_access" => {
                    let mut base = NONE;
                    let mut child = self.node(at).first_child;
                    while child != NONE {
                        if !self.is_layout(child) {
                            base = child;
                            break;
                        }
                        child = self.node(child).next_sibling;
                    }
                    if base == NONE || base == at {
                        return None;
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
        // value, and reading it a second time reuses the same row.
        let symbol = self.frame().symbol;
        let full = self.decl_value(id);
        let index = *self.java_call_nodes.get(&(symbol, creation))?;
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
        let first = self.node(id).first_child;
        if first == NONE || self.kind(first) != "identifier" {
            return false;
        }
        let operator = self.node(first).next_sibling;
        operator != NONE && self.kind(operator) == "="
    }

    /// The members of an anonymous class body as the one-pass reader writes
    /// them: one merge of what the block's statements read as. A method there
    /// is a call of its name (see [`Self::java_anon_method`]) and every other
    /// member keeps the value the CST gives it.
    pub(crate) fn java_anon_body(&mut self, body: u32) -> String {
        let mut parts = Vec::new();
        let mut member = self.node(body).first_child;
        while member != NONE {
            if !self.is_layout(member) {
                let value = if self.kind(member) == "method_declaration" {
                    self.java_anon_method(member)
                } else {
                    self.decl_value(member)
                };
                if !value.is_empty() && value != "0" {
                    parts.push(value);
                }
            }
            member = self.node(member).next_sibling;
        }
        java_join_merge(parts, "0")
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
        let name = self.java_def_name(id, Some("formal_parameters"));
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
                let line = self.line(id);
                if let Some(name) = &name {
                    let index = self.java_push_call(id, name.clone(), line);
                    parts.push(format!("[\"c\",{index},0,[{}]]", params.join(",")));
                }
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        java_join_merge(parts, "0")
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
        // Walk leaves left-to-right and stop immediately at the first top-level `=`
        // so large RHS initializers (arrays, anonymous classes) are never traversed.
        let mut targets = Vec::with_capacity(2);
        let mut current: Option<&[u8]> = None;
        let mut stack = Vec::with_capacity(16);
        let mut scratch = Vec::new();
        stack.push(id);
        let mut depth = 0i32;
        while let Some(node) = stack.pop() {
            let first = self.node(node).first_child;
            if first != NONE {
                scratch.clear();
                let mut child = first;
                while child != NONE {
                    scratch.push(child);
                    child = self.node(child).next_sibling;
                }
                stack.extend(scratch.iter().rev().copied());
                continue;
            }
            let bytes = self.text(node);
            match bytes {
                b"(" | b"[" | b"{" | b"<" => {
                    depth += 1;
                    continue;
                }
                b")" | b"]" | b"}" | b">" => {
                    depth = (depth - 1).max(0);
                    continue;
                }
                b">>" => {
                    depth = (depth - 2).max(0);
                    continue;
                }
                b">>>" => {
                    depth = (depth - 3).max(0);
                    continue;
                }
                b"=" if depth == 0 => break,
                b"," if depth == 0 => {
                    if let Some(ident) = current.take() {
                        targets.push(String::from_utf8_lossy(ident).into_owned());
                    }
                    continue;
                }
                _ => {}
            }
            if bytes.first().is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_' || *byte == b'$')
                && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'$')
            {
                current = Some(bytes);
            }
        }
        if let Some(ident) = current {
            targets.push(String::from_utf8_lossy(ident).into_owned());
        }
        targets
    }

    /// The path segment a Java node names where the shared arms stop short:
    /// `((Outer.Impl) ret).sym` is a member of `ret`, whatever the cast calls
    /// its type.
    pub(super) fn java_path_segment(&self, id: u32, root: bool) -> Option<String> {
        match self.kind(id) {
            "cast_expression" => {
                let mut operand = NONE;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !self.is_layout(child) {
                        operand = child;
                    }
                    child = self.node(child).next_sibling;
                }
                (operand != NONE).then(|| self.decl_path_seg(operand, root))
            }
            _ => None,
        }
    }

    /// The object of `list.<T>get(x)`, whose type arguments keep it a child of
    /// the call itself.
    pub(super) fn java_generic_call_object(&self, call: u32) -> Option<u32> {
        if self.language.name != "java" || self.kind(call) != "method_invocation" {
            return None;
        }
        let mut first_obj = NONE;
        let mut child = self.node(call).first_child;
        while child != NONE {
            let ck = self.kind(child);
            if ck == "type_arguments" {
                return (first_obj != NONE).then_some(first_obj);
            }
            if first_obj == NONE && ck != "." && !self.is_layout(child) {
                first_obj = child;
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// The name of a Java type or member: `record open(…)` and `void with()`
    /// have a word of the module syntax for one, which is no identifier to the
    /// grammar.
    pub(super) fn java_def_name(&self, id: u32, params: Option<&str>) -> Option<String> {
        let mut name = NONE;
        let mut prev = NONE;
        let mut child = self.node(id).first_child;
        match params {
            Some(params) => {
                while child != NONE {
                    if self.kind(child) == params {
                        name = prev;
                        break;
                    }
                    prev = child;
                    child = self.node(child).next_sibling;
                }
            }
            None => {
                while child != NONE {
                    if matches!(self.kind(child), "class" | "interface" | "enum" | "record" | "@interface") {
                        name = self.node(child).next_sibling;
                        break;
                    }
                    child = self.node(child).next_sibling;
                }
            }
        }
        if name == NONE {
            return None;
        }
        if self.node(name).first_child != NONE {
            return None;
        }
        let text = self.text_string(name);
        (!text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')).then_some(text)
    }

    pub(crate) fn java_assign(&mut self, id: u32, out: Option<&mut Vec<String>>) {
        let children = self.children(id);
        let split = children.iter().position(|&child| {
            self.node(child).first_child == NONE
                && matches!(
                    self.text(child),
                    b"=" | b"+=" | b"-=" | b"*=" | b"/=" | b"%=" | b"&=" | b"|=" | b"^=" | b"<<=" | b">" | b">="
                )
        });
        let Some(at) = split else {
            let value = self.decl_value(id);
            let line = self.line(id);
            self.lexer_event(b'x', line, &[], &value, false);
            if let Some(out) = out {
                if !value.is_empty() && value != "0" {
                    out.push(value);
                }
            }
            return;
        };
        let compound = self.text(children[at]) != b"=";
        // `x >>= 1`: the grammar reads the operator as `>` and `>=`.
        let end = at + children[at..].iter().take_while(|&&child| matches!(self.kind(child), ">joined" | ">" | ">=")).count().max(1);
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
        if let Some(class) = children[end..].first().and_then(|&value| self.constructed_class(value)) {
            if let Some(target) = targets.first() {
                self.facts.vars.push((target.clone(), class));
            }
        }
        let split = match &children[end..] {
            [node, ..] if children.len() == end + 1 => self.java_statement_split(*node),
            _ => None,
        };
        let value = match &split {
            Some((creation, _)) => creation.clone(),
            None => self.decl_values(&children[end..]),
        };
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, compound);
        if let Some((_, rest)) = split {
            self.java_chain_statement(line, &rest);
        }
        if let Some(out) = out {
            for target in &targets {
                let mut n = "[\"n\",".to_string();
                push_string(&mut n, target);
                n.push(']');
                out.push(n);
            }
            if !value.is_empty() && value != "0" {
                out.push(value);
            }
        }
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

    /// `try (A a = f(); lock)`: a declared resource is the assignment it reads
    /// like, and a bare one states its value.
    pub(crate) fn java_resource_specification(&mut self, id: u32) {
        let mut resource = self.node(id).first_child;
        while resource != NONE {
            if self.is_layout(resource) {
                resource = self.node(resource).next_sibling;
                continue;
            }
            let children = self.children(resource);
            let line = self.line(resource);
            let equal = children.iter().position(|&child| self.kind(child) == "=");
            let name = equal.and_then(|equal| children[..equal].last()).and_then(|&name| self.leaf_name(name));
            match (equal, name) {
                (Some(equal), Some(name)) => {
                    let value = self.decl_values(&children[equal + 1..]);
                    self.lexer_event(b'a', line, &[name], &value, false);
                }
                _ => {
                    let value = self.decl_values(&children);
                    if !value.is_empty() {
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
            }
            resource = self.node(resource).next_sibling;
        }
    }

    pub(crate) fn java_return(&mut self, id: u32) {
        let mut rest = Vec::with_capacity(2);
        let first = self.node(id).first_child;
        let mut child = if first != NONE { self.node(first).next_sibling } else { NONE };
        while child != NONE {
            if !self.is_layout(child) {
                rest.push(child);
            }
            child = self.node(child).next_sibling;
        }
        let line = self.line(id);
        let split = match rest[..] {
            [node] => self.java_statement_split(node),
            _ => None,
        };
        if let Some((creation, chain)) = split {
            self.lexer_event(b'r', line, &[], &creation, false);
            self.java_chain_statement(line, &chain);
            return;
        }
        let value = self.decl_values(&rest);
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
            "assignment_expression" => self.java_assign(id, None),
            "parenthesized_expression" | "binary_expression" => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    self.java_condition_events(child);
                    child = self.node(child).next_sibling;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn java_header(&mut self, id: u32) {
        let mut parts = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.is_layout(child) {
                child = self.node(child).next_sibling;
                continue;
            }
            let kind = self.kind(child);
            if matches!(
                kind,
                "block" | "class_body" | "constructor_body" | "else_clause" | "catch_clause" | "finally_clause"
                    | "resource_specification" | "switch_block"
            ) {
                child = self.node(child).next_sibling;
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
                            "assignment_expression" => self.java_assign(fc, Some(&mut parts)),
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
                    child = self.node(child).next_sibling;
                    continue;
                }
                if self.text(child).contains(&b':') {
                    let non_layout: Vec<u32> = fchildren.into_iter().filter(|&n| !self.is_layout(n)).collect();
                    if non_layout.len() >= 2 {
                        let rhs = non_layout[non_layout.len() - 1];
                        let target_node = non_layout[non_layout.len() - 2];
                        if let Some(name) = self.leaf_name(target_node) {
                            let val = self.decl_values(&[rhs]);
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
                child = self.node(child).next_sibling;
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
            child = self.node(child).next_sibling;
        }
        let value = java_join_merge(parts, "");
        if !value.is_empty() {
            // `do { … } while (c);` has its condition behind the body.
            let head = match self.kind(id) {
                "do_statement" => self.child_of_kind(id, "while").unwrap_or(id),
                _ => id,
            };
            let line = self.line(head);
            self.lexer_event(b'x', line, &[], &value, false);
        }
        self.event("[\"b\"]");
    }

    pub(crate) fn java_case(&mut self, id: u32) {
        self.event("[\"e\"]");
        let mut child = self.node(id).first_child;
        while child != NONE {
            self.java_statement(child);
            child = self.node(child).next_sibling;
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
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !self.is_layout(child) {
                if self.kind(child) == "catch_formal_parameter" {
                    let value = self.decl_value(child);
                    if !value.is_empty() && value != "0" {
                        let line = self.line(id);
                        let index = self.java_push_call(id, "catch".to_string(), line);
                        parts.push(format!("[\"c\",{index},0,[{value}]]"));
                    }
                } else {
                    let value = self.decl_value(child);
                    if !value.is_empty() && value != "0" {
                        parts.push(value);
                    }
                }
            }
            child = self.node(child).next_sibling;
        }
        java_join_merge(parts, "0")
    }

    /// The Java CST nests one `import_declaration` per dotted segment, so
    /// `import java.util.List;` reaches `java_import` once per prefix and files
    /// carry both `java.util` and `java.util.List`. One statement is one
    /// import: keep the longest module on each line and drop its prefixes.
    /// Java spells the receiver `this.` where every other reader spells `self.`.
    /// Each call node is filed once by [`Self::java_push_call`], so two
    /// identical calls on one line keep their own rows.
    pub(crate) fn normalize_java_calls(&mut self) {
        for symbol in self.facts.symbols.iter_mut() {
            for call in symbol.calls.iter_mut() {
                if call.path.starts_with("this.") {
                    call.path.replace_range(..4, "self");
                }
            }
        }
    }

    /// File a Java call node once per symbol and return its row index. Reading
    /// a block as a value and walking it later meets the same call node twice,
    /// while `f(); f();` on one line is two nodes and two calls.
    pub(crate) fn java_push_call(&mut self, node: u32, path: String, line: u32) -> usize {
        let symbol = self.frame().symbol;
        if let Some(&index) = self.java_call_nodes.get(&(symbol, node)) {
            return index;
        }
        let index = self.push_call(path, line);
        self.java_call_nodes.insert((symbol, node), index);
        index
    }

    pub(crate) fn prune_java_import_prefixes(&mut self) {
        let len = self.facts.imports.len();
        if len <= 1 {
            return;
        }
        // Nested `import_declaration` nodes on one statement share a line and
        // are emitted contiguously in pre-order. Compact in place in O(N) by
        // checking each row only against its same-line run.
        let mut write = 0usize;
        let mut run_start = 0usize;
        let mut keep_run = Vec::new();
        while run_start < len {
            let line = self.facts.imports[run_start].line;
            let mut run_end = run_start + 1;
            while run_end < len && self.facts.imports[run_end].line == line {
                run_end += 1;
            }
            if run_end - run_start == 1 {
                if write != run_start {
                    self.facts.imports.swap(write, run_start);
                }
                write += 1;
            } else {
                keep_run.clear();
                for i in run_start..run_end {
                    let row = &self.facts.imports[i];
                    let shadowed = (run_start..run_end).any(|j| {
                        let other = &self.facts.imports[j];
                        if other.module.len() <= row.module.len() {
                            return false;
                        }
                        let tail = &other.module.as_bytes()[row.module.len()..];
                        let deeper = other.module.starts_with(&row.module) && tail.first() == Some(&b'.');
                        let named = !row.name.is_empty()
                            && tail.len() == row.name.len() + 1
                            && tail[0] == b'.'
                            && &tail[1..] == row.name.as_bytes();
                        deeper || named
                    });
                    keep_run.push(!shadowed);
                }
                for (offset, &keep) in keep_run.iter().enumerate() {
                    if keep {
                        let src = run_start + offset;
                        if write != src {
                            self.facts.imports.swap(write, src);
                        }
                        write += 1;
                    }
                }
            }
            run_start = run_end;
        }
        self.facts.imports.truncate(write);
    }

    pub(crate) fn java_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut module = String::new();
        let mut star = false;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == "*" {
                star = true;
                child = self.node(child).next_sibling;
                continue;
            }
            // The segments are read by their text, not their kind: `when`,
            // `module` and `record` are contextual keywords this grammar gives
            // their own kind, and an import of `Mockito.when` names one.
            if let Some(name) = self.leaf_name(child) {
                if name == "import" || (name == "static" && module.is_empty()) {
                    child = self.node(child).next_sibling;
                    continue;
                }
                if !module.is_empty() {
                    module.push('.');
                }
                module.push_str(&name);
            }
            child = self.node(child).next_sibling;
        }
        if module.is_empty() {
            return;
        }
        if star {
            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
        } else {
            let alias = module.rsplit('.').next().unwrap_or(&module).to_string();
            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }
}
