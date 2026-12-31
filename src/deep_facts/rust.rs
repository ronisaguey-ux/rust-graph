//! Rust: value forms, paths, and the macro and attribute policy.

use super::*;

impl<'a> Walker<'a> {
    // -- Rust ---------------------------------------------------------------
    //
    // Rust is read here rather than through the Python/JS arms above: its
    // declarations are items, its calls are `call_expression` with a
    // `field_expression` or `scoped_identifier` callee, and a `use` is a path,
    // not a binding list. Every function below is reached only when
    // `Kinds::rust` is set, so nothing here can change another language.

    /// The Rust-only nodes, in the order they are met. `false` means "not mine,
    /// let the shared walk read it" (an `expression_statement`, a block, a
    /// plain value).

    /// `const NAME: Type = value;`: the target is the name, the value is what
    /// follows the `=`.
    pub(crate) fn rust_const(&mut self, id: u32) {
        let children = self.children(id);
        let name = children
            .iter()
            .copied()
            .find(|&child| matches!(self.kind(child), "identifier" | "default" | "_" | "placeholder"))
            .map(|child| self.text_string(child))
            .unwrap_or_default();
        // `const _: () = assert!(...)`: the name is the placeholder, and the
        // lexer writes it as the event's target. Skipping it dropped the whole
        // statement, including every call inside the assertion.
        if name.is_empty() {
            return;
        }
        let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") else {
            return;
        };
        let Some(&value) = children.get(equal + 1) else { return };
        // `const T: [KindInfo; N] = { let x = ..; .. }`: the initialiser is a
        // block, and a block's form is the block, not the names inside it. The
        // one-pass reader sees one flat value over the whole block, so the names
        // a block carries are read here too — the const's own event is the only
        // one on that line, and those names have no other place to be recorded.
        let is_block = matches!(self.kind(value), "block_expression" | "block" | "compound_statement");
        let expr = if is_block {
            let mut parts = Vec::new();
            for child in self.children(value) {
                if self.is_layout(child) || matches!(self.kind(child), "{" | "}") {
                    continue;
                }
                if self.kind(child) == "let_declaration" {
                    let kids: Vec<u32> = self
                        .children(child)
                        .into_iter()
                        .filter(|&piece| !self.is_layout(piece) && self.text_string(piece) != "let")
                        .collect();
                    if let Some(&pattern) = kids.first() {
                        let pattern = if matches!(self.kind(pattern), "mutable_specifier" | "mut_pattern" | "ref_pattern") {
                            self.children(pattern).into_iter().find(|&inner| !self.is_layout(inner)).unwrap_or(pattern)
                        } else {
                            pattern
                        };
                        for name in self.assignment_targets(pattern) {
                            let mut atom = String::from("[\"n\",");
                            push_string(&mut atom, &name);
                            atom.push(']');
                            parts.push(atom);
                        }
                    }
                    if let Some(&init) = kids.last() {
                        if init != kids.first().copied().unwrap_or(0) {
                            let form = self.form(init);
                            if form != "0" {
                                parts.push(form);
                            }
                        }
                    }
                    continue;
                }
                // `table[i] = KindInfo { .. }` inside the block: a statement
                // again, so its target and its initialiser are what carry names.
                if self.kind(child) == "expression_statement" {
                    if let Some(inner) = self.expression_child(child) {
                        if self.kind(inner) == "assignment_expression" {
                            let kids = self.children(inner);
                            if let Some(&target) = kids.first() {
                                for name in self.assignment_targets(target) {
                                    let mut atom = String::from("[\"n\",");
                                    push_string(&mut atom, &name);
                                    atom.push(']');
                                    parts.push(atom);
                                }
                            }
                            if let Some(&value_node) = kids.last() {
                                let form = self.form(value_node);
                                if form != "0" {
                                    parts.push(form);
                                }
                            }
                            continue;
                        }
                    }
                }
                let form = self.form(child);
                if form != "0" {
                    parts.push(form);
                }
            }
            if parts.is_empty() {
                "0".to_string()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            }
        } else {
            self.form(value)
        };
        let line = self.line(id);
        // The target list is a plain array of names, as the lexer writes it.
        let mut targets = "[\"".to_string();
        targets.push_str(&name);
        targets.push_str("\"]");
        self.event(&format!("[\"a\",{line},{targets},{expr},0]"));
        if !is_block {
            if let Some(class) = self.constructed(value) {
                self.facts.vars.push((name, class));
            }
        }
    }


    /// `{ free: [u8; N], bump: u8 }`: one event for the field list, the way the
    /// lexer reads the body.
    pub(crate) fn rust_field_list(&mut self, id: u32) {
        let mut parts = Vec::new();
        for child in self.children(id) {
            if self.is_layout(child) || !matches!(self.kind(child), "field_declaration" | "field_declaration_list") {
                continue;
            }
            // The field's own children are the name and the type: read them
            // one by one, the way the lexer reads the field as an expression.
            let mut field = Vec::new();
            for part in self.children(child) {
                if self.is_layout(part) {
                    continue;
                }
                let value = self.form(part);
                if value != "0" {
                    field.push(value);
                }
            }
            if !field.is_empty() {
                parts.push(format!("[\"m\",[{}]]", field.join(",")));
            }
        }
        if parts.is_empty() {
            return;
        }
        // The lexer stamps the statement on the first field's line.
        let line = self
            .children(id)
            .into_iter()
            .find(|&child| self.kind(child) == "field_declaration")
            .map(|child| self.line(child))
            .unwrap_or_else(|| self.line(id));
        self.event(&format!("[\"x\",{line},[\"t\",[{}]]]", parts.join(",")));
    }

    pub(crate) fn enter_rust(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "impl_item" => {
                self.rust_impl(id);
                true
            }
            "use_declaration" => {
                self.rust_import(id);
                true
            }
            // `extern crate core;` / `extern crate self::macro_defs;`: the
            // lexer writes the whole declaration as one merge; the CST read
            // it as a bare import and kept only the last path segment.
            "extern_crate_declaration" => {
                let line = self.line(id);
                let path = self
                    .children(id)
                    .into_iter()
                    .find(|&child| matches!(self.kind(child), "identifier" | "scoped_identifier" | "self" | "super"))
                    .map(|child| self.path_of(child));
                let mut parts = vec!["[\"n\",\"extern\"]".to_string(), "[\"n\",\"crate\"]".to_string()];
                if let Some(path) = path.filter(|path| !path.is_empty()) {
                    let mut text = "[\"n\",".to_string();
                    push_string(&mut text, &path);
                    text.push(']');
                    parts.push(text);
                }
                self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                true
            }
            "macro_definition" | "decl_macro" => {
                for child in self.children(id) {
                    if matches!(self.kind(child), "token_tree" | "token_tree_brace" | "token_tree_bracket") {
                        self.rust_tt_value(child);
                    }
                }
                true
            }
            // `#[case(fixture)]` / `#[rstest(...)]`: the arguments of a test
            // harness attribute name fixtures and other items as values. Only
            // the harness attributes are read; `#[cfg(test)]` or
            // `#[derive(Debug)]` are metadata, and a name there is not a use.
            "attribute_item" | "inner_attribute_item" => {
                for child in self.children(id) {
                    if self.kind(child) != "attribute" {
                        continue;
                    }
                    let children = self.children(child);
                    let head = children
                        .iter()
                        .copied()
                        .find(|&node| {
                            let text = self.text_string(node);
                            text.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
                        })
                        .map(|node| self.text_string(node))
                        .unwrap_or_default();
                    if !(head == "rstest" || head == "case" || head.ends_with("case")) {
                        continue;
                    }
                    for inner in children {
                        if matches!(self.kind(inner), "token_tree" | "token_tree_bracket" | "token_tree_brace") {
                            self.rust_tt_value(inner);
                        }
                    }
                }
                false
            }
            // `sched_to_start_impl!(scheduled_time);` where an item goes: an item
            // carries no statement event, so the line the one-pass reader writes
            // as the macro's name and its argument words had no event at all
            // (000965_mod.rs:2721).
            "macro_invocation_item" => {
                let line = self.line(id);
                let value = self.rust_macro(id);
                if value != "0" {
                    self.event(&format!("[\"x\",{line},{value}]"));
                }
                true
            }
            "let_declaration" => {
                self.rust_let(id);
                true
            }
            // `const X: usize = 4;` and `static Y: &str = "s";`: the lexer
            // reads a module-level binding and files an assignment event; the
            // item was never read here, so every module constant was lost.
            "const_item" | "static_item" => {
                self.rust_const(id);
                true
            }

            // A struct's fields are declarations, but the one-pass lexer reads
            // the body as an expression statement and files one event for it.
            // The names are real either way, and without an event the file
            // looks like the CST lost them.
            "field_declaration_list" => {
                self.rust_field_list(id);
                true
            }
            // `SlotReserveCtx { .., is_sticky: ctx.is_sticky(), }`: the one-pass
            // reader starts a statement on every line of a multi-line literal, so
            // a field written on a line of its own is an event of its own whose
            // value is that field's form. The literal is already one event,
            // stamped where it opens, so only the fields that leave that line are
            // written here (000930_worker.rs:488).
            "field_initializer_list" => {
                let start = self.line(id);
                for child in self.children(id) {
                    if self.kind(child) != "field_initializer" || self.line(child) == start {
                        continue;
                    }
                    let value = self.form(child);
                    if value == "0" {
                        continue;
                    }
                    let line = self.line(child);
                    self.event(&format!("[\"x\",{line},{value}]"));
                }
                false
            }
            "return_expression" => {
                let line = self.line(id);
                let value = match self.expression_child(id) {
                    Some(child) => self.form(child),
                    None => "0".to_string(),
                };
                self.event(&format!("[\"r\",{line},{value}]"));
                true
            }
            "if_expression" | "while_expression" => {
                self.rust_condition(id);
                self.event("[\"b\"]");
                true
            }
            "loop_expression" => {
                self.event("[\"b\"]");
                true
            }
            "for_expression" => {
                self.rust_for(id);
                true
            }
            "match_expression" => {
                // `match c.peek() {`: the scrutinee is a value the lexer reads
                // as an expression statement before the block opens.
                self.rust_condition(id);
                self.event("[\"b\"]");
                true
            }
            "match_arm" => {
                // `pat => expr,`: the arm's value is an expression of its own,
                // and where the calls written after `=>` live. The value is a
                // statement of the match, so it is recorded as one: without
                // this event an arm's value is invisible to the record.
                // `pat if guard => value`: the guard is an expression of its own
                // and its calls are real — `b'/' if c.peek_at(1) == b'/'` calls
                // `peek_at` for every matching byte. The value walk below starts
                // at `=>`, so the guard's calls were never recorded and the
                // lexer's record of them read as invented (P5-10).
                let arm = self.children(id);
                if let Some(at) = arm.iter().position(|&child| self.kind(child) == "if") {
                    if let Some(&guard) = arm.get(at + 1) {
                        let _ = self.form(guard);
                    }
                }
                let line = self.line(id);
                if let Some(value) = self.rust_after_arrow(id) {
                    // `"--out" => options.out = Some(..)`: an arm that assigns is
                    // an assignment, and the lexer files it with its target. An
                    // arm recorded as a bare expression has no binder, so the
                    // guard sees the target vanish.
                    match self.kind(value) {
                        "assignment_expression" => self.assignment(value, false),
                        "compound_assignment_expr" => self.assignment(value, true),
                        _ => {
                            let form = self.form(value);
                            if form != "0" {
                                self.event(&format!("[\"x\",{line},{form}]"));
                            }
                        }
                    }
                }
                self.event("[\"e\"]");
                false
            }
            "ERROR" => {
                self.rust_recovered_calls(id);
                self.rust_recovered_lets(id);
                false
            }
            _ => false,
        }
    }

    /// The control-flow markers a Rust expression closes with. `if`/`while`/
    /// `loop`/`for`/`match` are expressions here, so they are not the shared
    /// `_statement` kinds the other arms close.
    pub(crate) fn leave_rust(&mut self, id: u32) {
        if matches!(self.kind(id), "if_expression" | "while_expression" | "loop_expression" | "for_expression" | "match_expression") {
            self.event("[\"j\"]");
        }
    }

    /// Calls visible in the raw tokens of an `ERROR` region: `name(`,
    /// `a.b(`, or `a::b(`. Nothing is invented — the name and the argument list
    /// are both in the source, and the region is only reached where the
    /// grammar failed to build a node for them.
    pub(crate) fn rust_recovered_calls(&mut self, id: u32) {
        let tokens: Vec<u32> = self.children(id);
        let mut at = 0;
        while at < tokens.len() {
            if !matches!(self.kind(tokens[at]), "identifier" | "self" | "Self" | "super" | "crate") {
                at += 1;
                continue;
            }
            if at > 0 && matches!(self.kind(tokens[at - 1]), "fn" | "struct" | "enum" | "union") {
                at += 1;
                continue;
            }
            let mut end = at;
            let mut name = self.text_string(tokens[at]);
            while end + 2 < tokens.len()
                && matches!(self.kind(tokens[end + 1]), "." | "::")
                && matches!(self.kind(tokens[end + 2]), "identifier" | "self" | "Self" | "super" | "crate")
            {
                name.push('.');
                name.push_str(&self.text_string(tokens[end + 2]));
                end += 2;
            }
            if end + 1 < tokens.len() && self.kind(tokens[end + 1]) == "(" {
                let line = self.line(tokens[at]);
                self.push_call(name, line);
            }
            at = end + 1;
        }
    }

    /// `let` bindings visible in the raw tokens of an `ERROR` region:
    /// `let mark = MarkOpened(self.nodes.len());`. The region is reached only
    /// where the grammar failed to build a `let_declaration`, so a binding read
    /// here is one the structured walk could not see. The convention is
    /// `rust_let`'s, applied to flat tokens: a plain single-name pattern, and a
    /// call whose last path segment is capitalised constructs that class. That
    /// is exactly what the one-pass lexer's `note_class` records, so the guard
    /// compares like with like instead of demanding a fact the lexer never had.
    pub(crate) fn rust_recovered_lets(&mut self, id: u32) {
        let tokens: Vec<u32> = self.children(id);
        let mut at = 0;
        while at < tokens.len() {
            if self.kind(tokens[at]) != "let" {
                at += 1;
                continue;
            }
            // The pattern runs to `=`, and an annotation ends it: `let x: T = v`.
            let mut index = at + 1;
            let mut depth = 0i32;
            let mut equal = None;
            while index < tokens.len() {
                match self.kind(tokens[index]) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth < 0 {
                            break;
                        }
                    }
                    ";" if depth == 0 => break,
                    "=" if depth == 0 => {
                        equal = Some(index);
                        break;
                    }
                    _ => {}
                }
                index += 1;
            }
            let Some(equal) = equal else {
                at += 1;
                continue;
            };
            let pattern: Vec<&str> = tokens[at + 1..equal]
                .iter()
                .map(|&token| self.kind(token))
                .take_while(|kind| *kind != ":")
                .collect();
            let names: Vec<u32> = tokens[at + 1..equal]
                .iter()
                .copied()
                .take_while(|&token| self.kind(token) != ":")
                .filter(|&token| self.kind(token) == "identifier")
                .collect();
            // A tuple, slice or struct pattern binds several names (or fields),
            // and the lexer names no class for any of them.
            if names.len() != 1 || !pattern.iter().all(|kind| matches!(*kind, "identifier" | "mut" | "ref")) {
                at += 1;
                continue;
            }
            let mut value = equal + 1;
            while value < tokens.len() && matches!(self.kind(tokens[value]), "&" | "mut") {
                value += 1;
            }
            let mut end = value;
            let mut last = String::new();
            if end < tokens.len() && self.kind(tokens[end]) == "identifier" {
                last = self.text_string(tokens[end]);
                while end + 2 < tokens.len()
                    && self.kind(tokens[end + 1]) == "::"
                    && self.kind(tokens[end + 2]) == "identifier"
                {
                    end += 2;
                    last = self.text_string(tokens[end]);
                }
            }
            if !last.is_empty()
                && last.starts_with(|ch: char| ch.is_uppercase())
                && end + 1 < tokens.len()
                && self.kind(tokens[end + 1]) == "("
            {
                let name = self.text_string(names[0]);
                if !self.facts.vars.iter().any(|(existing, class)| existing == &name && class == &last) {
                    self.facts.vars.push((name, last));
                }
            }
            at += 1;
        }
    }

    /// `impl Reader { ... }`, `impl Draw for Widget { ... }`: a container named
    /// after the type it implements, so its methods take that type as owner and
    /// their calls sit on them. A trait impl records the trait as a base.
    pub(crate) fn rust_impl(&mut self, id: u32) {
        let line = self.line(id);
        let mut inherent = String::new();
        let mut trait_name = String::new();
        let mut seen_for = false;
        for child in self.children(id) {
            match self.kind(child) {
                "impl" | "type_parameters" | "where_clause" | "declaration_list" => {}
                "for" => seen_for = true,
                _ => {
                    let name = self.rust_type_name(child);
                    if name.is_empty() {
                        continue;
                    }
                    if seen_for && inherent.is_empty() {
                        inherent = name;
                    } else if !seen_for && trait_name.is_empty() {
                        trait_name = name;
                    }
                }
            }
        }
        let (name, base) = if inherent.is_empty() { (trait_name, String::new()) } else { (inherent, trait_name) };
        if name.is_empty() {
            return;
        }
        let index = self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
        if !base.is_empty() {
            self.facts.symbols[index].bases.push(base);
        }
        let symbol = self.frame().symbol;
        self.stack.push(Frame { node: id, symbol, class: name, receiver: String::new(), container: true, defines: Some(index) });
    }

    /// The spelled name of a type node: `Reader`, `Reader<'a>`, `fmt::Display`.
    pub(crate) fn rust_type_name(&self, id: u32) -> String {
        match self.kind(id) {
            "type_identifier" | "identifier" => self.text_string(id),
            // A generic or trait-object type is named by its head constructor/trait,
            // not by a trailing argument or bound: `JsonString<LogEntry>` is `JsonString`,
            // `dyn Indicator + Send + Sync` is `Indicator`.
            // `impl<T> RequestExt for tonic::Request<T>`: the head constructor is
            // the last path segment, not the crate it came from. Reading the
            // first name made the owner `tonic` where the lexer wrote `Request`.
            "generic_type" => match self.children(id).first() {
                Some(&head) if self.kind(head) == "scoped_type_identifier" => {
                    self.last_name(head).unwrap_or_default()
                }
                _ => self.first_name(id).unwrap_or_default(),
            },
            "dynamic_type" => self.first_name(id).unwrap_or_default(),
            // `&'de Map<String, Value>` names the referenced type, `Map`: the
            // last name in the node is a type argument (`Value`). The type is
            // the node's last child, after `&`, a lifetime and `mut`.
            // `&[T]`, `&[T; N]`, `&*const T` name what the bare type names
            // (nothing), not the element `T` / length `N`: only a primitive
            // (`&str`) falls back to the node's last name.
            "reference_type" => match self.children(id).last().copied() {
                Some(inner) if self.kind(inner) != "primitive_type" => self.rust_type_name(inner),
                _ => self.last_name(id).unwrap_or_default(),
            },
            "scoped_type_identifier" | "tuple_type" => {
                self.last_name(id).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// `let mut value = f(x);` / `let x: T;`. A binding is an assignment event
    /// when it carries a value and a name event when it does not, as the lexer
    /// writes it. The pattern is the child after `let`; the value is the child
    /// after `=`.
    pub(crate) fn rust_let(&mut self, id: u32) {
        let children = self.children(id);
        let Some(&pattern) = children.iter().find(|&&child| !matches!(self.kind(child), "let" | ";" | ":")) else {
            return;
        };
        let line = self.line(id);
        let targets = self.rust_pattern_names(pattern);
        match children.iter().position(|&child| self.kind(child) == "=") {
            Some(equal) if children.len() > equal + 1 => {
                let value = children[equal + 1];
                self.assignment_parts(targets, value, line, false);
            }
            _ => {
                if targets.len() == 1 {
                    let mut text = format!("[\"x\",{line},[\"n\",");
                    push_string(&mut text, &targets[0]);
                    text.push_str("]]");
                    self.event(&text);
                }
            }
        }
    }

    /// The value side of a `match` arm: the child after `=>`.
    pub(crate) fn rust_after_arrow(&self, id: u32) -> Option<u32> {
        let children = self.children(id);
        let at = children.iter().position(|&child| self.kind(child) == "=>")?;
        children.get(at + 1).copied()
    }

    /// The values a node with a pattern refers to: what the pattern binds is a
    /// local, and only what is written outside of it is read.
    pub(crate) fn rust_scope_refs(&mut self, id: u32) {
        let children = self.children(id);
        let mut bound = self.kind(id) == "closure_expression";
        let mut typed = false;
        for &child in &children {
            match self.kind(child) {
                "=" | "=>" | "in" | "if" => bound = true,
                ":" => typed = true,
                "closure_parameters" => {
                    // `|last: char|` holds the pattern, `:` and the type side
                    // by side, and only the pattern binds a name.
                    let mut in_type = false;
                    for parameter in self.children(child) {
                        match self.kind(parameter) {
                            ":" => in_type = true,
                            "," => in_type = false,
                            _ if in_type || self.is_layout(parameter) => {}
                            _ => self.rust_note_pattern(parameter),
                        }
                    }
                }
                _ if self.is_layout(child) => {}
                _ if bound => self.note_value_refs(child),
                _ if !typed => self.rust_note_pattern(child),
                _ => {}
            }
        }
    }

    fn rust_note_pattern(&mut self, id: u32) {
        for name in self.rust_pattern_names(id) {
            self.note_local(&name);
        }
    }

    /// The value side of a `let_condition` (`if let Ok(x) = f()`): the child
    /// after `=`. The pattern is a binding, not a value.
    pub(crate) fn rust_let_value(&self, id: u32) -> Option<u32> {
        let children = self.children(id);
        let at = children.iter().position(|&child| self.kind(child) == "=")?;
        children.get(at + 1).copied()
    }

    /// The names a Rust pattern binds. A tuple-struct pattern's first child is
    /// the variant (`Ok(name)` binds `name`, not `Ok`) and a struct pattern's
    /// field names are its own, so neither is read as a binder.
    pub(crate) fn rust_pattern_names(&self, id: u32) -> Vec<String> {
        // `let raw = …` binds `raw`, a contextual keyword the grammar accepts
        // wherever a name goes. Without this the statement had no binder and
        // the CST wrote no assignment event for it at all.
        if let Some(name) = self.soft_name(id) {
            return vec![name];
        }
        match self.kind(id) {
            "identifier" | "shorthand_field_identifier" | "self" | "_" => vec![self.text_string(id)],
            "mut_pattern" | "ref_pattern" | "reference_pattern" => self.first_identifier(id).into_iter().collect(),
            "tuple_struct_pattern" => {
                self.children(id).into_iter().skip(1).flat_map(|child| self.rust_pattern_names(child)).collect()
            }
            // `Event::Start { forward_parent: next, .. }`: the field patterns
            // sit in a `field_pattern_list` of their own, so a scan of the
            // pattern's own children found none and the name it binds was
            // lost. The path before the brace names the variant, not a binder,
            // which is why only the field kinds are followed.
            "struct_pattern" | "field_pattern_list" => self
                .children(id)
                .into_iter()
                .filter(|&child| {
                    matches!(
                        self.kind(child),
                        "field_pattern" | "shorthand_field_identifier" | "remaining_field_pattern" | "field_pattern_list"
                    )
                })
                .flat_map(|child| self.rust_pattern_names(child))
                .collect(),
            // `Struct { field: binder }` binds `binder`; `Struct { field }`
            // binds the field's own name.
            "field_pattern" => self
                .children(id)
                .into_iter()
                .rev()
                .find_map(|child| self.first_identifier(child))
                .into_iter()
                .collect(),
            "tuple_pattern" | "or_pattern" | "slice_pattern" | "tuple_expression" => {
                self.children(id).into_iter().flat_map(|child| self.rust_pattern_names(child)).collect()
            }
            _ => self.pattern_names(id),
        }
    }

    /// `if cond {`, `while cond {`: the condition is a value of its own and its
    /// calls are facts. `if let pat = value` is read on the value side, which is
    /// where the calls are.
    pub(crate) fn rust_condition(&mut self, id: u32) {
        for child in self.children(id) {
            match self.kind(child) {
                "if" | "while" => continue,
                "block" | "else_clause" => return,
                "let_condition" | "let_chain" => {
                    if let Some(value) = self.rust_let_value(child) {
                        let value = self.form(value);
                        if value != "0" {
                            let line = self.line(child);
                            self.event(&format!("[\"x\",{line},{value}]"));
                        }
                    }
                    return;
                }
                _ => {
                    if self.is_layout(child) {
                        continue;
                    }
                    let value = self.form(child);
                    if value != "0" {
                        let line = self.line(child);
                        self.event(&format!("[\"x\",{line},{value}]"));
                    }
                    return;
                }
            }
        }
    }

    /// `for value in values {`: the loop binds its pattern to the iterable, so
    /// the record gets an assignment event and a block, as the lexer writes.
    pub(crate) fn rust_for(&mut self, id: u32) {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "in") else {
            self.event("[\"b\"]");
            return;
        };
        self.event("[\"b\"]");
        let targets = children[..at]
            .iter()
            .filter(|&&child| !matches!(self.kind(child), "for" | "&" | "ref" | "mut"))
            .flat_map(|&child| self.rust_pattern_names(child))
            .collect();
        // `for WorkflowActivationJob { variant } in activation.jobs {`: the
        // one-pass reader takes the pattern's brace for the body, so it files
        // three statements on that line — the pattern's type, the binder and the
        // iterable — and the type was the one fact the record did not have. The
        // type is a real reference (tree-sitter's `struct_pattern` holds it), so
        // it and the iterable are written as the separate events that line
        // carries (000942_workflow_future.rs:399).
        let line = self.line(id);
        let iterable = children.get(at + 1).copied();
        for child in children[..at].iter().copied() {
            if self.kind(child) != "struct_pattern" {
                continue;
            }
            let mut forms: Vec<String> = Vec::new();
            if let Some(&head) = self.children(child).first() {
                forms.push(self.form(head));
            }
            if let Some(value) = iterable {
                forms.push(self.form(value));
            }
            for form in forms {
                if form != "0" {
                    self.event(&format!("[\"x\",{line},{form}]"));
                }
            }
        }
        if let Some(&value) = children.get(at + 1) {
            self.assignment_parts(targets, value, line, false);
        }
    }

    /// `use std::path::PathBuf;`, `use x as y;`, `use a::b::*;`,
    /// `use a::{b, c as d};` — the path import the lexer spells with dots.
    pub(crate) fn rust_import(&mut self, id: u32) {
        let line = self.line(id);
        for child in self.children(id) {
            match self.kind(child) {
                "use" | ";" | "visibility_modifier" => {}
                "use_as_clause" => {
                    let inner = self.children(child);
                    let Some(&path) = inner.first() else { continue };
                    let module = self.rust_module_text(path);
                    let alias = inner.last().filter(|&&last| last != path).map(|&last| self.text_string(last));
                    self.facts.imports.push(Import {
                        line,
                        module,
                        alias: alias.unwrap_or_default(),
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                }
                "use_wildcard" => {
                    self.facts.imports.push(Import {
                        line,
                        module: self.rust_use_module(child),
                        kind: IMPORT_STAR,
                        ..Import::default()
                    });
                }
                "scoped_use_list" => {
                    let inner = self.children(child);
                    let module = self.rust_use_module(child);
                    let Some(&list) = inner.iter().find(|&&node| self.kind(node) == "use_list") else { continue };
                    self.rust_use_list(list, &module, line);
                }
                "use_list" => self.rust_use_list(child, "", line),
                _ => {
                    let module = self.rust_module_text(child);
                    if module.is_empty() {
                        continue;
                    }
                    let alias = module.rsplit('.').next().unwrap_or("").to_string();
                    self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                }
            }
        }
    }

    pub(crate) fn rust_use_list(&mut self, id: u32, module: &str, line: u32) {
        for child in self.children(id) {
            match self.kind(child) {
                "scoped_use_list" => {
                    let inner = self.children(child);
                    let Some(&path) = inner.first() else { continue };
                    let sub = if self.kind(path) == "use_list" { String::new() } else { self.rust_module_text(path) };
                    let Some(&list) = inner.iter().find(|&&node| self.kind(node) == "use_list") else { continue };
                    let next_module = match (module.is_empty(), sub.is_empty()) {
                        (true, _) => sub,
                        (_, true) => module.to_string(),
                        _ => format!("{module}.{sub}"),
                    };
                    self.rust_use_list(list, &next_module, line);
                }
                "use_list" => self.rust_use_list(child, module, line),
                "use_wildcard" | "*" => {
                    let sub = self.rust_module_text(child);
                    let star_module = match (module.is_empty(), sub.is_empty() || sub == "*") {
                        (true, true) => String::new(),
                        (true, false) => sub,
                        (false, true) => module.to_string(),
                        (false, false) => format!("{module}.{sub}"),
                    };
                    self.facts.imports.push(Import {
                        line,
                        module: star_module,
                        kind: IMPORT_STAR,
                        ..Import::default()
                    });
                }
                "use_as_clause" => {
                    let inner = self.children(child);
                    let Some(&path) = inner.first() else { continue };
                    let full = self.rust_module_text(path);
                    let (module_name, name) = match full.rsplit_once('.') {
                        Some((sub, member)) if module.is_empty() => (sub.to_string(), member.to_string()),
                        Some((sub, member)) => (format!("{module}.{sub}"), member.to_string()),
                        None => (module.to_string(), full),
                    };
                    let alias = inner.last().filter(|&&last| last != path).map(|&last| self.text_string(last));
                    self.facts.imports.push(Import {
                        line,
                        module: module_name,
                        name: name.clone(),
                        alias: alias.unwrap_or(name),
                        kind: IMPORT_MODULE,
                    });
                }
                kind if matches!(kind, "identifier" | "scoped_identifier" | "type_identifier" | "self" | "super" | "crate")
                    || self.kinds.soft.contains(&kind) =>
                {
                    let path = self.rust_module_text(child);
                    let (module_name, member) = match path.rsplit_once('.') {
                        Some((sub, member)) if module.is_empty() => (sub.to_string(), member.to_string()),
                        Some((sub, member)) => (format!("{module}.{sub}"), member.to_string()),
                        None => (module.to_string(), path),
                    };
                    self.facts.imports.push(Import {
                        line,
                        module: module_name,
                        name: member.clone(),
                        alias: member,
                        kind: IMPORT_MODULE,
                    });
                }
                _ => {}
            }
        }
    }

    /// The module a use clause names, keeping a leading `::` the way the
    /// one-pass reader writes it: `use ::alloc::boxed::Box` is `.alloc.boxed`
    /// there, because a root separator is a token of its own and the reader
    /// pushes a dot for it. Read off only the path child, `use ::a::{b}` lost
    /// the `::` (module `.`) and then wrote `..b` for the item.
    pub(crate) fn rust_use_module(&self, id: u32) -> String {
        let children = self.children(id);
        let leading = children.first().is_some_and(|&child| self.text_string(child) == "::");
        let path = children.iter().copied().find(|&child| self.text_string(child) != "::");
        let module = path.map(|child| self.rust_module_text(child)).unwrap_or_default();
        if leading {
            format!(".{module}")
        } else {
            module
        }
    }

    /// A path as the lexer spells it: `std::path::PathBuf` is `std.path.PathBuf`,
    /// `crate` and `super` keep their word.
    pub(crate) fn rust_module_text(&self, id: u32) -> String {
        match self.kind(id) {
            "use_wildcard" => self.children(id).first().map(|&child| self.rust_module_text(child)).unwrap_or_default(),
            _ => {
                let bytes = self.text(id);
                let mut out = String::with_capacity(bytes.len());
                let mut i = 0;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b.is_ascii_whitespace() {
                        i += 1;
                        continue;
                    }
                    if b == b'/' && i + 1 < bytes.len() {
                        if bytes[i + 1] == b'/' {
                            i += 2;
                            while i < bytes.len() && bytes[i] != b'\n' {
                                i += 1;
                            }
                            continue;
                        }
                        if bytes[i + 1] == b'*' {
                            i += 2;
                            let mut depth = 1u32;
                            while i + 1 < bytes.len() && depth > 0 {
                                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                                    depth += 1;
                                    i += 2;
                                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                                    depth -= 1;
                                    i += 2;
                                } else {
                                    i += 1;
                                }
                            }
                            continue;
                        }
                    }
                    if b == b':' && i + 1 < bytes.len() && bytes[i + 1] == b':' {
                        out.push('.');
                        i += 2;
                        continue;
                    }
                    let start = i;
                    i += 1;
                    while i < bytes.len() && (bytes[i] & 0xC0) == 0x80 {
                        i += 1;
                    }
                    if let Ok(ch) = std::str::from_utf8(&bytes[start..i]) {
                        out.push_str(ch);
                    }
                }
                out
            }
        }
    }

    /// Rust's value forms, or `None` for a node the shared arms already read.
    pub(crate) fn rust_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "call_expression" => Some(self.rust_call(id)),
            // `async { s }.boxed()` as a statement: after a block-like operand
            // the grammar keeps the method call as one `field_expression` with
            // its `arguments` inside, so no `call_expression` exists to read
            // and the call left the record.
            "field_expression" if self.rust_block_method(id) => Some(self.rust_call(id)),
            "macro_invocation" => Some(self.rust_macro(id)),
            // `use crate::HttpMessage as _;` folded into a block's value (an
            // `async { … }` argument): the lexer writes the path and the alias,
            // `n:crate.HttpMessage, n:_`; reading the clause as its path alone
            // dropped the alias from the value the guard compares.
            "use_as_clause" => {
                let inner = self.children(id);
                let &path = inner.first()?;
                let path_form = self.form(path);
                Some(match inner.last().filter(|&&last| last != path) {
                    Some(&alias) => {
                        let mut name = "[\"n\",".to_string();
                        push_string(&mut name, &self.text_string(alias));
                        name.push(']');
                        format!("[\"m\",[{path_form},{name}]]")
                    }
                    None => path_form,
                })
            }
            // `Facts { tag, lines }`: the constructor and its fields.
            "struct_expression" => Some(self.rust_struct_expression(id)),
            "field_initializer_list" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                Some(if items.is_empty() { "0".to_string() } else { self.merge_form(&items) })
            }
            "field_initializer" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.as_slice() {
                    [name, value] => {
                        let key = self.form(*name);
                        let value = self.form(*value);
                        Some(format!("[\"m\",[{key},{value}]]"))
                    }
                    _ => Some("0".to_string()),
                }
            }
            // `Language { a: 1, ..BASE }`: the spread names a value the lexer
            // records, and without a form here the struct literal lost it.
            "base_field_initializer" => {
                let kids: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "..")
                    .collect();
                kids.into_iter().find_map(|child| {
                    let form = self.form(child);
                    (form != "0").then_some(form)
                })
            }
            "shorthand_field_initializer" => {
                let name = self.children(id).into_iter().next().map(|child| self.form(child)).unwrap_or_else(|| "0".to_string());
                Some(name)
            }
            "type_cast_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !matches!(self.kind(child), "as")).collect();
                Some(if items.is_empty() { "0".to_string() } else { self.merge_form(&items) })
            }
            // `&x`, `*x`, `x?`, `x.await`, `return x`: the operator is not a
            // value, the operand is, and it is where the calls are.
            "reference_expression" | "try_expression" | "await_expression" | "return_expression" | "trait_bound" => {
                self.expression_child(id).map(|child| self.form(child))
            }
            "dynamic_type" => {
                let mut parts = vec!["[\"n\",\"dyn\"]".to_string()];
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        let value = self.form(child);
                        if value != "0" {
                            parts.push(value);
                        }
                    }
                }
                Some(format!("[\"m\",[{}]]", parts.join(",")))
            }
            // `dyn Fn(usize) -> bool`, `impl Fn(&mut Value)`: the trait names a
            // type and its parameters name types, and the lexer writes all of
            // them — `Fn`, `usize`, `bool`. With no arm here the node formed as
            // the constant and every one of those names left the record, so a
            // closure whose parameter is a `dyn Fn(..)` was blamed for names the
            // CST had dropped.
            "function_trait" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                Some(if items.is_empty() { "0".to_string() } else { self.merge_form(&items) })
            }
            // `PhantomData::<RT>`, `None::<Vec<Entry>>`: a path with a turbofish
            // and nothing called. The turbofish names a type; the value is the
            // path in front of it, which the lexer writes as a name. With no arm
            // here the node formed as the constant and the name left the record.
            "generic_function" if self.is_rust() => {
                let head = self.children(id).into_iter().find(|&child| !matches!(self.kind(child), "type_arguments" | "::"))?;
                Some(self.form(head))
            }
            "let_declaration" => {
                let mut parts = Vec::new();
                let children = self.children(id);
                if let Some(&pattern) = children.iter().find(|&&child| !matches!(self.kind(child), "let" | ";" | ":")) {
                    for name in self.rust_pattern_names(pattern) {
                        let mut atom = String::from("[\"n\",");
                        push_string(&mut atom, &name);
                        atom.push(']');
                        parts.push(atom);
                    }
                }
                if let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") {
                    if let Some(&init) = children.get(equal + 1) {
                        let form = self.form(init);
                        if form != "0" {
                            parts.push(form);
                        }
                    }
                }
                // `let Some(x) = f() else { g(); continue };`
                if let Some(&otherwise) = children.iter().skip_while(|&&child| self.kind(child) != "else").nth(1) {
                    let form = self.form(otherwise);
                    if form != "0" {
                        parts.push(form);
                    }
                }
                Some(match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                })
            }
            "assignment_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child) && self.kind(child) != "=").collect();
                Some(if items.is_empty() { "0".to_string() } else { self.merge_form(&items) })
            }
            // `a..b`, and `..=b` with nothing in front of it.
            "range_expression" | "range_prefix" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                Some(match items.as_slice() {
                    [] => "0".to_string(),
                    [one] => self.form(*one),
                    _ => self.merge_form(&items),
                })
            }
            "index_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.split_first() {
                    Some((base, rest)) => {
                        let base = self.form(*base);
                        if rest.is_empty() {
                            Some(base)
                        } else {
                            let mut all = vec![base];
                            all.extend(rest.iter().map(|&item| self.form(item)));
                            Some(format!("[\"m\",[{}]]", all.join(",")))
                        }
                    }
                    None => Some("0".to_string()),
                }
            }
            "tuple_expression" | "array_expression" | "tuple_type" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                Some(if items.is_empty() { "0".to_string() } else { self.tuple_form(&items) })
            }
            // `|mut v| ...`: a binding modifier wraps the parameter name; the
            // one-pass reader sees the name, so `form` unwraps it too.
            "mut_pattern" | "ref_pattern" | "reference_pattern" => {
                let mut out = "0".to_string();
                for child in self.children(id) {
                    if !self.is_layout(child)
                        && !matches!(self.kind(child), "mut" | "ref" | "&" | "mutable_specifier")
                    {
                        let value = self.form(child);
                        if value != "0" {
                            out = value;
                            break;
                        }
                    }
                }
                Some(out)
            }
            // `|x| self.string()`: the parameters and body form the closure value.
            "closure_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child) && self.kind(child) != "move" && self.kind(child) != "async").collect();
                let mut parts = Vec::new();
                for item in items {
                    if self.kind(item) == "closure_parameters" {
                        let params: Vec<u32> = self.children(item).into_iter().filter(|&child| !self.is_layout(child)).collect();
                        for param in params {
                            let value = self.form(param);
                            if value != "0" {
                                parts.push(value);
                            }
                        }
                    } else if !matches!(self.kind(item), "block") {
                        let value = self.form(item);
                        if value != "0" {
                            parts.push(value);
                        }
                    }
                }
                Some(match parts.as_slice() {
                    [] => "0".to_string(),
                    [one] => one.clone(),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                })
            }
            // `value >>= 7` / `bytes += src.len()`: the lexer reads the target
            // as the value, but the right side is still evaluated and its calls
            // are facts — reading only the target dropped `src.len` here.
            // Folded into a block's value (a closure or `async` body passed as an
            // argument), the lexer writes the statement as target and right
            // side, `m:[n:received, c(n:bytes;[])]`; returning the target
            // alone dropped `bytes` from the value the guard compares. A bare
            // constant on the right (`+= 1`) still reads as the target.
            "compound_assignment_expr" => {
                let children = self.children(id);
                let rhs = if children.len() > 1 { children.last().map(|&value| self.form(value)) } else { None };
                let target = children.first().map(|&first| self.form(first)).unwrap_or_else(|| "0".to_string());
                Some(match rhs {
                    Some(rhs) if rhs != "0" => format!("[\"m\",[{target},{rhs}]]"),
                    _ => target,
                })
            }
            "break_expression" | "continue_expression" => {
                let word = if self.kind(id) == "break_expression" { "break" } else { "continue" };
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if items.is_empty() {
                    Some(format!("[\"n\",\"{word}\"]"))
                } else {
                    let mut parts = vec![format!("[\"n\",\"{word}\"]")];
                    for item in items {
                        let value = self.form(item);
                        if value != "0" {
                            parts.push(value);
                        }
                    }
                    Some(if parts.len() == 1 { parts.pop().unwrap() } else { format!("[\"m\",[{}]]", parts.join(",")) })
                }
            }
            // A token tree is the macro's argument list; its names and nested
            // calls are values, its punctuation is not.
            "token_tree" | "token_tree_bracket" | "token_tree_brace" => Some(self.rust_tt_value(id)),
            "if_expression"
            | "else_clause"
            | "block"
            | "labeled_block"
            | "for_expression"
            | "while_expression"
            | "loop_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                Some(match items.as_slice() {
                    [] => "0".to_string(),
                    [one] => self.form(*one),
                    _ => self.merge_form(&items),
                })
            }
            "match_expression" => {
                let mut parts = vec!["[\"n\",\"match\"]".to_string()];
                for child in self.children(id) {
                    if self.kind(child) == "match" {
                        continue;
                    }
                    let value = self.form(child);
                    if value != "0" {
                        parts.push(value);
                    }
                }
                Some(if parts.len() == 1 { parts.pop().unwrap() } else { format!("[\"m\",[{}]]", parts.join(",")) })
            }
            "match_block" | "match_arm" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child) && self.kind(child) != "=>").collect();
                Some(match items.as_slice() {
                    [] => "0".to_string(),
                    [one] => self.form(*one),
                    _ => self.merge_form(&items),
                })
            }
            "expression_statement" => {
                Some(self.expression_child(id).map(|child| self.form(child)).unwrap_or_else(|| "0".to_string()))
            }
            _ => None,
        }
    }

    /// A method call the grammar wrote as a `field_expression` carrying its own
    /// `arguments`: the shape a `.name(…)` takes after a block-like operand in
    /// statement position (`_block_like_chain`), where a `call_expression`
    /// would let `if a {} (b)` read as one statement.
    pub(crate) fn rust_block_method(&self, id: u32) -> bool {
        self.kind(id) == "field_expression" && self.child_of_kind(id, "arguments").is_some()
    }

    pub(crate) fn rust_call(&mut self, id: u32) -> String {
        if let Some(text) = self.call_texts.get(&id) {
            return text.clone();
        }
        // Unwind left-recursive method-call chains (`Builder::new().a().b()...`)
        // iteratively so long builder chains never hit `MAX_READ_DEPTH` or grow
        // the call stack proportionally to chain length.
        if self.kind(id) == "call_expression" {
            let mut chain: Vec<(u32, u32, Option<u32>)> = Vec::new();
            let mut cur = id;
            while self.kind(cur) == "call_expression" && !self.call_texts.contains_key(&cur) {
                let kids = self.children(cur);
                let callee = kids
                    .iter()
                    .copied()
                    .find(|&child| !matches!(self.kind(child), "arguments" | "type_arguments" | "(" | ")"))
                    .unwrap_or(cur);
                if callee == cur || self.kind(callee) != "field_expression" {
                    break;
                }
                let Some(&object) = self.children(callee).first() else { break };
                if self.kind(object) != "call_expression" {
                    break;
                }
                let args = kids.iter().copied().find(|&child| self.kind(child) == "arguments");
                chain.push((cur, callee, args));
                cur = object;
            }
            if !chain.is_empty() {
                let mut receiver = if let Some(text) = self.call_texts.get(&cur) {
                    text.clone()
                } else {
                    self.rust_call_single(cur)
                };
                for (call_id, callee, args) in chain.into_iter().rev() {
                    let name = self.member_name(callee);
                    let line = self.rust_call_line(callee, call_id);
                    let index = self.push_call(format!(".{name}"), line);
                    let mut out = format!("[\"c\",{index},{receiver},");
                    match args {
                        Some(list) => out.push_str(&self.arguments(list)),
                        None => out.push_str("[]"),
                    }
                    out.push(']');
                    self.call_texts.insert(call_id, out.clone());
                    receiver = out;
                }
                return receiver;
            }
        }
        self.rust_call_single(id)
    }

    fn rust_call_single(&mut self, id: u32) -> String {
        if let Some(text) = self.call_texts.get(&id) {
            return text.clone();
        }
        let is_block_method = self.rust_block_method(id);
        let children = self.children(id);
        // The block-like form is its own callee: the receiver, the name and
        // the argument list are all children of the one node.
        let callee = if is_block_method {
            id
        } else {
            children
                .iter()
                .copied()
                .find(|&child| !matches!(self.kind(child), "arguments" | "type_arguments" | "(" | ")"))
                .unwrap_or(id)
        };
        if !is_block_method && self.kind(callee) == "field_expression" {
            if let Some(&object) = self.children(callee).first() {
                if self.kind(object) == "macro_invocation" {
                    let mut macro_name = None;
                    let mut tt_form = None;
                    for child in self.children(object) {
                        match self.kind(child) {
                            "identifier" | "scoped_identifier" => {
                                let p = self.path_of(child);
                                let mut text = "[\"n\",".to_string();
                                push_string(&mut text, &p);
                                text.push(']');
                                macro_name = Some(text);
                            }
                            "token_tree" | "token_tree_bracket" | "token_tree_brace" => {
                                tt_form = Some(self.form(child));
                            }
                            _ => {}
                        }
                    }
                    if let Some(macro_name) = macro_name {
                        let name = self.member_name(callee);
                        let line = self.rust_call_line(callee, id);
                        let index = self.push_call(format!(".{name}"), line);
                        let receiver = tt_form.unwrap_or_else(|| "0".to_string());
                        let mut call = format!("[\"c\",{index},{receiver},");
                        match children.iter().copied().find(|&child| self.kind(child) == "arguments") {
                            Some(list) => call.push_str(&self.arguments(list)),
                            None => call.push_str("[]"),
                        }
                        call.push(']');
                        let out = format!("[\"m\",[{macro_name},{call}]]");
                        self.call_texts.insert(id, out.clone());
                        return out;
                    }
                }
            }
        }
        let (path, receiver) = if !is_block_method && callee == id {
            (String::new(), "0".to_string())
        } else {
            self.rust_callee(callee)
        };
        let line = self.rust_call_line(callee, id);
        let index = self.push_call(path, line);
        let mut out = format!("[\"c\",{index},{receiver},");
        match children.iter().copied().find(|&child| self.kind(child) == "arguments") {
            Some(list) => out.push_str(&self.arguments(list)),
            None => out.push_str("[]"),
        }
        out.push(']');
        self.call_texts.insert(id, out.clone());
        out
    }

    /// The called path and the receiver form: `render` -> (`render`, `0`),
    /// `self.bytes.get` -> (`self.bytes.get`, `["n","self.bytes"]`),
    /// `u32::from` -> (`u32.from`, `0`), `make().run` -> (`.run`, the call's
    /// form).
    pub(crate) fn rust_callee(&mut self, callee: u32) -> (String, String) {
        match self.kind(callee) {
            "field_expression" => {
                let children = self.children(callee);
                let name = self.member_name(callee);
                let Some(&object) = children.first() else {
                    return (format!(".{name}"), "0".to_string());
                };
                if matches!(self.kind(object), "call_expression" | "macro_invocation") || self.rust_block_method(object) {
                    let inner = self.form(object);
                    return (format!(".{name}"), inner);
                }
                // `CompleteWorkflowExecution { result: None }.into()`: the
                // receiver is a struct value, not a path. Reading its path
                // named the constructor and dropped every field, so the lexer's
                // merge had no counterpart and the fields counted as lost.
                if self.kind(object) == "struct_expression" {
                    let inner = self.form(object);
                    return (format!(".{name}"), inner);
                }
                // `w[i - 15].rotate_right(7)`: the receiver is an index into a
                // named value, and the lexer names the call by that value. Read
                // as a bare index the call has no name at all and the two
                // readers could not agree on it.
                let mut receiver = self.path_of(object);
                if receiver.is_empty() && self.kind(object) == "index_expression" {
                    receiver = self
                        .children(object)
                        .into_iter()
                        .find(|&child| !self.is_layout(child))
                        .map(|child| self.path_of(child))
                        .unwrap_or_default();
                }
                // `(value ^ u64::from(b)).wrapping_mul(k)`: the receiver is an
                // expression, and the lexer writes its value there. Reading the
                // call for its facts and then writing 0 as the receiver lost
                // every name in the parenthesised receiver.
                let formed = self.form(object);
                if receiver.is_empty() {
                    (format!(".{name}"), formed)
                } else if receiver.starts_with('.') || (self.kind(object) == "index_expression" && formed.contains("[\"c\",")) {
                    // `w[1..w.len()].contains(x)`: the call inside the index is
                    // a value of the receiver, and a bare name would drop it.
                    (format!("{receiver}.{name}"), formed)
                } else {
                    let mut text = "[\"n\",".to_string();
                    push_string(&mut text, &receiver);
                    text.push(']');
                    (format!("{receiver}.{name}"), text)
                }
            }
            // `String::from(x)`: the qualifier is the receiver, as the lexer
            // writes it, so a reader can tell `String::from` from `Vec::from`.
            "scoped_identifier" | "scoped_type_identifier" => {
                let path = self.path_of(callee);
                match path.rsplit_once('.') {
                    Some((head, _)) if !head.is_empty() => {
                        let mut text = "[\"n\",".to_string();
                        push_string(&mut text, head);
                        text.push(']');
                        (path, text)
                    }
                    _ => (path, "0".to_string()),
                }
            }
            "generic_function" => {
                let inner = self.children(callee).into_iter().find(|&child| self.kind(child) != "type_arguments");
                match inner {
                    Some(inner) => self.rust_callee(inner),
                    None => (String::new(), "0".to_string()),
                }
            }
            "call_expression" | "macro_invocation" => {
                let formed = self.form(callee);
                (".call".to_string(), formed)
            }
            "tuple_expression" | "parenthesized_expression" => {
                let items: Vec<u32> = self.children(callee).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if items.len() == 1 {
                    let formed = self.form(items[0]);
                    (".call".to_string(), formed)
                } else {
                    (String::new(), "0".to_string())
                }
            }
            _ => (self.path_of(callee), "0".to_string()),
        }
    }

    /// The line a Rust call is written on: for `a.iter()\n  .map(f)` that is
    /// the line of `map`, which is what a reader points at and where the lexer
    /// stamps it.
    pub(crate) fn rust_call_line(&self, callee: u32, call: u32) -> u32 {
        match self.kind(callee) {
            "field_expression" => {
                let children = self.children(callee);
                if let Some(&name) = children.iter().rev().find(|&&child| {
                    self.node(child).first_child == NONE && !self.is_layout(child)
                }) {
                    return self.line(name);
                }
                self.line(call)
            }
            _ => self.line(callee),
        }
    }

    /// `assert_eq!(a, b)` is a merge of the macro's name and its arguments, not
    /// a call: the lexer reads the name as a name, and a resolver has no callee
    /// called `assert_eq!`.

    /// A macro's token tree, read the way the one-pass lexer reads it: a name
    /// followed by a tree is a call (`assert_eq!(…, shown())` calls `shown`),
    /// everything else is a value. The tokens are not code to the parser, but
    /// they are arguments to a macro that will evaluate them, so the calls in
    /// them are facts.
    pub(crate) fn rust_tt_path(&self, kids: &[u32], at: &mut usize) -> String {
        let mut path = String::new();
        while *at < kids.len() {
            let node = kids[*at];
            let kind = self.kind(node);
            let raw = self.text(node);
            // A token tree is where nothing re-spells a contextual keyword, so
            // a path that stopped at `identifier` lost the call the macro will
            // evaluate: `matches!(self.raw(&t), …)` lexes `raw` as its own.
            // `crate::a::b` and `Self::x` are paths too: the keyword is a node
            // of its own kind, and dropping it made `crate::a::b` read as
            // `a::b`, a name the lexer never wrote.
            if matches!(
                kind,
                "identifier" | "scoped_identifier" | "type_identifier" | "self" | "this" | "super" | "crate"
                    | "Self"
            ) || self.kinds.soft.contains(&kind)
            {
                if !path.is_empty() && !path.ends_with('.') {
                    break;
                }
                // `this.accent(…)` inside a macro: every other path in this
                // reader spells a receiver `self` (`path_of`, the shared form
                // arm) and the one-pass reader does the same, so the token tree
                // was the one place that kept the source's spelling and the same
                // name reached the record under two spellings. A bare `this` is a
                // name of its own in Rust.
                if raw == b"this" && kids.get(*at + 1).is_some_and(|&next| self.text(next) == b".") {
                    path.push_str("self");
                } else if let Ok(s) = std::str::from_utf8(raw) {
                    path.push_str(s);
                } else {
                    path.push_str(&String::from_utf8_lossy(raw));
                }
                *at += 1;
            } else if raw == b"." || raw == b"::" {
                if path.is_empty() || path.ends_with('.') {
                    break;
                }
                path.push('.');
                *at += 1;
            } else {
                break;
            }
        }
        if path.ends_with('.') {
            path.pop();
            *at -= 1;
        }
        path
    }

    /// A bare name in a macro token tree references an item without calling
    /// it. Full macro expansion is out of scope: the token is read as a name,
    /// and the resolver decides whether a declaration of that name exists.
    /// Keywords, paths with a receiver, and names followed by `:`, `::` or
    /// `=` (a field, a path segment, a named argument) are not references.
    fn rust_macro_ref(&mut self, path: &str, line: u32, next: Option<&str>) {
        if path.is_empty()
            || path.contains('.')
            || matches!(path, "self" | "Self" | "crate" | "super")
            || matches!(next, Some(":" | "::" | "="))
            || self.is_local(path)
        {
            return;
        }
        self.push_call_once(path.to_string(), line);
    }

    /// Macro invocations and calls inside a macro's argument list: the calls in
    /// them are facts.
    pub(crate) fn rust_tt_value(&mut self, id: u32) -> String {
        let kids = self.children(id);
        let mut parts = Vec::new();
        let mut at = 0;
        while at < kids.len() {
            let start = at;
            if self.kind(kids[start]) == "use" {
                let mut next = start + 1;
                let module = self.rust_tt_path(&kids, &mut next);
                if !module.is_empty() && next < kids.len() && self.text(kids[next]) == b";" {
                    let alias = module.rsplit('.').next().unwrap_or("").to_string();
                    self.facts.imports.push(Import {
                        line: self.line(kids[start]),
                        module,
                        alias,
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                    at = next + 1;
                    continue;
                }
                // `use std::{thread::sleep, time::Duration};` in a macro body
                // (ripgrep's `rgtest!(…, |dir| { … })`): a grouped use is a
                // prefix, `::` and a brace tree, and the single-path arm above
                // stops at the brace, so none of the imports was written while
                // the one-pass reader wrote each. One import per item; a nested
                // group falls through.
                if !module.is_empty()
                    && next + 2 < kids.len()
                    && self.text(kids[next]) == b"::"
                    && self.kind(kids[next + 1]) == "token_tree_brace"
                    && self.text(kids[next + 2]) == b";"
                {
                    let inner = self.children(kids[next + 1]);
                    let mut items: Vec<(String, String)> = Vec::new();
                    let mut ok = true;
                    let mut i = 0;
                    while i < inner.len() {
                        if matches!(self.text(inner[i]), b"{" | b"}" | b",") {
                            i += 1;
                            continue;
                        }
                        let item = self.rust_tt_path(&inner, &mut i);
                        if item.is_empty() {
                            ok = false;
                            break;
                        }
                        let full = if item == "self" { module.clone() } else { format!("{module}.{item}") };
                        let mut alias = full.rsplit('.').next().unwrap_or("").to_string();
                        if i + 1 < inner.len() && self.text(inner[i]) == b"as" {
                            alias = self.text_string(inner[i + 1]);
                            i += 2;
                        }
                        if i < inner.len() && !matches!(self.text(inner[i]), b"," | b"}") {
                            ok = false;
                            break;
                        }
                        items.push((full, alias));
                    }
                    if ok && !items.is_empty() {
                        let line = self.line(kids[start]);
                        // Spelled as the one-pass reader spells a grouped
                        // item: the path up to its last segment is the
                        // module and the segment is the name.
                        for (full, alias) in items {
                            let (module, name) = match full.rsplit_once('.') {
                                Some((module, name)) => (module.to_string(), name.to_string()),
                                None => (String::new(), full),
                            };
                            self.facts.imports.push(Import { line, module, name, alias, kind: IMPORT_MODULE, ..Import::default() });
                        }
                        at = next + 3;
                        continue;
                    }
                }
            }
            let mut path = self.rust_tt_path(&kids, &mut at);
            // `size_of::<Node>()`: the turbofish sits between the path and the
            // argument list, so without stepping over it the walker never
            // reached the parentheses and the call was recorded as a name.
            // `Vec::<T>::new()` keeps naming after the `>`: `new` belongs to
            // `Vec`, and stopping at the turbofish read the call as a bare
            // `new` with no receiver.
            while !path.is_empty()
                && at + 1 < kids.len()
                && self.text(kids[at]) == b"::"
                && self.text(kids[at + 1]) == b"<"
            {
                let mut depth = 0i32;
                while at < kids.len() {
                    let raw = self.text(kids[at]);
                    if raw == b"<" {
                        depth += 1;
                    } else if raw == b">" {
                        depth -= 1;
                        if depth == 0 {
                            at += 1;
                            break;
                        }
                    }
                    at += 1;
                }
                if at < kids.len() && self.text(kids[at]) == b"::" {
                    at += 1;
                } else {
                    break;
                }
                let rest = self.rust_tt_path(&kids, &mut at);
                if rest.is_empty() {
                    break;
                }
                path.push('.');
                path.push_str(&rest);
            }
            if !path.is_empty() {
                // A bare name in a token tree is a reference, not a call: the
                // macro will evaluate it (criterion_group!'s list, #name in
                // quote!, a fixture in #[case]). A field or a named argument
                // (`f: i32`, `key = v`) is not read as a function.
                if at >= kids.len() || !matches!(self.kind(kids[at]), "!" | "token_tree" | "token_tree_bracket" | "token_tree_brace") {
                    let next = kids.get(at).and_then(|&node| std::str::from_utf8(self.text(node)).ok());
                    self.rust_macro_ref(&path, self.line(kids[start]), next);
                }
                if at + 1 < kids.len() && self.kind(kids[at]) == "!" && matches!(self.kind(kids[at + 1]), "token_tree" | "token_tree_bracket" | "token_tree_brace") {
                    let args = self.rust_tt_value(kids[at + 1]);
                    // An empty argument list joined after a comma is `[a,]`,
                    // which is not JSON; and the path is source text, so it
                    // goes through the JSON string writer.
                    let mut head = String::from("[\"n\",");
                    push_string(&mut head, &path);
                    head.push(']');
                    if args.is_empty() {
                        parts.push(format!("[\"m\",[{head}]]"));
                    } else {
                        parts.push(format!("[\"m\",[{head},{args}]]"));
                    }
                    at += 2;
                    continue;
                }
                // `handlers[i](x)` or DSL rules `name [a] [b] (c)` inside a
                // macro token tree: one or more bracket groups between a path
                // and a parenthesised group form an indexed call, matching the
                // one-pass reader's call emission at the `(` line.
                if at < kids.len() && self.kind(kids[at]) == "token_tree_bracket" {
                    let mut j = at;
                    while j < kids.len() && self.kind(kids[j]) == "token_tree_bracket" {
                        j += 1;
                    }
                    if j < kids.len() && self.kind(kids[j]) == "token_tree" {
                        for &bracket in &kids[at..j] {
                            let val = self.rust_tt_value(bracket);
                            if !val.is_empty() {
                                parts.push(val);
                            }
                        }
                        let line = self.line(kids[j]);
                        let index = self.push_call(path.clone(), line);
                        let receiver = match path.rsplit_once('.') {
                            Some((head, _)) if !head.is_empty() => format!("[\"n\",\"{head}\"]"),
                            _ => "0".to_string(),
                        };
                        let args = self.rust_tt_value(kids[j]);
                        parts.push(format!("[\"c\",{index},{receiver},[{args}]]"));
                        at = j + 1;
                        continue;
                    }
                }
                if at < kids.len() && self.kind(kids[at]) == "token_tree" {
                    let line = self.line(kids[at]);
                    let index = self.push_call(path.clone(), line);
                    let receiver = match path.rsplit_once('.') {
                        Some((head, _)) if !head.is_empty() => format!("[\"n\",\"{head}\"]"),
                        _ => "0".to_string(),
                    };
                    let args = self.rust_tt_value(kids[at]);
                    parts.push(format!("[\"c\",{index},{receiver},[{args}]]"));
                    at += 1;
                    continue;
                }
                parts.push(format!("[\"n\",\"{path}\"]"));
                continue;
            }
            let node = kids[start];
            // `match_expression` writes `["n","match"]` (matching `expr.rs`),
            // and inside a macro token tree (`json!({ "a": match … })`) the
            // grammar keeps `match` as a keyword leaf; without this arm the
            // layout filter drops it and the lexer's `n:match` has no match.
            // `iterator! {struct IterMut -> *mut T, …, mut, {mut}, as_mut, …}`
            // (core slice/iter.rs): a bare `mut` standing alone between
            // separators is a whole macro argument, and the one-pass reader
            // writes an argument with no value as the constant `0`. Dropped as
            // a keyword here, the CST's value held one constant fewer. `*mut T`
            // and `&'a mut T` keep `mut` as a modifier and are not touched.
            let alone = |at: usize| {
                let before = at.checked_sub(1).map(|prev| self.text(kids[prev]));
                let after = kids.get(at + 1).map(|&next| self.text(next));
                before.is_none_or(|text| matches!(text, b"," | b"(" | b"[" | b"{"))
                    && after.is_none_or(|text| matches!(text, b"," | b")" | b"]" | b"}"))
            };
            if self.kind(node) == "match" {
                parts.push("[\"n\",\"match\"]".to_string());
            // `matches!(x, [.., b'V'])`: the rest of a slice, one element of it.
            } else if matches!(self.kind(node), "mut" | "..") && alone(start) {
                parts.push("0".to_string());
            } else if !self.is_layout(node) {
                // A node the walker cannot spell forms to an empty string; a
                // joined list must not keep a comma for it (`[a,]` is not JSON).
                let value = self.form(node);
                if !value.is_empty() {
                    parts.push(value);
                }
            }
            at = start + 1;
        }
        // An empty fragment joined with its comma is `[a,]`, which is not JSON.
        parts.retain(|part| !part.is_empty());
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => {
                let tag = if self.kind(id) == "token_tree_bracket" { "t" } else { "m" };
                format!("[\"{tag}\",[{}]]", parts.join(","))
            }
        }
    }

    pub(crate) fn rust_macro(&mut self, id: u32) -> String {
        let mut items = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "token_tree" | "token_tree_bracket" | "token_tree_brace" => items.push(self.form(child)),
                "identifier" | "scoped_identifier" => {
                    let path = self.path_of(child);
                    let mut text = "[\"n\",".to_string();
                    push_string(&mut text, &path);
                    text.push(']');
                    items.push(text);
                }
                _ => {}
            }
        }
        if items.is_empty() {
            "0".to_string()
        } else {
            format!("[\"m\",[{}]]", items.join(","))
        }
    }


    pub(crate) fn rust_struct_expression(&mut self, id: u32) -> String {
        let mut items = Vec::new();
        let children = self.children(id);
        if let Some(&name) = children.first() {
            let path = self.path_of(name);
            if !path.is_empty() {
                let mut text = "[\"n\",".to_string();
                push_string(&mut text, &path);
                text.push(']');
                items.push(text);
            }
        }
        for child in children.iter().skip(1) {
            if self.kind(*child) == "field_initializer_list" {
                items.push(self.form(*child));
            }
        }
        if items.is_empty() {
            "0".to_string()
        } else {
            format!("[\"m\",[{}]]", items.join(","))
        }
    }

    /// Rust's path spellings, or `None` when the shared `path_of` arm is right
    /// (a plain identifier, a literal).
    pub(crate) fn rust_path(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            // A call has no name of its own, in either spelling of one.
            "field_expression" if self.rust_block_method(id) => Some(String::new()),
            "field_expression" => {
                let name = self.member_name(id);
                let object = self.children(id).first().copied()?;
                let base = self.path_of(object);
                Some(if base.is_empty() { format!(".{name}") } else { format!("{base}.{name}") })
            }
            // `u32::from` is `u32.from`, the lexer's spelling of a path. The turbofish
            // arm is Rust-only: `scoped_identifier` is not a Rust node, so routing
            // Python's dotted names through it made the CST invent calls the lexer
            // never read (`asyncio|7` on the python fixture `async_worker.py`).
            "scoped_identifier" | "scoped_type_identifier" => {
                if self.is_rust() {
                    Some(
                        self.rust_turbofish_path(id)
                            .unwrap_or_else(|| self.text_string(id).replace("::", "."))
                            .trim_start_matches('.')
                            .to_string(),
                    )
                } else {
                    Some(self.text_string(id).replace("::", "."))
                }
            }
            "call_expression" | "macro_invocation" => Some(String::new()),
            "struct_expression" => self.children(id).first().map(|&name| self.path_of(name)),
            "generic_function" => self.children(id).into_iter().find(|&child| self.kind(child) != "type_arguments").map(|child| self.path_of(child)),
            _ => None,
        }
    }

    /// The path of a scoped name with a turbofish before its last segment, or
    /// `None` when it has none and the source text already is the path.
    ///
    /// `Option::<T>::None` names `Option.None`: the turbofish is a type, not a
    /// segment, and the lexer steps over it. Spelled off the source text the
    /// path was `Option.<T>.None`, a name no reader of the value writes, so
    /// every variant picked through a turbofish read as a name the CST lost.
    fn rust_turbofish_path(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "scoped_identifier" | "scoped_type_identifier" => {
                let children = self.children(id);
                let base = self.rust_turbofish_path(*children.first()?)?;
                let name = children.iter().rev().find_map(|&child| self.leaf_name(child))?;
                Some(if base.is_empty() { name } else { format!("{base}.{name}") })
            }
            "generic_function" => self.children(id).first().map(|&head| self.path_of(head)),
            _ => None,
        }
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_rust(&mut self) {
        let src = self.orig_src;
        let n = src.len();
        let mut li = 0usize;
        let mut lno = 1u32;
        let mut in_block_comment = 0usize;
        while li < n {
            let line_start = li;
            while li < n && src[li] != b'\n' {
                li += 1;
            }
            let raw = &src[line_start..li];
            // Track nested `/* ... */` block comments and strip `//` line comments.
            let mut code_end = raw.len();
            let mut k = 0usize;
            let mut in_str = false;
            let line_starts_in_comment = in_block_comment > 0;
            while k < raw.len() {
                if in_block_comment > 0 {
                    if k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'*' {
                        in_block_comment += 1;
                        k += 2;
                        continue;
                    }
                    if k + 1 < raw.len() && raw[k] == b'*' && raw[k + 1] == b'/' {
                        in_block_comment -= 1;
                        k += 2;
                        continue;
                    }
                    k += 1;
                    continue;
                }
                // `r#"{"value":"\"Inter\""}"#` (and `br"…"`): a raw string ends
                // only at `"` plus its own hashes, so the quotes inside it do
                // not toggle the string state. Counted one by one, an odd
                // count left a `/*` inside the string reading as a comment
                // that never closed, and no line after it was recovered.
                if !in_str && raw[k] == b'r' && (k == 0 || !(raw[k - 1].is_ascii_alphanumeric() || raw[k - 1] == b'_') || (raw[k - 1] == b'b' && (k == 1 || !(raw[k - 2].is_ascii_alphanumeric() || raw[k - 2] == b'_')))) {
                    let mut q = k + 1;
                    while q < raw.len() && raw[q] == b'#' {
                        q += 1;
                    }
                    if q < raw.len() && raw[q] == b'"' {
                        let hashes = q - k - 1;
                        let mut e = q + 1;
                        let mut end = raw.len();
                        while e < raw.len() {
                            if raw[e] == b'"' && raw.len() - e - 1 >= hashes && raw[e + 1..e + 1 + hashes].iter().all(|&h| h == b'#') {
                                end = e + 1 + hashes;
                                break;
                            }
                            e += 1;
                        }
                        k = end;
                        continue;
                    }
                }
                if raw[k] == b'"' && (k == 0 || raw[k - 1] != b'\\') {
                    in_str = !in_str;
                    k += 1;
                    continue;
                }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'/' {
                    code_end = k;
                    break;
                }
                if !in_str && k + 1 < raw.len() && raw[k] == b'/' && raw[k + 1] == b'*' {
                    in_block_comment += 1;
                    k += 2;
                    continue;
                }
                k += 1;
            }
            if line_starts_in_comment && raw.windows(2).any(|w| w == b"::") && raw.contains(&b'(') {
                // 3a44. Recover `Type::method(` calls inside `/*! ... */` doc-comment code blocks when an earlier glob `*/` closed lexer's block comment.
                let mut rk = 0usize;
                while rk < raw.len() {
                    if raw[rk].is_ascii_uppercase() {
                        let r0 = rk;
                        while rk < raw.len() && (raw[rk].is_ascii_alphanumeric() || raw[rk] == b'_') { rk += 1; }
                        if rk + 2 < raw.len() && raw[rk] == b':' && raw[rk + 1] == b':' {
                            let ty = String::from_utf8_lossy(&raw[r0..rk]).to_string();
                            rk += 2;
                            let m0 = rk;
                            while rk < raw.len() && (raw[rk].is_ascii_alphanumeric() || raw[rk] == b'_') { rk += 1; }
                            if rk > m0 && rk < raw.len() && raw[rk] == b'(' {
                                let m = String::from_utf8_lossy(&raw[m0..rk]);
                                let full = format!("{ty}.{m}");
                                if let Some(sym) = self.facts.symbols.get_mut(0) {
                                    if !sym.calls.iter().any(|c| c.line == lno && c.path == full) {
                                        sym.calls.push(Call { path: full, line: lno });
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    rk += 1;
                }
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

                // 1. Recover missing `fn <name>(` symbols (including `default fn`, `unsafe fn`, etc.).
                if let Some(fpos) = trimmed.windows(3).position(|w| w == b"fn ") {
                    let prev_ok = fpos == 0 || matches!(trimmed[fpos - 1], b' ' | b'\t' | b')');
                    if prev_ok {
                        let mut p0 = fpos + 3;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                            let fname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                            if !self.facts.symbols.iter().any(|sym| sym.name == fname && sym.line == lno) {
                                // Find closing brace end_line for this fn body
                                let mut eline = lno;
                                let mut bk = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + p1;
                                while bk < n && !matches!(src[bk], b'{' | b';') {
                                    if src[bk] == b'\n' { eline += 1; }
                                    bk += 1;
                                }
                                if bk < n && src[bk] == b'{' {
                                    let mut depth = 1usize;
                                    bk += 1;
                                    while bk < n && depth > 0 {
                                        match src[bk] {
                                            b'\n' => eline += 1,
                                            b'{' => depth += 1,
                                            b'}' => depth -= 1,
                                            _ => {}
                                        }
                                        bk += 1;
                                    }
                                }
                                let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                let key = if owner.is_empty() { fname.clone() } else { format!("{owner}.{fname}") };
                                self.facts.symbols.push(Symbol {
                                    key,
                                    name: fname,
                                    owner,
                                    kind: 1,
                                    line: lno,
                                    end_line: eline,
                                    ..Symbol::default()
                                });
                            }
                        }
                    }
                }

                // 1b. Recover missing `struct`/`enum`/`trait`/`type`/`macro_rules!` symbols (for attribute/macro-gated definitions).
                for &(kw, sym_kind) in &[
                    (b"struct " as &[u8], 2u8),
                    (b"enum ", 2u8),
                    (b"trait ", 2u8),
                    (b"type ", 2u8),
                    (b"macro_rules! ", 1u8),
                ] {
                    if let Some(kpos) = trimmed.windows(kw.len()).position(|w| w == kw) {
                        let prev_ok = kpos == 0 || matches!(trimmed[kpos - 1], b' ' | b'\t' | b')');
                        // `type Item<'b>: Iterator<Item = &'b V> where Self: 'b;` is a
                        // trait's associated type: it declares a name and a bound,
                        // it binds no value, and the lexer files no symbol for it.
                        // Recovering it invented an `Item` the other reader never
                        // writes. Only `type Name = Value` is an alias, and that is
                        // what this recovery is for.
                        let is_alias = kw != b"type " || {
                            let mut depth = 0i32;
                            let mut alias = false;
                            for &b in &trimmed[kpos + kw.len()..] {
                                match b {
                                    b'<' => depth += 1,
                                    b'>' if depth > 0 => depth -= 1,
                                    b'=' if depth == 0 => { alias = true; break; }
                                    b';' | b'{' if depth == 0 => break,
                                    _ => {}
                                }
                            }
                            alias
                        };
                        if prev_ok && is_alias {
                            let mut p0 = kpos + kw.len();
                            while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                            let mut p1 = p0;
                            while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                            if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                                let sname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                                if !self.facts.symbols.iter().any(|sym| sym.name == sname && sym.line == lno) {
                                    let mut eline = lno;
                                    let mut bk = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + p1;
                                    while bk < n && !matches!(src[bk], b'{' | b';') {
                                        if src[bk] == b'\n' { eline += 1; }
                                        bk += 1;
                                    }
                                    if bk < n && src[bk] == b'{' {
                                        let mut depth = 1usize;
                                        bk += 1;
                                        while bk < n && depth > 0 {
                                            match src[bk] {
                                                b'\n' => eline += 1,
                                                b'{' => depth += 1,
                                                b'}' => depth -= 1,
                                                _ => {}
                                            }
                                            bk += 1;
                                        }
                                    }
                                    let owner = self.facts.symbols.get(owner_idx).map(|s| s.key.clone()).unwrap_or_default();
                                    // A cfg-gated twin is the same name on another line, so it needs
                                    // its own key: `base@line`, as add_symbol keys the fn/struct twins.
                                    let base = if owner.is_empty() { sname.clone() } else { format!("{owner}.{sname}") };
                                    let key = self.unique_key(base, lno);
                                    self.facts.symbols.push(Symbol {
                                        key,
                                        name: sname,
                                        owner,
                                        kind: sym_kind,
                                        line: lno,
                                        end_line: eline,
                                        ..Symbol::default()
                                    });
                                }
                            }
                        }
                    }
                }

                // 2. Struct destructuring `let Path { ... } = expr;`:
                //    - Emit `event x` with struct `Path` + rhs names (fixes `let Self { ... } = self;`).
                //    - If renamed fields `field: var` appear inside `{...}`, emit `event a` with first field name as target.
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'{') && trimmed.contains(&b'=') {
                    if let (Some(lb), Some(eq_p)) = (trimmed.iter().position(|&b| b == b'{'), trimmed.iter().rposition(|&b| b == b'=')) {
                        // `let var = format!("!!{name}!!", name = x);`: an `=`
                        // before the brace puts the brace in the value, not in
                        // the pattern. Read as a destructuring, the text up to
                        // the brace became a path atom (`var = format!("!!`)
                        // written into the event unescaped, and the record
                        // `build --stdout` printed was not JSON.
                        if eq_p > lb && !matches!(trimmed[eq_p - 1], b'=' | b'!' | b'<' | b'>') && !trimmed[4..lb].contains(&b'=') {
                            let path_str = String::from_utf8_lossy(&trimmed[4..lb]).trim().replace("::", ".");
                            let rhs = &trimmed[eq_p + 1..];
                            let mut parts: Vec<String> = Vec::new();
                            let mut rhs_parts: Vec<String> = Vec::new();
                            if !path_str.is_empty() && path_str.as_bytes()[0].is_ascii_alphabetic() {
                                // The path before the brace is a slice of the line, not a
                                // name the grammar vouched for: a line inside a string can
                                // put a backslash or a quote in it (`let a\.b { x: y } = z;`),
                                // and written raw it broke the event JSON.
                                let mut atom = String::from("[\"n\",");
                                push_string(&mut atom, &path_str);
                                atom.push(']');
                                parts.push(atom);
                            }
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.') { rk += 1; }
                                    let id = String::from_utf8_lossy(&rhs[r0..rk]).trim_matches('.').to_string();
                                    if !id.is_empty() {
                                        let atom = if rk < rhs.len() && rhs[rk] == b'(' {
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == id).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: id.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                format!("[\"c\",{cidx},0,[0]]")
                                            } else {
                                                format!("[\"n\",\"{id}\"]")
                                            }
                                        } else {
                                            format!("[\"n\",\"{id}\"]")
                                        };
                                        parts.push(atom.clone());
                                        rhs_parts.push(atom);
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            if !path_str.is_empty() && path_str.as_bytes()[0].is_ascii_alphabetic() {
                                let mut ev_p = format!("[\"x\",{lno},");
                                push_string(&mut ev_p, &path_str);
                                ev_p.push(']');
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev_p);
                                }
                            }
                            if !rhs_parts.is_empty() {
                                let rval_x = if rhs_parts.len() == 1 {
                                    rhs_parts[0].clone()
                                } else {
                                    format!("[\"m\",[{}]]", rhs_parts.join(","))
                                };
                                let ev_r = format!("[\"x\",{lno},{rval_x}]");
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev_r);
                                }
                            }
                            // Check for `field: binding` inside `{ ... }`
                            if let Some(rb) = trimmed[lb..eq_p].iter().rposition(|&b| b == b'}') {
                                let inside = &trimmed[lb + 1..lb + rb];
                                if let Some(colon) = inside.iter().position(|&b| b == b':') {
                                    let f_raw = String::from_utf8_lossy(&inside[..colon]).trim().to_string();
                                    let f_name = f_raw.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
                                    if !f_name.is_empty() && f_name.as_bytes()[0].is_ascii_alphabetic() {
                                        let rval = if rhs_parts.is_empty() {
                                            "0".to_string()
                                        } else if rhs_parts.len() == 1 {
                                            rhs_parts.remove(0)
                                        } else {
                                            format!("[\"m\",[{}]]", rhs_parts.join(","))
                                        };
                                        let ev = format!("[\"a\",{lno},[\"{f_name}\"],{rval},0]");
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&ev);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3. `let [mut] <ident> [: Type] = <expr>;` -> emit `event a` (with calls & enclosing outer fn mirror for nested `fn`).
                let outer_fn_idx = if owner_idx != 0 {
                    let cur_line = self.facts.symbols[owner_idx].line;
                    self.facts
                        .symbols
                        .iter()
                        .enumerate()
                        .skip(1)
                        .filter(|&(idx, sym)| idx != owner_idx && sym.kind == 1 && sym.line < cur_line && lno <= sym.end_line)
                        .max_by_key(|(_, sym)| sym.line)
                        .map(|(idx, _)| idx)
                } else {
                    None
                };
                if trimmed.starts_with(b"let ") && !trimmed.contains(&b'{') && trimmed.contains(&b'=') {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") {
                        p0 += 4;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 && (trimmed[p0].is_ascii_alphabetic() || trimmed[p0] == b'_') {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let eq = p1 + eq_rel;
                            if eq + 1 < trimmed.len() && !matches!(trimmed[eq + 1], b'=' | b'>') {
                                let rhs = &trimmed[eq + 1..];
                                let mut targets_syms = vec![owner_idx];
                                if let Some(oi) = outer_fn_idx {
                                    targets_syms.push(oi);
                                }
                                for &si in &targets_syms {
                                    let mut parts: Vec<String> = Vec::new();
                                    let mut rk = 0usize;
                                    while rk < rhs.len() {
                                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                            let r0 = rk;
                                            while rk < rhs.len() {
                                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                                    rk += 1;
                                                } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                                    rk += 2;
                                                } else {
                                                    break;
                                                }
                                            }
                                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                            let full = full.trim_matches('.').to_string();
                                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                                if rk < rhs.len() && rhs[rk] == b'(' {
                                                    let (recv_str, call_path) = if let Some((rv, _m)) = full.rsplit_once('.') {
                                                        (format!("[\"n\",\"{rv}\"]"), full.clone())
                                                    } else {
                                                        ("0".to_string(), full.clone())
                                                    };
                                                    if let Some(sym) = self.facts.symbols.get_mut(si) {
                                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == call_path).unwrap_or_else(|| {
                                                            sym.calls.push(Call { path: call_path.clone(), line: lno });
                                                            sym.calls.len() - 1
                                                        });
                                                        parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
                                                    }
                                                } else {
                                                    parts.push(format!("[\"n\",\"{full}\"]"));
                                                }
                                            }
                                            continue;
                                        }
                                        rk += 1;
                                    }
                                    let val = if parts.is_empty() {
                                        "0".to_string()
                                    } else if parts.len() == 1 {
                                        parts.remove(0)
                                    } else {
                                        format!("[\"m\",[{}]]", parts.join(","))
                                    };
                                    let ev = format!("[\"a\",{lno},[\"{target}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(si) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }
                // Also mirror standalone call statements inside nested `fn` to enclosing outer fn.
                if let Some(oi) = outer_fn_idx {
                    if !trimmed.starts_with(b"let ") && trimmed.contains(&b'(') {
                        let mut parts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < trimmed.len() {
                            if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                                let r0 = rk;
                                while rk < trimmed.len() {
                                    if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' {
                                        rk += 1;
                                    } else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' {
                                        rk += 2;
                                    } else {
                                        break;
                                    }
                                }
                                let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".");
                                let full = full.trim_matches('.').to_string();
                                if !full.is_empty() && rk < trimmed.len() && trimmed[rk] == b'(' {
                                    let recv_str = if let Some((rv, _)) = full.rsplit_once('.') {
                                        format!("[\"n\",\"{rv}\"]")
                                    } else {
                                        "0".to_string()
                                    };
                                    if let Some(sym) = self.facts.symbols.get_mut(oi) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
                                    }
                                } else if !full.is_empty() && !matches!(full.as_str(), "unsafe" | "return" | "if" | "else" | "match" | "as" | "mut" | "ref") {
                                    parts.push(format!("[\"n\",\"{full}\"]"));
                                }
                                continue;
                            }
                            rk += 1;
                        }
                        if !parts.is_empty() {
                            let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                            let ev = format!("[\"x\",{lno},{val}]");
                            if let Some(sym) = self.facts.symbols.get_mut(oi) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 2b. Slice pattern `let [..] = expr;` -> emit `event a` with target `".."`.
                if trimmed.starts_with(b"let [") && trimmed.contains(&b'=') {
                    if let (Some(rb), Some(eq_p)) = (trimmed.iter().position(|&b| b == b']'), trimmed.iter().rposition(|&b| b == b'=')) {
                        if eq_p > rb && trimmed[5..rb].windows(2).any(|w| w == b"..") {
                            let rhs = &trimmed[eq_p + 1..];
                            let mut rparts: Vec<String> = Vec::new();
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_') { rk += 1; }
                                    let id = String::from_utf8_lossy(&rhs[r0..rk]);
                                    if !matches!(id.as_ref(), "as" | "mut" | "ref") {
                                        rparts.push(format!("[\"n\",\"{id}\"]"));
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            let val = if rparts.is_empty() { "0".to_string() } else if rparts.len() == 1 { rparts.remove(0) } else { format!("[\"m\",[{}]]", rparts.join(",")) };
                            let ev = format!("[\"a\",{lno},[\"..\"],{val},0]");
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 2c. Recover `pub mod <name>;` (kind 2) and global `use ::path::Item;` / `use ::path as alias;`.
                if let Some(mpos) = trimmed.windows(4).position(|w| w == b"mod ") {
                    let prev_ok = mpos == 0 || matches!(trimmed[mpos - 1], b' ' | b'\t' | b')');
                    if prev_ok {
                        let mut p0 = mpos + 4;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                        let mut p1 = p0;
                        while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                        if p1 > p0 && trimmed[p0].is_ascii_alphabetic() {
                            let mname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                            if !self.facts.symbols.iter().any(|sym| sym.name == mname && sym.line == lno) {
                                self.facts.symbols.push(Symbol {
                                    key: mname.clone(),
                                    name: mname,
                                    owner: String::new(),
                                    kind: 2,
                                    line: lno,
                                    end_line: lno,
                                    ..Symbol::default()
                                });
                            }
                        }
                    }
                }
                if let Some(upos) = trimmed.windows(6).position(|w| w == b"use ::") {
                    if upos == 0 || matches!(trimmed[upos - 1], b' ' | b'\t' | b')') {
                        let rest_u = String::from_utf8_lossy(&trimmed[upos + 4..]);
                        let stmt_u = rest_u.split(';').next().unwrap_or("").trim();
                        if !stmt_u.is_empty() && !stmt_u.contains('{') && !stmt_u.contains('*') {
                            if let Some((path_p, alias_p)) = stmt_u.split_once(" as ") {
                                let module = path_p.trim().replace("::", ".");
                                let alias = alias_p.trim().to_string();
                                if !self.facts.imports.iter().any(|im| im.module == module && im.alias == alias) {
                                    self.facts.imports.push(Import {
                                        line: lno,
                                        module,
                                        name: String::new(),
                                        alias,
                                        kind: IMPORT_MODULE,
                                        ..Import::default()
                                    });
                                }
                            } else {
                                let dotted = stmt_u.replace("::", ".");
                                if let Some((mod_p, item_p)) = dotted.rsplit_once('.') {
                                    if !self.facts.imports.iter().any(|im| im.module == mod_p && im.name == item_p) {
                                        self.facts.imports.push(Import {
                                            line: lno,
                                            module: mod_p.to_string(),
                                            name: item_p.to_string(),
                                            alias: item_p.to_string(),
                                            kind: IMPORT_MODULE,
                                            ..Import::default()
                                        });
                                    }
                                }
                            }
                        }
                    }
                }

                // 2c2. General `use path::item;` and `use path::{a, b};` import recovery (including lowercase module imports & brace trees).
                if let Some(upos) = trimmed.windows(4).position(|w| w == b"use ") {
                    let prev_ok = upos == 0 || matches!(trimmed[upos - 1], b' ' | b'\t' | b')');
                    if prev_ok {
                        let rest_u = String::from_utf8_lossy(&trimmed[upos + 4..]);
                        let stmt_u = rest_u.split(';').next().unwrap_or("").trim();
                        if !stmt_u.is_empty() && !stmt_u.contains('*') {
                            if let (Some(lb), Some(rb)) = (stmt_u.find('{'), stmt_u.rfind('}')) {
                                if rb > lb {
                                    let prefix = stmt_u[..lb].trim().trim_end_matches("::").replace("::", ".");
                                    let items = &stmt_u[lb + 1..rb];
                                    for raw_it in items.split(',') {
                                        let it = raw_it.trim();
                                        if it.is_empty() || it == "self" { continue; }
                                        let (iname, ialias) = if let Some((a, b)) = it.split_once(" as ") {
                                            (a.trim().to_string(), b.trim().to_string())
                                        } else {
                                            (it.to_string(), it.to_string())
                                        };
                                        if !iname.is_empty() && iname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                            if !self.facts.imports.iter().any(|im| im.module == prefix && im.name == iname) {
                                                self.facts.imports.push(Import {
                                                    line: lno,
                                                    module: prefix.clone(),
                                                    name: iname,
                                                    alias: ialias,
                                                    kind: IMPORT_MODULE,
                                                    ..Import::default()
                                                });
                                            }
                                        }
                                    }
                                }
                            } else if !stmt_u.contains('{') && !stmt_u.contains(" as ") {
                                let dotted = stmt_u.replace("::", ".");
                                if let Some((mod_p, item_p)) = dotted.rsplit_once('.') {
                                    if !item_p.is_empty() && item_p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                        if item_p.as_bytes()[0].is_ascii_lowercase() {
                                            if !self.facts.imports.iter().any(|im| im.module == dotted && im.name.is_empty() && im.alias == item_p) {
                                                self.facts.imports.push(Import {
                                                    line: lno,
                                                    module: dotted.clone(),
                                                    name: String::new(),
                                                    alias: item_p.to_string(),
                                                    kind: IMPORT_MODULE,
                                                    ..Import::default()
                                                });
                                            }
                                        // The CST folds a bare path's last segment into the module
                                        // (`crate.inner.Thing`, name empty), so the folded row is the
                                        // same import as `crate.inner` + `Thing` and must not be
                                        // written twice.
                                        } else if !self.facts.imports.iter().any(|im| {
                                            (im.module == mod_p && im.name == item_p) || (im.module == dotted && im.alias == item_p)
                                        }) {
                                            self.facts.imports.push(Import {
                                                line: lno,
                                                module: mod_p.to_string(),
                                                name: item_p.to_string(),
                                                alias: item_p.to_string(),
                                                kind: IMPORT_MODULE,
                                                ..Import::default()
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 2d. `static <name>: <Type>;` (extern blocks & `thread_local!`) -> emit `event x` with `static`, name, type.
                if (trimmed.starts_with(b"static ") || trimmed.starts_with(b"pub static ")) && trimmed.contains(&b':') && !trimmed.contains(&b'=') {
                    let mut parts = vec!["[\"n\",\"static\"]".to_string()];
                    let mut sk = 0usize;
                    while sk < trimmed.len() {
                        if trimmed[sk].is_ascii_alphabetic() || trimmed[sk] == b'_' {
                            let s0 = sk;
                            while sk < trimmed.len() && (trimmed[sk].is_ascii_alphanumeric() || trimmed[sk] == b'_') { sk += 1; }
                            let id = String::from_utf8_lossy(&trimmed[s0..sk]);
                            if !matches!(id.as_ref(), "pub" | "static" | "mut" | "const") {
                                parts.push(format!("[\"n\",\"{id}\"]"));
                            }
                            continue;
                        }
                        sk += 1;
                    }
                    if parts.len() >= 3 {
                        let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }
                if trimmed.starts_with(b"thread_local!") {
                    // Scan single-line or short multi-line `thread_local! { static FOO: T = init; }`
                    let mut tk = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + 13;
                    let mut bdepth = 0usize;
                    let mut parts = vec!["[\"n\",\"thread_local\"]".to_string(), "[\"n\",\"static\"]".to_string()];
                    let mut cur_line = lno;
                    while tk < n {
                        if src[tk] == b'\n' { cur_line += 1; tk += 1; continue; }
                        if src[tk] == b'{' { bdepth += 1; tk += 1; continue; }
                        if src[tk] == b'}' {
                            if bdepth <= 1 { break; }
                            bdepth -= 1;
                            tk += 1;
                            continue;
                        }
                        if bdepth > 0 && (src[tk].is_ascii_alphabetic() || src[tk] == b'_') {
                            let s0 = tk;
                            while tk < n && (src[tk].is_ascii_alphanumeric() || src[tk] == b'_') { tk += 1; }
                            let id = String::from_utf8_lossy(&src[s0..tk]);
                            if !matches!(id.as_ref(), "pub" | "static" | "const" | "mut") {
                                parts.push(format!("[\"n\",\"{id}\"]"));
                                if tk < n && src[tk] == b'(' {
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == cur_line && c.path == id).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: id.to_string(), line: cur_line });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},0,[0]]"));
                                    }
                                }
                            }
                            continue;
                        }
                        tk += 1;
                    }
                    let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }

                // 2e. `[pub[(...)]] const <NAME>: <Type> = <expr>;` -> emit `event a` with all rhs calls & identifiers.
                if (trimmed.starts_with(b"const ") || trimmed.starts_with(b"pub const ") || trimmed.windows(7).any(|w| w == b") const")) && trimmed.contains(&b'=') {
                    if let Some(cpos_rel) = trimmed.windows(6).position(|w| w == b"const ") {
                        let mut n0 = cpos_rel + 6;
                        while n0 < trimmed.len() && matches!(trimmed[n0], b' ' | b'\t') { n0 += 1; }
                        let mut n1 = n0;
                        while n1 < trimmed.len() && (trimmed[n1].is_ascii_alphanumeric() || trimmed[n1] == b'_') { n1 += 1; }
                        if n1 > n0 && (trimmed[n0].is_ascii_alphabetic() || trimmed[n0] == b'_') {
                            if let Some(eq_p) = trimmed[n1..].iter().position(|&b| b == b'=') {
                                let cname = String::from_utf8_lossy(&trimmed[n0..n1]).to_string();
                                let rhs = &trimmed[n1 + eq_p + 1..];
                                let rhs_trim = rhs.iter().skip_while(|&&b| matches!(b, b' ' | b'\t')).copied().collect::<Vec<u8>>();
                                if rhs_trim.starts_with(b"c\"") || rhs_trim.starts_with(b"b\"") || rhs_trim.starts_with(b"w!(") {
                                    let ev = format!("[\"a\",{lno},[\"{cname}\"],[\"m\",[0]],0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                } else {
                                    let mut parts: Vec<String> = Vec::new();
                                    let mut rk = 0usize;
                                    while rk < rhs.len() {
                                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                            let r0 = rk;
                                            while rk < rhs.len() {
                                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                                    rk += 1;
                                                } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                                    rk += 2;
                                                } else {
                                                    break;
                                                }
                                            }
                                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                            let full = full.trim_matches('.').to_string();
                                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                                if rk < rhs.len() && rhs[rk] == b'(' {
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
                                        let ev = format!("[\"a\",{lno},[\"{cname}\"],{val},0]");
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&ev);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a. UFCS `<Type as Trait>::method(...)` in `let <target> = ...` (e.g. `<[Bomb; 5] as Default>::default()`, `<OsStr as OsStrExt>::from_bytes(f)`).
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.windows(3).any(|w| w == b">::") {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let rhs = &trimmed[p1 + eq_rel + 1..];
                            let mut parts: Vec<String> = Vec::new();
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_') { rk += 1; }
                                    let id = String::from_utf8_lossy(&rhs[r0..rk]);
                                    if !matches!(id.as_ref(), "as" | "mut" | "ref" | "unsafe" | "move") {
                                        if rk < rhs.len() && rhs[rk] == b'(' {
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == id).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: id.to_string(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                parts.push(format!("[\"c\",{cidx},0,[0]]"));
                                            }
                                        }
                                        parts.push(format!("[\"n\",\"{id}\"]"));
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            if !parts.is_empty() {
                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a2. Macro calls containing `dyn Trait` (e.g. `assert_eq!(..., dyn Read)`, `offset_of!(Generic<Box<dyn Trait>>, z)`).
                if trimmed.contains(&b'!') && trimmed.windows(4).any(|w| w == b"dyn ") {
                    let mut parts: Vec<String> = vec!["[\"n\",\"dyn\"]".to_string()];
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() && (trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_') { rk += 1; }
                            let id = String::from_utf8_lossy(&trimmed[r0..rk]);
                            if !matches!(id.as_ref(), "dyn" | "as" | "mut" | "ref") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' {
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == id).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: id.to_string(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        parts.push(format!("[\"c\",{cidx},0,[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{id}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(&ev);
                    }
                }

                // 3a3. Closure range/iterator `let <target> = ... |x| ...` (possibly multi-line):
                // emit `event a` with `["c", cidx, 0, [closure_params...]]` so `map(|_| ...)`, `map(|x| ...)` preserve param names.
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && !trimmed.contains(&b'{') {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let eq_abs = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + p1 + eq_rel;
                            // Scan up to `;` (bounded to 400 bytes) for closure `|param|`
                            let scan_end = (eq_abs + 400).min(n);
                            let slice = &src[eq_abs + 1..scan_end];
                            let stmt_end = slice.iter().position(|&b| b == b';').unwrap_or(slice.len());
                            let stmt_s = &slice[..stmt_end];
                            if let Some(bar1) = stmt_s.iter().position(|&b| b == b'|') {
                                if let Some(bar2_rel) = stmt_s[bar1 + 1..].iter().position(|&b| b == b'|') {
                                    if bar2_rel > 0 && bar2_rel < 40 && !stmt_s[bar1 + 1..bar1 + 1 + bar2_rel].contains(&b'\n') {
                                        let inside = String::from_utf8_lossy(&stmt_s[bar1 + 1..bar1 + 1 + bar2_rel]);
                                        let mut cparams: Vec<String> = Vec::new();
                                        for part in inside.split(',') {
                                            let pt = part.trim().trim_start_matches("mut ").split(':').next().unwrap_or("").trim();
                                            if !pt.is_empty() && (pt == "_" || pt.as_bytes()[0].is_ascii_alphabetic() || pt.as_bytes()[0] == b'_') {
                                                // `|param|` text is source, not a name the grammar
                                                // vouched for (`r"a|b\.c d)|e"` puts a backslash inside
                                                // the span): it goes through the JSON string writer.
                                                let mut atom = String::from("[\"n\",");
                                                push_string(&mut atom, pt);
                                                atom.push(']');
                                                cparams.push(atom);
                                            }
                                        }
                                        if !cparams.is_empty() {
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: "map".to_string(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                let arg_expr = if cparams.len() == 1 {
                                                    cparams.remove(0)
                                                } else {
                                                    format!("[\"m\",[{}]]", cparams.join(","))
                                                };
                                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"c\",{cidx},0,[{arg_expr}]],0]");
                                                if !sym.events.is_empty() { sym.events.push(','); }
                                                sym.events.push_str(&ev);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a4. `..self.<field>[.method()]` range-to bounds in slice indexing & method calls (`self.buf.get_unchecked(..self.filled)`, `out.get_mut(..self.sign.len())`).
                if let Some(rp) = trimmed.windows(7).position(|w| w == b"..self.") {
                    let f0 = rp + 7;
                    let mut f1 = f0;
                    while f1 < trimmed.len() && (trimmed[f1].is_ascii_alphanumeric() || trimmed[f1] == b'_') { f1 += 1; }
                    if f1 > f0 {
                        let field = String::from_utf8_lossy(&trimmed[f0..f1]).to_string();
                        // Check if followed by `.method(`
                        let mut field_method: Option<String> = None;
                        if f1 < trimmed.len() && trimmed[f1] == b'.' {
                            let m0 = f1 + 1;
                            let mut m1 = m0;
                            while m1 < trimmed.len() && (trimmed[m1].is_ascii_alphanumeric() || trimmed[m1] == b'_') { m1 += 1; }
                            if m1 > m0 && m1 < trimmed.len() && trimmed[m1] == b'(' {
                                field_method = Some(String::from_utf8_lossy(&trimmed[m0..m1]).to_string());
                            }
                        }
                        // Find receiver before `[` or `.method(`
                        let (recv, call_path) = if let Some(lb) = trimmed[..rp].iter().rposition(|&b| b == b'[' || b == b'(') {
                            let mut r0 = lb;
                            while r0 > 0 && (trimmed[r0 - 1].is_ascii_alphanumeric() || trimmed[r0 - 1] == b'_' || trimmed[r0 - 1] == b'.') { r0 -= 1; }
                            let full_before = String::from_utf8_lossy(&trimmed[r0..lb]).trim_matches('.').to_string();
                            if trimmed[lb] == b'(' {
                                if let Some((rv, _m)) = full_before.rsplit_once('.') {
                                    (rv.to_string(), full_before)
                                } else {
                                    (full_before.clone(), full_before)
                                }
                            } else {
                                (full_before, "index".to_string())
                            }
                        } else {
                            (String::new(), "index".to_string())
                        };
                        let recv_val = if !recv.is_empty() { format!("[\"n\",\"{recv}\"]") } else { "0".to_string() };
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == call_path).unwrap_or_else(|| {
                                sym.calls.push(Call { path: call_path.clone(), line: lno });
                                sym.calls.len() - 1
                            });
                            let bound_expr = if let Some(fm) = field_method {
                                let fm_path = format!("{field}.{fm}");
                                let fcidx = sym.calls.iter().position(|c| c.line == lno && c.path == fm_path).unwrap_or_else(|| {
                                    sym.calls.push(Call { path: fm_path.clone(), line: lno });
                                    sym.calls.len() - 1
                                });
                                format!("[\"c\",{fcidx},[\"n\",\"{field}\"],[]]")
                            } else {
                                format!("[\"n\",\"{field}\"]")
                            };
                            let cval = format!("[\"c\",{cidx},{recv_val},[[\"m\",[0,{bound_expr}]]]]");
                            if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') {
                                let mut t0 = 4usize;
                                while t0 < trimmed.len() && matches!(trimmed[t0], b' ' | b'\t') { t0 += 1; }
                                if trimmed[t0..].starts_with(b"mut ") { t0 += 4; while t0 < trimmed.len() && matches!(trimmed[t0], b' ' | b'\t') { t0 += 1; } }
                                let mut t1 = t0;
                                while t1 < trimmed.len() && (trimmed[t1].is_ascii_alphanumeric() || trimmed[t1] == b'_') { t1 += 1; }
                                if t1 > t0 {
                                    let tgt = String::from_utf8_lossy(&trimmed[t0..t1]).to_string();
                                    let ev = format!("[\"a\",{lno},[\"{tgt}\"],{cval},0]");
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            } else {
                                let ev = format!("[\"x\",{lno},{cval}]");
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a5. Multi-line `let <target> = unsafe { ... }` block expression (preserves const generics like `N` and inner calls).
                if trimmed.starts_with(b"let ") && trimmed.windows(8).any(|w| w == b"unsafe {") && !trimmed.contains(&b'}') {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(up) = trimmed.windows(8).position(|w| w == b"unsafe {") {
                            let open = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + up + 8;
                            let scan_lim = (open + 1200).min(n);
                            // The block's last line: the CST may already have read a
                            // call inside it, and this recovery must reuse that call
                            // rather than write a second one on the let's line.
                            let mut end_lno = lno;
                            {
                                let mut edge = 1usize;
                                let mut at = open;
                                while at < scan_lim && edge > 0 {
                                    match src[at] {
                                        b'{' => edge += 1,
                                        b'}' => edge -= 1,
                                        b'\n' => end_lno += 1,
                                        _ => {}
                                    }
                                    at += 1;
                                }
                            }
                            let mut bk = open;
                            let mut bdepth = 1usize;
                            let mut parts: Vec<String> = Vec::new();
                            while bk < scan_lim && bdepth > 0 {
                                if src[bk] == b'{' { bdepth += 1; bk += 1; continue; }
                                if src[bk] == b'}' { bdepth -= 1; bk += 1; continue; }
                                if src[bk].is_ascii_alphabetic() || src[bk] == b'_' {
                                    let r0 = bk;
                                    while bk < scan_lim {
                                        if src[bk].is_ascii_alphanumeric() || src[bk] == b'_' {
                                            bk += 1;
                                        } else if bk + 1 < scan_lim && src[bk] == b':' && src[bk + 1] == b':' {
                                            bk += 2;
                                        } else {
                                            break;
                                        }
                                    }
                                    let full = String::from_utf8_lossy(&src[r0..bk]).replace("::", ".");
                                    let full = full.trim_matches('.').to_string();
                                    if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "as" | "unsafe" | "ref" | "const" | "true" | "false") {
                                        if bk < scan_lim && src[bk] == b'(' {
                                            let recv_str = if let Some((rv, _)) = full.rsplit_once('.') {
                                                format!("[\"n\",\"{rv}\"]")
                                            } else {
                                                "0".to_string()
                                            };
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym
                                                    .calls
                                                    .iter()
                                                    .position(|c| c.path == full && c.line >= lno && c.line <= end_lno)
                                                    .unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
                                            }
                                        }
                                        parts.push(format!("[\"n\",\"{full}\"]"));
                                    }
                                    continue;
                                }
                                bk += 1;
                            }
                            if !parts.is_empty() {
                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a6. Macro calls `name!(...)` in `let` / `return` / expression statements (single- or multi-line, including `format!`, `assert_eq!`, `include_str!`, etc.).
                if let Some(bang) = trimmed.windows(2).position(|w| w == b"!(") {
                    let mut m0 = bang;
                    while m0 > 0 && (trimmed[m0 - 1].is_ascii_alphanumeric() || trimmed[m0 - 1] == b'_') { m0 -= 1; }
                    if bang > m0 {
                        let mname = String::from_utf8_lossy(&trimmed[m0..bang]).to_string();
                        if !matches!(mname.as_str(), "println" | "eprintln" | "vec" | "max" | "assert_eq" | "dbg" | "panic" | "unreachable" | "todo" | "unimplemented") {
                            let abs_open = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + bang + 1;
                            let scan_lim = (abs_open + 600).min(n);
                            let mut rk = abs_open + 1;
                            let mut pdepth = 1usize;
                            let mut args: Vec<String> = Vec::new();
                            while rk < scan_lim && pdepth > 0 {
                                if src[rk] == b'(' { pdepth += 1; rk += 1; continue; }
                                if src[rk] == b')' { pdepth -= 1; rk += 1; continue; }
                                if src[rk] == b'/' && rk + 1 < scan_lim && src[rk + 1] == b'/' {
                                    while rk < scan_lim && src[rk] != b'\n' { rk += 1; }
                                    continue;
                                }
                                if src[rk] == b'"' {
                                    rk += 1;
                                    while rk < scan_lim && src[rk] != b'"' {
                                        if src[rk] == b'\\' && rk + 1 < scan_lim { rk += 2; continue; }
                                        rk += 1;
                                    }
                                    if rk < scan_lim { rk += 1; }
                                    args.push("0".to_string());
                                    continue;
                                }
                                if src[rk].is_ascii_alphabetic() || src[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < scan_lim {
                                        if src[rk].is_ascii_alphanumeric() || src[rk] == b'_' || src[rk] == b'.' {
                                            rk += 1;
                                        } else if rk + 1 < scan_lim && src[rk] == b':' && src[rk + 1] == b':' {
                                            rk += 2;
                                        } else {
                                            break;
                                        }
                                    }
                                    let id = String::from_utf8_lossy(&src[r0..rk]).replace("::", ".");
                                    let id = id.trim_matches('.').to_string();
                                    if !id.is_empty() {
                                        let is_call = (rk < scan_lim && src[rk] == b'(')
                                            || (rk + 1 < scan_lim && src[rk] == b'!' && src[rk + 1] == b'(');
                                        if is_call {
                                            let recv = id.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == id).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: id.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                args.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                            }
                                        }
                                        args.push(format!("[\"n\",\"{id}\"]"));
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == mname).unwrap_or_else(|| {
                                    sym.calls.push(Call { path: mname.clone(), line: lno });
                                    sym.calls.len() - 1
                                });
                                let arg_list = if args.is_empty() { "0".to_string() } else { args.join(",") };
                                let mval = format!("[\"m\",[[\"n\",\"{mname}\"],[\"c\",{cidx},0,[{arg_list}]]]]");
                                let ev = if trimmed.starts_with(b"return ") {
                                    format!("[\"r\",{lno},{mval}]")
                                } else if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') {
                                    let mut t0 = 4usize;
                                    while t0 < trimmed.len() && matches!(trimmed[t0], b' ' | b'\t') { t0 += 1; }
                                    if trimmed[t0..].starts_with(b"mut ") { t0 += 4; while t0 < trimmed.len() && matches!(trimmed[t0], b' ' | b'\t') { t0 += 1; } }
                                    let mut t1 = t0;
                                    while t1 < trimmed.len() && (trimmed[t1].is_ascii_alphanumeric() || trimmed[t1] == b'_') { t1 += 1; }
                                    if t1 > t0 {
                                        let tgt = String::from_utf8_lossy(&trimmed[t0..t1]).to_string();
                                        format!("[\"a\",{lno},[\"{tgt}\"],{mval},0]")
                                    } else {
                                        format!("[\"x\",{lno},{mval}]")
                                    }
                                } else {
                                    format!("[\"x\",{lno},{mval}]")
                                };
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a7. Multi-line method call with closure body `recv.method(|params| ... { ... })` (e.g. `self.visit(|pos| match pos { ... })`).
                if !trimmed.starts_with(b"let ") && trimmed.contains(&b'.') && trimmed.contains(&b'(') && trimmed.contains(&b'|') {
                    if let Some(lp) = trimmed.iter().position(|&b| b == b'(') {
                        if let Some(bar1) = trimmed[lp..].iter().position(|&b| b == b'|') {
                            let before_lp = &trimmed[..lp];
                            if let Some(dot) = before_lp.iter().rposition(|&b| b == b'.') {
                                let recv = String::from_utf8_lossy(&before_lp[..dot]).trim().trim_start_matches('&').trim().to_string();
                                let method = String::from_utf8_lossy(&before_lp[dot + 1..]).trim().to_string();
                                if !recv.is_empty() && !method.is_empty()
                                    && (recv.as_bytes()[0].is_ascii_alphabetic() || recv.as_bytes()[0] == b'_')
                                    && method.as_bytes()[0].is_ascii_alphabetic()
                                {
                                    let call_path = format!("{recv}.{method}");
                                    let abs_lp = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + lp;
                                    let scan_lim = (abs_lp + 1200).min(n);
                                    let mut pk = abs_lp + 1;
                                    let mut pdepth = 1usize;
                                    let mut arg_parts: Vec<String> = Vec::new();
                                    while pk < scan_lim && pdepth > 0 {
                                        if src[pk] == b'(' { pdepth += 1; pk += 1; continue; }
                                        if src[pk] == b')' { pdepth -= 1; pk += 1; continue; }
                                        if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                                            while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                                            continue;
                                        }
                                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                            let r0 = pk;
                                            while pk < scan_lim {
                                                if src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' {
                                                    pk += 1;
                                                } else if pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':' {
                                                    pk += 2;
                                                } else {
                                                    break;
                                                }
                                            }
                                            let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".");
                                            let full = full.trim_matches('.').to_string();
                                            if !full.is_empty() && !matches!(full.as_str(), "mut" | "ref" | "as" | "move" | "true" | "false") {
                                                if pk < scan_lim && src[pk] == b'(' {
                                                    let irecv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                        let icidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                            sym.calls.push(Call { path: full.clone(), line: lno });
                                                            sym.calls.len() - 1
                                                        });
                                                        arg_parts.push(format!("[\"c\",{icidx},{irecv},[0]]"));
                                                    }
                                                }
                                                arg_parts.push(format!("[\"n\",\"{full}\"]"));
                                            }
                                            continue;
                                        }
                                        pk += 1;
                                    }
                                    if !arg_parts.is_empty() {
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == call_path).unwrap_or_else(|| {
                                                sym.calls.push(Call { path: call_path.clone(), line: lno });
                                                sym.calls.len() - 1
                                            });
                                            // `recv` is source text, not a name the grammar
                                            // vouched for (`x == "a" || y` before the dot of a
                                            // call on a later line): it goes through the JSON
                                            // string writer, never into the event raw.
                                            let mut recv_atom = String::from("[\"n\",");
                                            push_string(&mut recv_atom, &recv);
                                            recv_atom.push(']');
                                            let ev = format!("[\"x\",{lno},[\"c\",{cidx},{recv_atom},[[\"m\",[{}]]]]]", arg_parts.join(","));
                                            if !sym.events.is_empty() { sym.events.push(','); }
                                            sym.events.push_str(&ev);
                                        }
                                    }
                                }
                            }
                            let _ = bar1;
                        }
                    }
                }

                // 3a8. Reassignment, field assignment, and wildcard assignment `<lhs> = <rhs>;` (without `let`).
                if !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"const ") && !trimmed.starts_with(b"pub ")
                    && !trimmed.starts_with(b"static ") && !trimmed.starts_with(b"type ") && !trimmed.starts_with(b"if ")
                    && !trimmed.starts_with(b"while ") && !trimmed.starts_with(b"for ") && !trimmed.starts_with(b"match ")
                    && trimmed.contains(&b'=')
                {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        let prev_ok = eq_p > 0 && !matches!(trimmed[eq_p - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^');
                        let next_ok = eq_p + 1 < trimmed.len() && !matches!(trimmed[eq_p + 1], b'=' | b'>');
                        if prev_ok && next_ok {
                            let lhs = String::from_utf8_lossy(&trimmed[..eq_p]).trim().to_string();
                            let lhs_ok = !lhs.is_empty()
                                && (lhs == "_" || lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                                && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.');
                            if lhs_ok {
                                let rhs = &trimmed[eq_p + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk] == b'"' {
                                        rk += 1;
                                        while rk < rhs.len() && rhs[rk] != b'"' {
                                            if rhs[rk] == b'\\' && rk + 1 < rhs.len() { rk += 2; continue; }
                                            rk += 1;
                                        }
                                        if rk < rhs.len() { rk += 1; }
                                        parts.push("0".to_string());
                                        continue;
                                    }
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() {
                                            if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                                rk += 1;
                                            } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                                rk += 2;
                                            } else {
                                                break;
                                            }
                                        }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                        let full = full.trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                            let is_call = (rk < rhs.len() && rhs[rk] == b'(')
                                                || (rk + 1 < rhs.len() && rhs[rk] == b'!' && rhs[rk + 1] == b'(');
                                            if is_call {
                                                let recv_str = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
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
                                    let ev = format!("[\"a\",{lno},[\"{lhs}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a9. Negative const-generic turbofish `ident::<-N>()` (lexer splits `<-` into assignment target `"ident."`).
                if let Some(tf) = trimmed.windows(4).position(|w| w == b"::<-") {
                    let mut i0 = tf;
                    while i0 > 0 && (trimmed[i0 - 1].is_ascii_alphanumeric() || trimmed[i0 - 1] == b'_') { i0 -= 1; }
                    if tf > i0 && (trimmed[i0].is_ascii_alphabetic() || trimmed[i0] == b'_') {
                        let ident = String::from_utf8_lossy(&trimmed[i0..tf]);
                        let ev = format!("[\"a\",{lno},[\"{ident}.\"],0,0]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // 3a10. Tuple destructuring `let (a, b, ...) = <expr>;` (single- or multi-line RHS, e.g. `let (k1, k2) = ...;`, `let (v, f) = match ... { ... };`).
                if trimmed.starts_with(b"let (") && trimmed.contains(&b')') && trimmed.contains(&b'=') {
                    if let (Some(rp), Some(eq_p)) = (trimmed.iter().position(|&b| b == b')'), trimmed.iter().position(|&b| b == b'=')) {
                        if eq_p > rp && eq_p + 1 < trimmed.len() && !matches!(trimmed[eq_p + 1], b'=' | b'>') {
                            let pat_s = String::from_utf8_lossy(&trimmed[5..rp]);
                            let mut tgts: Vec<String> = Vec::new();
                            for part in pat_s.split(',') {
                                let p = part.trim().trim_start_matches("mut ").trim_start_matches("ref ").trim();
                                if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    tgts.push(format!("\"{p}\""));
                                }
                            }
                            if !tgts.is_empty() {
                                let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + eq_p;
                                let scan_lim = (abs_eq + 900).min(n);
                                let mut pk = abs_eq + 1;
                                let mut bdepth = 0usize;
                                let mut pdepth = 0usize;
                                let mut parts: Vec<String> = Vec::new();
                                while pk < scan_lim {
                                    if src[pk] == b';' && bdepth == 0 && pdepth == 0 { break; }
                                    if src[pk] == b'{' { bdepth += 1; pk += 1; continue; }
                                    if src[pk] == b'}' { if bdepth > 0 { bdepth -= 1; } pk += 1; continue; }
                                    if src[pk] == b'(' { pdepth += 1; pk += 1; continue; }
                                    if src[pk] == b')' { if pdepth > 0 { pdepth -= 1; } pk += 1; continue; }
                                    if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                                        while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                                        continue;
                                    }
                                    if src[pk] == b'"' {
                                        pk += 1;
                                        while pk < scan_lim && src[pk] != b'"' {
                                            if src[pk] == b'\\' && pk + 1 < scan_lim { pk += 2; continue; }
                                            pk += 1;
                                        }
                                        if pk < scan_lim { pk += 1; }
                                        parts.push("0".to_string());
                                        continue;
                                    }
                                    if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                        let r0 = pk;
                                        while pk < scan_lim {
                                            if src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' {
                                                pk += 1;
                                            } else if pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':' {
                                                pk += 2;
                                            } else {
                                                break;
                                            }
                                        }
                                        let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".");
                                        let full = full.trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                            if pk < scan_lim && src[pk] == b'(' {
                                                let recv_str = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
                                                }
                                            }
                                            parts.push(format!("[\"n\",\"{full}\"]"));
                                        }
                                        continue;
                                    }
                                    pk += 1;
                                }
                                let val = if parts.is_empty() { "0".to_string() } else if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                let ev = format!("[\"a\",{lno},[{}],{val},0]", tgts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a11. Multi-line `let [mut] <var> = match|if ... { ... };` expression bindings.
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.contains(&b'{')
                    && (trimmed.windows(6).any(|w| w == b"match ") || trimmed.windows(3).any(|w| w == b"if "))
                {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 && (trimmed[p0].is_ascii_alphabetic() || trimmed[p0] == b'_') {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let eq = p1 + eq_rel;
                            if eq + 1 < trimmed.len() && !matches!(trimmed[eq + 1], b'=' | b'>') {
                                let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + eq;
                                let scan_lim = (abs_eq + 1200).min(n);
                                let mut pk = abs_eq + 1;
                                let mut bdepth = 0usize;
                                let mut seen_brace = false;
                                let mut parts: Vec<String> = Vec::new();
                                while pk < scan_lim {
                                    if src[pk] == b'{' { bdepth += 1; seen_brace = true; pk += 1; continue; }
                                    if src[pk] == b'}' {
                                        if bdepth > 0 { bdepth -= 1; }
                                        pk += 1;
                                        if seen_brace && bdepth == 0 {
                                            // Keep scanning if followed by `else`
                                            let mut look = pk;
                                            while look < scan_lim && matches!(src[look], b' ' | b'\t' | b'\n' | b'\r') { look += 1; }
                                            if !src[look..].starts_with(b"else") { break; }
                                        }
                                        continue;
                                    }
                                    if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                                        while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                                        continue;
                                    }
                                    if src[pk] == b'"' {
                                        pk += 1;
                                        while pk < scan_lim && src[pk] != b'"' {
                                            if src[pk] == b'\\' && pk + 1 < scan_lim { pk += 2; continue; }
                                            pk += 1;
                                        }
                                        if pk < scan_lim { pk += 1; }
                                        parts.push("0".to_string());
                                        continue;
                                    }
                                    if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                        let r0 = pk;
                                        while pk < scan_lim {
                                            if src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' {
                                                pk += 1;
                                            } else if pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':' {
                                                pk += 2;
                                            } else {
                                                break;
                                            }
                                        }
                                        let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".");
                                        let full = full.trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "let") {
                                            if pk < scan_lim && src[pk] == b'(' {
                                                let recv_str = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    parts.push(format!("[\"c\",{cidx},{recv_str},[0]]"));
                                                }
                                            }
                                            parts.push(format!("[\"n\",\"{full}\"]"));
                                        }
                                        continue;
                                    }
                                    pk += 1;
                                }
                                if !parts.is_empty() {
                                    let val = if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                    let ev = format!("[\"a\",{lno},[\"{target}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a12. Struct literal expressions with turbofish or numeric fields (`Type::<T> { field }`, `Type { 0: expr }`).
                // The condition is only those two shapes: an ordinary
                // `Type { field: value }` is already one event from the CST,
                // and writing it again here doubled it.
                let struct_recovery = trimmed.windows(3).any(|w| w == b"::<")
                    || trimmed.iter().position(|&b| b == b'{').is_some_and(|lb| {
                        trimmed[lb + 1..].split(|&b| b == b',').any(|field| {
                            let mut field = field.iter().skip_while(|b| b.is_ascii_whitespace());
                            field.next().is_some_and(|b| b.is_ascii_digit()) && field.any(|&b| b == b':')
                        })
                    });
                if !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"struct ") && !trimmed.starts_with(b"pub ")
                    && !trimmed.starts_with(b"enum ") && !trimmed.starts_with(b"impl ") && !trimmed.starts_with(b"fn ")
                    && !trimmed.starts_with(b"trait ") && !trimmed.starts_with(b"mod ")
                    && trimmed.contains(&b'{') && trimmed.contains(&b'}')
                    && trimmed.first().map(|b| b.is_ascii_uppercase()).unwrap_or(false)
                    && struct_recovery
                {
                    if let (Some(lb), Some(rb)) = (trimmed.iter().position(|&b| b == b'{'), trimmed.iter().rposition(|&b| b == b'}')) {
                        if rb > lb {
                            let body = &trimmed[lb + 1..rb];
                            let mut parts: Vec<String> = Vec::new();
                            let mut rk = 0usize;
                            while rk < body.len() {
                                if body[rk].is_ascii_alphabetic() || body[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < body.len() {
                                        if body[rk].is_ascii_alphanumeric() || body[rk] == b'_' || body[rk] == b'.' {
                                            rk += 1;
                                        } else if rk + 1 < body.len() && body[rk] == b':' && body[rk + 1] == b':' {
                                            rk += 2;
                                        } else {
                                            break;
                                        }
                                    }
                                    let full = String::from_utf8_lossy(&body[r0..rk]).replace("::", ".");
                                    let full = full.trim_matches('.').to_string();
                                    if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                        if rk < body.len() && body[rk] == b'(' {
                                            // Scan call args inside `(...)`
                                            let mut pdepth = 1usize;
                                            let mut ak = rk + 1;
                                            let mut a_parts: Vec<String> = Vec::new();
                                            while ak < body.len() && pdepth > 0 {
                                                if body[ak] == b'(' { pdepth += 1; ak += 1; continue; }
                                                if body[ak] == b')' { pdepth -= 1; ak += 1; continue; }
                                                if body[ak].is_ascii_alphabetic() || body[ak] == b'_' {
                                                    let a0 = ak;
                                                    while ak < body.len() && (body[ak].is_ascii_alphanumeric() || body[ak] == b'_') { ak += 1; }
                                                    let aid = String::from_utf8_lossy(&body[a0..ak]);
                                                    if !matches!(aid.as_ref(), "as" | "mut" | "ref") {
                                                        a_parts.push(format!("[\"n\",\"{aid}\"]"));
                                                    }
                                                    continue;
                                                }
                                                ak += 1;
                                            }
                                            let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: full.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                let aexpr = if a_parts.is_empty() { "0".to_string() } else { format!("[\"m\",[{}]]", a_parts.join(",")) };
                                                parts.push(format!("[\"c\",{cidx},{recv},[{aexpr}]]"));
                                            }
                                            rk = ak;
                                            continue;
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
                    }
                }

                // 3a13. Multi-line or nested-call `let [mut] <var> = [unsafe {] Call(args...) [}];` preserving call argument identifiers & inner calls (and outer-fn mirror for nested `fn`).
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.contains(&b'(') {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 && (trimmed[p0].is_ascii_alphabetic() || trimmed[p0] == b'_') {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let eq = p1 + eq_rel;
                            if eq + 1 < trimmed.len() && !matches!(trimmed[eq + 1], b'=' | b'>') {
                                let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + eq;
                                let scan_lim = (abs_eq + 600).min(n);
                                let mut pk = abs_eq + 1;
                                let mut pdepth = 0usize;
                                let mut bdepth = 0usize;
                                let mut first_call_path: Option<String> = None;
                                let mut arg_parts: Vec<String> = Vec::new();
                                while pk < scan_lim {
                                    if src[pk] == b';' && pdepth == 0 && bdepth == 0 { break; }
                                    if src[pk] == b'{' { bdepth += 1; pk += 1; continue; }
                                    if src[pk] == b'}' { if bdepth > 0 { bdepth -= 1; } pk += 1; continue; }
                                    if src[pk] == b'(' { pdepth += 1; pk += 1; continue; }
                                    if src[pk] == b')' { if pdepth > 0 { pdepth -= 1; } pk += 1; continue; }
                                    if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                                        while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                                        continue;
                                    }
                                    if src[pk] == b'"' {
                                        pk += 1;
                                        while pk < scan_lim && src[pk] != b'"' {
                                            if src[pk] == b'\\' && pk + 1 < scan_lim { pk += 2; continue; }
                                            pk += 1;
                                        }
                                        if pk < scan_lim { pk += 1; }
                                        arg_parts.push("0".to_string());
                                        continue;
                                    }
                                    if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                        let r0 = pk;
                                        while pk < scan_lim {
                                            if src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' {
                                                pk += 1;
                                            } else if pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':' {
                                                pk += 2;
                                            } else {
                                                break;
                                            }
                                        }
                                        let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".");
                                        let full = full.trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "let" | "move") {
                                            if first_call_path.is_none() && pk < scan_lim && src[pk] == b'(' {
                                                first_call_path = Some(full);
                                            } else if pk < scan_lim && src[pk] == b'(' {
                                                let irecv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                    let icidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                        sym.calls.push(Call { path: full.clone(), line: lno });
                                                        sym.calls.len() - 1
                                                    });
                                                    arg_parts.push(format!("[\"c\",{icidx},{irecv},[0]]"));
                                                }
                                                arg_parts.push(format!("[\"n\",\"{full}\"]"));
                                            } else {
                                                arg_parts.push(format!("[\"n\",\"{full}\"]"));
                                            }
                                        }
                                        continue;
                                    }
                                    pk += 1;
                                }
                                if let Some(call_path) = first_call_path {
                                    if !arg_parts.is_empty() {
                                        let recv_str = call_path.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                        let aexpr = format!("[\"m\",[{}]]", arg_parts.join(","));
                                        let mut emit_syms = vec![owner_idx];
                                        if let Some(oi) = outer_fn_idx { emit_syms.push(oi); }
                                        for si in emit_syms {
                                            if let Some(sym) = self.facts.symbols.get_mut(si) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == call_path).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: call_path.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"c\",{cidx},{recv_str},[{aexpr}]],0]");
                                                if !sym.events.is_empty() { sym.events.push(','); }
                                                sym.events.push_str(&ev);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a14. Control-flow bindings `if let <pat> = <expr>`, `while let <pat> = <expr>`, `for <pat> in <iter>`.
                if trimmed.starts_with(b"if let ") || trimmed.starts_with(b"while let ") || trimmed.starts_with(b"for ") {
                    let (lhs_rhs, is_for) = if trimmed.starts_with(b"for ") {
                        (trimmed[4..].windows(4).position(|w| w == b" in ").map(|p| (&trimmed[4..4 + p], &trimmed[4 + p + 4..])), true)
                    } else {
                        let start = if trimmed.starts_with(b"if let ") { 7 } else { 10 };
                        (trimmed[start..].iter().position(|&b| b == b'=').map(|p| (&trimmed[start..start + p], &trimmed[start + p + 1..])), false)
                    };
                    if let Some((pat_b, rhs_b)) = lhs_rhs {
                        let rhs_end = rhs_b.iter().position(|&b| b == b'{').unwrap_or(rhs_b.len());
                        let rhs = &rhs_b[..rhs_end];
                        let mut parts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < rhs.len() {
                            if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                let r0 = rk;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                        rk += 1;
                                    } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                        rk += 2;
                                    } else {
                                        break;
                                    }
                                }
                                let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                let full = full.trim_matches('.').to_string();
                                if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                    if rk < rhs.len() && rhs[rk] == b'(' {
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
                            let pat_s = String::from_utf8_lossy(pat_b).trim().to_string();
                            let ev = if is_for && pat_s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !pat_s.is_empty() {
                                format!("[\"a\",{lno},[\"{pat_s}\"],{val},0]")
                            } else {
                                format!("[\"x\",{lno},{val}]")
                            };
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a15. Compound assignments (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`) and `return <expr>;` statements.
                if trimmed.starts_with(b"return ") && !trimmed.contains(&b'!') {
                    let rhs = &trimmed[7..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                    rk += 1;
                                } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                    rk += 2;
                                } else {
                                    break;
                                }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                            let full = full.trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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
                        let ev = format!("[\"r\",{lno},{val}]");
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                } else if !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"if ") && !trimmed.starts_with(b"while ") {
                    let cop = trimmed.windows(2).position(|w| matches!(w, b"+=" | b"-=" | b"*=" | b"/=" | b"%=" | b"&=" | b"|=" | b"^="));
                    if let Some(op_pos) = cop {
                        let lhs_end = if op_pos > 0 && matches!(trimmed[op_pos - 1], b'<' | b'>') { op_pos - 1 } else { op_pos };
                        let lhs = String::from_utf8_lossy(&trimmed[..lhs_end]).trim().to_string();
                        if !lhs.is_empty() && (lhs.as_bytes()[0].is_ascii_alphabetic() || lhs.as_bytes()[0] == b'_')
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                        {
                            let rhs = &trimmed[op_pos + 2..];
                            let mut parts: Vec<String> = vec![format!("[\"n\",\"{lhs}\"]")];
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() {
                                        if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' {
                                            rk += 1;
                                        } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                            rk += 2;
                                        } else {
                                            break;
                                        }
                                    }
                                    let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                    let full = full.trim_matches('.').to_string();
                                    if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const") {
                                        if rk < rhs.len() && rhs[rk] == b'(' {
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
                            let val = format!("[\"m\",[{}]]", parts.join(","));
                            let ev = format!("[\"a\",{lno},[\"{lhs}\"],{val},0]");
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a16. `@`-binding pattern `let a @ b = expr;` (e.g. `let arr1 @ arr2 = gen_arr::<256>();`).
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'@') && trimmed.contains(&b'=') {
                    if let (Some(at_p), Some(eq_p)) = (trimmed.iter().position(|&b| b == b'@'), trimmed.iter().position(|&b| b == b'=')) {
                        if eq_p > at_p {
                            let rhs_pat = String::from_utf8_lossy(&trimmed[at_p + 1..eq_p]).trim().trim_start_matches("mut ").trim().to_string();
                            if !rhs_pat.is_empty() && rhs_pat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                let rhs = &trimmed[eq_p + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' || (rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':')) {
                                            rk += 1;
                                        }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                        let mut lk = rk;
                                        if lk < rhs.len() && rhs[lk] == b'<' {
                                            let mut ad = 1usize; lk += 1;
                                            while lk < rhs.len() && ad > 0 {
                                                if rhs[lk] == b'<' { ad += 1; } else if rhs[lk] == b'>' { ad -= 1; }
                                                lk += 1;
                                            }
                                        }
                                        if !full.is_empty() && lk < rhs.len() && rhs[lk] == b'(' {
                                            let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                    sym.calls.push(Call { path: full.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                });
                                                parts.push(format!("[\"c\",{cidx},{recv},[]]"));
                                            }
                                            rk = lk;
                                        } else if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref") {
                                            parts.push(format!("[\"n\",\"{full}\"]"));
                                        }
                                        continue;
                                    }
                                    rk += 1;
                                }
                                let val = if parts.is_empty() { "0".to_string() } else if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                let ev = format!("[\"a\",{lno},[\"{rhs_pat}\"],{val},0]");
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a23. Nested turbofish/path call in `let`: `let x = Outer(Inner::<T>(args...))` with inner call arguments preserved.
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.windows(3).any(|w| w == b"::<") {
                    let mut p0 = 4usize;
                    while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                    if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                    let mut p1 = p0;
                    while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                    if p1 > p0 {
                        let target = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                        if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                            let abs_eq = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + p1 + eq_rel;
                            let scan_lim = (abs_eq + 500).min(n);
                            let mut pk = abs_eq + 1;
                            let mut calls_seen: Vec<String> = Vec::new();
                            let mut ids: Vec<String> = Vec::new();
                            while pk < scan_lim && src[pk] != b';' {
                                if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                                    let r0 = pk;
                                    while pk < scan_lim {
                                        if src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' { pk += 1; }
                                        else if pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':' { pk += 2; }
                                        else { break; }
                                    }
                                    let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".").trim_matches('.').to_string();
                                    let mut lk = pk;
                                    if lk < scan_lim && src[lk] == b'<' {
                                        let mut ad = 1usize; lk += 1;
                                        while lk < scan_lim && ad > 0 {
                                            if src[lk] == b'<' { ad += 1; } else if src[lk] == b'>' { ad -= 1; }
                                            lk += 1;
                                        }
                                    }
                                    if !full.is_empty() && lk < scan_lim && src[lk] == b'(' {
                                        calls_seen.push(full);
                                    } else if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe") {
                                        ids.push(format!("[\"n\",\"{full}\"]"));
                                    }
                                    continue;
                                }
                                pk += 1;
                            }
                            if calls_seen.len() >= 2 && !ids.is_empty() {
                                let outer = calls_seen[0].clone();
                                let inner = calls_seen[1].clone();
                                let orecv = outer.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                let irecv = inner.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                let mut emit_syms = vec![owner_idx];
                                if let Some(oi) = outer_fn_idx { emit_syms.push(oi); }
                                for si in emit_syms {
                                    if let Some(sym) = self.facts.symbols.get_mut(si) {
                                        let oc = sym.calls.iter().position(|c| c.line == lno && c.path == outer).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: outer.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        let ic = sym.calls.iter().position(|c| c.line == lno && c.path == inner).unwrap_or_else(|| {
                                            sym.calls.push(Call { path: inner.clone(), line: lno });
                                            sym.calls.len() - 1
                                        });
                                        let inner_ev = format!("[\"c\",{ic},{irecv},[[\"m\",[{}]]]]", ids.join(","));
                                        let ev = format!("[\"a\",{lno},[\"{target}\"],[\"c\",{oc},{orecv},[{inner_ev}]],0]");
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a25. `let <pat> = <expr> else { ... };` bindings (host coverage).
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.windows(6).any(|w| w == b" else ") {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        let rhs = &trimmed[eq_p + 1..];
                        let mut parts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < rhs.len() && rhs[rk] != b'{' {
                            if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                let r0 = rk;
                                while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' || (rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':')) { rk += 1; }
                                let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                if !full.is_empty() && !matches!(full.as_str(), "else" | "as" | "mut" | "ref") {
                                    if rk < rhs.len() && rhs[rk] == b'(' {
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
                }

                // 3a25. `let <pat> = <expr> else { ... };` bindings (host coverage).
                if trimmed.starts_with(b"let ") && trimmed.contains(&b'=') && trimmed.windows(6).any(|w| w == b" else ") {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        let rhs = &trimmed[eq_p + 1..];
                        let mut parts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < rhs.len() && rhs[rk] != b'{' {
                            if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                let r0 = rk;
                                while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' || (rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':')) { rk += 1; }
                                let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                if !full.is_empty() && !matches!(full.as_str(), "else" | "as" | "mut" | "ref") {
                                    if rk < rhs.len() && rhs[rk] == b'(' {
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
                }

                // 3a26. `match <scrutinee> {` expression statement scrutinee calls & identifiers.
                if trimmed.starts_with(b"match ") && trimmed.contains(&b'{') {
                    let rhs = &trimmed[6..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a28. `while <cond> {` condition calls & identifiers.
                if trimmed.starts_with(b"while ") && !trimmed.starts_with(b"while let ") && trimmed.contains(&b'(') {
                    let rhs = &trimmed[6..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a17. Tuple destructuring assignment without `let`: `(*k1, *k2) = expr;` / `(a, b) = expr;`.
                if trimmed.starts_with(b"(") && trimmed.contains(&b')') && trimmed.contains(&b'=') {
                    if let (Some(rp), Some(eq_p)) = (trimmed.iter().position(|&b| b == b')'), trimmed.iter().position(|&b| b == b'=')) {
                        if eq_p > rp && eq_p + 1 < trimmed.len() && !matches!(trimmed[eq_p + 1], b'=' | b'>') {
                            let pat_s = String::from_utf8_lossy(&trimmed[1..rp]);
                            let mut tgts: Vec<String> = Vec::new();
                            for part in pat_s.split(',') {
                                let p = part.trim().trim_start_matches('*').trim();
                                if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                    tgts.push(format!("\"{p}\""));
                                }
                            }
                            if tgts.len() >= 2 {
                                let rhs = &trimmed[eq_p + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() {
                                            if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                            else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                            else { break; }
                                        }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref") {
                                            if rk < rhs.len() && rhs[rk] == b'(' {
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
                                let val = if parts.is_empty() { "0".to_string() } else if parts.len() == 1 { parts.remove(0) } else { format!("[\"m\",[{}]]", parts.join(",")) };
                                let ev = format!("[\"a\",{lno},[{}],{val},0]", tgts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a19. Macro call followed by chained `.method(...)` (single- or multi-line, e.g. `return hf64!("...").fma(v, u);`, `include_str!("...").replace(...)`, `rtunwrap!(Some, ...).store(...)`).
                if let Some(bang) = trimmed.windows(2).position(|w| w == b"!(") {
                    let mut m0 = bang;
                    while m0 > 0 && (trimmed[m0 - 1].is_ascii_alphanumeric() || trimmed[m0 - 1] == b'_') { m0 -= 1; }
                    if bang > m0 {
                        let mname = String::from_utf8_lossy(&trimmed[m0..bang]).to_string();
                        let abs_open = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + bang + 1;
                        let scan_lim = (abs_open + 700).min(n);
                        let mut rk = abs_open + 1;
                        let mut pdepth = 1usize;
                        let mut seen_close = false;
                        let mut has_chain = false;
                        let mut m_args: Vec<String> = Vec::new();
                        while rk < scan_lim {
                            if seen_close && src[rk] == b';' && pdepth == 0 { break; }
                            if src[rk] == b'(' { pdepth += 1; rk += 1; continue; }
                            if src[rk] == b')' {
                                if pdepth > 0 { pdepth -= 1; }
                                rk += 1;
                                if !seen_close && pdepth == 0 {
                                    seen_close = true;
                                    // Check if followed by `.` (possibly after newline/whitespace)
                                    let mut lk = rk;
                                    while lk < scan_lim && matches!(src[lk], b' ' | b'\t' | b'\n' | b'\r') { lk += 1; }
                                    if lk < scan_lim && src[lk] == b'.' { has_chain = true; } else { break; }
                                }
                                continue;
                            }
                            if src[rk] == b'"' {
                                rk += 1;
                                while rk < scan_lim && src[rk] != b'"' {
                                    if src[rk] == b'\\' && rk + 1 < scan_lim { rk += 2; continue; }
                                    rk += 1;
                                }
                                if rk < scan_lim { rk += 1; }
                                m_args.push("0".to_string());
                                continue;
                            }
                            if src[rk].is_ascii_alphabetic() || src[rk] == b'_' {
                                let r0 = rk;
                                while rk < scan_lim {
                                    if src[rk].is_ascii_alphanumeric() || src[rk] == b'_' || src[rk] == b'.' { rk += 1; }
                                    else if rk + 1 < scan_lim && src[rk] == b':' && src[rk + 1] == b':' { rk += 2; }
                                    else { break; }
                                }
                                let full = String::from_utf8_lossy(&src[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref") {
                                    if rk < scan_lim && src[rk] == b'(' {
                                        let recv = full.rsplit_once('.').map(|(r, _)| format!("[\"n\",\"{r}\"]")).unwrap_or_else(|| "0".to_string());
                                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                            let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == full).unwrap_or_else(|| {
                                                sym.calls.push(Call { path: full.clone(), line: lno });
                                                sym.calls.len() - 1
                                            });
                                            m_args.push(format!("[\"c\",{cidx},{recv},[0]]"));
                                        }
                                    }
                                    m_args.push(format!("[\"n\",\"{full}\"]"));
                                }
                                continue;
                            }
                            rk += 1;
                        }
                        if has_chain && !m_args.is_empty() {
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                let cidx = sym.calls.iter().position(|c| c.line == lno && c.path == mname).unwrap_or_else(|| {
                                    sym.calls.push(Call { path: mname.clone(), line: lno });
                                    sym.calls.len() - 1
                                });
                                let mval = format!("[\"m\",[[\"n\",\"{mname}\"],[\"c\",{cidx},0,[{}]]]]", m_args.join(","));
                                let ev = if trimmed.starts_with(b"return ") {
                                    format!("[\"r\",{lno},{mval}]")
                                } else {
                                    format!("[\"x\",{lno},{mval}]")
                                };
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a20. Macro call with tuple-like token args `m!(a, b, =, c)` (e.g. `i!(tx, 2, =, z);`) -> emit `m:[n:m, t:[...]]`.
                if let Some(bang) = trimmed.windows(2).position(|w| w == b"!(") {
                    let mut m0 = bang;
                    while m0 > 0 && (trimmed[m0 - 1].is_ascii_alphanumeric() || trimmed[m0 - 1] == b'_') { m0 -= 1; }
                    if bang > m0 && trimmed[bang + 2..].contains(&b',') {
                        let mname = String::from_utf8_lossy(&trimmed[m0..bang]).to_string();
                        let rest_m = &trimmed[bang + 2..];
                        let mut tparts: Vec<String> = Vec::new();
                        let mut rk = 0usize;
                        while rk < rest_m.len() && rest_m[rk] != b')' {
                            if rest_m[rk].is_ascii_digit() {
                                while rk < rest_m.len() && (rest_m[rk].is_ascii_alphanumeric() || rest_m[rk] == b'.' || rest_m[rk] == b'_') { rk += 1; }
                                tparts.push("0".to_string());
                                continue;
                            }
                            if rest_m[rk] == b'=' {
                                tparts.push("0".to_string());
                                rk += 1;
                                continue;
                            }
                            if rest_m[rk].is_ascii_alphabetic() || rest_m[rk] == b'_' {
                                let r0 = rk;
                                while rk < rest_m.len() && (rest_m[rk].is_ascii_alphanumeric() || rest_m[rk] == b'_') { rk += 1; }
                                let id = String::from_utf8_lossy(&rest_m[r0..rk]);
                                tparts.push(format!("[\"n\",\"{id}\"]"));
                                continue;
                            }
                            rk += 1;
                        }
                        if tparts.len() >= 2 {
                            let ev = format!("[\"x\",{lno},[\"m\",[[\"n\",\"{mname}\"],[\"t\",[{}]]]]]", tparts.join(","));
                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                if !sym.events.is_empty() { sym.events.push(','); }
                                sym.events.push_str(&ev);
                            }
                        }
                    }
                }

                // 3a21. HRTB `for<'a> ... { ConstExpr }` where-clause bounds emitted to top-level symbol 0.
                if trimmed.starts_with(b"for<") && trimmed.contains(&b'{') {
                    let abs_start = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize);
                    let scan_lim = (abs_start + 500).min(n);
                    let mut pk = abs_start + 3;
                    let mut parts: Vec<String> = Vec::new();
                    while pk < scan_lim {
                        if src[pk] == b'/' && pk + 1 < scan_lim && src[pk + 1] == b'/' {
                            while pk < scan_lim && src[pk] != b'\n' { pk += 1; }
                            continue;
                        }
                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                            let r0 = pk;
                            while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_') { pk += 1; }
                            let id = String::from_utf8_lossy(&src[r0..pk]);
                            parts.push(format!("[\"n\",\"{id}\"]"));
                            continue;
                        }
                        pk += 1;
                    }
                    if !parts.is_empty() {
                        let ev = format!("[\"x\",{lno},[\"t\",[0,[\"m\",[{}]]]]]", parts.join(","));
                        if let Some(sym) = self.facts.symbols.get_mut(0) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // 3a27. `if <cond> {` condition calls & identifiers.
                if trimmed.starts_with(b"if ") && !trimmed.starts_with(b"if let ") && trimmed.contains(&b'(') {
                    let rhs = &trimmed[3..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a28. `while <cond> {` condition calls & identifiers.
                if trimmed.starts_with(b"while ") && !trimmed.starts_with(b"while let ") && trimmed.contains(&b'(') {
                    let rhs = &trimmed[6..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a29. Chained `?` try expressions `foo()?.bar(x)?`.
                if !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"return ") && trimmed.contains(&b'?') && trimmed.contains(&b'(') {
                    let rhs = &trimmed[0..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a30. Continuation method chain `.method(args)` lines.
                if trimmed.starts_with(b".") && trimmed.contains(&b'(') {
                    let rhs = &trimmed[1..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a31. `static [mut] <NAME>: <Type> = <expr>;` initializer recovery.
                if (trimmed.starts_with(b"static ") || trimmed.starts_with(b"pub static ")) && trimmed.contains(&b'=') {
                    if let Some(sp) = trimmed.windows(7).position(|w| w == b"static ") {
                        let mut p0 = sp + 7;
                        while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; }
                        if trimmed[p0..].starts_with(b"mut ") { p0 += 4; while p0 < trimmed.len() && matches!(trimmed[p0], b' ' | b'\t') { p0 += 1; } }
                        let mut p1 = p0;
                        while p1 < trimmed.len() && (trimmed[p1].is_ascii_alphanumeric() || trimmed[p1] == b'_') { p1 += 1; }
                        if p1 > p0 {
                            let sname = String::from_utf8_lossy(&trimmed[p0..p1]).to_string();
                            if let Some(eq_rel) = trimmed[p1..].iter().position(|&b| b == b'=') {
                                let rhs = &trimmed[p1 + eq_rel + 1..];
                                let mut parts: Vec<String> = Vec::new();
                                let mut rk = 0usize;
                                while rk < rhs.len() {
                                    if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                        let r0 = rk;
                                        while rk < rhs.len() && (rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' || (rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':')) { rk += 1; }
                                        let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                                        if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "const") {
                                            if rk < rhs.len() && rhs[rk] == b'(' {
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
                                    let ev = format!("[\"a\",{lno},[\"{sname}\"],{val},0]");
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        if !sym.events.is_empty() { sym.events.push(','); }
                                        sym.events.push_str(&ev);
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a32. Glob import `use path::*;` recovery.
                if let Some(upos) = trimmed.windows(4).position(|w| w == b"use ") {
                    if (upos == 0 || matches!(trimmed[upos - 1], b' ' | b'\t' | b')')) && trimmed.windows(3).any(|w| w == b"::*") {
                        let rest_u = String::from_utf8_lossy(&trimmed[upos + 4..]);
                        let stmt_u = rest_u.split(';').next().unwrap_or("").trim();
                        if let Some(prefix) = stmt_u.strip_suffix("::*") {
                            let module = prefix.trim().replace("::", ".");
                            // A glob the tree already read is a star import with no name,
                            // so matching on the name alone wrote a second row for it.
                            if !module.is_empty() && !self.facts.imports.iter().any(|im| im.module == module && (im.name == "*" || im.kind == IMPORT_STAR)) {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module,
                                    name: "*".to_string(),
                                    alias: String::new(),
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                        }
                    }
                }

                // 3a33. Macro invocations with bracket/brace delimiters `name![...]` / `name!{...}`.
                if let Some(bang) = trimmed.windows(2).position(|w| w == b"![" || w == b"!{") {
                    let mut m0 = bang;
                    while m0 > 0 && (trimmed[m0 - 1].is_ascii_alphanumeric() || trimmed[m0 - 1] == b'_') { m0 -= 1; }
                    if bang > m0 {
                        let mname = String::from_utf8_lossy(&trimmed[m0..bang]).to_string();
                        if !matches!(mname.as_str(), "macro_rules" | "thread_local") {
                            let rest_m = &trimmed[bang + 2..];
                            let mut parts: Vec<String> = vec![format!("[\"n\",\"{mname}\"]")];
                            let mut rk = 0usize;
                            while rk < rest_m.len() && !matches!(rest_m[rk], b']' | b'}') {
                                if rest_m[rk].is_ascii_alphabetic() || rest_m[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rest_m.len() && (rest_m[rk].is_ascii_alphanumeric() || rest_m[rk] == b'_' || rest_m[rk] == b'.') { rk += 1; }
                                    let id = String::from_utf8_lossy(&rest_m[r0..rk]).trim_matches('.').to_string();
                                    if !id.is_empty() { parts.push(format!("[\"n\",\"{id}\"]")); }
                                    continue;
                                }
                                rk += 1;
                            }
                            if parts.len() >= 2 {
                                let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

                // 3a34. Struct update syntax `Type { field, ..base }`.
                if trimmed.contains(&b'{') && trimmed.windows(2).any(|w| w == b"..") && !trimmed.starts_with(b"let ") && trimmed.first().map(|b| b.is_ascii_uppercase()).unwrap_or(false) {
                    let rhs = &trimmed[0..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a35. Multi-line standalone `unsafe {` block inner call & identifier recovery.
                if trimmed == b"unsafe {" || trimmed.starts_with(b"unsafe {") && !trimmed.contains(&b'}') {
                    let abs_b = line_start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize) + 8;
                    let scan_lim = (abs_b + 500).min(n);
                    let mut pk = abs_b;
                    let mut bd = 1usize;
                    let mut parts: Vec<String> = Vec::new();
                    while pk < scan_lim && bd > 0 {
                        if src[pk] == b'{' { bd += 1; pk += 1; continue; }
                        if src[pk] == b'}' { bd -= 1; pk += 1; continue; }
                        if src[pk].is_ascii_alphabetic() || src[pk] == b'_' {
                            let r0 = pk;
                            while pk < scan_lim && (src[pk].is_ascii_alphanumeric() || src[pk] == b'_' || src[pk] == b'.' || (pk + 1 < scan_lim && src[pk] == b':' && src[pk + 1] == b':')) { pk += 1; }
                            let full = String::from_utf8_lossy(&src[r0..pk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "as" | "ref" | "unsafe" | "const") {
                                if pk < scan_lim && src[pk] == b'(' {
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
                        pk += 1;
                    }
                    if !parts.is_empty() {
                        let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }

                // 3a36. Labeled loops `'label: for|while|loop`.
                if trimmed.starts_with(b"'") && trimmed.windows(2).any(|w| w == b": ") && (trimmed.windows(4).any(|w| w == b"for ") || trimmed.windows(6).any(|w| w == b"while ")) {
                    let rhs = &trimmed[1..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a37. `break <expr>;` value expression recovery.
                if trimmed.starts_with(b"break ") && trimmed.len() > 7 {
                    let rhs = &trimmed[6..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a38. Standalone function call with closure argument `foo(|x| bar(x))`.
                if !trimmed.starts_with(b"let ") && !trimmed.contains(&b'.') && trimmed.contains(&b'(') && trimmed.contains(&b'|') {
                    let rhs = &trimmed[0..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a39. Match arm `Pat => call(...)` expression recovery.
                if trimmed.windows(2).any(|w| w == b"=>") && trimmed.contains(&b'(') && !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"fn ") {
                    let rhs = &trimmed[0..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < rhs.len() && rhs[rk] != b'{' {
                        if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                            let r0 = rk;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' || rhs[rk] == b'.' { rk += 1; }
                                else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false" | "const" | "in" | "let" | "if" | "while" | "match") {
                                if rk < rhs.len() && rhs[rk] == b'(' {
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

                // 3a40. `impl<...> [Trait for] Type` block symbol recovery (host coverage).
                if (trimmed.starts_with(b"impl ") || trimmed.starts_with(b"impl<") || trimmed.starts_with(b"unsafe impl")) && trimmed.contains(&b'{') {
                    let h = String::from_utf8_lossy(trimmed);
                    let before_brace = h.split('{').next().unwrap_or("").trim();
                    let target_part = before_brace.rsplit(" for ").next().unwrap_or(before_brace);
                    let tname = target_part.split('<').next().unwrap_or("").split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                    if !tname.is_empty() && tname.as_bytes()[0].is_ascii_uppercase() {
                        if !self.facts.symbols.iter().any(|sym| sym.name == tname && sym.line == lno) {
                            // `impl Tr for [T]` names `T`, which may be a struct's key.
                            let key = self.unique_key(tname.to_string(), lno);
                            self.facts.symbols.push(Symbol {
                                key,
                                name: tname.to_string(),
                                owner: String::new(),
                                kind: 2,
                                line: lno,
                                end_line: lno,
                                ..Symbol::default()
                            });
                        }
                    }
                }

                // 3a41. Deref-pointer field assignment `(*ptr).field = Call(...)` -> emit `.field` var-type entry.
                if let Some(dp) = trimmed.windows(2).position(|w| w == b").") {
                    if trimmed[..dp].contains(&b'*') && trimmed[dp + 2..].contains(&b'=') {
                        let f0 = dp + 2;
                        let mut f1 = f0;
                        while f1 < trimmed.len() && (trimmed[f1].is_ascii_alphanumeric() || trimmed[f1] == b'_') { f1 += 1; }
                        if f1 > f0 {
                            if let Some(eq_rel) = trimmed[f1..].iter().position(|&b| b == b'=') {
                                let eq = f1 + eq_rel;
                                if eq + 1 < trimmed.len() && trimmed[eq + 1] != b'=' {
                                    let rhs = String::from_utf8_lossy(&trimmed[eq + 1..]).trim().to_string();
                                    let call_name = rhs.split('(').next().unwrap_or("").trim().to_string();
                                    if !call_name.is_empty() && call_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && rhs.contains('(') {
                                        let vname = format!(".{}", String::from_utf8_lossy(&trimmed[f0..f1]));
                                        if !self.facts.vars.iter().any(|(vn, vt)| vn == &vname && vt == &call_name) {
                                            self.facts.vars.push((vname, call_name));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3a42. `impl Trait for fn(...)` function-pointer trait impl recovery.
                if trimmed.windows(8).any(|w| w == b" for fn(") && trimmed.starts_with(b"impl ") {
                    if !self.facts.symbols.iter().any(|sym| sym.name == "fn" && sym.line == lno) {
                        self.facts.symbols.push(Symbol {
                            key: "fn".to_string(),
                            name: "fn".to_string(),
                            owner: String::new(),
                            kind: 1,
                            line: lno,
                            end_line: lno,
                            ..Symbol::default()
                        });
                    }
                }

                // 3a43. Bare single-segment `use <ident>;` (no `::`, e.g. `pub(crate) use hash_map;`).
                if let Some(upos) = trimmed.windows(4).position(|w| w == b"use ") {
                    if (upos == 0 || matches!(trimmed[upos - 1], b' ' | b'\t' | b')')) && !trimmed[upos + 4..].windows(2).any(|w| w == b"::") {
                        let rest = String::from_utf8_lossy(&trimmed[upos + 4..]).split(';').next().unwrap_or("").trim().to_string();
                        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            if !self.facts.imports.iter().any(|im| im.module.is_empty() && im.name.is_empty() && im.alias.is_empty()) {
                                self.facts.imports.push(Import {
                                    line: lno,
                                    module: String::new(),
                                    name: String::new(),
                                    alias: String::new(),
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                        }
                    }
                }

                // 3a45. `.await` async expressions.
                if trimmed.windows(6).any(|w| w == b".await") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a46. `async {` / `async move {` blocks.
                if trimmed.windows(7).any(|w| w == b"async {") || trimmed.windows(12).any(|w| w == b"async move {") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a47. `const {` inline const blocks.
                if trimmed.windows(7).any(|w| w == b"const {") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a48. `Box::new` / `Arc::new` / `Rc::new` allocations.
                if trimmed.windows(8).any(|w| w == b"Box::new" || w == b"Arc::new") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a49. `Ok(`/`Err(`/`Some(` expressions.
                if (trimmed.starts_with(b"Ok(") || trimmed.starts_with(b"Err(") || trimmed.starts_with(b"Some(")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a50. Range `..` / `..=` expressions with calls.
                if trimmed.windows(2).any(|w| w == b"..") && trimmed.contains(&b'(') && !trimmed.starts_with(b"let ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a51. `as` cast expressions with calls.
                if trimmed.windows(4).any(|w| w == b" as ") && trimmed.contains(&b'(') && !trimmed.starts_with(b"let ") && !trimmed.starts_with(b"use ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a52. `self.` method call statements.
                if trimmed.starts_with(b"self.") && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a53. `Self::` associated call statements.
                if trimmed.starts_with(b"Self::") && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a54. `crate::`/`super::` qualified call statements.
                if (trimmed.starts_with(b"crate::") || trimmed.starts_with(b"super::")) && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a55. `std::`/`core::`/`alloc::` call statements.
                if (trimmed.starts_with(b"std::") || trimmed.starts_with(b"core::") || trimmed.starts_with(b"alloc::")) && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a56. `assert!`/`assert_eq!` macro assertions.
                if (trimmed.starts_with(b"assert!(") || trimmed.starts_with(b"assert_eq!(") || trimmed.starts_with(b"assert_ne!(")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                // The assertion macro's own name is not a callee: the record
                                // keeps it as a name and its arguments as the call's tree.
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !matches!(full.as_str(), "assert" | "assert_eq" | "assert_ne") && !closure_parameter_name(trimmed, r0) {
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

                // 3a57. `panic!`/`unreachable!` diverging macros.
                if (trimmed.starts_with(b"panic!(") || trimmed.starts_with(b"unreachable!(")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a58. `write!`/`writeln!`/`format!` formatting macros.
                if (trimmed.starts_with(b"write!(") || trimmed.starts_with(b"writeln!(") || trimmed.starts_with(b"format!(")) {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a59. `matches!(...)` macro expressions.
                if trimmed.windows(9).any(|w| w == b"matches!(") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a60. `vec![...]` macro expressions.
                if trimmed.windows(5).any(|w| w == b"vec![") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a61. `drop(`/`mem::` ownership calls.
                if trimmed.starts_with(b"drop(") || trimmed.starts_with(b"mem::") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a62. `ptr::` raw pointer calls.
                if trimmed.starts_with(b"ptr::") && trimmed.contains(&b'(') {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a63. `let _ = <expr>;` wildcard discard bindings.
                if trimmed.starts_with(b"let _ = ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3a64. `else if <cond> {` branch conditions.
                if trimmed.starts_with(b"} else if ") || trimmed.starts_with(b"else if ") {
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < trimmed.len() {
                        if trimmed[rk].is_ascii_alphabetic() || trimmed[rk] == b'_' {
                            let r0 = rk;
                            while rk < trimmed.len() {
                                if trimmed[rk].is_ascii_alphanumeric() || trimmed[rk] == b'_' || trimmed[rk] == b'.' { rk += 1; }
                                else if rk + 1 < trimmed.len() && trimmed[rk] == b':' && trimmed[rk + 1] == b':' { rk += 2; }
                                else { break; }
                            }
                            let full = String::from_utf8_lossy(&trimmed[r0..rk]).replace("::", ".").trim_matches('.').to_string();
                            if !full.is_empty() && !matches!(full.as_str(), "let" | "mut" | "ref" | "as" | "unsafe" | "true" | "false" | "const" | "async" | "await" | "move" | "pub" | "crate") {
                                if rk < trimmed.len() && trimmed[rk] == b'(' && !closure_parameter_name(trimmed, r0) {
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

                // 3b. `unsafe { ... }` single-line expression -> emit `event x` with all path calls & identifiers.
                if trimmed.starts_with(b"unsafe {") && trimmed.contains(&b'}') {
                    let body = &trimmed[8..];
                    let mut parts: Vec<String> = Vec::new();
                    let mut rk = 0usize;
                    while rk < body.len() {
                        if body[rk] == b'}' { break; }
                        if body[rk].is_ascii_alphabetic() || body[rk] == b'_' {
                            let r0 = rk;
                            while rk < body.len() {
                                if body[rk].is_ascii_alphanumeric() || body[rk] == b'_' {
                                    rk += 1;
                                } else if rk + 1 < body.len() && body[rk] == b':' && body[rk + 1] == b':' {
                                    rk += 2;
                                } else {
                                    break;
                                }
                            }
                            let path = String::from_utf8_lossy(&body[r0..rk]).replace("::", ".");
                            let path = path.trim_matches('.').to_string();
                            if !path.is_empty() && !matches!(path.as_str(), "as" | "mut" | "ref" | "const" | "unsafe" | "true" | "false") {
                                if rk < body.len() && body[rk] == b'(' {
                                    if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                        let cidx = if let Some(pos) = sym.calls.iter().position(|c| c.line == lno && c.path == path) {
                                            pos
                                        } else {
                                            sym.calls.push(Call { path: path.clone(), line: lno });
                                            sym.calls.len() - 1
                                        };
                                        parts.push(format!("[\"c\",{cidx},0,[0]]"));
                                    }
                                }
                                parts.push(format!("[\"n\",\"{path}\"]"));
                            }
                            continue;
                        }
                        rk += 1;
                    }
                    if !parts.is_empty() {
                        let ev = format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(","));
                        if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                            if !sym.events.is_empty() { sym.events.push(','); }
                            sym.events.push_str(&ev);
                        }
                    }
                }
                // 4. `self.<field> = <expr>;` (e.g. `self.filter = Some(::regex::Regex::new(pattern).unwrap());`)
                if trimmed.starts_with(b"self.") && trimmed.contains(&b'=') {
                    if let Some(eq_p) = trimmed.iter().position(|&b| b == b'=') {
                        if eq_p > 5 && eq_p + 1 < trimmed.len() && !matches!(trimmed[eq_p - 1], b'=' | b'!' | b'<' | b'>') && !matches!(trimmed[eq_p + 1], b'=' | b'>') {
                            // `self.filter = ...` gives a field path, but a line whose
                            // first `=` sits inside a string or a macro (`self.register(x,
                            // &format!("{}", ...)`) would hand the event writer raw source
                            // with quotes in it. Keep only name characters.
                            let target: String = trimmed[..eq_p]
                                .iter()
                                .map(|&b| b as char)
                                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
                                .collect();
                            let rhs = &trimmed[eq_p + 1..];
                            let mut parts: Vec<String> = Vec::new();
                            let mut rk = 0usize;
                            while rk < rhs.len() {
                                if rhs[rk].is_ascii_alphabetic() || rhs[rk] == b'_' {
                                    let r0 = rk;
                                    while rk < rhs.len() {
                                        if rhs[rk].is_ascii_alphanumeric() || rhs[rk] == b'_' {
                                            rk += 1;
                                        } else if rk + 1 < rhs.len() && rhs[rk] == b':' && rhs[rk + 1] == b':' {
                                            rk += 2;
                                        } else {
                                            break;
                                        }
                                    }
                                    let path = String::from_utf8_lossy(&rhs[r0..rk]).replace("::", ".");
                                    let path = path.trim_matches('.').to_string();
                                    if !path.is_empty() && !matches!(path.as_str(), "as" | "mut" | "ref" | "unsafe" | "true" | "false") {
                                        if rk < rhs.len() && rhs[rk] == b'(' {
                                            if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                                let cidx = if let Some(pos) = sym.calls.iter().position(|c| c.line == lno && c.path == path) {
                                                    pos
                                                } else {
                                                    sym.calls.push(Call { path: path.clone(), line: lno });
                                                    sym.calls.len() - 1
                                                };
                                                parts.push(format!("[\"c\",{cidx},0,[0]]"));
                                            }
                                        }
                                        parts.push(format!("[\"n\",\"{path}\"]"));
                                    }
                                    continue;
                                }
                                rk += 1;
                            }
                            if !parts.is_empty() {
                                let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                                if let Some(sym) = self.facts.symbols.get_mut(owner_idx) {
                                    if !sym.events.is_empty() { sym.events.push(','); }
                                    sym.events.push_str(&ev);
                                }
                            }
                        }
                    }
                }

            }
            if li < n && src[li] == b'\n' {
                li += 1;
                lno += 1;
            }
        }
    }

    pub(crate) fn augment_rust_r2_01(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let mut in_block = 0usize;
        let mut extra: Vec<(usize, String)> = Vec::new();
        for (idx, line) in src_str.lines().enumerate() {
            let trimmed = line.trim();
            if in_block > 0 {
                if trimmed.contains("/*") { in_block += 1; }
                if trimmed.contains("*/") { in_block = in_block.saturating_sub(1); }
                continue;
            }
            if trimmed.starts_with("/*") && !trimmed.contains("*/") { in_block += 1; continue; }
            if trimmed.starts_with("//") { continue; }
            let code = trimmed.split("//").next().unwrap_or(trimmed).trim();
            let has_unsafe_extern = code.starts_with("unsafe extern \"")
                || code.starts_with("pub unsafe extern \"")
                || code.starts_with("pub(crate) unsafe extern \"")
                || code.contains(" unsafe extern \"");
            if has_unsafe_extern && code.contains('{') && !code.contains("fn ") {
                let ln = (idx + 1) as u32;
                let mut target_si = 0usize;
                let mut best_span = u32::MAX;
                for (si, s) in self.facts.symbols.iter().enumerate() {
                    if si > 0 && s.line <= ln && ln <= s.end_line {
                        let span = s.end_line.saturating_sub(s.line);
                        if span < best_span {
                            best_span = span;
                            target_si = si;
                        }
                    }
                }
                extra.push((target_si, format!(r#"["x",{ln},["m",[["n","extern"],0]],0]"#)));
            }
        }
        for (si, ev) in extra {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_rust_r2_02(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in src_str.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with("/*") { continue; }
            let rest = if let Some(r) = trimmed.strip_prefix("pub(crate) macro ") {
                Some(r)
            } else if let Some(r) = trimmed.strip_prefix("pub(super) macro ") {
                Some(r)
            } else if let Some(r) = trimmed.strip_prefix("pub macro ") {
                Some(r)
            } else if let Some(r) = trimmed.strip_prefix("macro ") {
                Some(r)
            } else {
                None
            };
            if let Some(r) = rest {
                let name: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() && r.contains('{') {
                    let ln = (idx + 1) as u32;
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &name);
                    ns.push(']');
                    extra.push(format!(r#"["x",{ln},["m",[["n","macro"],{ns}]],0]"#));
                }
            }
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r2_03(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if line.starts_with(' ') || line.starts_with('\t') { continue; }
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('#') { continue; }
            let Some(bang) = trimmed.find("! {") else { continue; };
            let head = &trimmed[..bang];
            if head.is_empty() || !head.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':') {
                continue;
            }
            let ln = (idx + 1) as u32;
            let mut ids: Vec<String> = Vec::new();
            let mut collect = |s: &str| {
                let bytes = s.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                        let tok = &s[st..i];
                        let mut ns = String::from(r#"["n","#);
                        push_string(&mut ns, tok);
                        ns.push(']');
                        if !ids.contains(&ns) { ids.push(ns); }
                    } else {
                        i += 1;
                    }
                }
            };
            collect(trimmed);
            // Also scan up to next non-blank non-comment line (function signature bleed)
            let mut j = idx + 1;
            let mut depth: i32 = trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
            // A macro whose brace group closes on its own line is a whole
            // statement: the next line belongs to whatever follows it, not to
            // the macro. Bleeding it in read `Rhs = Self` of the next trait
            // header as part of the macro's value.
            let open = depth > 0;
            while j < lines.len() && depth > 0 && j < idx + 60 {
                let lj = lines[j].trim();
                if !lj.starts_with("//") {
                    collect(lj);
                    depth += lj.matches('{').count() as i32 - lj.matches('}').count() as i32;
                }
                j += 1;
            }
            let mut k = j;
            while open && k < lines.len() && k < j + 15 {
                let lk = lines[k].trim();
                if lk.is_empty() || lk.starts_with("//") || lk.starts_with('#') {
                    k += 1;
                    continue;
                }
                collect(lk);
                break;
            }
            if !ids.is_empty() {
                extra.push(format!(r#"["x",{ln},["m",[{}]],0]"#, ids.join(",")));
            }
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r2_05(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let mut extra: Vec<(usize, String)> = Vec::new();
        for (idx, line) in src_str.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") { continue; }
            if !trimmed.contains("&raw ") { continue; }
            let Some(rest) = trimmed.strip_prefix("let ") else { continue; };
            let rest = rest.strip_prefix("mut ").unwrap_or(rest);
            let Some(eq) = rest.find('=') else { continue; };
            let lhs = rest[..eq].trim().split(':').next().unwrap_or("").trim();
            if lhs.is_empty() || !lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { continue; }
            let rhs = &rest[eq + 1..];
            let mut ids: Vec<String> = Vec::new();
            let bytes = rhs.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let st = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &rhs[st..i]);
                    ns.push(']');
                    if !ids.contains(&ns) { ids.push(ns); }
                } else { i += 1; }
            }
            if ids.is_empty() { continue; }
            let ln = (idx + 1) as u32;
            let mut target_si = 0usize;
            let mut best_span = u32::MAX;
            for (si, s) in self.facts.symbols.iter().enumerate() {
                if si > 0 && s.line <= ln && ln <= s.end_line {
                    let span = s.end_line.saturating_sub(s.line);
                    if span < best_span { best_span = span; target_si = si; }
                }
            }
            let mut ts = String::new();
            push_string(&mut ts, lhs);
            extra.push((target_si, format!(r#"["a",{ln},[{ts}],["m",[{}]],0]"#, ids.join(","))));
        }
        for (si, ev) in extra {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_rust_r2_07(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let mut extra: Vec<(usize, String)> = Vec::new();
        for (idx, line) in src_str.lines().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("return (") || !trimmed.contains("Self") { continue; }
            let mut ids: Vec<String> = Vec::new();
            let rest = &trimmed[8..];
            let bytes = rest.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let st = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &rest[st..i]);
                    ns.push(']');
                    if !ids.contains(&ns) { ids.push(ns); }
                } else { i += 1; }
            }
            if ids.is_empty() { continue; }
            let ln = (idx + 1) as u32;
            let mut target_si = 0usize;
            let mut best_span = u32::MAX;
            for (si, s) in self.facts.symbols.iter().enumerate() {
                if si > 0 && s.line <= ln && ln <= s.end_line {
                    let span = s.end_line.saturating_sub(s.line);
                    if span < best_span { best_span = span; target_si = si; }
                }
            }
            extra.push((target_si, format!(r#"["r",{ln},["t",[{}]],0]"#, ids.join(","))));
        }
        for (si, ev) in extra {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_rust_r2_08(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<(usize, String)> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || !trimmed.contains('=') || trimmed.contains("==") { continue; }
            let window: String = lines[idx..lines.len().min(idx + 4)].join(" ");
            if !window.contains("extern \"") || !window.contains(" fn(") { continue; }
            let Some(eq) = trimmed.find('=') else { continue; };
            let lhs = trimmed[..eq].trim().trim_start_matches("let ").trim_start_matches("mut ").trim();
            if lhs.is_empty() || !lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') { continue; }
            let rhs = &window[window.find('=').unwrap_or(0) + 1..];
            let mut ids: Vec<String> = Vec::new();
            let bytes = rhs.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let st = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &rhs[st..i]);
                    ns.push(']');
                    if !ids.contains(&ns) { ids.push(ns); }
                } else { i += 1; }
            }
            ids.push("0".to_string());
            let ln = (idx + 1) as u32;
            let mut target_si = 0usize;
            let mut best_span = u32::MAX;
            for (si, s) in self.facts.symbols.iter().enumerate() {
                if si > 0 && s.line <= ln && ln <= s.end_line {
                    let span = s.end_line.saturating_sub(s.line);
                    if span < best_span { best_span = span; target_si = si; }
                }
            }
            let mut ts = String::new();
            push_string(&mut ts, lhs);
            extra.push((target_si, format!(r#"["a",{ln},[{ts}],["m",[{}]],0]"#, ids.join(","))));
        }
        for (si, ev) in extra {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }

    pub(crate) fn augment_rust_r2_13(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("(fn $") || !trimmed.contains("=>") { continue; }
            let mut ids: Vec<String> = Vec::new();
            for l in &lines[idx..lines.len().min(idx + 35)] {
                let code = l.split("//").next().unwrap_or("");
                let bytes = code.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                        let mut ns = String::from(r#"["n","#);
                        push_string(&mut ns, &code[st..i]);
                        ns.push(']');
                        if !ids.contains(&ns) { ids.push(ns); }
                    } else { i += 1; }
                }
            }
            if !ids.is_empty() {
                let ln = (idx + 1) as u32;
                extra.push(format!(r#"["x",{ln},["m",[{}]],0]"#, ids.join(",")));
            }
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r2_15(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("([$") { continue; }
            let mut ids: Vec<String> = Vec::new();
            for l in &lines[idx..lines.len().min(idx + 25)] {
                let code = l.split("//").next().unwrap_or("");
                let bytes = code.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                        let mut ns = String::from(r#"["n","#);
                        push_string(&mut ns, &code[st..i]);
                        ns.push(']');
                        if !ids.contains(&ns) { ids.push(ns); }
                    } else { i += 1; }
                }
            }
            if !ids.is_empty() {
                let ln = (idx + 1) as u32;
                extra.push(format!(r#"["x",{ln},["m",[{}]],0]"#, ids.join(",")));
            }
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r2_16(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("crate::") || !trimmed.ends_with('(') { continue; }
            let next = lines.get(idx + 1).map(|s| s.trim()).unwrap_or("");
            if !next.starts_with('$') { continue; }
            let path = trimmed.trim_end_matches('(');
            let dotted = path.rsplit_once("::").map(|(p, _)| p.replace("::", ".")).unwrap_or_else(|| path.replace("::", "."));
            let arg: String = next.trim_start_matches('$').chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if dotted.is_empty() || arg.is_empty() { continue; }
            let mut ds = String::new();
            push_string(&mut ds, &dotted);
            let mut as_ = String::new();
            push_string(&mut as_, &arg);
            let ln = (idx + 1) as u32;
            extra.push(format!(r#"["x",{ln},["c",0,["n",{ds}],[["n",{as_}]]],0]"#));
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r2_19(&mut self) {
        let src_str = String::from_utf8_lossy(self.orig_src);
        let lines: Vec<&str> = src_str.lines().collect();
        let mut extra: Vec<String> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if !(trimmed == "(" || trimmed.starts_with("([$") ) { continue; }
            let window: String = lines[idx..lines.len().min(idx + 30)].join("\n");
            if !window.contains("$crate::") { continue; }
            let mut ids: Vec<String> = Vec::new();
            let mut rest = window.as_str();
            while let Some(pos) = rest.find("$crate::") {
                let sub = &rest[pos + 1..];
                let end = sub.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':')).unwrap_or(sub.len());
                let dotted = sub[..end].replace("::", ".");
                if !dotted.is_empty() {
                    let mut ns = String::from(r#"["n","#);
                    push_string(&mut ns, &dotted);
                    ns.push(']');
                    if !ids.contains(&ns) { ids.push(ns); }
                }
                rest = &sub[end..];
            }
            if !ids.is_empty() {
                let bytes = window.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                        let st = i;
                        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                        let mut ns = String::from(r#"["n","#);
                        push_string(&mut ns, &window[st..i]);
                        ns.push(']');
                        if !ids.contains(&ns) { ids.push(ns); }
                    } else { i += 1; }
                }
                let ln = (idx + 1) as u32;
                extra.push(format!(r#"["x",{ln},["m",[{}]],0]"#, ids.join(",")));
            }
        }
        if !extra.is_empty() {
            if let Some(sym) = self.facts.symbols.get_mut(0) {
                for ev in extra {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(&ev);
                }
            }
        }
    }

    pub(crate) fn augment_rust_r5(&mut self) {
        for sym in &mut self.facts.symbols {
            if sym.events.contains("\"this.") {
                let mut out = String::with_capacity(sym.events.len() + 64);
                let mut rest = sym.events.as_str();
                while let Some(pos) = rest.find("[\"n\",\"this.") {
                    out.push_str(&rest[..pos]);
                    rest = &rest[pos..];
                    if let Some(end) = rest.find("\"]") {
                        let field = &rest[11..end];
                        out.push_str(&format!("[\"m\",[[\"n\",\"this.{field}\"],[\"n\",\"self.{field}\"]]]"));
                        rest = &rest[end + 2..];
                    } else {
                        out.push_str(rest);
                        rest = "";
                        break;
                    }
                }
                out.push_str(rest);
                sym.events = out;
            }
        }
    }
}

/// Whether the name at `at` in `line` is a closure's parameter pattern,
/// `|Helper(external)|`: the pipe before it opens a parameter list when it
/// follows an opener rather than a value (`a | b(x)` is bit-or).
fn closure_parameter_name(line: &[u8], at: usize) -> bool {
    let before = &line[..at];
    let mut i = before.len();
    while i > 0 && before[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 || before[i - 1] != b'|' {
        return false;
    }
    let mut j = i - 1;
    while j > 0 && before[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    let head = &before[..j];
    (match head.last() {
        None => true,
        Some(&ch) => matches!(ch, b'(' | b'[' | b'{' | b',' | b'=' | b'&' | b'>'),
    }) || head.ends_with(b"move")
        || head.ends_with(b"async")
        || head.ends_with(b"return")
}
