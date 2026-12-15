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
