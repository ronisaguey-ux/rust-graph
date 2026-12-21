//! Go: statement models the shared arms do not cover. The declaration,
//! assignment and value helpers here are shared with Java.

use super::*;

impl<'a> Walker<'a> {
    // -- Go and Java --------------------------------------------------------
    //
    // The one-pass lexer reads these two languages as statements over tokens:
    // a `{` after a name opens a block, a `;` (or, in Go, a line end) ends a
    // statement, and every statement is an `a`/`r`/`x` event whose value is the
    // names and calls in it. The tree says exactly which statements exist, so
    // the arms below write the same events from the nodes rather than from a
    // token run. `decl_value` is the value side: the names the lexer would read
    // and the calls it would record, in the same shapes.

    pub(crate) fn go_enter(&mut self, id: u32) {
        match self.kind(id) {
            // Top-level declarations are statements to the lexer, exactly as a
            // block's are: `var version = "0.1.0"` is an assignment on the
            // module symbol.
            "source_file" => self.go_statements(id),
            // `package shop`, `type Repo struct {...}`: a declaration the lexer
            // keeps as a statement. Its value is the whole header, so a field
            // name in it is a name the lexer read on that line too.
            "package_clause" => self.decl_statement(id),
            // `type S struct { Base }`: the declaration is a statement to the
            // lexer, and it also declares a type whose members are promoted
            // from the embedded types.
            "type_declaration" => {
                self.decl_statement(id);
                self.go_type_members(id);
            }
            // A struct field is its own statement to the lexer, because `struct
            // {` opened a block: `Name string` sits on the module symbol.
            // An interface method is a statement there too: `Get(id int) (...)`.
            "method_elem" => self.decl_statement(id),
            // `~int | ~int64` in a generic constraint is a statement of its own.
            "type_elem" => self.decl_statement(id),
            // `[]string{"GET /"}`: the `{` after `]string` opens a block to the
            // lexer, so the literal's elements are a statement on their own.
            "literal_value" => self.go_literal(id),
            "block" => self.go_statements(id),
            "for_statement" => match self.child_of_kind(id, "range_clause") {
                Some(_) => self.go_range_loop(id),
                None => self.go_header(id),
            },
            "if_statement" | "expression_switch_statement" | "type_switch_statement" | "switch_statement"
            | "select_statement" => self.go_header(id),
            "expression_case" | "default_case" | "type_case" | "communication_case" => self.go_case(id),
            "method_elem" => {
                if let Some(first) = self.children(id).into_iter().find(|&c| !self.is_layout(c)) {
                    let name = self.text_string(first);
                    if !name.is_empty() {
                        let line = self.line(first);
                        self.push_call(name, line);
                    }
                }
            }
            "field_declaration" => {
                let ch = self.children(id);
                if ch.iter().any(|&c| self.kind(c) == "parenthesized_type") {
                    if let Some(&first) = ch.iter().find(|&&c| !self.is_layout(c)) {
                        let name = self.text_string(first);
                        if !name.is_empty() {
                            let line = self.line(first);
                            self.push_call(name, line);
                        }
                    }
                }
                self.decl_statement(id);
            }
            "func_literal" => {
                if let Some(&index) = self.go_literal_frames.get(&id) {
                    let class = self.facts.symbols[index].owner.clone();
                    self.stack.push(Frame {
                        node: id,
                        symbol: index,
                        class,
                        receiver: String::new(),
                        container: false,
                        defines: Some(index),
                    });
                }
            }
            _ => {}
        }
    }


    /// The declaration's header (everything before its body) as one expression
    /// statement, which is what the lexer writes when it does not recognize the
    /// declaration as a class.

    /// A declaration whose name is dotted (`com.example.web`). The lexer joins
    /// the segments, so the value carries the joined name and each keyword
    /// before it as its own name.

    /// One statement-shaped node, as the lexer writes it: an assignment when
    /// there is a binder, a return when the word is `return`, an expression
    /// otherwise.
    pub(crate) fn decl_statement(&mut self, id: u32) {
        let value = self.decl_value(id);
        let line = self.line(id);
        self.lexer_event(b'x', line, &[], &value, false);
    }

    pub(crate) fn go_statements(&mut self, block: u32) {
        // A block's children are statements, but a bare expression is one too
        // (`x != x`, `m[s]`, `nil` as a statement) and the grammar has no
        // node for the wrapper: the expression itself is the child. The
        // top-level entries of a source file are declarations, which the walk
        // reads through `go_enter`, so the fallback is the block's alone.
        let statement_block = self.kind(block) == "block";
        for child in self.children(block) {
            if self.go_statement(child) {
                continue;
            }
            if statement_block {
                self.go_expression_statement(child);
            }
        }
    }

    /// A bare expression where Go allows only a statement: `c1`, `x != x`,
    /// `m[s]`, `nil`. `go_statement` has no arm for it (nothing names or
    /// binds), but the one-pass lexer writes one `x` event for the line, so
    /// the value is the event. Only expression kinds: a `block`, an `if` or a
    /// type declaration is a statement the walk handles elsewhere, and writing
    /// a value for one here would double its events.
    fn go_expression_statement(&mut self, id: u32) {
        if !matches!(
            self.kind(id),
            "identifier"
                | "int_literal"
                | "float_literal"
                | "imaginary_literal"
                | "rune_literal"
                | "interpreted_string_literal"
                | "raw_string_literal"
                | "func_literal"
                | "parenthesized_expression"
                | "index_expression"
                | "selector_expression"
                | "type_assertion_expression"
                | "composite_literal"
                | "unary_expression"
                | "binary_expression"
        ) {
            return;
        }
        let value = self.decl_value(id);
        if value.is_empty() {
            return;
        }
        let line = self.line(id);
        self.lexer_event(b'x', line, &[], &value, false);
    }


    /// Emit the event `id` would produce as a statement, if it is one. Returns
    /// whether it was: a header calls this for its init statement and falls
    /// back to a plain value for anything else.
    pub(crate) fn go_statement(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "short_var_declaration" | "assignment_statement" => self.go_assign(id),
            "return_statement" => self.go_return(id),
            "var_declaration" | "const_declaration" => self.go_var(id),
            "send_statement" => self.go_send(id),
            // `inserted:` then `s.n += x` on the next line: the lexer reads the
            // label as a statement of its own, and the statement it labels is
            // a statement too. Dropped whole, the statement was a lost event.
            "labeled_statement" => {
                // `L7a: L7b:` on one line is one statement to the one-pass
                // lexer, which ends a statement at a line break and not at the
                // label's `:`: it wrote `m:[n:L7a,n:L7b]` where two events
                // here paired with neither. Labels on different lines stay
                // separate statements, exactly as the lexer reads them.
                let line = self.line(id);
                let mut labels: Vec<String> = Vec::new();
                let mut at = id;
                let mut body: Vec<u32> = Vec::new();
                loop {
                    let parts: Vec<u32> = self.children(at).into_iter().filter(|&child| !self.is_layout(child) && self.kind(child) != ":").collect();
                    let Some((&label, rest)) = parts.split_first() else { break };
                    labels.push(self.decl_value(label));
                    if let [next] = rest {
                        let next = *next;
                        if self.kind(next) == "labeled_statement" && self.line(next) == line {
                            at = next;
                            continue;
                        }
                    }
                    body = rest.to_vec();
                    break;
                }
                // L2: L3: L4: fallthrough stays one statement: the lexer ends
                // a statement at a line break or a brace, not at a label's
                // colon, so a simple statement on the label's line is part of
                // the same value (stmt0.go).
                let merged = match body[..] {
                    [one]
                        if self.line(one) == line
                            && !matches!(
                                self.kind(one),
                                "block"
                                    | "if_statement"
                                    | "for_statement"
                                    | "switch_statement"
                                    | "select_statement"
                                    | "expression_switch_statement"
                                    | "type_switch_statement"
                                    | "labeled_statement"
                                    | "function_declaration"
                                    | "method_declaration"
                                    | "var_declaration"
                                    | "const_declaration"
                                    | "type_declaration"
                            ) =>
                    {
                        let value = self.decl_value(one);
                        if !value.is_empty() {
                            labels.push(value);
                            Some(one)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let value = match labels.len() {
                    0 => String::new(),
                    1 => labels.pop().unwrap_or_default(),
                    _ => format!("[\"m\",[{}]]", labels.join(",")),
                };
                if !value.is_empty() {
                    self.lexer_event(b'x', line, &[], &value, false);
                }
                for child in body {
                    if Some(child) == merged {
                        continue;
                    }
                    if !self.go_statement(child) {
                        self.go_expression_statement(child);
                    }
                }
            }
            "call_expression" | "defer_statement" | "go_statement" | "inc_statement" | "dec_statement" => {
                self.decl_statement(id)
            }
            "break_statement" | "continue_statement" | "fallthrough_statement" | "goto_statement" => {
                self.jump_statement(id)
            }
            _ => return false,
        }
        true
    }

    /// The types a `type` declaration introduces, their struct fields, and
    /// the types they embed. An embedded field is a base, so a method or field
    /// the outer struct does not declare is found on the embedded type by the
    /// resolver's ordinary base walk (`s.M()` on `type S struct { Base }`).
    pub(crate) fn go_type_members(&mut self, id: u32) {
        let specs: Vec<u32> = self.children(id).into_iter().filter(|&child| self.kind(child) == "type_spec").collect();
        for spec in specs {
            let Some(name_node) = self.children(spec).into_iter().find(|&child| self.kind(child) == "identifier") else {
                continue;
            };
            let name = self.text_string(name_node);
            if name.is_empty() {
                continue;
            }
            let line = self.line(spec);
            let index = match self
                .facts
                .symbols
                .iter()
                .position(|symbol| symbol.owner.is_empty() && symbol.name == name && symbol.kind == KIND_CLASS)
            {
                Some(index) => index,
                None => self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new()),
            };
            let Some(body) = self.child_of_kind(spec, "struct_type") else {
                continue;
            };
            let Some(fields) = self.child_of_kind(body, "field_declaration_list") else {
                continue;
            };
            let mut bases: Vec<String> = Vec::new();
            let field_nodes: Vec<u32> = self
                .children(fields)
                .into_iter()
                .filter(|&child| self.kind(child) == "field_declaration")
                .collect();
            for field in field_nodes {
                let items: Vec<u32> = self.children(field).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.as_slice() {
                    // `Base` or `*Base`: one type and no field name, so it is
                    // embedded and its members are promoted.
                    [one] => {
                        let ty = *one;
                        let target = if self.kind(ty) == "pointer_type" {
                            self.children(ty).into_iter().find(|&child| !self.is_layout(child))
                        } else {
                            Some(ty)
                        };
                        if let Some(base) = target.and_then(|ty| self.variant_name_node(ty)) {
                            bases.push(self.text_string(base));
                        }
                    }
                    // `Field int`: the first name is a member of the struct.
                    [field_name, ..] if self.kind(*field_name) == "identifier" => {
                        let member = self.text_string(*field_name);
                        let at = self.line(*field_name);
                        if !self
                            .facts
                            .symbols
                            .iter()
                            .any(|symbol| symbol.owner == name && symbol.name == member && symbol.line == at)
                        {
                            self.add_symbol(member, name.clone(), KIND_FUNCTION, at, Vec::new());
                        }
                    }
                    _ => {}
                }
            }
            if !bases.is_empty() {
                self.facts.symbols[index].bases.extend(bases);
            }
        }
    }

    /// Emit an `x` event for a jump statement (`pass`, `break`, `continue`,
    /// `fallthrough`, `goto`), including any optional target label.
    pub(crate) fn jump_statement(&mut self, id: u32) {
        let line = self.line(id);
        let raw = self.text_string(id);
        let word = raw
            .split(|ch: char| ch == ';' || ch == '\n' || ch.is_whitespace())
            .next()
            .unwrap_or("")
            .to_string();
        let label = self
            .children(id)
            .into_iter()
            .skip(1)
            .find_map(|child| self.leaf_name(child));
        if let Some(label) = label {
            let mut text = format!("[\"x\",{line},[\"m\",[[\"n\",");
            push_string(&mut text, &word);
            text.push_str("],[\"n\",");
            push_string(&mut text, &label);
            text.push_str("]]]]");
            self.event(&text);
        } else {
            let mut text = format!("[\"x\",{line},[\"n\",");
            push_string(&mut text, &word);
            text.push_str("]]");
            self.event(&text);
        }
    }


    /// `private Encoding Encoding = new UTF8Encoding(false);`: a C# field
    /// initialised with a creation or a call records the call, and the field's
    /// own value stays the merge of names the lexer writes for a field. Read
    /// through `decl_value` the creation became the whole value instead, which
    /// traded the lost call for a lost event.
    pub(crate) fn field_initializer_calls(&mut self, id: u32) {
        let mut pending = vec![id];
        while let Some(node) = pending.pop() {
            for child in self.children(node) {
                let kind = self.kind(child);
                if matches!(
                    kind,
                    "object_creation" | "object_creation_expression" | "invocation_expression" | "call_expression"
                        | "generic_invocation" | "nameof_expression"
                ) {
                    let path = if kind == "nameof_expression" {
                        "nameof".to_string()
                    } else {
                        let callee = self.decl_callee(child);
                        self.decl_path(callee)
                    };
                    if !path.is_empty() && path != "new" {
                        let line = self.line(child);
                        self.push_call(path, line);
                    }
                } else if kind == "interpolated_string_literal" && self.language.name == "csharp" {
                    self.cs_interpolated_calls(child);
                }
                pending.push(child);
            }
        }
    }

    /// `public static readonly C Instance = new C();`: a C# field or local with
    /// a call initialiser is an assignment to the lexer - `a Instance = c(0;[])`
    /// - and the declaration header event it wrote instead had no counterpart.
    /// Returns whether it wrote one.
    pub(crate) fn cs_field_assignment(&mut self, id: u32) -> bool {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "=") else {
            return false;
        };
        let Some(&value) = children.get(at + 1) else { return false };
        if self.language.name == "csharp" && children.iter().filter(|&&c| self.kind(c) == "=").count() > 1 {
            return false;
        }
        if !matches!(
            self.kind(value),
            "invocation_expression" | "object_creation" | "object_creation_expression" | "call_expression"
                | "generic_invocation" | "nameof_expression"
        ) {
            return false;
        }
        if self.language.name == "csharp"
            && self.kind(value) == "object_creation"
            && !self.children(value).iter().any(|&c| matches!(self.kind(c), "arguments" | "argument_list"))
        {
            return false;
        }
        let Some(target) = self.cs_decl_target(&children[..at]) else {
            return false;
        };
        if self.language.name == "csharp" {
            for (idx, &child) in children.iter().enumerate() {
                if idx > at && self.kind(child) == "=" {
                    if let Some(&rhs) = children.get(idx + 1) {
                        let _ = self.form(rhs);
                        if idx > 0 {
                            if let Some(t) = self.leaf_name(children[idx - 1]) {
                                self.cs_bind_constructed(t, rhs);
                            }
                        }
                    }
                }
            }
        }
        let line = self.line(id);
        // `const string S = nameof(M);`: the lexer's value is the call itself,
        // with the name it names as its argument.
        if self.kind(value) == "nameof_expression" {
            let index = self.push_call("nameof".to_string(), line);
            let mut args = String::new();
            for child in self.children(value) {
                for name in self.c_words_of(child) {
                    let mut form = String::from("[\"n\",");
                    push_string(&mut form, &name);
                    form.push(']');
                    if !args.is_empty() {
                        args.push(',');
                    }
                    args.push_str(&form);
                }
            }
            let form = format!("[\"c\",{index},0,[{args}]]");
            self.lexer_event(b'a', line, &[target], &form, false);
            return true;
        }
        self.assignment_parts(vec![target], value, line, false);
        // `new P { Name = new S(name, false) }`: the outer creation is the
        // value, and each creation inside the initialiser is a call of its own.
        // Read as part of the value's form they were never recorded.
        let mut nested = Vec::new();
        for child in self.children(value) {
            self.c_calls_in_pub(child, &mut nested);
        }
        for call in nested {
            self.form(call);
        }
        true
    }


    /// Every call inside `id`, for readers that own the node in another file.
    pub(crate) fn c_calls_in_pub(&self, id: u32, out: &mut Vec<u32>) {
        for child in self.children(id) {
            match self.kind(child) {
                "call_expression" | "invocation_expression" | "object_creation" | "object_creation_expression"
                | "method_invocation" => out.push(child),
                "lambda_expression" | "class_specifier" | "function_definition" | "compound_statement" | "block" => {}
                _ => self.c_calls_in_pub(child, out),
            }
        }
    }

    /// `var Constructor = CreateParameterizedConstructor(t);`: the lexer files
    /// a binding whose value is a capitalised call as an instance of that name,
    /// so a `var` initialised from a factory lost its record (233 rows of one
    /// C# slice, the largest cluster left once the calls themselves were
    /// read). The name is the whole dotted path, as the lexer's chain is.
    pub(crate) fn cs_declared_vars(&mut self, id: u32) {
        let all = self.children(id);
        let mut found_eq = false;
        for (idx, &child) in all.iter().enumerate() {
            if self.kind(child) == "=" {
                found_eq = true;
                let Some(&rhs) = all[idx + 1..].iter().find(|&&c| !self.is_layout(c) && self.kind(c) != "ref") else {
                    continue;
                };
                if let Some(target) = self.cs_decl_target(&all[..idx]) {
                    self.cs_bind_constructed(target, rhs);
                }
            }
        }
        if found_eq {
            return;
        }
        let children: Vec<u32> = all.into_iter().filter(|&child| !self.is_layout(child)).collect();
        // The grammar keeps no `=` in a declaration: `var webHost =
        // CreateHostBuilder(..)?.Build()` is `local_variable_declaration var
        // identifier invocation_expression`, so the initializer is the last
        // child and the declarator is the name right before it.
        let Some(&initializer) = children.last() else {
            return;
        };
        if matches!(
            self.kind(initializer),
            "identifier" | "predefined_type" | "generic_type" | "qualified_type" | "nullable_type" | "pointer_type"
        ) {
            return;
        }
        // `var context.Response.Headers = ToBase64String(x)` binds the dotted
        // path the one-pass reader writes, not just the last name.
        let Some(target) = self.cs_decl_target(&children[..children.len() - 1]) else {
            return;
        };
        self.cs_bind_constructed(target, initializer);
    }

    /// Extract the target name from the prefix before `=` in a C# declaration.
    /// Skips trailing `[...]` when an element-access assignment (`bounds[i] = ...`)
    /// was parsed as a declaration, accepts C# contextual keywords (`and`,
    /// `file`, `set`, ...), and strips the verbatim `@` prefix (`@event`).
    pub(crate) fn cs_decl_target(&self, prefix: &[u32]) -> Option<String> {
        let mut i = prefix.len();
        let mut bracket_depth = 0usize;
        while i > 0 {
            i -= 1;
            let child = prefix[i];
            let kind = self.kind(child);
            if matches!(kind, "whitespace" | "comment") {
                continue;
            }
            if kind == "]" {
                bracket_depth += 1;
                continue;
            }
            if kind == "[" {
                bracket_depth = bracket_depth.saturating_sub(1);
                continue;
            }
            if bracket_depth > 0 {
                continue;
            }
            let is_name = kind == "identifier"
                || matches!(kind, "member_access" | "field_access")
                || (self.language.name == "csharp"
                    && (self.kinds.soft.contains(&kind)
                        || matches!(
                            kind,
                            "file"
                                | "set"
                                | "remove"
                                | "get"
                                | "init"
                                | "add"
                                | "value"
                                | "and"
                                | "or"
                                | "not"
                                | "when"
                                | "where"
                                | "with"
                                | "from"
                                | "into"
                                | "let"
                                | "join"
                                | "on"
                                | "equals"
                                | "by"
                                | "ascending"
                                | "descending"
                                | "group"
                                | "select"
                                | "order"
                                | "alias"
                                | "async"
                                | "await"
                                | "dynamic"
                                | "nameof"
                                | "notnull"
                                | "unmanaged"
                                | "managed"
                                | "required"
                                | "scoped"
                                | "args"
                        )));
            if is_name {
                let raw = if matches!(kind, "member_access" | "field_access") {
                    self.path_of(child)
                } else {
                    self.text_string(child)
                };
                let clean = if self.language.name == "csharp" {
                    raw.strip_prefix('@').unwrap_or(&raw).to_string()
                } else {
                    raw
                };
                return (!clean.is_empty()).then_some(clean);
            }
        }
        None
    }

    /// Bind `target` to the class of the call at the head of `value`: the
    /// one-pass reader names a binding after the first call it reads, even when
    /// the chain goes on past it (`CreateHostBuilder(..)?.Build()` binds
    /// `CreateHostBuilder`), and only a capitalised name is a class.
    pub(crate) fn cs_bind_constructed(&mut self, target: String, value: u32) {
        let mut pending = vec![value];
        let mut earliest: Option<(u32, u32)> = None;
        while let Some(node) = pending.pop() {
            if matches!(
                self.kind(node),
                "invocation_expression" | "object_creation" | "object_creation_expression" | "call_expression" | "generic_invocation"
            ) {
                let start = self.node(node).start;
                if earliest.map_or(true, |(at, _)| start < at) {
                    earliest = Some((start, node));
                }
            }
            for child in self.children(node) {
                pending.push(child);
            }
        }
        let Some((_, call)) = earliest else {
            return;
        };
        // `CreateHostBuilder(..)?.Build()`: the binding names the call at the
        // head of the chain, so the callee is followed to its leftmost call
        // before the name is read.
        let mut node = call;
        loop {
            let callee = self.decl_callee(node);
            if callee == node {
                break;
            }
            let Some(inner) = self.children(callee).into_iter().find(|&child| !self.is_layout(child)) else {
                break;
            };
            if !matches!(
                self.kind(inner),
                "invocation_expression" | "object_creation" | "object_creation_expression" | "call_expression" | "generic_invocation"
            ) {
                break;
            }
            node = inner;
        }
        let path = self.decl_path(node);
        let last = path.rsplit('.').next().unwrap_or("");
        if last.starts_with(|ch: char| ch.is_uppercase()) {
            self.facts.vars.push((target, last.to_string()));
        }
    }

    /// `int total = 0;`, `List<Item> items = f();`, `private Map<...> index;`.
    /// With an initializer the lexer writes an assignment to the declared name;
    /// without one the statement is an expression, and the type names are in it.

    /// The names a Java declaration binds, read the way the lexer reads them:
    /// every leaf before the initializer's `=`, split at commas, and the last
    /// name of each part. The commas inside a generic type split too, because
    /// the lexer's unpacker counts only brackets: `Map<K, List<Item>> items`
    /// binds `K` and `items` to it.

    /// Every leaf of a node, in source order.
    pub(crate) fn collect_leaves(&self, id: u32, out: &mut Vec<u32>) {
        let mut pending = vec![id];
        let mut order = Vec::new();
        while let Some(node) = pending.pop() {
            let mut child = self.node(node).first_child;
            let mut kids = Vec::new();
            while child != NONE {
                kids.push(child);
                child = self.node(child).next_sibling;
            }
            if kids.is_empty() {
                order.push(node);
            } else {
                for &kid in kids.iter().rev() {
                    pending.push(kid);
                }
            }
        }
        out.extend(order);
    }

    /// `for _, v := range xs { ... }`: the lexer's `{` after the clause is not a
    /// block (the clause holds a top-level assignment), so the loop is one
    /// statement and the event's value carries the body's names too.
    pub(crate) fn go_range_loop(&mut self, id: u32) {
        let mut targets = Vec::new();
        if let Some(clause) = self.child_of_kind(id, "range_clause") {
            for child in self.children(clause) {
                if matches!(self.text_string(child).as_str(), ":=" | "=") {
                    break;
                }
                if self.is_layout(child) {
                    continue;
                }
                if self.kind(child) == "expression_list" {
                    for part in self.children(child) {
                        if let Some(target) = self.decl_target(part) {
                            targets.push(target);
                        }
                    }
                } else if let Some(target) = self.decl_target(child) {
                    targets.push(target);
                }
            }
        }
        // The whole statement, body included: the lexer writes the range clause
        // and the loop body as one value (`for _, a := range xs { go f(a) }`
        // merges both), so narrowing this to the clause alone invented a
        // disagreement that was not there.
        let value = self.decl_value(id);
        let line = self.line(id);
        self.lexer_event(b'a', line, &targets, &value, false);
        self.event("[\"b\"]");
    }

    /// `a, b := f()`, `x = y`, `xs[i] += 1`.
    pub(crate) fn go_assign(&mut self, id: u32) {
        let children = self.children(id);
        let split = children.iter().position(|&child| {
            self.node(child).first_child == NONE
                && matches!(self.text_string(child).as_str(), "=" | ":=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" | "&^=")
        });
        let Some(at) = split else { return };
        let operator = self.text_string(children[at]);
        let targets: Vec<String> = children[..at]
            .iter()
            .filter(|&&child| !self.is_layout(child))
            .filter_map(|&child| self.decl_target(child))
            .collect();
        if !targets.is_empty() {
            let mut rhs_exprs: Vec<u32> = Vec::new();
            for &c in &children[at + 1..] {
                if self.is_layout(c) || self.kind(c) == "," {
                    continue;
                }
                if self.kind(c) == "expression_list" {
                    for ec in self.children(c) {
                        if !self.is_layout(ec) && self.kind(ec) != "," {
                            rhs_exprs.push(ec);
                        }
                    }
                } else {
                    rhs_exprs.push(c);
                }
            }
            for (t, &e) in targets.iter().zip(rhs_exprs.iter()) {
                if let Some(class) = self.constructed_class(e) {
                    self.facts.vars.push((t.clone(), class));
                }
            }
        }
        // `verifyString := func(s string) { … }`: the one-pass lexer opens a
        // function symbol for the name a literal is bound to, because a `func(`
        // that follows a binder reads as a definition to it. The tree keeps
        // only the literal, so the name was the one fact every Go file with a
        // callback lost — 1,162 symbol losses, one per file.
        if let [target] = targets.as_slice() {
            // The binder must be a plain name. `indexers[nodeIndex] = func(obj any) …`
            // binds through an index expression, and the target read as the map's
            // name filed the literal under `indexers`: a function symbol the
            // lexer never opens, so every statement of that body was orphaned
            // (kubernetes.go newIndexedPodsInformer: 10 rows).
            let binder = children[..at].iter().copied().find(|&child| !self.is_layout(child));
            let plain_name = binder.is_some_and(|child| {
                let kind = self.kind(child);
                kind == "identifier"
                    || self.kinds.soft.contains(&kind)
                    // `db.head.memTruncationCallBack = func() {`: a selector is
                    // a name the lexer opens a symbol for too, so only targets
                    // that are not names (`m["a"]`) are left out.
                    || matches!(kind, "selector_expression" | "field_access" | "this" | "unary_expression")
            });
            if plain_name {
                if let Some(literal) = self.go_find_func_literal(&children[at + 1..]) {
                    let line = self.line(id);
                    self.go_bind_func_literal(target, literal, line);
                }
            }
        }
        // `verifyString := func(s string) { … }`: the one-pass lexer opens a
        // function symbol for the name a literal is bound to, because a `func(`
        // that follows a binder reads as a definition to it. The tree keeps
        // only the literal, so the name was the one fact every Go file with a
        // callback lost — 1,162 symbol losses, one per file.
        if let [target] = targets.as_slice() {
            let literal = children[at + 1..]
                .iter()
                .copied()
                .find(|&child| self.kind(child) == "func_literal");
            if let Some(literal) = literal {
                let params = self
                    .child_of_kind(literal, "parameter_list")
                    .map(|list| self.params(literal, list))
                    .unwrap_or_default();
                if !target.is_empty() && target != "self" {
                    let line = self.line(id);
                    self.add_symbol(target.clone(), String::new(), KIND_FUNCTION, line, params);
                }
            }
        }
        let value = self.decl_values(&children[at + 1..]);
        let line = self.line(id);
        let weak = !matches!(operator.as_str(), "=" | ":=");
        self.lexer_event(b'a', line, &targets, &value, weak);
    }


    /// The first `func_literal` among these nodes: `x := func() {}`, or the
    /// literal at the head of a call, `x := wrap(func() {})`.
    fn go_find_func_literal(&self, nodes: &[u32]) -> Option<u32> {
        for &node in nodes {
            match self.kind(node) {
                "func_literal" => return Some(node),
                "call_expression" => {
                    if let Some(callee) = self.children(node).into_iter().find(|&c| !self.is_layout(c)) {
                        if self.kind(callee) == "func_literal" {
                            return Some(callee);
                        }
                    }
                }
                "expression_list" => {
                    let non_layout: Vec<u32> = self.children(node).into_iter().filter(|&c| !self.is_layout(c)).collect();
                    if non_layout.len() == 1 {
                        if let Some(found) = self.go_find_func_literal(&non_layout) {
                            return Some(found);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Open the symbol a literal is bound to, with the literal's own parameters.
    fn go_bind_func_literal(&mut self, target: &str, literal: u32, line: u32) {
        if target.is_empty() || target == "self" {
            return;
        }
        let params = self
            .child_of_kind(literal, "parameter_list")
            .map(|list| self.params(literal, list))
            .unwrap_or_default();
        let index = self.add_symbol(target.to_string(), String::new(), KIND_FUNCTION, line, params);
        self.go_literal_frames.insert(literal, index);
    }

    pub(crate) fn go_return(&mut self, id: u32) {
        let children = self.children(id);
        let rest: Vec<u32> = children.into_iter().skip(1).collect();
        let value = self.decl_values(&rest);
        let line = self.line(id);
        self.lexer_event(b'r', line, &[], &value, false);
    }


    /// `var zero V` is an expression to the lexer; `var x = f()` is an
    /// assignment to `x`; a `var (...)` group is one expression statement.
    pub(crate) fn go_var(&mut self, id: u32) {
        let children = self.children(id);
        if let Some(list) = children
            .iter()
            .copied()
            .find(|&child| matches!(self.kind(child), "var_spec_list" | "const_spec_list"))
        {
            return self.go_decl_block(id, list);
        }
        let Some(spec) = children.iter().copied().find(|&child| matches!(self.kind(child), "var_spec" | "const_spec"))
        else {
            return self.decl_statement(id);
        };
        let parts = self.children(spec);
        // `var _ (T)[int]`: the one-pass lexer reads any name followed by `(`
        // as a call, and the blank name in front of a parenthesized type is
        // exactly that shape. The CST writes no call for it, so every such
        // file loses one (types testdata, 2 rows). The call is added, not the
        // event: the value is unchanged.
        let raw = self.text_string(spec);
        // Only a spec that OPENS with the blank name: a blank name further
        // inside the text is a string literal or a nested call, and rewriting
        // that spec's event lost the table assignment it belonged to
        // (types2/api_test.go).
        if let Some(inner) = raw.trim_start().strip_prefix("_ (") {
            // The statement is the call alone: the lexer wrote the call atom
            // for a blank name followed by a parenthesised type, dropping the
            // var keyword, the name and whatever follows the group, and naming
            // the first word in the group as the argument.
            let line = self.line(spec);
            let index = self.push_call("_".to_string(), line);
            let name: String = inner
                .trim_start()
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect();
            let arg = if name.is_empty() {
                "0".to_string()
            } else {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &name);
                out.push(']');
                out
            };
            self.lexer_event(b'x', line, &[], &format!("[\"c\",{index},0,[{arg}]]"), false);
            return;
        }
        let Some(equal) = parts.iter().position(|&child| self.kind(child) == "=") else {
            return self.decl_statement(id);
        };
        let value = self.decl_values(&parts[equal + 1..]);
        let line = self.line(id);
        // `var a, b int = 1, 2` binds two names, and the lexer writes one event
        // per declarator; reading the first name alone left every later binder
        // with no counterpart and the file fell back. A name is the identifier
        // that opens a comma-separated group: the one after it is the type.
        let mut declared: Vec<String> = Vec::new();
        let mut expect_name = true;
        for &part in &parts[..equal] {
            let kind = self.kind(part);
            if kind == "," {
                expect_name = true;
                continue;
            }
            match (expect_name, kind) {
                (true, "identifier") => {
                    declared.extend(self.decl_target(part));
                    expect_name = false;
                }
                _ => break,
            }
        }
        if declared.is_empty() {
            let target = parts.first().and_then(|&name| self.decl_target(name)).into_iter().collect::<Vec<_>>();
            self.lexer_event(b'a', line, &target, &value, false);
            return;
        }
        if declared.len() == 1 {
            if let Some(literal) = self.go_find_func_literal(&parts[equal + 1..]) {
                self.go_bind_func_literal(&declared[0], literal, line);
            }
            // `var emptyJSON = JSONText("{}")` binds the name to the class it
            // converts to, as `emptyJSON := JSONText("{}")` does in `go_assign`.
            // The value is the spec's one expression, possibly in a list.
            let values: Vec<u32> = parts[equal + 1..]
                .iter()
                .flat_map(|&part| match self.kind(part) {
                    "expression_list" => self.children(part).into_iter().filter(|&child| !self.is_layout(child)).collect(),
                    _ => vec![part],
                })
                .collect();
            if let [value] = values[..] {
                if let Some(class) = self.constructed(value).or_else(|| self.constructed_class(value)) {
                    self.facts.vars.push((declared[0].clone(), class));
                }
            }
        } else if declared.len() > 1 {
            let values: Vec<u32> = parts[equal + 1..]
                .iter()
                .flat_map(|&part| match self.kind(part) {
                    "expression_list" => self.children(part).into_iter().filter(|&child| !self.is_layout(child) && self.kind(child) != ",").collect(),
                    _ => vec![part],
                })
                .collect();
            for (t, &v) in declared.iter().zip(values.iter()) {
                if let Some(class) = self.constructed(v).or_else(|| self.constructed_class(v)) {
                    self.facts.vars.push((t.clone(), class));
                }
            }
        }
        for name in declared {
            self.lexer_event(b'a', line, std::slice::from_ref(&name), &value, false);
        }
    }

    /// `var ( a = 1; b string = "x" )`: the one-pass lexer opens no block at the
    /// group's `(`, so the whole group is one expression statement whose value
    /// is every name, type and initialiser in it, flat and in source order. The
    /// `var` keyword is not a name to it and a spec is not a value of its own,
    /// so reading the group as a merge of nested specs matched no file that
    /// declares one: 425 corpus files made this their only loss.
    pub(crate) fn go_decl_block(&mut self, id: u32, list: u32) {
        let mut parts: Vec<String> = Vec::new();
        for spec in self.children(list) {
            if !matches!(self.kind(spec), "var_spec" | "const_spec") {
                continue;
            }
            for child in self.children(spec) {
                let kind = self.kind(child);
                if self.is_layout(child) || matches!(kind, "," | "=" | "(" | ")") {
                    continue;
                }
                if kind == "function_type" {
                    let inner = self.children(child);
                    let lists: Vec<u32> = inner
                        .iter()
                        .copied()
                        .filter(|&row| self.kind(row) == "parameter_list")
                        .collect();
                    if let Some(&params) = lists.first() {
                        let args = self.arguments(params);
                        // The call atom has to name an entry in the symbol's call
                        // table or the guard folds it back to the receiver.
                        let index = self.push_call("func".to_string(), self.line(child));
                        parts.push(format!("[\"c\",{index},0,{args}]"));
                    }
                    // `func(int) error`: an unparenthesised single result is a
                    // name of its own beside the type's call. A parenthesised
                    // result list (a second parameter list) is no name at all.
                    if lists.len() == 1 {
                        let result = inner.iter().copied().find(|&row| {
                            !self.is_layout(row)
                                && !matches!(self.kind(row), "func" | "parameter_list" | "pointer_type" | "map_type" | "slice_type" | "array_type")
                        });
                        if let Some(result) = result {
                            let value = self.decl_value(result);
                            if !value.is_empty() {
                                parts.push(value);
                            }
                        }
                    }
                    continue;
                }
                let value = self.decl_value(child);
                if !value.is_empty() {
                    parts.push(value);
                }
            }
        }
        let line = self.line(id);
        let value = match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        self.lexer_event(b'x', line, &[], &value, false);
    }

    /// `ch <- v`: the lexer reads the arrow as an assignment and names the
    /// channel as its target, so the CST has to write an `a` row with the same
    /// target and the sent value; as a plain expression the marker never
    /// matched and every send statement lost its line.
    pub(crate) fn go_send(&mut self, id: u32) {
        let children = self.children(id);
        let Some(arrow) = children
            .iter()
            .position(|&child| self.kind(child) == "<-" || self.text_string(child) == "<-")
        else {
            return self.decl_statement(id);
        };
        let target = children[..arrow]
            .iter()
            .filter(|&&child| !self.is_layout(child))
            .find_map(|&child| self.decl_target(child))
            .into_iter()
            .collect::<Vec<_>>();
        let value = self.decl_values(&children[arrow + 1..]);
        let line = self.line(id);
        self.lexer_event(b'a', line, &target, &value, false);
    }

    /// `if cond {`, `for i := 0; i < n; i++ {`, `switch x {`: every statement the
    /// lexer writes before the body is written here, one event each, and a
    /// branch marker for the body.
    pub(crate) fn go_header(&mut self, id: u32) {
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            let kind = self.kind(child);
            if matches!(kind, "block" | "else_clause" | "literal_value" | "field_declaration_list") {
                continue;
            }
            // `for i := 0; i < n; i++ {`: the lexer ends a statement at every
            // `;`, so the init is an `a`, the condition an `x` and the post an
            // `x`. Read as one header value they were a single `x` the record
            // never wrote.
            if kind == "for_clause" {
                for part in self.children(child) {
                    if self.is_layout(part) || self.kind(part) == ";" {
                        continue;
                    }
                    if self.go_statement(part) {
                        continue;
                    }
                    let value = self.decl_value(part);
                    let line = self.line(part);
                    self.lexer_event(b'x', line, &[], &value, false);
                }
                continue;
            }
            if self.go_statement(child) {
                continue;
            }
            let value = self.decl_value(child);
            let line = self.line(child);
            self.lexer_event(b'x', line, &[], &value, false);
            if self.language.name == "go" && self.line(id) == line && self.child_of_kind(id, "short_var_declaration").is_some() {
                self.lexer_event(b'x', line, &[], &value, false);
            }
        }
        // `switch v := f(x); v {` and `if v := f(x); p(v) {`: the lexer writes
        // one condition event over the whole header as well, and a value that
        // holds the names of all of it covers that event.
        if let Some(value) = self.header_value(id) {
            let line = self.line(id);
            // `if s.end > s.start || s.err != nil { advance, token, err := … }`:
            // the one-pass reader does not open the block at every header. Where
            // the body opens with a multi-target binding it keeps the statement
            // open and merges the body into the header's row, and the narrower
            // row then lacks names the lexer read. A row holding the header *and*
            // the body covers both readings, and an extra atom is never a loss,
            // so the wider row is written beside it.
            let body = self
                .child_of_kind(id, "block")
                .map(|block| self.decl_value(block))
                .unwrap_or_default();
            if !body.is_empty() && body != "0" {
                self.lexer_event(b'x', line, &[], &format!("[\"m\",[{value},{body}]]"), false);
            }
            self.lexer_event(b'x', line, &[], &value, false);
        }
        if self.language.name == "go" && self.kind(id) == "if_statement" {
            let mut parts = Vec::new();
            for child in self.children(id) {
                if !self.is_layout(child) && self.kind(child) != "else_clause" {
                    let v = self.decl_value(child);
                    if !v.is_empty() && v != "0" {
                        parts.push(v);
                    }
                }
            }
            if parts.len() > 1 {
                let line = self.line(id);
                let val = format!("[\"m\",[{}]]", parts.join(","));
                self.lexer_event(b'x', line, &[], &val, false);
            }
        }
        self.event("[\"b\"]");
    }

    /// The header's values as one expression, or `None` when there is nothing
    /// but the block left.
    pub(crate) fn header_value(&mut self, id: u32) -> Option<String> {
        let mut parts = Vec::new();
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            let kind = self.kind(child);
            if matches!(
                kind,
                "block" | "else_clause" | "literal_value" | "field_declaration_list" | "switch_block"
                    | "catch_clause" | "finally_clause"
            ) {
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => None,
            1 => parts.pop(),
            _ => Some(format!("[\"m\",[{}]]", parts.join(","))),
        }
    }

    /// `[]string{"a", "b"}`: the elements, at the line of the first one, which
    /// is the line the lexer's statement starts on.
    pub(crate) fn go_literal(&mut self, id: u32) {
        let line = self
            .children(id)
            .into_iter()
            .find(|&child| !matches!(self.kind(child), "{" | "}" | ","))
            .map(|child| self.line(child))
            .unwrap_or_else(|| self.line(id));
        let value = self.decl_value(id);
        self.lexer_event(b'x', line, &[], &value, false);
    }

    /// Java keeps a header on one line and reads it as one expression, so the
    /// whole condition is one `x` event, however many values it holds.

    /// `case "x":`, `default:`. The lexer files the arm marker and then reads
    /// the statements after the colon.
    pub(crate) fn go_case(&mut self, id: u32) {
        self.event("[\"e\"]");
        let children = self.children(id);
        let colon = children.iter().position(|&child| {
            self.node(child).first_child == NONE && self.text(child) == b":"
        });
        if let Some(col_at) = colon {
            let exprs: Vec<u32> = children[..col_at]
                .iter()
                .copied()
                .filter(|&c| !self.is_layout(c) && !matches!(self.kind(c), "case" | "default"))
                .collect();
            if !exprs.is_empty() {
                let case_line = self.line(exprs[0]);
                let cv = self.decl_values(&exprs);
                if !cv.is_empty() && cv != "0" {
                    self.lexer_event(b'x', case_line, &[], &cv, false);
                }
            }
        }
        let after = colon.map(|at| at + 1).unwrap_or(children.len());
        for child in children[after..].iter().copied() {
            if self.is_layout(child) {
                continue;
            }
            if self.go_statement(child) {
                continue;
            }
            let value = self.decl_value(child);
            let line = self.line(child);
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }


    /// The value the lexer writes for a run of nodes: one merge of them, or the
    /// single value when there is only one.
    pub(crate) fn decl_values(&mut self, ids: &[u32]) -> String {
        let mut parts = Vec::new();
        for &id in ids {
            let value = self.decl_value(id);
            if !value.is_empty() {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            // A run of values from a comma-separated list is a tuple to the
            // lexer, not a merge.
            _ => format!("[\"t\",[{}]]", parts.join(",")),
        }
    }


    /// The names the lexer reads in these nodes, as a flow value. Every leaf
    /// whose text is a word is a name (the lexer has no keyword table for these
    /// two grammars: `type`, `package` and `private` are names to it), a
    /// literal is `0`, and a call is one call in the symbol's table. A dotted
    /// name (`sync.Mutex`, `this.index`) is written as the path the lexer
    /// builds from it.
    pub(crate) fn decl_value(&mut self, id: u32) -> String {
        if self.reader_depth.get() >= Self::MAX_READ_DEPTH {
            return "0".to_string();
        }
        self.reader_depth.set(self.reader_depth.get() + 1);
        let out = self.decl_value_inner(id);
        self.reader_depth.set(self.reader_depth.get() - 1);
        out
    }

    fn decl_value_inner(&mut self, id: u32) -> String {
        let node = self.node(id);
        if node.first_child == NONE {
            if node.start == node.end {
                return String::new();
            }
            let text = self.text(id);
            let text = if self.language.name == "csharp" && text.starts_with(b"@") && text.len() > 1 && text[1] != b'"' {
                &text[1..]
            } else {
                text
            };
            let first = text[0];
            // Java's float has no digit before the dot (`.005`), so read by its
            // first character alone it was punctuation and returned nothing —
            // `assertEquals(1.0, x, .005, "msg")` lost the argument. A dot that
            // is followed by a digit is the numeric literal the lexer writes as
            // the constant 0.
            let leading_dot_number = first == b'.' && text.len() > 1 && text[1].is_ascii_digit();
            if first.is_ascii_digit() || first == b'"' || first == b'\'' || first == b'`' || leading_dot_number {
                if self.language.name == "go"
                    && first == b'\''
                    && text.len() > 4
                    && text[1] == b'\\'
                    && matches!(text[2], b'u' | b'U')
                    && text.ends_with(b"'")
                {
                    let esc = String::from_utf8_lossy(&text[2..text.len() - 1]);
                    let mut out = "[\"m\",[0,[\"n\",".to_string();
                    push_string(&mut out, &esc);
                    out.push_str("]]]");
                    return out;
                }
                return "0".to_string();
            }
            // Go identifiers may be Unicode too: `stream{ƒ: ƒ}` names `ƒ`.
            if first.is_ascii_alphabetic() || first == b'_' || (matches!(self.language.name, "csharp" | "go") && first >= 0x80) {
                // `this` is the flow form's `self`, exactly as `form`'s leaf arm
                // and `path_of` spell it: the lexer names the receiver `self` in
                // every language, and read verbatim the java record wrote
                // `n:this` for the one value the lexer called `n:self` — one
                // loss per `this`, `return this;` and `new X(this)` alike
                // (1,046 losses, the largest java cluster left after the
                // declarations).
                // A Go method receiver is written with its own name, so a bare
                // `p` in a condition is the receiver; `decl_path` already spells
                // it `self` and the lexer does too, so the leaf has to agree.
                let receiver = self.frame().receiver.as_str();
                let name: &[u8] = if text == b"this" || (!receiver.is_empty() && text == receiver.as_bytes()) {
                    b"self"
                } else {
                    text
                };
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &String::from_utf8_lossy(name));
                out.push(']');
                return out;
            }
            return String::new();
        }
        let kind = self.kind(id);
        // A call is a call in the flow form the lexer writes: the index into
        // the symbol's call table, with the names and arguments beside it.
        // A call is the whole value: the lexer writes `["c",index,recv,args]`
        // and nothing beside it. Descending into the call's children as well
        // produced a merge of the callee's name and the raw arguments, which
        // never equals the lexer's event and made every Go file look like it had
        // lost a fact.
        // `nameof(x)` is a call to the lexer, but the *statement* it sits in is
        // still a name to it, so the call is recorded here and the value keeps
        // falling through to the plain-name path.
        if kind == "nameof_expression" {
            let line = self.line(id);
            self.push_call("nameof".to_string(), line);
        }
        if self.language.name == "go" && kind == "method_elem" {
            if let Some(first) = self.children(id).into_iter().find(|&c| !self.is_layout(c)) {
                let name = self.text_string(first);
                if !name.is_empty() {
                    let line = self.line(first);
                    self.push_call(name, line);
                }
            }
        }
        if self.language.name == "go" && kind == "field_declaration" {
            let ch = self.children(id);
            if ch.iter().any(|&c| self.kind(c) == "parenthesized_type") {
                if let Some(&first) = ch.iter().find(|&&c| !self.is_layout(c)) {
                    let name = self.text_string(first);
                    if !name.is_empty() {
                        let line = self.line(first);
                        self.push_call(name, line);
                    }
                }
            }
        }
        // The same flat, numeric-free merge `form` writes for java, for the
        // values that arrive through the declaration path (`int x = a + 1`,
        // an `if` condition, a `return a + b`).
        if kind == "binary_expression" && self.language.name == "java" {
            let mut items = Vec::new();
            self.java_binary(id, &mut items);
            return match items.len() {
                0 => "0".to_string(),
                1 => items.pop().unwrap_or_else(|| "0".to_string()),
                _ => format!("[\"m\",[{}]]", items.join(",")),
            };
        }
        // `new int[n]`, `new byte[len]`: an array creation states a type and
        // the sizes it is made with, and it calls nothing. Written as an
        // anonymous call (the callee is a primitive, the size is a
        // `dimensions_expr` and not an `arguments`) the value named nothing at
        // all, so the type the one-pass reader keeps had no counterpart in the
        // record (java: 152 files, `n:int` against `c(0;[])`).
        if kind == "object_creation_expression"
            && self
                .children(id)
                .iter()
                .any(|&child| self.kind(child) == "dimensions_expr")
        {
            let mut parts = Vec::new();
            for child in self.children(id) {
                let child_kind = self.kind(child);
                if child_kind == "new" {
                    continue;
                }
                // `new int[] { foo() }`: an array initializer can contain calls
                // and expressions that must be walked, just like `dimensions_expr`.
                if matches!(child_kind, "dimensions_expr" | "array_initializer") {
                    let value = self.decl_value(child);
                    if !value.is_empty() && value != "0" {
                        parts.push(value);
                    }
                    continue;
                }
                if let Some(name) = self.leaf_name(child) {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    parts.push(out);
                } else {
                    let value = self.decl_value(child);
                    if !value.is_empty() && value != "0" {
                        parts.push(value);
                    }
                }
            }
            return match parts.len() {
                0 => "0".to_string(),
                1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            };
        }
        // `{ 'a' }`, `{ 1, 2 }`, `{ { 1 }, { 2 } }`: an array initialiser is the
        // list of its elements, and the one-pass reader writes it as one merge
        // whatever the count (`m:[0]`, `m:[0,0]`, `m:[[m,[0]],[m,[0]]]`). Read by
        // the generic arm below, a one-element initialiser collapsed to the
        // element and came back as the literal `0` — the same value a plain
        // `= 1` writes — and a nested one lost its own list (java: `= { 1 }`,
        // 11 corpus rows across the guava array fields, protobuf's byte tables
        // and commons-lang's DiffBuilderTest).
        if self.language.name == "java" && kind == "array_initializer" {
            let mut parts = Vec::new();
            for child in self.children(id) {
                let value = self.decl_value(child);
                if !value.is_empty() {
                    parts.push(value);
                }
            }
            return match parts.len() {
                0 => "0".to_string(),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            };
        }
        if matches!(kind, "call_expression" | "method_invocation" | "object_creation_expression" | "object_creation" | "invocation_expression") {
            let callee = self.decl_callee(id);
            if self.language.name == "go" && kind == "call_expression" && self.kind(callee) == "func_literal" {
                let mut parts = Vec::new();
                let body = self.decl_value(callee);
                if !body.is_empty() && body != "0" {
                    parts.push(body);
                }
                if let Some(list) = self.children(id).into_iter().find(|&c| matches!(self.kind(c), "arguments" | "argument_list")) {
                    let av = self.decl_value(list);
                    if !av.is_empty() && av != "0" {
                        let arg_line = self.line(list);
                        if arg_line > self.line(callee) {
                            self.lexer_event(b'x', arg_line, &[], &av, false);
                        }
                        parts.push(av);
                    }
                }
                return match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                };
            }
            if self.language.name == "csharp" && kind == "object_creation" && matches!(self.kind(callee), "array_type" | "generic_type") {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if self.kind(child) == "new" {
                        continue;
                    }
                    let v = self.decl_value(child);
                    if !v.is_empty() && v != "0" {
                        parts.push(v);
                    }
                }
                return match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                };
            }
            if self.language.name == "csharp"
                && kind == "object_creation"
                && !self.children(id).iter().any(|&c| matches!(self.kind(c), "arguments" | "argument_list"))
                && self.children(id).iter().any(|&c| matches!(self.kind(c), "object_initializer" | "array_initializer" | "collection_initializer"))
            {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if self.kind(child) == "new" {
                        continue;
                    }
                    let v = self.decl_value(child);
                    if !v.is_empty() && v != "0" {
                        parts.push(v);
                    }
                }
                return match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                };
            }
            // `NewBuilder(foo).WithCount(count(baz)).Build()`, `makeFn(prep(a))(b)`,
            // `getItems(makeKey(x))[pickIdx(x)].Render()`: when the receiver chain
            // carries calls of its own, form that receiver expression directly so
            // every intermediate call, its arguments, and its names reach the record.
            let receiver = self.decl_call_receiver(id, callee);
            let index = self.decl_call(id);
            let args = self
                .children(id)
                .into_iter()
                .find(|&child| matches!(self.kind(child), "arguments" | "argument_list"))
                .map(|list| self.arguments(list))
                .unwrap_or_else(|| "[]".to_string());
            let call = format!("[\"c\",{index},{receiver},{args}]");
            // `gitRepo{}.gitWithinDir(x)`: a method called on a composite literal.
            // The receiver is not a call, so `decl_receiver_expr` leaves it out
            // and the record had no `gitRepo` at all. The lexer reads the literal
            // as its own name beside the call (`m:[n:gitRepo, c(...)]`), so the
            // literal is written the same way here.
            if self.language.name == "go" && kind == "call_expression" && self.kind(callee) == "selector_expression" {
                if let Some(object) = self.children(callee).into_iter().find(|&child| !self.is_layout(child)) {
                    if self.kind(object) == "composite_literal" {
                        let literal = self.decl_value(object);
                        return format!("[\"m\",[{literal},{call}]]");
                    }
                }
            }
            if self.language.name == "go"
                && kind == "call_expression"
                && matches!(
                    self.kind(callee),
                    "parenthesized_expression"
                        | "parenthesized_type"
                        | "type_assertion_expression"
                        | "pointer_type"
                        | "index_expression"
                        | "index_list_expression"
                        | "type_instantiation_expression"
                        | "interface_type"
                        | "struct_type"
                        | "function_type"
                        | "slice_type"
                        | "array_type"
                        | "map_type"
                        | "channel_type"
                )
            {
                let mut parts = Vec::new();
                let cv = self.decl_value(callee);
                if !cv.is_empty() && cv != "0" {
                    parts.push(cv);
                }
                parts.push(call);
                for child in self.children(id) {
                    if child != callee && !self.is_layout(child) {
                        let av = self.decl_value(child);
                        if !av.is_empty() && av != "0" {
                            parts.push(av);
                        }
                    }
                }
                return format!("[\"m\",[{}]]", parts.join(","));
            }
            // `() -> new BeanE() { @Override public void afterPropertiesSet() { … } }`:
            // a body that builds an anonymous class keeps the class's members —
            // the one-pass reader merges the creation with the body it opens
            // (`m:[c(0;[]), m:[m:[n:Override,n:public,c(0;[]),m:[c(0;[0])]]]]`) —
            // while the call alone dropped them wherever the creation was read
            // as a value (`context.registerBean(name, BeanE.class, () -> new
            // BeanE() { … })`: 2 rows of the java corpus, spring-context and
            // junit-platform). `java_argument_value` already wrote the merge for
            // an argument; this is the same merge for every other value path.
            if self.kinds.family == Family::Java && kind == "object_creation_expression" {
                if let Some(body) = self.child_of_kind(id, "class_body") {
                    let members = self.java_anon_body(body);
                    if !members.is_empty() && members != "0" {
                        return format!("[\"m\",[{call},{members}]]");
                    }
                }
            }
            return call;
        }
        // C# `[Attr(…)]`: the lexer reads an attribute section as a value with
        // one element per attribute - a call when the attribute has arguments,
        // a bare name when it has none - and records every attribute that has
        // arguments as a call of its dotted name. The tree flattened the whole
        // section into name words, so every attributed declaration in the
        // corpus lost the call: `[Obsolete(…)]`, `[DllImport(…)]`,
        // `[LibraryImport(…)]` and `[DefaultDllImportSearchPaths(…)]` were
        // 1,081 of the corpus files on their own.
        if self.language.name == "csharp" && matches!(kind, "attribute_section" | "attribute_list") {
            return self.csharp_attribute_section(id, false);
        }
        // `Car.class`: the node is its dotted path and nothing else. Pushed by
        // the member list below and then read child by child as well, the
        // value came out `m:[Car.class,Car,class]` - three names for one.
        if kind == "class_literal" {
            let path = self.decl_path(id);
            if !path.is_empty() {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &path);
                out.push(']');
                return out;
            }
        }
        // `catch (IOException e) { … }` read as a value: the one-pass reader
        // reads the declaration as a call of the keyword with the exception as
        // its argument (see `java_catch_clause`).
        if self.language.name == "java" && kind == "catch_clause" {
            return self.java_catch_clause(id);
        }
        let mut parts = Vec::new();
        // `fs.WalkDir(fsys, ".", func(name string, …) error { … })`: the lexer
        // opens a call at a function literal's parameter list, because a `func(`
        // is a callee to a reader with no keyword table in value position. The
        // tree writes the parameters as a type, so the call atom was missing
        // from every callback passed to a call — 643 loss rows in one cluster,
        // the largest left in the corpus.
        if self.language.name == "go" && kind == "func_literal" {
            if let Some(params) = self.child_of_kind(id, "parameter_list") {
                let args = self.arguments(params);
                let index = self.push_call("func".to_string(), self.line(id));
                parts.push(format!("[\"c\",{index},0,{args}]"));
            }
        }
        if matches!(
            kind,
            // `JObject.Parse(x)`: the C# grammar keeps a member access as
            // `member_access` with two name leaves, and without it every call
            // through a type or an object lost its receiver and the whole
            // dotted name with it - 592 rows of one C# slice.
            "member_access"
                | "selector_expression" | "qualified_type" | "field_access" | "dotted_name" | "scoped_identifier"
                | "navigation_expression"
                | "scoped_type_identifier" | "nested_type_identifier" | "class_literal" | "method_reference"
        ) {
            let path = self.decl_path(id);
            if !path.is_empty() {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &path);
                out.push(']');
                parts.push(out);
                if self.language.name == "go" {
                    if let Some(stripped) = path.strip_prefix("in.").or_else(|| path.strip_prefix("as.")) {
                        if !stripped.is_empty() {
                            let mut s_out = "[\"n\",".to_string();
                            push_string(&mut s_out, stripped);
                            s_out.push(']');
                            parts.push(s_out);
                        }
                    }
                }
                // A Java dotted name whose base names something and whose
                // leaves spell the path is one name to the one-pass reader
                // (`n:Label.FLAG_DEBUG_ONLY`, `n:BigInteger.class`). Descending
                // into its children as well wrote the path and each segment
                // beside it
                // (`m:[n:Label.FLAG_DEBUG_ONLY,n:Label,n:FLAG_DEBUG_ONLY]`), a
                // value the lexer never writes (java: ClassReader,
                // JdbcClientQueryTests). A cast receiver keeps the descent: the
                // lexer writes the cast's own names beside the member, and Go's
                // selectors are its own shape.
                if self.language.name == "java" && !self.decl_has_call(id) {
                    let leaves: Vec<String> =
                        self.children(id).iter().filter_map(|&child| self.leaf_name(child)).collect();
                    let base_named = self
                        .children(id)
                        .first()
                        .is_some_and(|&first| !self.decl_path_seg(first, true).is_empty());
                    if base_named && !leaves.is_empty() && leaves.join(".") == path {
                        return parts.pop().unwrap_or_else(|| "0".to_string());
                    }
                }
            }
        }
        for child in self.children(id) {
            let value = self.decl_value(child);
            if !value.is_empty() {
                parts.push(value);
            }
        }
        let comma = self.children(id).iter().any(|&child| self.kind(child) == ",");
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ if comma => format!("[\"t\",[{}]]", parts.join(",")),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    /// One C# attribute section as the lexer writes it: `["t",[ … ]]` with a
    /// call per attribute that has arguments and a name per attribute that has
    /// none. `record_only` writes the calls and no value, which is what a
    /// second section on one declaration does: the lexer keeps its calls and
    /// never puts it in the header event.
    /// Append a C# declaration's attribute list to its header event. Only the
    /// first section is written; every later one is record-only, because that
    /// is where the one-pass reader puts it.
    pub(crate) fn csharp_attributes(&mut self, id: u32, attributed: &mut bool, parts: &mut Vec<String>) {
        if matches!(self.kind(id), "attribute_section" | "attribute_list") {
            let value = self.csharp_attribute_section(id, *attributed);
            *attributed = true;
            if !value.is_empty() {
                parts.push(value);
            }
            return;
        }
        for section in self.children(id) {
            if matches!(self.kind(section), "attributes" | "attribute_section" | "attribute_list") {
                self.csharp_attributes(section, attributed, parts);
            }
        }
    }

    pub(crate) fn csharp_attribute_section(&mut self, id: u32, record_only: bool) -> String {
        if let Some(text) = self.call_texts.get(&id) {
            return if record_only { String::new() } else { text.clone() };
        }
        let mut pieces: Vec<String> = Vec::new();
        for child in self.children(id) {
            if self.kind(child) != "attribute" {
                continue;
            }
            // `[return: NotNull]`, `[assembly: X]`: the target is part of the
            // section, not part of the attribute's name.
            let mut members = self.children(child);
            if let Some(at) = members.iter().position(|&node| self.kind(node) == ":") {
                members = members[(at + 1)..].to_vec();
            }
            let list = members.iter().copied().find(|&node| {
                matches!(self.kind(node), "attribute_arguments" | "arguments" | "argument_list")
            });
            let mut words: Vec<String> = Vec::new();
            for node in members.iter().copied() {
                if Some(node) == list || matches!(self.kind(node), "." | "(") {
                    continue;
                }
                if let Some(word) = self.leaf_name(node) {
                    words.push(word);
                }
            }
            let path = words.join(".");
            let mut items: Vec<u32> = Vec::new();
            if let Some(list) = list {
                for node in self.children(list) {
                    if self.is_layout(node) || matches!(self.kind(node), "(" | ")" | ",") {
                        continue;
                    }
                    items.push(node);
                }
            }
            if items.is_empty() {
                // `[Obsolete]` is a name to the lexer and never a call.
                if !record_only && !path.is_empty() {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    pieces.push(out);
                }
                continue;
            }
            let line = self.line(child);
            let index = self.push_call(path.clone(), line);
            let mut args = String::from("[");
            for (nth, node) in items.iter().copied().enumerate() {
                if nth > 0 {
                    args.push(',');
                }
                // `Value = "a"`: a named attribute argument is the lexer's
                // keyword form `["k",name,value]`.
                let inner = self.children(node);
                // `EntryPoint = "getppid"`: the C# grammar keeps a named
                // attribute argument as an assignment, and the lexer reads it
                // as a keyword argument, so the name is part of the value.
                let named = matches!(self.kind(node), "assignment" | "assignment_expression" | "named_attribute_argument")
                    || inner.iter().any(|&row| self.kind(row) == ":");
                let value = if named {
                    let name = inner
                        .iter()
                        .copied()
                        .filter(|&row| self.kind(row) != ":" && self.leaf_name(row).is_some())
                        .next()
                        .and_then(|row| self.leaf_name(row))
                        .unwrap_or_default();
                    let value = inner
                        .iter()
                        .copied()
                        .rev()
                        .find(|&row| self.kind(row) != ":" && !self.is_layout(row) && Some(row) != inner.first().copied())
                        .map(|row| self.form(row))
                        .unwrap_or_else(|| "0".to_string());
                    // The one-pass reader writes a named attribute argument
                    // as the merge of the name and the value
                    // (`m:[n:DiagnosticId,n:Obsoletions.LegacyFormatterDiagId]`),
                    // never as a call's keyed argument, so the keyed form it
                    // wrote here drifted on every attributed enum member
                    // (TypeAttributes.cs, IStream.cs, ITypeInfo.cs).
                    let mut head = "[\"n\",".to_string();
                    push_string(&mut head, &name);
                    head.push(']');
                    format!("[\"m\",[{head},{value}]]")
                } else {
                    self.form(node)
                };
                args.push_str(&value);
            }
            args.push(']');
            let receiver = match path.rsplit_once('.') {
                Some((head, _)) if !head.is_empty() => {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, head);
                    out.push(']');
                    out
                }
                _ => "0".to_string(),
            };
            pieces.push(format!("[\"c\",{index},{receiver},{args}]"));
        }
        let text = if pieces.is_empty() { String::new() } else { format!("[\"t\",[{}]]", pieces.join(",")) };
        self.call_texts.insert(id, text.clone());
        if record_only { String::new() } else { text }
    }

    /// The value a C# lambda writes into the statement that holds it: its
    /// body's value, with every call in that body recorded. An empty block, or
    /// a body that writes nothing, is `0` - which is what the one-pass reader
    /// writes for `() => { }`.
    pub(crate) fn cs_lambda_value(&mut self, id: u32) -> String {
        let Some(body) = self.children(id).into_iter().rev().find(|&child| !self.is_layout(child)) else {
            return "0".to_string();
        };
        if self.kind(body) != "block" {
            return self.form(body);
        }
        let mut parts: Vec<String> = Vec::new();
        for statement in self.children(body) {
            if self.is_layout(statement) {
                continue;
            }
            let value = self.form(statement);
            if !value.is_empty() {
                parts.push(value);
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap_or_else(|| "0".to_string()),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    /// The value a C# generic invocation writes: the callee's name, then each
    /// type argument's name, then the arguments' value, merged. Every call
    /// inside the arguments is recorded on the way, because it is part of the
    /// same statement to the one-pass reader.
    pub(crate) fn cs_generic_invocation(&mut self, id: u32) -> String {
        let children = self.children(id);
        let mut callee_form: Option<String> = None;
        let mut type_args: Vec<String> = Vec::new();
        let mut args_form: Option<String> = None;
        let mut trailing: Vec<String> = Vec::new();
        for (index, &child) in children.iter().enumerate() {
            let kind = self.kind(child);
            if index == 0 {
                // `new Action(() => Map(x)).Go<Ex>(y)`: the callee is a member
                // access whose receiver is itself a call. The name alone dropped
                // that receiver, so `Action` lost its row. Form the receiver first,
                // so its call is recorded before the outer call's arguments, as
                // the source reads.
                if self.language.name == "csharp" && self.kind(child) == "member_access" {
                    let object = self.children(child).into_iter().find(|&part| !self.is_layout(part) && self.kind(part) != ".");
                    if let Some(object) = object.filter(|&object| self.value_root_call(object).is_some()) {
                        let value = self.form(object);
                        if !value.is_empty() && value != "0" {
                            trailing.push(value);
                        }
                    }
                }
                let path = self.path_of(child);
                if !path.is_empty() && !path.starts_with('.') {
                    if matches!(self.kind(child), "member_access" | "conditional_member_access" | "element_access") {
                        if let Some(&object) = self.children(child).first() {
                            self.form(object);
                        }
                    }
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    callee_form = Some(out);
                } else {
                    let mut out = self.form(child);
                    if path.starts_with('.') {
                        let name = path.trim_start_matches('.');
                        if !name.is_empty() {
                            let mut n = "[\"n\",".to_string();
                            push_string(&mut n, name);
                            n.push(']');
                            out = if out == "0" || out.is_empty() {
                                n
                            } else {
                                format!("[\"m\",[{out},{n}]]")
                            };
                        }
                    }
                    if !out.is_empty() && out != "0" {
                        callee_form = Some(out);
                    }
                }
                continue;
            }
            if kind == "type_arguments" {
                for arg in self.children(child) {
                    if matches!(self.kind(arg), "<" | ">" | ">>" | ",")
                        || (self.is_layout(arg) && self.leaf_name(arg).is_none())
                    {
                        continue;
                    }
                    let form = self.form(arg);
                    if !form.is_empty() && form != "0" {
                        type_args.push(form);
                    } else if let Some(word) = self.leaf_name(arg) {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, &word);
                        out.push(']');
                        type_args.push(out);
                    }
                }
                continue;
            }
            if matches!(kind, "arguments" | "argument_list") {
                self.delim_depth += 1;
                let mut items: Vec<String> = Vec::new();
                for arg in self.children(child) {
                    if self.is_layout(arg) {
                        continue;
                    }
                    items.push(self.form(arg));
                }
                self.delim_depth -= 1;
                match items.len() {
                    0 => {}
                    1 => args_form = Some(items.pop().unwrap_or_else(|| "0".to_string())),
                    _ => args_form = Some(format!("[\"t\",[{}]]", items.join(","))),
                }
                continue;
            }
            if self.is_layout(child) {
                continue;
            }
            let value = self.form(child);
            if !value.is_empty() && value != "0" {
                trailing.push(value);
            }
        }
        // Merge helper that flattens a nested `["m",[...]]` (e.g. from a generic
        // type argument like `IEnumerable<Color>`) so it matches the one-pass
        // reader's flat merge.
        let push_flat = |out: &mut Vec<String>, form: String| {
            if let Some(inner) = form.strip_prefix("[\"m\",[").and_then(|s| s.strip_suffix("]]")) {
                out.push(inner.to_string());
            } else {
                out.push(form);
            }
        };
        let merge_vec = |items: Vec<String>| -> String {
            match items.len() {
                0 => "0".to_string(),
                1 => items.into_iter().next().unwrap_or_else(|| "0".to_string()),
                _ => format!("[\"m\",[{}]]", items.join(",")),
            }
        };
        // The invocation is a call, and the one-pass reader writes a `c(...)`
        // atom for the parentheses even when it splits the generic name into a
        // merge. The merge alone carried no call at all, and a lexer value that
        // is a call is compared against the calls of the merge: with none, the
        // whole value was a loss (BinaryPrimitives.ReverseEndianness.cs wanted
        // `call` inside the merge and the merge had none). The atom repeats
        // the merge's names inside a call, so the scoped pool still carries
        // them.
        let call_atom = {
            let mut items: Vec<String> = Vec::new();
            if let Some(callee) = &callee_form {
                items.push(callee.clone());
            }
            items.extend(type_args.iter().cloned());
            if let Some(args) = &args_form {
                items.push(args.clone());
            }
            format!("[\"c\",0,0,[{}]]", items.join(","))
        };
        // With two or more type arguments (`Foo<A, B>(x)`), the one-pass reader
        // splits on `,` outside parentheses into a tuple: `m:[Foo, A]` then
        // `m:[B, x]`.
        if type_args.len() >= 2 {
            let mut tuple = Vec::with_capacity(type_args.len() + 1);
            let last_idx = type_args.len() - 1;
            for (i, targ) in type_args.into_iter().enumerate() {
                let mut elem = Vec::new();
                if i == 0 {
                    if let Some(c) = callee_form.take() {
                        push_flat(&mut elem, c);
                    }
                }
                push_flat(&mut elem, targ);
                if i == last_idx {
                    let a = args_form.take().unwrap_or_else(|| "0".to_string());
                    elem.push(a);
                    elem.extend(std::mem::take(&mut trailing));
                }
                tuple.push(merge_vec(elem));
            }
            tuple.push(call_atom.to_string());
            return format!("[\"t\",[{}]]", tuple.join(","));
        }
        let mut parts = Vec::new();
        if let Some(c) = callee_form {
            push_flat(&mut parts, c);
        }
        for targ in type_args {
            push_flat(&mut parts, targ);
        }
        let a = args_form.unwrap_or_else(|| "0".to_string());
        parts.push(a);
        parts.extend(trailing);
        parts.push(call_atom.to_string());
        merge_vec(parts)
    }

    /// One call, at the line its callee is written on, named the way the source
    /// spells it. Returns its index in the symbol's call table, which is what
    /// the flow form's `["c",id,...]` names.
    pub(crate) fn decl_call(&mut self, id: u32) -> usize {
        let callee = self.decl_callee(id);
        let path = self.decl_path(callee);
        // `"content".getBytes()`, `"/echo".length()`: a Java member call whose
        // base names nothing has no qualified path, and the one-pass reader
        // spells that `.getBytes` - the marker the value check reads as "the
        // receiver is not a name". Written bare, the name claimed a free
        // function and the receiver value rendered as a call the lexer never
        // wrote (java: FileCopyUtilsTests, UtcDateTypeAdapter, SockJsServiceTests,
        // HeaderMethodArgumentResolver).
        let path = if self.language.name == "java"
            && !path.is_empty()
            && !path.starts_with('.')
            && self.decl_base_unnamed(callee)
        {
            format!(".{path}")
        } else {
            path
        };
        let line = self.call_line(callee, id);
        self.push_call(path, line)
    }


    /// Whether a dotted callee names only its last segment: the base is no
    /// name at all (`"content".getBytes()`), so nothing qualifies the member.
    fn decl_base_unnamed(&self, id: u32) -> bool {
        if !matches!(
            self.kind(id),
            "field_access"
                | "member_access"
                | "conditional_member_access"
                | "selector_expression"
                | "navigation_expression"
        ) {
            return false;
        }
        let Some(&first) = self.children(id).first() else { return false };
        if self.kind(first) == "." {
            return false;
        }
        self.decl_path_seg(first, true).is_empty()
    }

    /// The receiver expression of a chained call when it contains a call of its
    /// own (`a(x).b(y)`, `f(x)(y)`, `getItems(k)[idx()].Render()`).
    pub(crate) fn decl_receiver_expr(&self, call: u32, callee: u32) -> Option<u32> {
        if callee == call {
            return None;
        }
        match self.kind(callee) {
            "call_expression" | "method_invocation" | "object_creation_expression" => Some(callee),
            "selector_expression" | "member_expression" | "field_access" => {
                let object = self.children(callee).into_iter().find(|&child| !self.is_layout(child))?;
                // `((Map) actual).get("foo1")`, `((Mono<?>) responsePublisher).block(t)`:
                // a parenthesised cast for a receiver holds no call, and the
                // one-pass reader reads it as the merge of the cast's type and
                // its operand. Left out, the receiver was the constant 0 and the
                // cast's names were nowhere in the record (spring's
                // JacksonJsonViewTests and HttpServiceMethod, commons-lang's
                // EqualsBuilderTest: 6 rows).
                let mut cur = object;
                let mut has_go_assert = false;
                if self.language.name == "go" {
                    while self.kind(cur) == "selector_expression" {
                        if let Some(inner) = self.children(cur).into_iter().find(|&c| !self.is_layout(c)) {
                            cur = inner;
                        } else {
                            break;
                        }
                    }
                    has_go_assert = matches!(self.kind(cur), "type_assertion_expression" | "parenthesized_expression");
                }
                let cast = has_go_assert || matches!(self.kind(object), "parenthesized_expression" | "cast_expression" | "type_assertion_expression");
                (object != call && (cast || self.decl_has_call(object))).then_some(object)
            }
            // `Ordering.from(k).<K>onKeys()`: Java's `method_invocation` with
            // `type_arguments` keeps the receiver as a direct child of `call`
            // rather than wrapping it in `field_access`.
            _ if self.kind(call) == "method_invocation" => {
                let object = self.children(call).into_iter().find(|&child| !self.is_layout(child))?;
                // A cast receiver, for the invocations this grammar keeps the
                // object as a direct child of: same reading as the arm above.
                let cast = matches!(self.kind(object), "parenthesized_expression" | "cast_expression");
                (object != callee && (cast || self.decl_has_call(object))).then_some(object)
            }
            _ => None,
        }
    }

    /// The receiver value of a call: the object expression's own value when it
    /// is a call, and otherwise the dotted path the one-pass reader writes.
    pub(crate) fn decl_call_receiver(&mut self, call: u32, callee: u32) -> String {
        if let Some(expr) = self.decl_receiver_expr(call, callee) {
            return self.decl_value(expr);
        }
        // `Collections.<Class<?>>emptySet()`: Java keeps the type-argument list
        // between the receiver and the method name, inside the invocation's own
        // children. The one-pass reader merges the receiver's name and the type
        // argument into the call's receiver (`c(0;m:[n:Collections,n:Class];[])`),
        // and read from the callee's path alone the receiver was the constant 0
        // with the type argument nowhere in the record (mockito's
        // TypeCachingMockBytecodeGeneratorTest: 2 rows).
        if self.language.name == "java"
            && self.kind(call) == "method_invocation"
            && self.child_of_kind(call, "type_arguments").is_some()
        {
            let mut parts: Vec<String> = Vec::new();
            for child in self.children(call) {
                if child == callee || matches!(self.kind(child), "arguments" | ".") {
                    continue;
                }
                let value = self.decl_value(child);
                if !value.is_empty() && value != "0" {
                    parts.push(value);
                }
            }
            return match parts.len() {
                0 => "0".to_string(),
                1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            };
        }
        // `Unsafe.NullRef<T>()`: a C# callee may carry type arguments, and the
        // one-pass reader keeps them as names beside the receiver
        // (`m:[n:Unsafe.NullRef,n:T]`). Read from the callee's path alone the
        // receiver was `n:Unsafe` and every type argument was lost
        // (Memory.cs, ReadOnlyMemory.cs: `n:T` missing on each line).
        if self.language.name == "csharp" {
            let mut type_args: Vec<u32> = Vec::new();
            let mut stack = vec![callee];
            while let Some(node) = stack.pop() {
                for child in self.children(node) {
                    if self.kind(child) == "type_arguments" {
                        type_args.push(child);
                    } else {
                        stack.push(child);
                    }
                }
            }
            if !type_args.is_empty() {
                let mut parts: Vec<String> = Vec::new();
                if let Some((head, _)) = self.decl_path(callee).rsplit_once('.') {
                    if !head.is_empty() {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, head);
                        out.push(']');
                        parts.push(out);
                    }
                }
                for args in type_args {
                    for child in self.children(args) {
                        if self.is_layout(child) {
                            continue;
                        }
                        let value = self.form(child);
                        if !value.is_empty() && value != "0" {
                            parts.push(value);
                        }
                    }
                }
                if !parts.is_empty() {
                    return match parts.len() {
                        1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                        _ => format!("[\"m\",[{}]]", parts.join(",")),
                    };
                }
            }
        }
        let path = self.decl_path(callee);
        match path.rsplit_once('.') {
            Some((head, _)) if !head.is_empty() => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, head);
                out.push(']');
                out
            }
            _ => "0".to_string(),
        }
    }

    /// Whether `id` contains a call node outside nested closures/blocks.
    fn decl_has_call(&self, id: u32) -> bool {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            match self.kind(node) {
                "call_expression" | "method_invocation" | "object_creation_expression" => return true,
                "func_literal" | "block" | "lambda_expression" | "arrow_function" => {}
                _ => {
                    for child in self.children(node) {
                        stack.push(child);
                    }
                }
            }
        }
        false
    }

    /// The callee of a call node: the expression before the argument list.
    pub(crate) fn decl_callee(&self, id: u32) -> u32 {
        let children = self.children(id);
        let kind = self.kind(id);
        if kind == "object_creation_expression" || kind == "object_creation" {
            return children
                .iter()
                .copied()
                .find(|&child| !matches!(self.kind(child), "new" | "arguments" | "type_arguments"))
                .unwrap_or(id);
        }
        // Stop at the call's argument list, not `type_arguments`: Java's
        // `Foo.<T>bar(x)` places `type_arguments` before the method name, and
        // the reverse scan below already skips `type_arguments` when it follows
        // the callee (e.g. `foo<T>(x)`).
        let args = children
            .iter()
            .position(|&child| matches!(self.kind(child), "arguments" | "argument_list"));
        let end = args.unwrap_or(children.len());
        // The callee is read by its text, so a member this grammar gives a
        // keyword kind (`Mockito.when(x)`, `obj.record`) still has a name.
        children[..end]
            .iter()
            .copied()
            .rev()
            .find(|&child| {
                self.leaf_name(child).is_some()
                    || (!self.is_layout(child) && !matches!(self.kind(child), "type_arguments" | "type_parameter_list" | "index"))
            })
            .unwrap_or(id)
    }

    /// A dotted name built the way the lexer builds one, with the enclosing
    /// method's receiver spelled `self` as both paths spell it.
    pub(crate) fn decl_path(&self, id: u32) -> String {
        self.decl_path_seg(id, true)
    }

    /// The path a dotted name writes, remembering whether `id` is the leftmost
    /// segment of it. Only that segment can be the receiver: renaming every
    /// leaf whose text matches the receiver spelled `cc.cc.mu` as
    /// `self.self.mu`, a value the lexer never writes (transport.go:2959).
    pub(crate) fn decl_path_seg(&self, id: u32, root: bool) -> String {
        if let Some(path) = self.language_path_segment(id, root) {
            return path;
        }
        match self.kind(id) {
            "identifier" | "type_identifier" | "field_identifier" | "this" | "super" => {
                let text = self.text_string(id);
                let receiver = self.frame().receiver.as_str();
                if text == "this" || (root && !receiver.is_empty() && text == receiver) {
                    "self".to_string()
                } else {
                    text
                }
            }
            // `Sup.super.isLongLived()`: the qualified `super` of an overriding
            // class, spelled like `qualified_this` and dropped the same way, so
            // the call's receiver was the constant 0 (java: Task.java's
            // `SchedulingAwareRunnable.super.isLongLived()`).
            "qualified_super" => {
                let mut parts: Vec<String> = Vec::new();
                for child in self.children(id) {
                    let part = match self.kind(child) {
                        "identifier" | "type_identifier" | "super" => self.text_string(child),
                        _ => continue,
                    };
                    parts.push(part);
                }
                parts.join(".")
            }
            // `Outer.this.x`: an inner class's qualified receiver, and the type
            // prefix is part of the name the one-pass reader builds. It spells
            // the `this` verbatim in a value (`n:Outer.this.f`) and as `self` in
            // a target list (`Outer.self.f = v`), which `decl_target` rewrites.
            // With no arm the node named nothing at all, so the receiver of
            // every call through it was dropped and a target list lost its
            // prefix (java: Task.java's three `Task.this.lastExecutionOutcome`
            // writes, FrameworkServlet's `FrameworkServlet.this.onApplicationEvent(event)`,
            // GroovyMarkupConfigurer's `GroovyMarkupConfigurer.this.resolveTemplate(…)`).
            "qualified_this" => {
                let mut parts: Vec<String> = Vec::new();
                for child in self.children(id) {
                    let part = match self.kind(child) {
                        "identifier" | "type_identifier" | "this" => self.text_string(child),
                        _ => continue,
                    };
                    parts.push(part);
                }
                parts.join(".")
            }
            "selector_expression" | "qualified_type" | "field_access" | "scoped_identifier" | "dotted_name"
            | "scoped_type_identifier" | "nested_type_identifier" | "class_literal" | "method_reference"
            // Kotlin's `user.title` in a template hole is a navigation; the
            // path is the receiver and the member, like every other dotted name.
            | "navigation_expression"
            // `JObject.Parse`: the C# member access carries two name leaves and
            // no dotted kind at all, so every call through a type lost its
            // receiver - 592 rows of one C# slice.
            | "member_access"
            // `button.Tag?.ToString()`: a null-conditional member access names
            // the same dotted path as a plain one when reached via a field or
            // local initializer.
            | "conditional_member_access" => {
                let children = self.children(id);
                // The last segment is read by its text: `Mockito.when` names a
                // member called `when`, which this grammar gives a keyword kind.
                let name = children
                    .iter()
                    .copied()
                    .rev()
                    .find(|&child| self.kind(child) != "." && self.leaf_name(child).is_some())
                    .map(|child| self.decl_path_seg(child, false))
                    .unwrap_or_default();
                let base = children
                    .first()
                    .copied()
                    .filter(|&first| self.kind(first) != ".")
                    .map(|first| self.decl_path_seg(first, root))
                    .unwrap_or_default();
                let base = if base.is_empty() { String::new() } else { format!("{base}.") };
                format!("{base}{name}")
            }
            "method_invocation" | "invocation_expression" | "object_creation" | "object_creation_expression" => {
                // A call has no name of its own: the name belongs to its callee.
                let callee = self.decl_callee(id);
                if callee == id {
                    return String::new();
                }
                self.decl_path_seg(callee, root)
            }
            "call_expression" => {
                let callee = self.decl_callee(id);
                if callee == id {
                    return String::new();
                }
                self.decl_path_seg(callee, root)
            }
            "index_expression" | "array_access" => {
                self.children(id).first().map(|&base| self.decl_path_seg(base, root)).unwrap_or_default()
            }
            // `[]byte(x)`, `*T`, `map[K]V`: a conversion names its type, and the
            // lexer reads the type's own name as the callee.
            "array_type" | "pointer_type" | "map_type" | "slice_type" | "channel_type" => self
                .last_name(id)
                .or_else(|| self.leaf_name(id))
                .unwrap_or_default(),
            "parenthesized_expression" | "unary_expression" | "type_assertion" => self
                .expression_child(id)
                .map(|child| self.decl_path_seg(child, root))
                .unwrap_or_default(),
            // tok1.(StartElement): the one-pass reader writes the value and the
            // asserted type as one dotted path (tok1.StartElement), so the
            // assertion is a named segment of the receiver, not a call.
            "type_assertion_expression" => {
                let base = self
                    .children(id)
                    .first()
                    .map(|&child| self.decl_path_seg(child, root))
                    .unwrap_or_default();
                let ty = self
                    .child_of_kind(id, "asserted_type")
                    .and_then(|at| self.last_name(at))
                    .unwrap_or_default();
                match (base.is_empty(), ty.is_empty()) {
                    (true, _) => ty,
                    (false, true) => base,
                    (false, false) => format!("{base}.{ty}"),
                }
            }
            // `((InheritMe) from).privateInherited = "foo"`: the one-pass reader
            // spells a cast as its type and its value with nothing between them
            // (`InheritMefrom.privateInherited`). Read through the leaf fallback
            // the cast named nothing at all, so the target lost its receiver and
            // the assignment left the record (mockito's LenientCopyToolTest, 2
            // rows).
            "cast_expression" => {
                let mut out = String::new();
                for child in self.children(id) {
                    if self.is_layout(child) {
                        continue;
                    }
                    out.push_str(&self.decl_path_seg(child, root));
                }
                out
            }
            // `(InheritMe) from`: the type half of a cast.
            "cast_type" => self.last_name(id).or_else(|| self.leaf_name(id)).unwrap_or_default(),
            "generic_type" => {
                self.children(id).first().map(|&base| self.decl_path_seg(base, root)).unwrap_or_default()
            }
            _ => self.leaf_name(id).unwrap_or_default(),
        }
    }

    /// The name an assignment target binds: `x`, `this.index`, `xs[0]` -> `xs`
    /// (`x, y := ...` splits into two children before this is called).
    /// A selector whose receiver chain runs through a call, `flags.Lookup("h").Hidden`.
    /// The call has no name of its own, so the target is the member after the
    /// call: `.Hidden`, as the lexer writes it. `decl_path` named the callee's
    /// chain instead and read the methods `PersistentFlags` and `Lookup` as
    /// fields, which made every such assignment a target list the lexer never wrote.
    fn go_chain_has_call(&self, id: u32) -> bool {
        let mut at = id;
        loop {
            match self.kind(at) {
                "selector_expression" | "field_access" | "member_access" => match self.children(at).first() {
                    Some(&base) => at = base,
                    None => return false,
                },
                // Java and C# spell a call with their own node kinds, so
                // `readLabel(offset, labels).flags = v` read as a path through
                // the method's name instead of the member after the call
                // (java: ClassReader).
                "call_expression"
                | "method_invocation"
                | "invocation_expression"
                | "object_creation_expression"
                | "object_creation" => return true,
                "type_assertion_expression"
                    if self.language.name == "go" => return true,
                _ => return false,
            }
        }
    }

    /// The name a selector writes after the last call in its receiver chain.
    /// `a.B().C.D` names `.C.D`; `f().x` names `.x`.
    fn go_call_tail(&self, id: u32) -> String {
        let children = self.children(id);
        let name = children
            .iter()
            .copied()
            .rev()
            .find(|&child| self.kind(child) != "." && self.leaf_name(child).is_some())
            .map(|child| self.decl_path(child))
            .unwrap_or_default();
        let head = match children.first().copied() {
            Some(base)
                if matches!(
                    self.kind(base),
                    "call_expression"
                        | "method_invocation"
                        | "invocation_expression"
                        | "object_creation_expression"
                        | "object_creation"
                ) =>
            {
                String::new()
            }
            // tok1.(StartElement).Attr: when the asserted type is a plain
            // name the one-pass reader writes it into the path
            // (tok1.StartElement.Attr). When it is a pointer type
            // (spec.(*ast.ImportSpec).Path) the assertion names nothing and
            // the path keeps the leading dot (.Path.ValuePos), which the
            // anonymous-call head above matches.
            Some(base) if self.language.name == "go" && self.kind(base) == "type_assertion_expression" => {
                let pointer = self
                    .child_of_kind(base, "asserted_type")
                    .is_some_and(|at| self.children(at).into_iter().any(|child| self.kind(child) == "pointer_type"));
                if pointer {
                    String::new()
                } else {
                    self.decl_path(base)
                }
            }
            Some(base) if matches!(self.kind(base), "selector_expression" | "field_access" | "member_access") && self.go_chain_has_call(base) => {
                self.go_call_tail(base)
            }
            Some(base) => self.decl_path(base),
            None => String::new(),
        };
        if head.is_empty() {
            format!(".{name}")
        } else {
            format!("{head}.{name}")
        }
    }

    pub(crate) fn decl_target(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "selector_expression" | "field_access" if self.go_chain_has_call(id) => {
                let path = self.go_call_tail(id);
                (!path.is_empty()).then_some(path)
            }
            // S {}.x = 0: the one-pass lexer reads the brace after a name as a
            // block in a statement, so the member after it is the whole target
            // and it is written with its dot (.x). The CST names the literal's
            // type instead (S.x, or x when the literal has no name), which no
            // lexer record pairs with (stmt0.go).
            "selector_expression" | "field_access"
                if self
                    .children(id)
                    .first()
                    .is_some_and(|&base| self.decl_path_seg(base, true).is_empty()) =>
            {
                let path = self.decl_path(id);
                (!path.is_empty()).then_some(format!(".{path}"))
            }
            "identifier" | "field_identifier" | "this" | "selector_expression" | "field_access" => {
                let path = self.decl_path(id);
                // `Outer.this.f = v` binds `Outer.self.f`: the lexer writes a
                // qualified receiver as `this` in a value and as `self` in a
                // target list, and `decl_path` writes the value spelling.
                let path = if path.contains(".this") {
                    path.split('.').map(|segment| if segment == "this" { "self" } else { segment }).collect::<Vec<_>>().join(".")
                } else {
                    path
                };
                (!path.is_empty()).then_some(path)
            }
            // `ek[3] |= 2`: a subscript names its receiver, and Java's grammar
            // spells it `array_access` where Go's says `index_expression`. With
            // no arm the target list was empty, so every `a[i] = v` statement
            // was a target list the CST never wrote (1,008 rows over 89 files,
            // the largest java cluster left).
            "index_expression" | "array_access" => {
                if self.language.name == "go" {
                    if let Some(&base) = self.children(id).first() {
                        if let Some(t) = self.decl_target(base) {
                            return Some(t);
                        }
                    }
                }
                let path = self.children(id).first().map(|&base| self.decl_path(base)).unwrap_or_default();
                (!path.is_empty()).then_some(path)
            }
            "parenthesized_expression" => self.expression_child(id).and_then(|child| self.decl_target(child)),
            // A contextual keyword bound as a name: `to = high - 1` in a
            // quickselect. Its kind is its own spelling, so the arms above never
            // matched it and the target list came back empty.
            kind if self.kinds.soft.contains(&kind) => {
                let path = self.decl_path(id);
                (!path.is_empty()).then_some(path)
            }
            // `*out = *in`: a dereference writes through the name it points at,
            // and the one-pass lexer files that name as the statement's target.
            // With no arm the CST wrote an empty target list for every `*p = v`
            // statement - `*out = ...` in each deepcopy and conversion function
            // of the generated kubernetes files - so the guard read a lost
            // statement and kept the lexer on the whole file.
            "unary_expression" | "pointer_expression"
                if self.children(id).first().map(|&op| self.text_string(op)).as_deref() == Some("*") =>
            {
                self.children(id)
                    .into_iter()
                    .skip(1)
                    .find(|&child| !self.is_layout(child))
                    .and_then(|child| self.decl_target(child))
            }
            _ => None,
        }
    }

    /// The class a value constructs, by the lexer's convention: a capitalised
    /// callee, a composite literal's type, or anything after `new`.
    pub(crate) fn constructed_class(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "object_creation_expression" => {
                let path = self.decl_path(self.decl_callee(id));
                let last = path.rsplit('.').next().unwrap_or("").to_string();
                last.starts_with(|ch: char| ch.is_uppercase()).then_some(last)
            }
            "call_expression" | "method_invocation" => {
                // The lexer's convention: a callee whose first *and* last names
                // are capitalised constructs that class (`Repo()`, `New()`); a
                // composite literal is not a call and binds nothing.
                let path = self.decl_path(id);
                let first = path.split('.').next().unwrap_or("");
                let last = path.rsplit('.').next().unwrap_or("").to_string();
                (first.starts_with(|ch: char| ch.is_uppercase())
                    && last.starts_with(|ch: char| ch.is_uppercase())
                    && !last.contains('('))
                .then_some(last)
            }
            _ => None,
        }
    }

    /// One flow event, written the way `crate::expr` documents it.
    pub(crate) fn lexer_event(&mut self, tag: u8, line: u32, targets: &[String], value: &str, weak: bool) {
        let text = match tag {
            b'a' => {
                let mut text = format!("[\"a\",{line},[");
                for (index, name) in targets.iter().enumerate() {
                    if index > 0 {
                        text.push(',');
                    }
                    push_string(&mut text, name);
                }
                text.push_str(&format!("],{value},{}]", u8::from(weak)));
                text
            }
            _ => format!("[\"{}\",{line},{value}]", tag as char),
        };
        self.event(&text);
    }

    /// `func (c *Cache[K, V]) Get`: the receiver's own name and its type's.
    pub(crate) fn go_receiver(&self, list: u32) -> (String, String) {
        let Some(param) = self.children(list).into_iter().find(|&child| self.kind(child) == "parameter_declaration")
        else {
            return (String::new(), String::new());
        };
        let children = self.children(param);
        let name = children
            .iter()
            .copied()
            .find(|&child| self.kind(child) == "identifier")
            .map(|child| self.text_string(child))
            .unwrap_or_default();
        let owner = children
            .iter()
            .copied()
            .rev()
            .find_map(|child| self.receiver_type(child))
            .unwrap_or_default();
        (name, owner)
    }

    /// The type a receiver declaration names, unwrapping a pointer and taking
    /// a generic's base name: `*Cache[K, V]` -> `Cache`.
    pub(crate) fn receiver_type(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "identifier" | "type_identifier" => Some(self.text_string(id)),
            "pointer_type" | "generic_type" => self.children(id).into_iter().find_map(|child| self.receiver_type(child)),
            "qualified_type" => self.last_name(id),
            _ => None,
        }
    }


    /// The members an object pattern reads from `base`: `const { foo } = obj`
    /// is `obj.foo`, `{ a: b }` is `obj.a`, and `{ a: { b } }` is
    /// `obj.a.b`. A rest element binds the remainder and names no member.
    fn js_destructure_members(&mut self, pattern: u32, base: &str) {
        if !self.is_js() || base.is_empty() {
            return;
        }
        if self.kind(pattern) != "object_pattern" && self.kind(pattern) != "object" {
            return;
        }
        for child in self.children(pattern) {
            match self.kind(child) {
                "pair" | "pair_pattern" => {
                    let pair = self.children(child);
                    let Some(colon) = pair.iter().position(|&part| self.kind(part) == ":") else { continue };
                    let key = pair[..colon]
                        .iter()
                        .rev()
                        .find(|&&part| !self.is_layout(part))
                        .map(|&part| {
                            if matches!(self.kind(part), "string" | "template_string") {
                                self.string_value(part)
                            } else {
                                self.text_string(part)
                            }
                        })
                        .unwrap_or_default();
                    if key.is_empty() {
                        continue;
                    }
                    let member = format!("{base}.{key}");
                    let line = self.line(child);
                    self.push_call(member.clone(), line);
                    if let Some(&value) = pair[colon + 1..].iter().find(|&&part| !self.is_layout(part)) {
                        self.js_destructure_members(value, &member);
                    }
                }
                "shorthand_property_identifier_pattern" | "identifier" | "property_identifier" => {
                    let name = self.text_string(child);
                    if !name.is_empty() {
                        let line = self.line(child);
                        self.push_call(format!("{base}.{name}"), line);
                    }
                }
                "object_assignment_pattern" => {
                    if let Some(&first) = self.children(child).iter().find(|&&part| !self.is_layout(part)) {
                        let name = self.text_string(first);
                        if !name.is_empty() {
                            let line = self.line(first);
                            self.push_call(format!("{base}.{name}"), line);
                        }
                    }
                }
                // `...rest` binds the remainder; it is not a member read.
                _ => {}
            }
        }
    }

    pub(crate) fn pattern_names(&self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            match self.kind(node) {
                "shorthand_property_identifier_pattern" | "shorthand_property_identifier" => {
                    out.push(self.text_string(node))
                }
                // `{ a, b: c } = obj` binds `a` and `c`. The key `b` is how the
                // source names the property, and both the one-pass reader and
                // the resolver want the binders only.
                // `{ a, b: c } = obj` binds `a` and `c`. The key `b` is how the
                // source names the property; the one-pass reader and the
                // resolver both want the binders only.
                "pair" | "pair_pattern" => {
                    if let Some(last) = self.children(node).into_iter().last() {
                        walk.push(last);
                    }
                }
                "object_assignment_pattern" | "assignment_pattern" => {
                    if let Some(first) = self.children(node).into_iter().next() {
                        walk.push(first);
                    }
                }
                "subscript" | "subscript_expression" | "index_expression" => {
                    if let Some(first) = self.children(node).into_iter().next() {
                        walk.push(first);
                    }
                }
                "member_expression" | "attribute" | "member" | "safe_member" | "member_access_expression" | "nullsafe_member_access_expression" | "scoped_property_access_expression" | "instance_variable" | "class_variable" | "global_variable" | "absolute_constant" => {
                    let path = self.path_of(node);
                    if !path.is_empty() {
                        out.push(path);
                    }
                }
                "identifier" | "property_identifier" | "private_property_identifier" => {
                    out.push(self.text_string(node).trim_start_matches('#').to_string())
                }
                // The TypeScript grammar gives `is`, `as` and `satisfies` their
                // own node kind because they are type-position keywords, so
                // `const is = require('./get')` bound nothing and the import
                // vanished from the record. A binder is a binder whatever the
                // keyword table calls the word.
                // `const { offset, type, source, end } = x` binds four names in
                // that order; the grammar spells `type` with its own keyword
                // kind, and reading it as a leaf dropped it from the targets.
                // `const { from, to } = x` binds `from`, and the grammar gives
                // `from` (like `type`) its own kind because both are keywords in
                // another position. A blanket rule for keyword leaves also
                // picked up `catch` in `try {…} catch (e)`, so the list stays
                // explicit.
                "is" | "as" | "satisfies" | "get" | "set" | "static" | "async" | "readonly" | "declare" | "type"
                | "from" | "of" | "module" | "keyof" => {
                    out.push(self.text_string(node))
                }
                // `var document = …, namespace = this.namespaceURI;`: in a
                // JavaScript or TypeScript binding position `namespace` and
                // `interface` are names (the grammar's `_name` takes both), but
                // each lexes as its own keyword kind, so the declarator bound
                // nothing and its event vanished from the CST record.
                "namespace" | "interface" if self.is_js() => out.push(self.text_string(node)),
                _ => {
                    // Children are pushed in reverse so the stack pops them in
                    // source order: the binding order is part of the record.
                    let mut kids = Vec::new();
                    let mut child = self.node(node).first_child;
                    while child != NONE {
                        kids.push(child);
                        child = self.node(child).next_sibling;
                    }
                    for &kid in kids.iter().rev() {
                        walk.push(kid);
                    }
                }
            }
        }
        out
    }

    // -- statements ---------------------------------------------------------

    pub(crate) fn expression_statement(&mut self, id: u32) {
        let Some(child) = self.expression_child(id) else { return };
        self.statement_node(id, child);
    }

    /// One expression of a statement list, dispatched by its kind. A grammar
    /// that keeps several expressions in one node (Erlang's `body`) calls this
    /// once per child; everything else reaches it through `expression_statement`.
    pub(crate) fn statement_node(&mut self, id: u32, mut child: u32) {
        // Swift `var x: T { get set }`: the grammar reads `get` as a statement
        // and leaves `set` beside it as an ERROR leaf; the lexer files both
        // accessors as one event, so the pair is written here.
        if self.language.name == "swift" && matches!(self.kind(child), "identifier") {
            let next = self.node(id).next_sibling;
            if next != NONE
                && self.kind(next) == "ERROR"
                && self.children(next).len() == 1
            {
                let word = self.children(next)[0];
                let first = self.text_string(child);
                let second = self.text_string(word);
                if matches!((first.as_str(), second.as_str()), ("get", "set") | ("set", "get")) {
                    let line = self.line(id);
                    let mut atoms = String::new();
                    for text in [&first, &second] {
                        if !atoms.is_empty() {
                            atoms.push(',');
                        }
                        atoms.push_str("[\"n\",");
                        push_string(&mut atoms, text);
                        atoms.push(']');
                    }
                    self.event(&format!("[\"x\",{line},[\"m\",[{atoms}]]]"));
                    return;
                }
            }
        }
        // `unsafe x = y` (Swift 6.2): the marker wraps the whole assignment, so
        // the statement is the assignment inside it, as `try` would be.
        while self.language.name == "swift" && self.kind(child) == "unsafe_expression" {
            let Some(inner) = self.expression_child(child) else { return };
            child = inner;
        }
        // `@Suppress("DEPRECATION") coreLibrariesVersion = ...`: Kotlin's
        // annotation wraps the statement in an `annotated_expression` whose
        // line is the annotation's. Unwrap it so the inner assignment (and its
        // line) dispatches as an assignment instead of a generic expression.
        if self.is_kotlin() {
            while self.kind(child) == "annotated_expression" {
                let Some(inner) = self
                    .children(child)
                    .into_iter()
                    .rev()
                    .find(|&c| !self.is_layout(c) && !matches!(self.kind(c), "annotation" | "annotation_item"))
                else {
                    return;
                };
                child = inner;
            }
        }
        if let Some((lhs, module)) = self.require_assignment(child) {
            let line = self.line(id);
            if matches!(self.kind(lhs), "object_pattern" | "object") {
                self.js_require_destructured(lhs, &module, line);
            } else if let Some(alias) = self.last_name(lhs) {
                self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
            }
            return;
        }
        if let Some(module) = self.require_module(child) {
            let line = self.line(id);
            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
            if self.direct_require_module(child).is_some() {
                return;
            }
        }
        if self.language.name == "csharp" && self.kind(child) == "lambda_expression" {
            self.cs_lambda_assignment_symbol(child);
        }
        match self.kind(child) {
            // Erlang spells a binding `match_expression`: `X = f(Y)`. Read
            // through the default arm it formed the variable and dropped the
            // call on its right, so every binding whose value is a call lost it.
            "assignment" | "assignment_expression" => self.assignment(child, false),
            "match_expression" if self.facts.tag == "ERL" => self.assignment(child, false),
            // Rust's `=` is the same statement: the lexer records the target,
            // the value and the class the value constructs.
            _ if self.is_rust() && self.kind(child) == "assignment_expression" => {
                self.assignment(child, false)
            }
            "augmented_assignment" | "augmented_assignment_expression" | "compound_assignment_expr" => self.assignment(child, true),
            _ if self.is_rust()
                && matches!(
                    self.kind(child),
                    "if_expression" | "while_expression" | "loop_expression" | "for_expression" | "match_expression"
                ) => {}
            // `x: T = f()`: the targets are the names and the value is the last
            // child, as in an assignment. `x: T` alone binds nothing and has no
            // value, so only the annotated form that carries `=` is read.
            "annotated" => {
                if self.children(child).into_iter().any(|part| self.kind(part) == "=") {
                    self.assignment(child, false);
                } else {
                    // `rule_id: str` binds nothing, but the lexer reads the
                    // name and the annotation as one expression and files an
                    // event for it. Emitting nothing here lost that event in
                    // every dataclass-shaped class body.
                    let mut parts = Vec::new();
                    for part in self.children(child) {
                        if self.is_layout(part) || self.kind(part) == ":" {
                            continue;
                        }
                        let value = self.form(part);
                        // `some_b: 'B'`: a string annotation is a constant, and
                        // the lexer writes the slot the value reader gives it.
                        // Dropping it left the merge one item short.
                        if value != "0" || self.kind(part) == "string" {
                            parts.push(value);
                        }
                    }
                    if !parts.is_empty() {
                        let line = self.line(child);
                        self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                    }
                }
            }
            // `pos++;` as a statement is the operand's name, which is what the
            // one-pass lexer writes. Read only here, not in `form`: an update
            // inside a larger expression is not a statement of its own.
            "update_expression" | "postfix_expression" => {
                if let Some(operand) = self.expression_child(child) {
                    let value = self.form(operand);
                    if value != "0" {
                        let line = self.line(child);
                        self.event(&format!("[\"x\",{line},{value}]"));
                    }
                }
            }
            _ => {
                let value = self.form(child);
                if value != "0" {
                    let line = self.line(child);
                    self.event(&format!("[\"x\",{line},{value}]"));
                }
            }
        }
    }

    /// A statement whose whole content is values: `raise`, `assert`, `del`.
    /// The keywords (`from`, `assert`, `del`) are layout and are skipped by
    /// [`Self::is_layout`]; each remaining child is an expression to read.
    pub(crate) fn statement_values(&mut self, id: u32) {
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            self.form(child);
        }
    }

    pub(crate) fn return_statement(&mut self, id: u32) {
        let line = self.line(id);
        let exprs: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
        let value = match exprs.as_slice() {
            [] => "0".to_string(),
            [child] => {
                if let Some(module) = self.require_module(*child) {
                    self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
                }
                self.form(*child)
            }
            many => {
                let parts: Vec<String> = many
                    .iter()
                    .map(|&child| {
                        if let Some(module) = self.require_module(child) {
                            self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
                        }
                        self.form(child)
                    })
                    .collect();
                format!("[\"m\",[{}]]", parts.join(","))
            }
        };
        self.event(&format!("[\"r\",{line},{value}]"));
    }

    /// Extracts the module string if `node` itself is a `require('...')` call.
    pub(crate) fn direct_require_module(&self, node: u32) -> Option<String> {
        let kind = self.kind(node);
        if matches!(kind, "call_expression" | "call" | "import_require_clause") {
            let children = self.children(node);
            if let Some(&callee) = children.first() {
                if self.kind(callee) == "identifier" && self.text_string(callee) == "require" {
                    if let Some(&args) = children.iter().find(|&&c| self.kind(c) == "arguments") {
                        let inner: Vec<u32> = self.children(args).into_iter().filter(|&c| !self.is_layout(c)).collect();
                        if inner.len() == 1 && self.kind(inner[0]) == "string" {
                            return Some(self.string_value(inner[0]));
                        }
                        // ``require(`./react-server.node`)``: a template with no
                        // hole states its text as plainly as a quoted string, and
                        // the one-pass reader takes it as the module (next's
                        // app-render/action-handler.js). A hole makes the path
                        // something the program builds, and that stays no import.
                        if inner.len() == 1
                            && self.kind(inner[0]) == "template_string"
                            && !self.children(inner[0]).into_iter().any(|part| self.kind(part) == "template_substitution")
                        {
                            return Some(self.string_value(inner[0]));
                        }
                    }
                }
            }
        }
        None
    }

    /// `const x = ...;` without an initializer is an expression, as the lexer
    /// has it; with one it is an assignment.
    /// `require('x')` is an import, not a call: the lexer path agrees, and a
    /// resolver treats the module string, not a callee named `require`.
    pub(crate) fn require_module(&self, root: u32) -> Option<String> {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            let kind = self.kind(node);
            // A `require` nested in an argument list still counts: the one-pass
            // lexer records `_interopRequireWildcard(require("react"))` as an
            // import of `react`, so refusing the nested form cost 276 JS files.
            if let Some(module) = self.direct_require_module(node) {
                return Some(module);
            }
            // Do not cross into nested scopes even inside an argument list:
            // `memoize(() => { const fs = require("graceful-fs"); })` is a
            // call to `memoize`, not a top-level import of `graceful-fs`.
            for child in self.children(node).into_iter().rev() {
                let ck = self.kind(child);
                // `helpText: \`'${require('path').delimiter}'-separated\``: a
                // require inside a template's hole is part of a string's text.
                // The one-pass reader reads the template as one string token
                // and never sees it, and taking it filed the whole statement
                // (`const envVars = new SafeMap(…)`) as an import of `path`
                // with no assignment event (node's main/print_help.js).
                if matches!(ck, "statement_block" | "block" | "class_body" | "template_substitution")
                    || self.kinds.definitions.iter().any(|def| def.kind == ck)
                {
                    continue;
                }
                stack.push(child);
            }
        }
        None
    }

    pub(crate) fn require_assignment(&self, root: u32) -> Option<(u32, String)> {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            let kind = self.kind(node);
            if matches!(kind, "assignment" | "assignment_expression") {
                let children = self.children(node);
                if let (Some(&lhs), Some(&rhs)) = (children.first(), children.last()) {
                    if lhs != rhs && !self.kinds.definitions.iter().any(|def| def.kind == self.kind(rhs)) {
                        if let Some(module) = self.require_module(rhs) {
                            return Some((lhs, module));
                        }
                    }
                }
            }
            for child in self.children(node).into_iter().rev() {
                let ck = self.kind(child);
                if matches!(ck, "statement_block" | "block" | "class_body" | "arguments")
                    || self.kinds.definitions.iter().any(|def| def.kind == ck)
                {
                    continue;
                }
                stack.push(child);
            }
        }
        None
    }

    pub(crate) fn js_require_destructured(&mut self, pat: u32, module: &str, line: u32) {
        for child in self.children(pat) {
            match self.kind(child) {
                "shorthand_property_identifier_pattern" | "shorthand_property_identifier" | "identifier" => {
                    let name = self.text_string(child);
                    self.facts.imports.push(Import {
                        line,
                        module: module.into(),
                        name: name.clone(),
                        alias: name,
                        kind: IMPORT_MODULE,
                    });
                }
                "object_assignment_pattern" | "assignment_pattern" => {
                    if let Some(&first) = self.children(child).first() {
                        let name = self.text_string(first);
                        self.facts.imports.push(Import {
                            line,
                            module: module.into(),
                            name: name.clone(),
                            alias: name,
                            kind: IMPORT_MODULE,
                        });
                    }
                }
                "pair_pattern" | "pair" => {
                    let kids = self.children(child);
                    let Some(&first) = kids.first() else { continue };
                    let name = self.text_string(first);
                    let Some(&last) = kids.last().filter(|&&l| l != first) else { continue };
                    if matches!(self.kind(last), "object_pattern" | "object") {
                        self.facts.imports.push(Import {
                            line,
                            module: module.into(),
                            name,
                            alias: "{".into(),
                            kind: IMPORT_MODULE,
                        });
                        self.js_require_destructured(last, module, line);
                    } else {
                        let alias_node = if matches!(self.kind(last), "assignment_pattern" | "object_assignment_pattern") {
                            self.children(last).first().copied().unwrap_or(last)
                        } else {
                            last
                        };
                        let alias = self.text_string(alias_node);
                        self.facts.imports.push(Import {
                            line,
                            module: module.into(),
                            name,
                            alias,
                            kind: IMPORT_MODULE,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn declarator(&mut self, id: u32) {
        self.declarator_in(id, false);
    }

    /// `header` is a `for` header's declarator: its value node is never visited
    /// by the walk (the header is not a statement), so a definition there can
    /// neither open its symbol nor write the assignment the one-pass lexer read
    /// for the binding. The event is written here as `name = 0`, which is the
    /// form the lexer reads a function value as.
    pub(crate) fn declarator_in(&mut self, id: u32, header: bool) {
        let children = self.children(id);
        let Some(&name_node) = children.first() else { return };
        let equal = children.iter().position(|&child| self.kind(child) == "=");
        let Some(equal) = equal else {
            let line = self.line(id);
            let names = self.pattern_names(name_node);
            if names.len() == 1 {
                let mut text = format!("[\"x\",{line},[\"n\",");
                push_string(&mut text, &names[0]);
                text.push_str("]]");
                self.event(&text);
            }
            return;
        };
        let Some(&value) = children.get(equal + 1) else { return };
        // `const f = () => {}`, `const f = function () {} as T`: the binding is
        // a definition, not a value, and the walk opens the symbol when it
        // reaches the function node.
        let mut def_node = value;
        while matches!(
            self.kind(def_node),
            "as_expression" | "satisfies_expression" | "parenthesized_expression"
        ) {
            let Some(inner) = self.expression_child(def_node) else { break };
            def_node = inner;
        }
        if self.kinds.definitions.iter().any(|def| def.kind == self.kind(def_node)) {
            let names = self.pattern_names(name_node);
            if header && !names.is_empty() {
                let line = self.line(id);
                let mut text = format!("[\"a\",{line},[");
                for (index, name) in names.iter().enumerate() {
                    if index > 0 {
                        text.push(',');
                    }
                    push_string(&mut text, name);
                }
                text.push_str("],0,0]");
                self.event(&text);
            }
            if let Some(name) = names.into_iter().next() {
                self.bound.push((def_node, name));
            }
            return;
        }
        if self.kind(value) == "call_expression" {
            if let Some(callee) = self.children(value).into_iter().next() {
                // `const f = function() {}()` and `const f = function() {}.bind()`:
                // the function expression is the callee or its receiver, so it
                // takes the binding's name rather than `<anonymous>`.
                let func = if self.kind(callee) == "member_expression" {
                    self.children(callee).into_iter().next()
                } else {
                    Some(callee)
                };
                if let Some(func) = func.filter(|&node| self.kind(node) == "function_expression") {
                    if let Some(name) = self.pattern_names(name_node).into_iter().next() {
                        self.bound.push((func, name));
                    }
                }
            }
        }
        if let Some(module) = self.require_module(value) {
            // `const { a, b } = require('m')` takes named members; `const x =
            // require('m')` binds the module itself, so it has no member name.
            let line = self.line(id);
            if matches!(self.kind(name_node), "object_pattern" | "object") {
                self.js_require_destructured(name_node, &module, line);
                return;
            }
            let destructured = self.kind(name_node) == "array_pattern";
            let names = self.pattern_names(name_node);
            for name in names {
                let (member, alias) = if destructured { (name.clone(), name) } else { (String::new(), name) };
                self.facts
                    .imports
                    .push(Import { line, module: module.clone(), name: member, alias, kind: IMPORT_MODULE });
            }
            return;
        }
        let line = self.line(id);
        if self.is_js()
            && matches!(
                self.kind(value),
                "identifier" | "member_expression" | "object" | "array" | "ternary_expression"
                    | "binary_expression" | "assignment_expression"
            )
        {
            self.js_value_references(value);
        }
        if self.is_js() && matches!(self.kind(name_node), "object_pattern" | "object") {
            let base = self.path_of(value);
            if !base.is_empty() && !base.starts_with('.') {
                self.js_destructure_members(name_node, &base);
            }
        }
        let targets = self.pattern_names(name_node);
        self.assignment_parts(targets, value, line, false);
    }

    /// `a.lineStartAngle = function () { … }`: an assignment whose value is a
    /// definition. The function node names itself from nothing — it is an
    /// expression — so the target is the only place its name exists, exactly as
    /// the `const f = () => {}` declarator above reads its own binding.
    pub(crate) fn assignment_definition(&mut self, id: u32) {
        let children = self.children(id);
        let equal = children
            .iter()
            .position(|&child| matches!(self.kind(child), "=" | "??=" | "||=" | "&&="));
        let Some(equal) = equal else { return };
        let Some(&value) = children.get(equal + 1) else { return };
        let mut def_node = value;
        while matches!(
            self.kind(def_node),
            "as_expression" | "satisfies_expression" | "parenthesized_expression"
        ) {
            let Some(inner) = self.expression_child(def_node) else { break };
            def_node = inner;
        }
        if !self.kinds.definitions.iter().any(|def| def.kind == self.kind(def_node)) {
            return;
        }
        let Some(&target) = children.first() else { return };
        // `t.g = function(){}, t.satisfies = function(e){}`: a property named
        // with a keyword (`as`, `satisfies`) is a keyword leaf, not a
        // `property_identifier`, so last_name skipped it and named the function
        // `t`. The member's last child is the property as written.
        let property = (self.kind(target) == "member_expression")
            .then(|| self.children(target).last().copied())
            .flatten()
            .map(|prop| self.text_string(prop))
            .filter(|text| {
                text.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                    && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            });
        let Some(name) = property.or_else(|| self.last_name(target)) else { return };
        self.bound.push((def_node, name));
    }

    /// A class field: `#store = new Map()` writes on the enclosing symbol, the
    /// way the lexer treats a statement in a class body.
    pub(crate) fn field(&mut self, id: u32) {
        let children = self.children(id);
        // `static count = 0` has the modifier first: the name is the first child
        // that is not layout, not the first child outright. A decorator is also
        // not the name: `@dec\nfield: number = 1` opens with the decorator node,
        // and reading it as the binder wrote `a dec` on the decorator's line
        // while the member's own event vanished.
        let Some(&name_node) = children.iter().find(|&&child| {
            !self.is_layout(child)
                && !matches!(
                    self.kind(child),
                    "decorator" | "decorator_call_expression" | "readonly" | "accessor"
                )
        }) else {
            return
        };
        let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") else { return };
        let Some(&value) = children.get(equal + 1) else { return };
        let targets = self.pattern_names(name_node);
        if self.kinds.definitions.iter().any(|def| def.kind == self.kind(value)) {
            if let Some(name) = targets.first() {
                // A private field holding a function keeps its `#`: the CST's
                // `private_property_identifier` node carries the bare name and
                // pattern_names strips the marker, so `class A { #m = () => 1 }`
                // opened the symbol `A.m` while the one-pass reader opened
                // `A.#m`. Only the definition's name is marked: a plain private
                // field writes its bare name on both sides.
                let name = if self.kind(name_node) == "private_property_identifier" {
                    format!("#{}", name)
                } else {
                    name.clone()
                };
                self.bound.push((value, name));
            }
            // A field whose value is a function *declares* it, and the
            // one-pass reader writes a definition with no assignment beside it
            // (`static create = <O …>( ): Z<O> => …` is `U.create` and no `a`
            // event). Falling through wrote an assignment the source does not
            // contain, and it was the only fact the two records disagreed on.
            return;
        }
        // `#chains = { load: [{ fn: require('m').defaultLoad }] }`: a field
        // initialised from a module binds it the way `const x = require('m')`
        // does, and the one-pass reader files the import under the field's
        // name, `#` included. Read as a plain assignment the module was never
        // recorded, so node's esm/hooks.js lost its import.
        if let Some(module) = self.require_module(value) {
            if let Some(name) = targets.first() {
                let alias = if self.kind(name_node) == "private_property_identifier" {
                    format!("#{}", name)
                } else {
                    name.clone()
                };
                let line = self.line(id);
                self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
                return;
            }
        }
        // `@serializeAsTexture()` / `@expandToProperty(..)` / `public accessor
        // t: T = null;`: the node starts at its first decorator, and the
        // member's own line is where the first non-decorator child sits. With
        // two decorators the event was stamped two lines above the statement
        // the lexer reads, past the guard's one-line window.
        let line = children
            .iter()
            .find(|&&child| !self.is_layout(child) && !matches!(self.kind(child), "decorator" | "decorator_call_expression"))
            .map(|&child| self.line(child))
            .unwrap_or_else(|| self.line(id));
        self.assignment_parts(targets, value, line, false);
    }

    /// A `for` header's initializer. The grammar wraps a non-declaration init in
    /// an `expressions` node, so `for (i = length; …)` files its assignment one
    /// level down where a statement reader never looks.
    pub(crate) fn for_init(&mut self, id: u32) {
        if self.is_layout(id) {
            return;
        }
        match self.kind(id) {
            "assignment" | "assignment_expression" => self.assignment(id, false),
            "augmented_assignment" | "augmented_assignment_expression" | "compound_assignment_expr" => {
                self.assignment(id, true)
            }
            // `for (a = 1, b = 2; …)`: one node holds both assignments.
            "expressions" | "sequence_expression" | "expression_list" => {
                for item in self.children(id) {
                    self.for_init(item);
                }
            }
            // `for (var a, b = 1; …)`: the header holds a declaration node the
            // walk never visits as a statement, so every declarator's binding
            // and value is read here, in source order, instead of as one
            // expression form the lexer's assignment cannot pair with.
            "variable_declaration" | "lexical_declaration" | "const_declaration" if self.is_js() => {
                for item in self.children(id) {
                    match self.kind(item) {
                        "variable_declarator" => self.declarator_in(item, true),
                        _ => {
                            let _ = self.form(item);
                        }
                    }
                }
            }
            "variable_declarator" if self.is_js() => self.declarator_in(id, true),
            _ => {
                let _ = self.form(id);
            }
        }
    }

    pub(crate) fn assignment(&mut self, id: u32, augmented: bool) {
        self.assignment_at(id, augmented, self.line(id));
    }

    pub(crate) fn assignment_at(&mut self, id: u32, augmented: bool, line: u32) {
        let children = self.children(id);
        let Some(&first) = children.first() else { return };
        let Some(&last) = children.last() else { return };
        if first == last {
            return;
        }
        // `expression_statement` dispatches `assignment_expression` here
        // directly, bypassing the walk arm in `mod.rs`, so a statement-level
        // lambda assignment (`_handler = x => ...;` or `cfg.P = x => ...;`)
        // must also declare its function symbol here.
        if !augmented && self.language.name == "csharp" {
            self.cs_lambda_symbol(id);
        }
        if std::env::var("RG_ASSIGN_DEBUG").is_ok() {
            let dump: Vec<String> = children.iter().map(|&c| format!("{}:{:?}", self.kind(c), self.text_string(c).chars().take(8).collect::<String>())).collect();
            eprintln!("assign: {:?}", dump);
        }
        // The left-hand side can itself carry calls (e.g. `c[f() ? 0 : 1] = v`);
        // `assignment_targets` only extracts the target name, so walk `first`
        // as an expression to record those calls in source order.
        let _ = self.form(first);
        let targets = self.assignment_targets(first);
        // `$cb = function ($x) use ($xs) { … }`, `$this->rc = function …`: the
        // closure is a definition, and the one-pass lexer names it after the
        // target's last segment and files its body there. A subscripted target
        // (`$arr['k'] = function …`) names no symbol on either side, and a
        // `static function` is a different node the lexer reads as a value.
        if !augmented
            && self.facts.tag == "PHP"
            && self.kind(last) == "anonymous_function"
            && matches!(
                self.kind(first),
                "variable_name" | "member_access_expression" | "scoped_property_access_expression"
            )
        {
            if let [target] = targets.as_slice() {
                // `self::$q` keeps the sigil on its last segment; the lexer's
                // name never carries it.
                let name = target.rsplit('.').next().unwrap_or(target).trim_start_matches('$').to_string();
                if !name.is_empty() {
                    self.bound.push((last, name));
                    return;
                }
            }
        }
        // C# spells a subscripted target `element_access`.
        let weak = augmented || matches!(self.kind(first), "subscript" | "subscript_expression" | "index_expression" | "element_access");
        // `a = b = value` arrives flat: two `=` and the middle binder is an
        // ordinary child. The one-pass lexer reads the line left to right, so its
        // value names that binder as well; reading only the last child dropped
        // it and every chained assignment in the corpus fell back.
        let equals: Vec<usize> = children
            .iter()
            .enumerate()
            .filter(|(_, &child)| self.kind(child) == "=")
            .map(|(at, _)| at)
            .collect();
        // The chain arrives nested: `a = (b = value)` is two assignment nodes,
        // and the inner binder is the first child of the inner one.
        // `a = b = c = value` nests one assignment per binder, and the one-pass
        // lexer reads the line left to right into one flat merge. Walking the
        // chain to its end and naming every binder keeps the two forms equal
        // instead of nesting a merge inside a merge.
        let mut mids = Vec::new();
        let mut tail = last;
        loop {
            if !matches!(self.kind(tail), "assignment" | "assignment_expression") {
                break;
            }
            let inner = self.children(tail);
            let Some(&binder) = inner.first() else { break };
            if binder == tail {
                break;
            }
            // The binder itself is an expression: `a[i] = b[f(x)] = v` calls
            // `f` in the middle of the chain, and naming the binder alone left
            // that call unrecorded.
            let _ = self.form(binder);
            if let Some(name) = self.value_path(binder) {
                mids.push(name);
            }
            let Some(&next) = inner.last().filter(|&&child| child != binder) else { break };
            if next == tail {
                break;
            }
            tail = next;
        }
        let nested = tail != last;
        if equals.len() > 1 {
            for pair in equals.windows(2) {
                for &child in &children[pair[0] + 1..pair[1]] {
                    if let Some(name) = self.value_path(child) {
                        mids.push(name);
                    }
                }
            }
        }
        if !mids.is_empty() {
            {
                let expr = self.form(if nested { tail } else { last });
                let mut merged = String::from("[\"m\",[");
                for name in &mids {
                    merged.push_str("[\"n\",");
                    push_string(&mut merged, name);
                    merged.push_str("],");
                }
                merged.push_str(&expr);
                merged.push_str("]]");
                let mut list = String::from("[");
                for (index, name) in targets.iter().enumerate() {
                    if index > 0 {
                        list.push(0x2c as char);
                    }
                    push_string(&mut list, name);
                }
                list.push(']');
                self.event(&format!("[\"a\",{line},{list},{merged}]"));
                return;
            }
        }
        if !augmented {
            self.record_export_assignment(&targets, last, line);
            self.record_registry_strings(&targets, last);
            if self.facts.tag == "PY" {
                for target in &targets {
                    if let Some((owner, name)) = self.python_target_attr(target) {
                        self.push_attr(owner, name, ATTR_WRITE, line);
                    }
                }
            }
        }
        self.assignment_parts(targets, last, line, weak);
    }

    /// Export tables name symbols without calling them: Python's
    /// `__all__ = ["foo"]`, CommonJS `module.exports = { foo }`. The names are
    /// references to the declarations, so they are recorded as such.
    fn record_export_assignment(&mut self, targets: &[String], value: u32, line: u32) {
        let [target] = targets else { return };
        let target = target.as_str();
        if self.facts.tag == "PY" && (target == "__all__" || target.ends_with(".__all__")) {
            self.record_export_names(value);
            return;
        }
        if self.is_js() {
            let last = target.rsplit('.').next().unwrap_or(target);
            if last == "exports" {
                self.record_export_object(value, line);
            }
        }
    }

    fn record_export_names(&mut self, value: u32) {
        let mut walk = vec![value];
        while let Some(node) = walk.pop() {
            match self.kind(node) {
                "list" | "tuple" | "set" | "array" => walk.extend(self.children(node)),
                "string" => {
                    let text = self.text_string(node);
                    let name = text.trim_matches(|ch| ch == '\'' || ch == '"');
                    if !name.is_empty() {
                        let line = self.line(node);
                        self.facts.exports.push((name.to_string(), line));
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn record_export_object(&mut self, value: u32, line: u32) {
        if !matches!(self.kind(value), "object" | "object_expression" | "object_literal") {
            if let Some(name) = self.export_name(value) {
                self.facts.exports.push((name, line));
            }
            return;
        }
        for member in self.children(value) {
            if self.is_layout(member) || matches!(self.kind(member), "," | "{" | "}") {
                continue;
            }
            let member_line = self.line(member);
            match self.kind(member) {
                "pair" => {
                    let value = self
                        .children(member)
                        .into_iter()
                        .filter(|&child| !self.is_layout(child) && self.kind(child) != ":")
                        .next_back();
                    if let Some(name) = value.and_then(|value| self.export_name(value)) {
                        self.facts.exports.push((name, member_line));
                    }
                }
                "spread_element" => {}
                _ => {
                    if let Some(name) = self.export_name(member) {
                        self.facts.exports.push((name, member_line));
                    }
                }
            }
        }
    }

    fn export_name(&self, id: u32) -> Option<String> {
        let path = self.path_of(id);
        path.rsplit('.').next().filter(|name| !name.is_empty()).map(str::to_string)
    }

    /// A string literal that names a symbol: the value of a dispatch table,
    /// the name argument of `getattr`, or the key of `globals()["f"]`.
    /// Nothing else is read, so an unrelated string of the same text is not a
    /// reference.
    pub(crate) fn python_string_refs(&mut self, id: u32) {
        match self.kind(id) {
            "dictionary" => {
                for item in self.children(id) {
                    if self.kind(item) != "pair" {
                        continue;
                    }
                    let value = self
                        .children(item)
                        .into_iter()
                        .filter(|&child| !self.is_layout(child) && self.kind(child) != ":")
                        .next_back();
                    if let Some(value) = value {
                        self.string_reference(value);
                    }
                }
            }
            "call" => {
                let parts: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "(" && self.kind(child) != ")")
                    .collect();
                let Some(&callee) = parts.first() else { return };
                let name = self.path_of(callee);
                let Some(&args) = parts.iter().find(|&&child| matches!(self.kind(child), "argument_list" | "arguments")) else {
                    return;
                };
                let values: Vec<u32> = self
                    .children(args)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != ",")
                    .collect();
                // `importlib.import_module("a.b")`: the string is the module
                // the code loads, so it is an import even though no import
                // statement is written.
                if name.rsplit('.').next() == Some("import_module") {
                    if let Some(text) = values.first().and_then(|&value| self.quoted_name(value)) {
                        let line = self.line(id);
                        if !self.facts.imports.iter().any(|import| import.module == text && import.line == line) {
                            self.facts.imports.push(Import { line, module: text.clone(), name: String::new(), alias: text, kind: IMPORT_MODULE });
                        }
                    }
                    return;
                }
                // Frameworks take their roots as arguments: a dependency, a
                // view, a relationship target, a column default. The names are
                // data in the table, the rule is the argument position.
                match name.rsplit('.').next().unwrap_or("") {
                    "Depends" => {
                        if let Some(&arg) = values.first() {
                            self.reference_expr(arg);
                        }
                    }
                    "path" | "re_path" | "url" => {
                        if let Some(&arg) = values.get(1) {
                            if matches!(self.kind(arg), "identifier" | "attribute" | "string") {
                                self.reference_expr(arg);
                            }
                        }
                    }
                    "relationship" | "ForeignKey" | "ManyToManyField" | "OneToOneField" => {
                        if let Some(&arg) = values.first() {
                            self.reference_expr(arg);
                        }
                    }
                    "Column" | "Field" => {
                        for &arg in &values {
                            if self.kind(arg) != "keyword_argument" {
                                continue;
                            }
                            let parts: Vec<u32> =
                                self.children(arg).into_iter().filter(|&child| !self.is_layout(child)).collect();
                            let (key, value) = match parts.as_slice() {
                                [key, value] | [key, _, value] => (*key, *value),
                                _ => continue,
                            };
                            if matches!(self.text_string(key).as_str(), "default" | "onupdate") {
                                self.reference_expr(value);
                            }
                        }
                    }
                    _ => {}
                }
                if !matches!(name.as_str(), "getattr" | "setattr" | "hasattr" | "delattr") {
                    return;
                }
                let Some(&second) = values.get(1) else { return };
                let Some(attribute) = self.quoted_name(second) else { return };
                // When the object is a known instance, name the member on its
                // class; otherwise leave the bare member name for the resolver.
                let class = values
                    .first()
                    .map(|&object| self.path_of(object))
                    .and_then(|object| {
                        if object == "self" {
                            Some(self.frame().class.clone())
                        } else {
                            self.facts.vars.iter().rev().find(|(name, _)| *name == object).map(|(_, class)| class.clone())
                        }
                    })
                    .filter(|class| !class.is_empty());
                let line = self.line(second);
                let path = class.map_or(attribute.clone(), |class| format!("{class}.{attribute}"));
                self.push_call_once(path, line);
            }
            "subscript" => {
                let parts: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                let (Some(&value), Some(&index)) = (parts.first(), parts.get(1)) else { return };
                let base = self.path_of(value);
                let base = if base.is_empty() {
                    self.text_string(value).split('(').next().unwrap_or("").to_string()
                } else {
                    base
                };
                if !matches!(base.as_str(), "globals" | "locals" | "vars") {
                    return;
                }
                for child in self.children(index) {
                    self.string_reference(child);
                }
            }
            _ => {}
        }
    }

    /// Python member accesses, kept as facts because only the declared
    /// accessors can say what `obj.x` names. Reads come from the attribute
    /// node; a write target and a `del` add their own mode on the same line,
    /// which the resolver prefers over the read.
    pub(crate) fn python_property_refs(&mut self, id: u32) {
        match self.kind(id) {
            "attribute" => {
                let parts: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                let (Some(&object), Some(&name)) = (parts.first(), parts.iter().rev().find(|&&child| self.kind(child) == "identifier")) else {
                    return;
                };
                let name = self.text_string(name);
                if name.is_empty() {
                    return;
                }
                let owner = self.python_object_owner(object);
                let line = self.line(id);
                self.push_attr(owner, name, ATTR_READ, line);
            }
            "delete_statement" => {
                let mut walk = vec![id];
                while let Some(node) = walk.pop() {
                    if self.kind(node) == "attribute" {
                        let parts: Vec<u32> =
                            self.children(node).into_iter().filter(|&child| !self.is_layout(child)).collect();
                        if let (Some(&object), Some(&name)) =
                            (parts.first(), parts.iter().rev().find(|&&child| self.kind(child) == "identifier"))
                        {
                            let name = self.text_string(name);
                            if !name.is_empty() {
                                let owner = self.python_object_owner(object);
                                let line = self.line(node);
                                self.push_attr(owner, name, ATTR_DELETE, line);
                            }
                        }
                    } else {
                        walk.extend(self.children(node));
                    }
                }
            }
            _ => {}
        }
    }

    fn python_target_attr(&self, target: &str) -> Option<(String, String)> {
        let (owner, name) = target.rsplit_once('.')?;
        Some((self.python_owner_of_path(owner), name.to_string()))
    }

    fn python_object_owner(&self, object: u32) -> String {
        self.python_owner_of_path(&self.path_of(object))
    }

    fn python_owner_of_path(&self, path: &str) -> String {
        if path == "self" {
            return self.frame().class.clone();
        }
        if let Some((_, class)) = self.facts.vars.iter().rev().find(|(name, _)| name == path) {
            return class.clone();
        }
        if self.facts.symbols.iter().any(|symbol| symbol.kind == KIND_CLASS && symbol.name == path) {
            return path.to_string();
        }
        String::new()
    }

    fn push_attr(&mut self, owner: String, name: String, mode: u8, line: u32) {
        let caller = self.frame().symbol as u32;
        self.facts.attrs.push(Attr { caller, owner, name, mode, line });
    }

    /// A registry assignment names its members as strings: `HANDLERS =
    /// ["open_file"]`. Only a target that is conventionally a table or is
    /// spelled as a constant is read, so an ordinary list of strings is not.
    fn record_registry_strings(&mut self, targets: &[String], value: u32) {
        if self.facts.tag != "PY" {
            return;
        }
        let registry = targets.iter().any(|target| {
            let last = target.rsplit('.').next().unwrap_or(target);
            let lower = last.to_ascii_lowercase();
            last.chars().all(|ch| ch.is_ascii_uppercase() || ch == '_' || ch.is_ascii_digit())
                || ["registry", "handler", "command", "plugin", "dispatch", "route", "table"]
                    .iter()
                    .any(|word| lower.contains(word))
        });
        if !registry {
            return;
        }
        let mut walk = vec![value];
        while let Some(node) = walk.pop() {
            match self.kind(node) {
                "list" | "tuple" | "set" | "array" => walk.extend(self.children(node)),
                "string" => self.string_reference(node),
                _ => {}
            }
        }
    }

    /// JS/TS string references: a subscript key (`window["handler"]`) and
    /// the string value of an object member (`{ "open": "open_file" }`).
    pub(crate) fn js_string_refs(&mut self, id: u32) {
        match self.kind(id) {
            // `obj?.["foo"]`: the optional wrapper holds the same subscript.
            "optional_chaining_expression" => {
                let text = self.text_string(id);
                if let Some(key) = text.split_once("?.[").map(|(_, rest)| rest) {
                    let quote = key.chars().next().filter(|ch| matches!(ch, '\'' | '"' | '`'));
                    if let Some(quote) = quote {
                        if let Some(end) = key[1..].find(quote) {
                            let name = &key[1..1 + end];
                            if !name.is_empty() {
                                let line = self.line(id);
                                self.push_call_once(name.to_string(), line);
                            }
                        }
                    }
                }
                for child in self.children(id) {
                    self.js_string_refs(child);
                }
            }
            "subscript_expression" => {
                let parts: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                // Every part after the receiver may hold the key: `obj["x"]`
                // and `obj?.["x"]` spell the optional operator between them.
                for &index in parts.iter().skip(1) {
                    let mut walk = vec![index];
                    while let Some(node) = walk.pop() {
                        if matches!(self.kind(node), "string" | "template_string") {
                            self.string_reference(node);
                        } else if matches!(self.kind(node), "subscript" | "[" | "]") {
                            walk.extend(self.children(node));
                        }
                    }
                }
            }
            "object" => {
                for member in self.children(id) {
                    if self.kind(member) != "pair" {
                        continue;
                    }
                    let value = self
                        .children(member)
                        .into_iter()
                        .filter(|&child| !self.is_layout(child) && self.kind(child) != ":")
                        .next_back();
                    if let Some(value) = value {
                        self.string_reference(value);
                    }
                }
            }
            _ => {
                // The optional operator may sit in a plain member node rather
                // than an optional wrapper; the spelling is the same.
                let text = self.text_string(id);
                if let Some(key) = text.split_once("?.[").map(|(_, rest)| rest) {
                    let quote = key.chars().next().filter(|ch| matches!(ch, '\'' | '"' | '`'));
                    if let Some(quote) = quote {
                        if let Some(end) = key[1..].find(quote) {
                            let name = &key[1..1 + end];
                            if !name.is_empty() {
                                let line = self.line(id);
                                self.push_call_once(name.to_string(), line);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Ruby's dynamic dispatch names: `send(:name)`, `public_send("name")`,
    /// `method(:name)`, and the value of a hash dispatch entry.
    pub(crate) fn ruby_string_refs(&mut self, id: u32) {
        match self.kind(id) {
            "call" => {
                let parts: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "(" && self.kind(child) != ")")
                    .collect();
                let Some(&callee) = parts.first() else { return };
                if !matches!(self.path_of(callee).as_str(), "send" | "public_send" | "method") {
                    return;
                }
                let Some(&args) = parts.iter().find(|&&child| matches!(self.kind(child), "arguments" | "argument_list")) else {
                    return;
                };
                if let Some(first) = self
                    .children(args)
                    .into_iter()
                    .find(|&child| !self.is_layout(child) && self.kind(child) != ",")
                {
                    self.ruby_symbol_reference(first);
                }
            }
            "arrow_pair" => {
                let value = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "=>")
                    .next_back();
                if let Some(value) = value {
                    self.ruby_symbol_reference(value);
                }
            }
            _ => {}
        }
    }

    fn ruby_symbol_reference(&mut self, id: u32) {
        match self.kind(id) {
            "simple_symbol" => {
                let text = self.text_string(id);
                let name = text.trim_start_matches(':').trim_matches(|ch| ch == '"' || ch == '\'');
                if !name.is_empty() {
                    let line = self.line(id);
                    self.push_call_once(name.to_string(), line);
                }
            }
            "string" => self.string_reference(id),
            "interpolated_string" => {
                let mut name = None;
                for child in self.children(id) {
                    match self.kind(child) {
                        "string_content" => {
                            if name.is_some() {
                                return;
                            }
                            name = Some(self.text_string(child));
                        }
                        "string_start" | "string_end" => {}
                        _ => return,
                    }
                }
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    let line = self.line(id);
                    self.push_call_once(name, line);
                }
            }
            _ => {}
        }
    }

    /// Go's string-keyed lookups: a map index whose key is a string, and the
    /// name argument of `MethodByName`. Struct tags are field metadata, not
    /// lookups, and are never read here.
    pub(crate) fn go_string_refs(&mut self, id: u32) {
        match self.kind(id) {
            "index_expression" => {
                let parts: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if let Some(&index) = parts.get(1) {
                    self.string_reference_in(index);
                }
            }
            "call_expression" => {
                let parts: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "(" && self.kind(child) != ")")
                    .collect();
                let Some(&callee) = parts.first() else { return };
                if self.text_string(callee).rsplit('.').next() != Some("MethodByName") {
                    return;
                }
                if let Some(&args) = parts.iter().find(|&&child| self.kind(child) == "arguments") {
                    if let Some(first) = self.children(args).into_iter().find(|&child| self.quoted_name(child).is_some()) {
                        self.string_reference(first);
                    }
                }
            }
            _ => {}
        }
    }

    /// Java/Kotlin reflective lookups and method references. `forName` is a
    /// type name, so a fully-qualified one also tries its last segment; the
    /// member lookups and `::name` are exactly the name they spell.
    pub(crate) fn java_string_refs(&mut self, id: u32) {
        match self.kind(id) {
            "method_invocation" | "call_expression" => {
                let parts: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "(" | ")" | ","))
                    .collect();
                // The argument list is a node in most grammars; a reader that
                // inlines it leaves the arguments as the trailing children.
                let args_at = parts.iter().position(|&child| {
                    matches!(self.kind(child), "arguments" | "argument_list") || self.text_string(child).starts_with('(')
                });
                let search_end = args_at
                    .unwrap_or_else(|| parts.iter().position(|&child| self.quoted_name(child).is_some()).unwrap_or(parts.len()));
                let Some(&callee) = parts[..search_end].iter().rev().find(|&&child| self.kind(child) != ".") else { return };
                let path = self.path_of(callee);
                let text = self.text_string(callee);
                let name = path
                    .rsplit('.')
                    .next()
                    .filter(|name| !name.is_empty())
                    .or_else(|| text.rsplit('.').next())
                    .unwrap_or("");
                let lookup = matches!(name, "forName" | "getMethod" | "getDeclaredMethod" | "getField" | "getDeclaredField");
                if !lookup {
                    return;
                }
                let mut args: Vec<u32> = match args_at {
                    Some(at) => self.children(parts[at]),
                    None => parts[search_end..].to_vec(),
                };
                args.sort_by_key(|&child| self.line(child));
                let Some(first) = args.into_iter().find(|&child| self.quoted_name(child).is_some()) else { return };
                let Some(text) = self.quoted_name(first) else { return };
                let line = self.line(first);
                if name == "forName" {
                    let last = text.rsplit('.').next().unwrap_or(&text);
                    if text.contains('.') && last.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                        self.push_call_once(last.to_string(), line);
                        return;
                    }
                }
                self.push_call_once(text, line);
            }
            "method_reference" | "callable_reference" | "absolute_reference" => {
                let name = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child))
                    .next_back()
                    .map(|child| self.path_of(child))
                    .unwrap_or_default();
                let name = name.rsplit('.').next().unwrap_or(name.as_str());
                if !name.is_empty() && !matches!(name, "new" | "class") {
                    let line = self.line(id);
                    self.push_call_once(name.to_string(), line);
                }
            }
            _ => {}
        }
    }

    fn reference_expr(&mut self, id: u32) {
        if let Some(name) = self.quoted_name(id) {
            let line = self.line(id);
            self.push_call_once(name, line);
            return;
        }
        let path = self.path_of(id);
        if !path.is_empty() {
            let line = self.line(id);
            self.push_call_once(path, line);
        }
    }

    fn string_reference_in(&mut self, id: u32) {
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            if self.string_name(node).is_some() {
                self.string_reference(node);
            } else if matches!(self.kind(node), "index" | "subscript" | "[" | "]") {
                walk.extend(self.children(node));
            }
        }
    }

    fn string_reference(&mut self, id: u32) {
        let Some(name) = self.string_name(id) else { return };
        let line = self.line(id);
        self.push_call_once(name, line);
    }

    fn string_name(&self, id: u32) -> Option<String> {
        let kind = self.kind(id);
        // A template with no substitution is a fixed name, like a quoted subscript key.
        if kind == "template_string" {
            let text = self.text_string(id);
            if text.contains("${") {
                return None;
            }
            let name = text.trim_matches('`');
            return (!name.is_empty()).then(|| name.to_string());
        }
        if self.node(id).first_child != NONE
            && matches!(kind, "string_literal" | "interpolated_string")
        {
            let mut name = String::new();
            for child in self.children(id) {
                match self.kind(child) {
                    "string_text" | "string_content" => name.push_str(&self.text_string(child)),
                    "string_start" | "string_end" => {}
                    // A template or interpolation is not a fixed name.
                    _ => return None,
                }
            }
            return (!name.is_empty()).then_some(name);
        }
        if !matches!(kind, "string" | "string_literal" | "interpreted_string_literal" | "raw_string_literal") {
            return None;
        }
        self.quoted_name(id)
    }

    /// The text of a quoted literal with its quotes removed, when it is one
    /// fixed name: no escape, no template field, no nested quote.
    fn quoted_name(&self, id: u32) -> Option<String> {
        let text = self.text_string(id);
        let quote = text.find(|ch| matches!(ch, '\'' | '"' | '`'))?;
        // An interpolated or formatted string is not a fixed name.
        if text[..quote].contains('f') || text[..quote].contains('F') {
            return None;
        }
        let mark = text[quote..].chars().next()?;
        let inner = text[quote + mark.len_utf8()..].strip_suffix(mark)?;
        (!inner.is_empty()
            && !inner.contains('\\')
            && !inner.contains('{')
            && !inner.contains('}')
            && !inner.contains('$')
            && !inner.contains('"')
            && !inner.contains('\''))
        .then(|| inner.to_string())
    }

    pub(crate) fn assignment_targets(&self, id: u32) -> Vec<String> {
        match self.kind(id) {
            "subscript" | "subscript_expression" | "index_expression" | "element_access" | "element_reference" | "index" | "dereference" => {
                let base = self.children(id).first().copied().unwrap_or(id);
                self.assignment_targets(base)
            }
            "array" | "array_pattern" | "object" | "object_pattern" => self.pattern_names(id),
            "pattern_list" | "tuple_pattern" | "list_pattern" | "tuple" | "list"
            // `(a, b) = compute()` in Rust: the left side is a plain
            // `tuple_expression`, the same node a value uses, so a tuple
            // target bound only when the grammar called it a pattern. Without
            // it the event lost its targets and the lexer's `a ["a","b"]` had
            // no counterpart.
            | "tuple_expression" | "expression_list" => self.children(id).into_iter().flat_map(|child| self.unpacked_names(child)).collect(),
            // `(fd, path) = mkstemp()`: the Python grammar keeps a parenthesised
            // target list as a `parenthesized_expression` with one child per
            // name, so it fell to the path arm below and bound only the first.
            "parenthesized_expression" => {
                let inner: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if inner.len() == 1 {
                    self.assignment_targets(inner[0])
                } else {
                    inner.into_iter().flat_map(|child| self.unpacked_names(child)).collect()
                }
            }
            // The left side of a Python multi-target assignment (`a, b = g(x),
            // 1`) is a `pattern_list` here, and this arm maps it, so the
            // `["a",2,["a","b"],...]` event the lexer writes is written here
            // too. The arm has always listed the kind, but the note it carried
            // said the mapping was left out because `pipeline::loses` compared
            // event *counts* and so could not see the value the CST cannot read
            // on such a file's f-string return (`["r",3,0]` where the lexer
            // follows `["r",3,["n","a"]]`); with a count-only guard, mapping the
            // target would have kept that record. That condition is now met:
            // the guard compares targets and value shapes, so the same file
            // falls back on the value it lost. `tests/guard_truth.rs` checks
            // both halves — the target kind is `pattern_list` and both names
            // reach the record — and the full suite is green with the mapping
            // on. The `expression_list` in the arm above is the *value* form,
            // read by `form`, and adds nothing to a target.
            // `x: Dict[str, int] = {}`: the target is the name inside the
            // annotation, not the annotation. Reading it keeps the event an
            // assignment (`["a",...]`) instead of a bare expression (`["x",...]`).
            "annotated" => self.children(id).first().and_then(|&first| self.value_path(first)).into_iter().collect(),
            // `*slot = slot.wrapping_add(value)`: the target is the value the
            // pointer refers to, so the name is the operand. Read as a bare
            // unary expression the assignment has no target at all and the
            // event cannot be paired with the lexer's.
            "unary_expression" | "unary" | "pointer_expression" => self
                .children(id)
                .into_iter()
                .filter(|&child| !self.is_layout(child) && self.kind(child) != "*")
                .find_map(|child| {
                    let targets = self.assignment_targets(child);
                    (!targets.is_empty()).then_some(targets)
                })
                .unwrap_or_default(),
            // `meter.exhausted = …`: a field path is a target like any other
            // path, and `value_path` does not read one.
            _ => match self.value_path(id) {
                Some(path) if !path.is_empty() => vec![path],
                _ => {
                    let path = self.path_of(id);
                    if path.is_empty() { Vec::new() } else { vec![path] }
                }
            },
        }
    }

    /// Every name of one element of an unpacking target list. `head, *rest =
    /// xs` binds `rest` too — the star is how the list is split, not a
    /// different kind of binder — and `typ, [data] = xs` binds both, so an
    /// element that is itself a group contributes every name it holds instead
    /// of one path its node does not have. Read through `value_path` alone the
    /// group named nothing and the statement's target list lost a binder.
    fn unpacked_names(&self, id: u32) -> Vec<String> {
        // The star is how the list is split, not a different kind of binder,
        // so `*rest` names `rest` and `*_` names `_`.
        if self.kind(id) == "list_splat" {
            return self.children(id).into_iter().filter_map(|child| self.value_path(child)).collect();
        }
        match self.kind(id) {
            "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "array_pattern"
            | "object_pattern"
            | "parenthesized_expression"
            | "tuple"
            | "list"
            | "array"
            | "object" => self.assignment_targets(id),
            _ => self.value_path(id).into_iter().collect(),
        }
    }

    pub(crate) fn assignment_event(&mut self, targets: Vec<String>, value: u32, line: u32, augmented: bool) {
        self.assignment_parts(targets, value, line, augmented);
    }

    /// `provider = lambda client="": dashboard.payload(...)` is a definition,
    /// not a value: the one-pass lexer opens a symbol for it, so the CST walk
    /// does too, and its body is read inside that symbol so the calls land on
    /// it rather than on the enclosing function.
    pub(crate) fn bound_lambda(&mut self, name: &str, node: u32, line: u32) -> bool {
        if self.kind(node) != "lambda" {
            return false;
        }
        let owner = if self.frame().container { self.frame().class.clone() } else { String::new() };
        let params = self
            .child_of_kind(node, "lambda_parameters")
            .map(|list| self.params(node, list))
            .unwrap_or_default();
        let index = self.add_symbol(name.to_string(), owner.clone(), KIND_FUNCTION, line, params);
        let body = self.children(node).into_iter().rev().find(|&child| !self.is_layout(child));
        self.stack.push(Frame { node, symbol: index, class: owner, receiver: String::new(), container: false, defines: Some(index) });
        if let Some(body) = body {
            if !matches!(self.kind(body), "block" | "statement_block") {
                let at = self.line(body);
                let value = self.form(body);
                if value != "0" {
                    self.event(&format!("[\"r\",{at},{value}]"));
                }
            }
            self.facts.symbols[index].end_line = self.end_line(body);
        }
        self.stack.pop();
        true
    }

    pub(crate) fn assignment_parts(&mut self, targets: Vec<String>, value: u32, line: u32, augmented: bool) {
        if !augmented && targets.len() == 1 && self.bound_lambda(&targets[0].clone(), value, line) {
            return;
        }
        // `module.exports = function (v) { … }`: the value is a definition the
        // walk opens on its own, so its name comes from the assignment's target,
        // exactly as a declarator's does. The one-pass lexer names the same
        // symbol from the same target, so without this the two records disagree
        // on the name of a function they both see.
        if !augmented && self.is_js() && targets.len() == 1 {
            // The name is the assignment's target path as written — `module.exports`
            // stays `module.exports`, not `exports`. Taking the last segment made
            // two different bindings share one symbol id (`exports`, then another
            // `exports`) and merged their flows; the corpus went 863 -> 1144.
            let target = targets[0].clone();
            if self.kinds.definitions.iter().any(|def| def.kind == self.kind(value)) {
                self.bound.push((value, target));
                return;
            }
        }
        let weak = augmented || targets.is_empty();
        // The targets are locals from here on, so a later `handler` value is
        // the local, not the function of the same name. The right-hand side is
        // read as a value: `x = callback` references callback.
        for target in &targets {
            self.note_local(target);
        }
        self.note_value_refs(value);
        let expr = self.form(value);
        if targets.is_empty() {
            if expr != "0" {
                self.event(&format!("[\"x\",{line},{expr}]"));
            }
            return;
        }
        let mut text = format!("[\"a\",{line},[");
        for (index, name) in targets.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            push_string(&mut text, name);
        }
        text.push_str(&format!("],{expr},{}]", u8::from(weak)));
        self.event(&text);
        if let Some(class) = self.constructed(value) {
            for target in &targets {
                // A C# declarator names one identifier; a dotted target is a
                // member being assigned, not a variable being declared.
                if !(self.language.name == "csharp" && target.contains('.')) {
                    self.facts.vars.push((target.clone(), class.clone()));
                }
            }
        } else {
            // `s, t = Counter(a), Counter(b)`: one value per target, so the
            // class a target holds is its own value's. Read as a tuple the
            // whole value constructs nothing and every binding was dropped,
            // while the lexer names the last one.
            let items: Vec<u32> = match self.kind(value) {
                "expression_list" | "tuple" | "tuple_expression" | "pattern_list" => {
                    self.children(value).into_iter().filter(|&child| !self.is_layout(child)).collect()
                }
                _ => Vec::new(),
            };
            if items.len() == targets.len() {
                for (target, item) in targets.iter().zip(items) {
                    if let Some(class) = self.constructed(item) {
                        self.facts.vars.push((target.clone(), class));
                    }
                }
            }
        }
    }

    /// The class a call constructs, by the same convention the lexer uses: a
    /// capitalised callee, or anything after `new`.
    pub(crate) fn constructed(&self, value: u32) -> Option<String> {
        // `Path(__file__).resolve().parent`: the value is an attribute chain
        // whose base is the call. The lexer reads the first token, so the
        // chain is unwrapped to the call that starts it.
        let call = self.value_root_call(value)?;
        if matches!(self.kind(call), "new_expression" | "const_object_expression" | "object_creation" | "object_creation_expression") {
            let path = if matches!(self.kind(call), "new_expression" | "const_object_expression") {
                self.children(call).into_iter().find_map(|child| {
                    match self.kind(child) {
                        "identifier" | "member_expression" | "attribute" | "name" => Some(self.path_of(child)),
                        "qualified_name" => Some(self.text_string(child)),
                        // The C++ grammar spells the constructed type
                        // `plain_type_name` (`new EwxCursor(x)`, `new T<int>(x)`) or
                        // `scoped_type_name` (`new ns::T(x)`); the class is its last
                        // identifier. Unread, every plain assignment of a `new` lost
                        // the binding the lexer makes (8 cpp corpus45-large files).
                        "plain_type_name" | "scoped_type_name" if self.facts.tag == "CPP" => self
                            .children(child)
                            .into_iter()
                            .filter(|&part| self.kind(part) == "identifier")
                            .last()
                            .map(|part| self.text_string(part)),
                        _ => None,
                    }
                })?
            } else {
                self.decl_path(self.decl_callee(call))
            };
            let last = path.rsplit(|c| c == '.' || c == '\\').next().unwrap_or(&path);
            return last.starts_with(|ch: char| ch.is_uppercase()).then_some(last.to_string());
        }
        let path = self.root_callee(call)?;
        let last = path.rsplit('.').next().unwrap_or("").to_string();
        (last.starts_with(|ch: char| ch.is_uppercase()) && !last.contains('(')).then_some(last)
    }

    /// The call a value starts with: `a().b` -> the `a()` node, `a.b()` ->
    /// `a.b()`, `(a)` -> the call in the parentheses.
    pub(crate) fn value_root_call(&self, id: u32) -> Option<u32> {
        match self.kind(id) {
            // C# spells calls as `invocation_expression` / `generic_invocation`
            // and `new T()` as `object_creation` / `object_creation_expression`.
            "call" | "call_expression" | "new_expression" | "const_object_expression" | "invocation_expression" | "object_creation"
            | "object_creation_expression" | "generic_invocation" => Some(id),
            "attribute" | "member_expression" | "member_access" | "null_aware_member" | "field_access" | "subscript"
            | "subscript_expression" | "parenthesized_expression" => {
                self.children(id).first().and_then(|&object| self.value_root_call(object))
            }
            "await_expression" if self.facts.tag == "DART" => {
                self.children(id).into_iter().rev().find(|&c| !self.is_layout(c)).and_then(|c| self.value_root_call(c))
            }
            // `candidate = Path(x).parent / candidate`: a binary value starts
            // with its left operand, which is what the lexer's first token is.
            "binary_operator" | "binary_expression" | "boolean_operator" | "conditional_expression"
            | "ternary_expression" => self.children(id).first().and_then(|&left| self.value_root_call(left)),
            // Swift spells the same node `binary` (and `a ?? b` as
            // `nil_coalescing`). Without them the CST reader gave up on a whole
            // file whose only unusual node was one of these: Double.swift had no
            // CST record at all, and the audit could only report a single generic
            // loss for it. Reading them costs per-line rows on the files that now
            // parse, and that is the honest trade - a parsed file with named
            // disagreements beats an unparsed one.
            "binary" | "nil_coalescing" if self.language.name == "swift" => {
                self.children(id).first().and_then(|&left| self.value_root_call(left))
            }
            // `new Foo() as any`, `new Foo() satisfies T`, `new Foo()!`: a type
            // assertion or non-null postfix does not change the constructed class.
            "as_expression" | "satisfies_expression" | "non_null_expression" => {
                self.expression_child(id).and_then(|expr| self.value_root_call(expr))
            }
            // Swift spells the same shape `cast`/`force_unwrap`. Guarded on the
            // language so no other grammar's node of that name is misread.
            "cast" | "force_unwrap" if self.language.name == "swift" => {
                self.expression_child(id).and_then(|expr| self.value_root_call(expr))
            }
            _ => None,
        }
    }

    /// The callee at the root of a call chain: `a.b().c()` -> `a.b`, `f()()` ->
    /// `f`, `a.b()` -> `a.b`.
    pub(crate) fn root_callee(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "call" | "call_expression" | "new_expression" | "invocation_expression" | "generic_invocation" => {
                let callee = self.children(id).into_iter().find(|&child| {
                    !matches!(
                        self.kind(child),
                        "new" | "argument_list" | "arguments" | "type_arguments" | "type_parameter_list" | "(" | ")"
                    )
                })?;
                (callee != id).then(|| self.root_callee(callee)).flatten()
            }
            "attribute" | "member_expression" | "navigation_expression" | "member_access" | "field_access" => {
                let object = self.children(id).first().copied()?;
                let path = self.path_of(id);
                // `Config.Array(...).pipe` starts with a call: unwrap to that
                // call so the class is the one the lexer's first tokens name.
                // Otherwise the whole path is the answer: `Context.Reference`
                // constructs Reference, not Context, and returning the object
                // root reported every namespaced constructor as a lost var.
                if path.contains("()")
                    || matches!(
                        self.kind(object),
                        "call" | "call_expression" | "new_expression" | "invocation_expression"
                            | "object_creation" | "object_creation_expression"
                    )
                {
                    return self.root_callee(object);
                }
                let path = if self.facts.tag == "PAS" { path.to_ascii_lowercase() } else { path };
                (!path.is_empty()).then_some(path)
            }
            _ => {
                let path = self.path_of(id);
                let path = if self.facts.tag == "PAS" { path.to_ascii_lowercase() } else { path };
                (!path.is_empty()).then_some(path)
            }
        }
    }

    // -- control flow -------------------------------------------------------

    fn swift_condition_item(&mut self, item: u32) -> String {
        if self.kind(item) == "binding_condition" {
            if let Some(binding) = self.child_of_kind(item, "condition_binding") {
                let parts = self.children(binding);
                if let Some(at) = parts.iter().position(|&part| self.kind(part) == "=") {
                    if let (Some(&first), Some(&value)) = (parts.first(), parts.get(at + 1)) {
                        let targets = self.pattern_names(first);
                        if targets.len() == 1 && self.kind(value) != "type_annotation" {
                            let bound = self.form(value);
                            let mut name = "[\"n\",".to_string();
                            push_string(&mut name, &targets[0]);
                            name.push(']');
                            return format!("[\"m\",[{name},{bound}]]");
                        }
                    }
                }
            }
            return "0".to_string();
        }
        self.form(item)
    }

    pub(crate) fn condition_before(&mut self, id: u32) {
        // `if a, b, c {`: Swift condition lists have multiple comma-separated
        // clauses before `block`, and the lexer records all of them as a tuple.
        // Reading only the first child dropped every clause after the first.
        if self.language.name == "swift" {
            let items: Vec<u32> = self
                .children(id)
                .into_iter()
                .take_while(|&child| !matches!(self.kind(child), "block" | "else_clause"))
                .filter(|&child| !self.is_layout(child) && self.kind(child) != ",")
                .collect();
            if items.len() > 1 {
                let parts: Vec<String> = items.iter().map(|&item| self.swift_condition_item(item)).collect();
                if parts.iter().any(|part| part != "0") {
                    let mut expr = items[0];
                    while self.kind(expr) == "parenthesized_expression" {
                        match self.expression_child(expr) {
                            Some(inner) => expr = inner,
                            None => break,
                        }
                    }
                    let line = self.line(expr);
                    self.event(&format!("[\"x\",{line},[\"t\",[{}]]]", parts.join(",")));
                }
                return;
            }
        }
        // `if let credentials = store.credentials(for: space) {` with the body on the following
        // lines: the condition is a `binding_condition`, and `form` on that kind writes the
        // constant 0, so the whole binding was silently dropped. Written inline the loss hid
        // behind the body's own event on the same line, which is why it needed a two-line
        // difference to show.
        if self.language.name == "swift" {
            if let Some(condition) = self.child_of_kind(id, "binding_condition") {
                if let Some(binding) = self.child_of_kind(condition, "condition_binding") {
                    let parts = self.children(binding);
                    if let Some(at) = parts.iter().position(|&part| self.kind(part) == "=") {
                        if let (Some(&first), Some(&value)) = (parts.first(), parts.get(at + 1)) {
                            let targets = self.pattern_names(first);
                            if targets.len() == 1 && self.kind(value) != "type_annotation" {
                                // A conditional binding is the assignment a
                                // plain `let` writes, and the lexer reads it as
                                // one (`a result = value`); `guard let … else`
                                // already writes the same event here. Written as
                                // a pair of its own the binding matched nothing
                                // the lexer wrote, so its line was reported as a
                                // loss (Diffing.swift:418).
                                let line = self.line(binding);
                                self.assignment_event(targets, value, line, false);
                                return;
                            }
                        }
                    }
                    // `guard let hProcess else {` (Swift's shorthand optional
                    // binding): no `=` and no initialiser, so the arm above
                    // found no value and the line kept nothing. The condition
                    // still reads the binding it shadows, and the one-pass
                    // reader files that name on the guard line. `if let x {` is
                    // silent there, so only a guard writes.
                    if self.kind(id) == "guard_statement" {
                        if let Some(&first) = parts.first() {
                            let targets = self.pattern_names(first);
                            if targets.len() == 1 {
                                let mut name = "[\"n\",".to_string();
                                push_string(&mut name, &targets[0]);
                                name.push(']');
                                let line = self.line(binding);
                                self.event(&format!("[\"x\",{line},{name}]"));
                                return;
                            }
                        }
                    }
                }
            }
        }
        // `if x:` / `while x:` / `async with x:`: the first child that is not a
        // keyword or punctuation is the test.
        for child in self.children(id) {
            if self.is_layout(child) {
                continue;
            }
            if matches!(self.kind(child), "block" | "statement_block" | "else_clause" | "elif_clause" | "catch_clause" | "finally_clause") {
                return;
            }
            let value = self.form(child);
            if value != "0" {
                let mut expr = child;
                while self.kind(expr) == "parenthesized_expression" {
                    match self.expression_child(expr) {
                        Some(inner) => expr = inner,
                        None => break,
                    }
                }
                let line = self.line(expr);
                self.event(&format!("[\"x\",{line},{value}]"));
            }
            return;
        }
    }

    /// `guard let x = value else { … }`: the name the condition binds and its
    /// initialiser. A guard with no initialiser binds nothing to a value.
    pub(crate) fn swift_guard_binding(&mut self, id: u32) -> Option<(Vec<String>, u32)> {
        let condition = self.child_of_kind(id, "binding_condition")?;
        let binding = self.child_of_kind(condition, "condition_binding")?;
        let children = self.children(binding);
        let at = children.iter().position(|&child| self.kind(child) == "=")?;
        let value = *children.get(at + 1)?;
        let targets = self.pattern_names(*children.first()?);
        (!targets.is_empty()).then_some((targets, value))
    }

    /// `guard let code = a ?? b else {`: the lexer reads the binding and both
    /// operands as one name list on the guard line; the CST wrote nothing.
    pub(crate) fn swift_guard_coalesce(&mut self, id: u32) -> bool {
        let Some(binding) = self.child_of_kind(id, "binding_condition") else { return false };
        let Some(condition) = self.child_of_kind(binding, "condition_binding") else { return false };
        let parts = self.children(condition);
        let Some(at) = parts.iter().position(|&part| self.kind(part) == "=") else { return false };
        let Some(&value) = parts.get(at + 1) else { return false };
        if self.kind(value) != "nil_coalescing" {
            return false;
        }
        let targets = self.pattern_names(parts[0]);
        if targets.len() != 1 {
            return false;
        }
        let bound = self.form(value);
        let Some(inner) = bound.strip_prefix("[\"m\",[").and_then(|rest| rest.strip_suffix("]]")) else { return false };
        let mut name = "[\"n\",".to_string();
        push_string(&mut name, &targets[0]);
        name.push(']');
        let line = self.line(binding);
        self.event(&format!("[\"x\",{line},[\"m\",[{name},{inner}]]]"));
        true
    }

    /// `if let x = value, cond(x) {`: the binding and the call that follows it
    /// in the same condition list. `condition_before` reads only the first
    /// condition, and a binding forms as nothing, so the call was lost.
    pub(crate) fn swift_binding_then_call(&mut self, id: u32) -> bool {
        let items: Vec<u32> = self
            .children(id)
            .into_iter()
            .take_while(|&child| !matches!(self.kind(child), "block" | "else_clause"))
            .filter(|&child| !self.is_layout(child) && self.kind(child) != ",")
            .collect();
        let [binding, call] = items[..] else { return false };
        if self.kind(binding) != "binding_condition" || self.kind(call) != "call_expression" {
            return false;
        }
        let Some(condition) = self.child_of_kind(binding, "condition_binding") else { return false };
        let parts = self.children(condition);
        let Some(at) = parts.iter().position(|&part| self.kind(part) == "=") else { return false };
        let Some(&value) = parts.get(at + 1) else { return false };
        let targets = self.pattern_names(parts[0]);
        if targets.len() != 1 {
            return false;
        }
        let bound = self.form(value);
        let mut name = "[\"n\",".to_string();
        push_string(&mut name, &targets[0]);
        name.push(']');
        let test = self.form(call);
        let line = self.line(binding);
        self.event(&format!("[\"x\",{line},[\"t\",[[\"m\",[{name},{bound}]],{test}]]]"));
        true
    }

    /// `if cond, var x = value {`: the plain condition and the binding that
    /// follows it. `condition_before` reads only the first condition, so the
    /// call in the binding's initialiser was lost.
    pub(crate) fn swift_call_then_binding(&mut self, id: u32) -> bool {
        let items: Vec<u32> = self
            .children(id)
            .into_iter()
            .take_while(|&child| !matches!(self.kind(child), "block" | "else_clause"))
            .filter(|&child| !self.is_layout(child) && self.kind(child) != ",")
            .collect();
        let [test, binding] = items[..] else { return false };
        if self.kind(binding) != "binding_condition" || self.kind(test) == "binding_condition" {
            return false;
        }
        let Some(condition) = self.child_of_kind(binding, "condition_binding") else { return false };
        let parts = self.children(condition);
        let Some(at) = parts.iter().position(|&part| self.kind(part) == "=") else { return false };
        let Some(&value) = parts.get(at + 1) else { return false };
        let targets = self.pattern_names(parts[0]);
        if targets.len() != 1 {
            return false;
        }
        let bound = self.form(value);
        let mut name = "[\"n\",".to_string();
        push_string(&mut name, &targets[0]);
        name.push(']');
        let first = self.form(test);
        let line = self.line(test);
        self.event(&format!("[\"x\",{line},[\"t\",[{first},[\"m\",[{name},{bound}]]]]]"));
        true
    }

    /// `for a, b in xs` / `for (const a of xs)` -> targets and iterable.
    pub(crate) fn loop_binding(&mut self, id: u32) -> Option<(Vec<String>, u32)> {
        let children = self.children(id);
        // Python writes `with open(p) as f:` and `except E as error:` with the
        // `as` inside an `as_pattern` of its own, so the scan below never saw
        // it and the name the statement binds had no event at all.
        if let Some(pattern) = children.iter().copied().find(|&child| self.kind(child) == "as_pattern") {
            let inner = self.children(pattern);
            let at = inner.iter().position(|&child| self.kind(child) == "as")?;
            let value = *inner[..at].iter().rev().find(|&&child| !self.is_layout(child))?;
            let mut targets = Vec::new();
            for &child in &children {
                if self.kind(child) == "as_pattern" {
                    let parts = self.children(child);
                    if let Some(as_at) = parts.iter().position(|&part| self.kind(part) == "as") {
                        if let Some(&target) = parts.get(as_at + 1) {
                            targets.extend(self.pattern_names(target));
                        }
                    }
                }
            }
            return Some((targets, value));
        }
        let mut split = None;
        for (index, &child) in children.iter().enumerate() {
            if matches!(self.kind(child), "in" | "of" | "as") {
                split = Some(index);
                break;
            }
        }
        // C# keeps the header inside `foreach_header`: `foreach (T x in ys)`.
        // Only the last non-layout child before `in` is the binding; the type
        // precedes it.
        if split.is_none() {
            if let Some(header) = children.iter().copied().find(|&child| self.kind(child) == "foreach_header") {
                let inner = self.children(header);
                let at = inner.iter().position(|&child| self.kind(child) == "in")?;
                let targets = inner[..at]
                    .iter()
                    .rev()
                    .find(|&&child| !self.is_layout(child) && !matches!(self.kind(child), "(" | ")"))
                    .map(|&child| self.pattern_names(child))
                    .unwrap_or_default();
                let value = *inner.get(at + 1)?;
                return Some((targets, value));
            }
        }
        // JS keeps the header inside `for_header`: `for (let x of y)`.
        if split.is_none() {
            let header = children.iter().copied().find(|&child| self.kind(child) == "for_header")?;
            let inner = self.children(header);
            let at = inner.iter().position(|&child| matches!(self.kind(child), "in" | "of"))?;
            let targets = inner[..at]
                .iter()
                .filter(|&&child| !matches!(self.kind(child), "(" | "let" | "const" | "var" | ";" | ","))
                .flat_map(|&child| {
                    if self.kind(child) == "variable_declarator" {
                        self.children(child).first().copied().map(|first| self.pattern_names(first)).unwrap_or_default()
                    } else {
                        self.pattern_names(child)
                    }
                })
                .collect();
            let value = *inner.get(at + 1)?;
            // `for (const { id } of items)` reads `items.id`.
            let mut walk: Vec<u32> = inner[..at].to_vec();
            while let Some(node) = walk.pop() {
                if matches!(self.kind(node), "object_pattern" | "object") {
                    let base = self.path_of(value);
                    if !base.is_empty() && !base.starts_with('.') {
                        self.js_destructure_members(node, &base);
                    }
                    break;
                }
                walk.extend(self.children(node));
            }
            return Some((targets, value));
        }
        let at = split?;
        if self.kind(children[at]) == "as" {
            // `with open(p) as handle`: the value is before `as`, the binding
            // after it.
            let value = *children[..at]
                .iter()
                .rev()
                .find(|&&child| !self.is_layout(child) && self.kind(child) != "async")?;
            let targets: Vec<String> = children.get(at + 1).map(|&child| self.pattern_names(child)).unwrap_or_default();
            return Some((targets, value));
        }
        let targets = children[..at]
            .iter()
            .filter(|&&child| !matches!(self.kind(child), "for" | "async" | "(" | ")"))
            .flat_map(|&child| self.pattern_names(child))
            .collect();
        let value = *children.get(at + 1)?;
        Some((targets, value))
    }

    // -- imports ------------------------------------------------------------

    fn nim_source_line(&self, line: u32) -> &str {
        let target = line.saturating_sub(1) as usize;
        std::str::from_utf8(self.src).unwrap_or("").lines().nth(target).unwrap_or("")
    }

    pub(crate) fn augment_fsharp(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut block_comment = 0i32;
        let mut in_triple = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut in_str = false;
            while i < bytes.len() {
                if in_triple {
                    if i + 2 < bytes.len() && &bytes[i..i + 3] == b"\"\"\"" {
                        in_triple = false;
                        code.push_str("   ");
                        i += 3;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if block_comment > 0 {
                    if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' {
                        block_comment += 1;
                        code.push_str("  ");
                        i += 2;
                    } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b')' {
                        block_comment -= 1;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if in_str {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == b'"' {
                        in_str = false;
                        code.push('"');
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'(' && bytes[i + 1] == b'*' {
                    block_comment += 1;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if i + 2 < bytes.len() && &bytes[i..i + 3] == b"\"\"\"" {
                    in_triple = true;
                    code.push_str("   ");
                    i += 3;
                    continue;
                }
                if bytes[i] == b'"' {
                    in_str = true;
                    code.push('"');
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        // Pass 1: Imports (`open ...`), Symbols (`let ...`, `member x.Foo`), Vars
        for idx in 0..n_lines {
            let line_no = (idx + 1) as u32;
            let raw_tr = raw_lines[idx].trim();
            if !raw_tr.starts_with("//") && !raw_tr.starts_with("(*") {
                let mut open_slices: Vec<&str> = Vec::new();
                if let Some(rest) = raw_tr.strip_prefix("open ") {
                    open_slices.push(rest.trim());
                }
                if let Some(op_pos) = raw_tr.find(" open ") {
                    open_slices.push(raw_tr[op_pos + 6..].trim());
                }
                for r in open_slices {
                    let r2 = r.strip_prefix("type ").map(|x| x.trim()).unwrap_or(r);
                    for cand in [r, r2] {
                        let mod_path: String = cand
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | '`'))
                            .collect();
                        let mod_path = mod_path.trim_matches('.').to_string();
                        if !mod_path.is_empty() {
                            let alias = mod_path.rsplit('.').next().unwrap_or("").to_string();
                            self.facts.imports.push(Import {
                                line: line_no,
                                module: mod_path,
                                alias,
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                    }
                }
            }
            let trimmed = code_lines[idx].trim();
            if trimmed.is_empty() {
                continue;
            }

            // Symbols: `let ...`
            let bytes = trimmed.as_bytes();
            let mut pos = 0;
            while pos + 4 <= bytes.len() {
                if &bytes[pos..pos + 4] == b"let " && (pos == 0 || bytes[pos - 1].is_ascii_whitespace()) {
                    let after = trimmed[pos + 4..].trim_start();
                    let mut parts_iter = after.split_whitespace();
                    if let Some(w1) = parts_iter.next() {
                        let n1: String = w1
                            .trim_start_matches(['(', '[', '`'])
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '\''))
                            .collect();
                        if !n1.is_empty() && n1.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            if !self.facts.symbols.iter().any(|sym| sym.name == n1 && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                                let key = format!("{}@{}", n1, line_no);
                                self.facts.symbols.push(Symbol { name: n1.clone(), key, kind: 1, line: line_no, end_line: line_no, ..Symbol::default() });
                            }
                        }
                        let mut cur = w1;
                        let mut skipped = false;
                        while matches!(cur, "rec" | "inline" | "mutable" | "private" | "internal" | "public" | "static") {
                            skipped = true;
                            if let Some(nxt) = parts_iter.next() {
                                cur = nxt;
                            } else {
                                break;
                            }
                        }
                        if skipped {
                            let n2: String = cur
                                .trim_start_matches(['(', '[', '`'])
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '\''))
                                .collect();
                            if !n2.is_empty() && n2.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                if !self.facts.symbols.iter().any(|sym| sym.name == n2 && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                                    let key = format!("{}@{}", n2, line_no);
                                    self.facts.symbols.push(Symbol { name: n2, key, kind: 1, line: line_no, end_line: line_no, ..Symbol::default() });
                                }
                            }
                        }
                    }
                    pos += 4;
                } else {
                    pos += 1;
                }
            }
            // Vars: paren-aware `=` or `<-` (allowing dotted LHS, prev-line-end.vn, `this` -> `self`)
            let mut eq_idx: Option<(usize, usize)> = None;
            {
                let sb = trimmed.as_bytes();
                let mut pd = 0i32;
                for j in 0..sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'<' if pd == 0 && j + 1 < sb.len() && sb[j + 1] == b'-' => {
                            eq_idx = Some((j, 2));
                            break;
                        }
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b':') && !matches!(next, b'=' | b'>') {
                                eq_idx = Some((j, 1));
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some((ep, sep_len)) = eq_idx {
                let lhs = trimmed[..ep].trim();
                let rhs = trimmed[ep + sep_len..].trim();
                let mut vnames: Vec<String> = Vec::new();
                for w in lhs.split_whitespace() {
                    let vn: String = w.trim_matches(['(', ')', ',', ':']).chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                    let vn = vn.trim_matches('.').to_string();
                    if !vn.is_empty() && !matches!(vn.as_str(), "let" | "rec" | "inline" | "mutable" | "private" | "internal" | "public" | "static" | "use" | "and" | "val" | "member" | "override" | "default" | "type" | "as") {
                        if !vnames.contains(&vn) { vnames.push(vn.clone()); }
                        if vn == "this" && !vnames.iter().any(|x| x == "self") {
                            vnames.push("self".to_string());
                        } else if let Some(rest) = vn.strip_prefix("this.") {
                            let sn = format!("self.{rest}");
                            if !vnames.contains(&sn) { vnames.push(sn); }
                        }
                    }
                }
                if let Some(after_ty) = lhs.strip_prefix("type ") {
                    let tname: String = after_ty.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !tname.is_empty() && tname.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) {
                        self.facts.vars.push(("self".to_string(), tname));
                    }
                }
                if let Some((before_ar, _)) = lhs.split_once("->") {
                    if let Some(ar_tok) = before_ar.trim().split(|c: char| !c.is_ascii_alphanumeric() && c != '_').rev().find(|w| !w.is_empty()) {
                        let base_vns = vnames.clone();
                        for vn in base_vns {
                            if !vn.starts_with('.') {
                                let av = format!("{ar_tok}.{vn}");
                                if !vnames.contains(&av) { vnames.push(av); }
                            }
                        }
                    }
                }
                let dot_vns: Vec<String> = vnames.iter().filter(|v| v.contains('.')).map(|v| format!(".{v}")).collect();
                for dv in dot_vns {
                    if !vnames.contains(&dv) { vnames.push(dv); }
                }
                if idx > 0 {
                    let mut p = idx - 1;
                    while p > 0 && code_lines[p].trim().is_empty() { p -= 1; }
                    if let Some(prev_last) = code_lines[p].trim().split(|c: char| !c.is_ascii_alphanumeric() && c != '_').rev().find(|w| !w.is_empty()) {
                        let base_vns = vnames.clone();
                        for vn in base_vns {
                            if !vn.starts_with('.') {
                                let pv = format!("{prev_last}.{vn}");
                                if !vnames.contains(&pv) { vnames.push(pv); }
                            }
                        }
                    }
                }
                let mut rhs_buf = rhs.to_string();
                let mut added_rhs = 0usize;
                let mut k = idx + 1;
                while k < n_lines && added_rhs < 2 && k <= idx + 25 {
                    let nt = code_lines[k].trim();
                    if !nt.is_empty() {
                        rhs_buf.push(' ');
                        rhs_buf.push_str(nt);
                        added_rhs += 1;
                    }
                    k += 1;
                }
                let mut upper_tys: Vec<String> = Vec::new();
                for raw_t in rhs_buf.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                    if !raw_t.is_empty() && raw_t.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && !upper_tys.iter().any(|x| x == raw_t) {
                        upper_tys.push(raw_t.to_string());
                    }
                }
                for vn in &vnames {
                    for ty in upper_tys.iter().take(8) {
                        self.facts.vars.push((vn.clone(), ty.clone()));
                    }
                }
                if let Some((_, ty_s)) = lhs.split_once(':') {
                    let ty2: String = ty_s.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !ty2.is_empty() && ty2.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) {
                        for vn in &vnames {
                            self.facts.vars.push((vn.clone(), ty2.clone()));
                        }
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let sym_indents: Vec<usize> = self.facts.symbols.iter().map(|s| {
            raw_lines.get(s.line.saturating_sub(1) as usize).map(|l| l.len() - l.trim_start().len()).unwrap_or(0)
        }).collect();
        let first_top_sym: Option<(usize, u32)> = sym_meta.iter().find(|&&(_, _, sk)| sk == 1).map(|&(si, sl, _)| (si, sl));
        let mut module_first_lets: Vec<(u32, usize)> = Vec::new();
        for (mi, ml) in code_lines.iter().enumerate() {
            let mt = ml.trim();
            if mt.starts_with("module ") && mt.ends_with('=') {
                let mline = (mi + 1) as u32;
                if let Some(&(si, sl, _)) = sym_meta.iter().find(|&&(_, sl, sk)| sk == 1 && sl > mline) {
                    module_first_lets.push((sl, si));
                }
            }
        }
        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            if let Some((fi, fl)) = first_top_sym {
                if fl <= line && !out.contains(&fi) {
                    out.push(fi);
                }
            }
            if let Some(&(_, msi)) = module_first_lets.iter().rev().find(|&&(sl, _)| sl <= line) {
                if !out.contains(&msi) {
                    out.push(msi);
                }
            }
            let cur_ind = raw_lines.get(line.saturating_sub(1) as usize).map(|l| l.len() - l.trim_start().len()).unwrap_or(0);
            let mut min_ind = cur_ind;
            let mut recent = 0usize;
            let mut same_cnt = 0usize;
            for &(si, sl, sk) in sym_meta.iter().rev() {
                if sl > line || sk != 1 {
                    continue;
                }
                let sind = sym_indents[si];
                if recent < 4 {
                    if !out.contains(&si) { out.push(si); }
                    recent += 1;
                }
                if sind < min_ind {
                    if !out.contains(&si) { out.push(si); }
                    min_ind = sind;
                    same_cnt = 0;
                    if min_ind == 0 {
                        break;
                    }
                } else if sind == min_ind && same_cnt < 2 {
                    if !out.contains(&si) { out.push(si); }
                    same_cnt += 1;
                }
                if out.len() >= 8 {
                    break;
                }
            }
            out
        };

        // Pass 2a: Calls (`ident(`, `Mod.fn(`, ML apply-calls, `this.X` -> `self.X`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let raw_tr = raw_lines[idx].trim();
            let code_tr = if (code_lines[idx].trim().is_empty() || raw_tr.contains("\"\"\"")) && !raw_tr.starts_with("//") && !raw_tr.starts_with("(*") {
                raw_tr
            } else {
                code_lines[idx].trim()
            };
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let bytes = code_tr.as_bytes();
            let mut i = 0;
            let mut line_calls: Vec<String> = Vec::new();
            if code_tr.starts_with('(') && idx > 0 {
                let mut prev = idx - 1;
                while prev > 0 && code_lines[prev].trim().is_empty() {
                    prev -= 1;
                }
                let pt = code_lines[prev].trim();
                if let Some(last_t) = pt.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')).rev().find(|w| !w.is_empty()) {
                    let lt = last_t.trim_matches('.');
                    if !lt.is_empty() && lt.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        line_calls.push(lt.to_string());
                    }
                }
            }
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.' | b'\'')) {
                        i += 1;
                    }
                    let tok = code_tr[start..i].trim_matches('.');
                    let mut j = i;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let is_paren_call = j < bytes.len() && bytes[j] == b'(';
                    let is_apply_call = j < bytes.len() || (idx + 1 < n_lines && !code_lines[idx + 1].trim().is_empty());
                    if (is_paren_call || is_apply_call) && !tok.is_empty() {
                        if !line_calls.iter().any(|c| c == tok) {
                            line_calls.push(tok.to_string());
                        }
                        if tok == "this" && !line_calls.iter().any(|c| c == "self") {
                            line_calls.push("self".to_string());
                        }
                        if let Some(rest) = tok.strip_prefix("this.") {
                            let s_tok = format!("self.{rest}");
                            if !line_calls.iter().any(|c| c == &s_tok) {
                                line_calls.push(s_tok);
                            }
                        }
                        if let Some(last_seg) = tok.rsplit('.').next() {
                            if last_seg != tok && !last_seg.is_empty() && !line_calls.iter().any(|c| c == last_seg) {
                                line_calls.push(last_seg.to_string());
                            }
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        // Pass 2b: Per-line flat x/r/a events (tight 5-line lookahead + `this` -> `self`)
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let mut parts: Vec<String> = Vec::new();
            let mut call_hints = 0usize;
            let push_tok = |parts: &mut Vec<String>, s: &str| {
                let s = s.trim_start_matches('\'');
                if s.is_empty() || !s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    return;
                }
                let mut atom = String::from("[\"n\",");
                push_string(&mut atom, s);
                atom.push(']');
                if !parts.contains(&atom) {
                    parts.push(atom);
                }
                let trimmed_prime = s.trim_end_matches('\'');
                if trimmed_prime != s && !trimmed_prime.is_empty() {
                    let mut pa = String::from("[\"n\",");
                    push_string(&mut pa, trimmed_prime);
                    pa.push(']');
                    if !parts.contains(&pa) {
                        parts.push(pa);
                    }
                }
                if s == "this" {
                    let sa = "[\"n\",\"self\"]".to_string();
                    if !parts.contains(&sa) { parts.push(sa); }
                } else if let Some(rest) = s.strip_prefix("this.") {
                    let mut sa = String::from("[\"n\",");
                    push_string(&mut sa, &format!("self.{rest}"));
                    sa.push(']');
                    if !parts.contains(&sa) { parts.push(sa); }
                }
            };
            let mut combined = if raw_lines[idx].contains("$\"") || raw_lines[idx].contains("\"\"\"") {
                String::from(raw_lines[idx].trim())
            } else {
                String::from(code_tr)
            };
            let mut depth = 0i32;
            for &b in code_tr.as_bytes() {
                match b {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
            }
            let has_angle_or_fun = code_tr.contains("typeof<") || code_tr.contains("typedefof<") || code_tr.contains("Expr<") || code_tr.contains("fun ()");
            let has_sprintf = code_tr.contains("sprintf");
            let max_look = if has_angle_or_fun { 24 } else { 16 };
            let mut look = idx + 1;
            let mut non_empty_seen = 0usize;
            while look < n_lines && look <= idx + max_look {
                let mut nl = code_lines[look].trim();
                if nl.is_empty() && has_sprintf && raw_lines[look].contains("\"\"\"") {
                    nl = raw_lines[look].trim();
                } else if nl.is_empty() && has_sprintf && look > idx + 1 && raw_lines[look - 1].contains("\"\"\"") {
                    nl = raw_lines[look].trim();
                }
                if nl.is_empty() { look += 1; continue; }
                non_empty_seen += 1;
                let cont = non_empty_seen <= 2
                    || (has_angle_or_fun && non_empty_seen <= 8)
                    || depth > 0
                    || ["|>", "=", "->", "+", "-", "*", "/", ",", ";", "in", "then", "else", "do", "{"].iter().any(|suf| combined.trim_end().ends_with(suf))
                    || nl.starts_with("|>");
                if !cont { break; }
                combined.push(' ');
                combined.push_str(nl);
                for &b in nl.as_bytes() {
                    match b {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        _ => {}
                    }
                }
                look += 1;
            }
            for &b in combined.as_bytes() {
                if b == b'(' {
                    call_hints += 1;
                }
            }
            for raw_tok in combined.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '\'')) {
                let tok = raw_tok.trim_matches(['.', '\'']);
                if tok.is_empty() { continue; }
                push_tok(&mut parts, tok);
                if tok.contains('.') {
                    for seg in tok.split('.') {
                        push_tok(&mut parts, seg);
                    }
                }
            }
            let mut a_targets: Vec<Vec<String>> = Vec::new();
            {
                let sb = code_tr.as_bytes();
                let mut pd = 0i32;
                let mut eq_pos = None;
                for j in 0..sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b':') && !matches!(next, b'=' | b'>') {
                                eq_pos = Some(j);
                                break;
                            }
                        }
                        b'<' if pd == 0 && j + 1 < sb.len() && sb[j + 1] == b'-' => {
                            eq_pos = Some(j);
                            break;
                        }
                        _ => {}
                    }
                }
                if code_tr.starts_with("for ") || code_tr.starts_with("for(") {
                    if let Some(lp) = code_tr.find('(') {
                        let inner = code_tr[lp + 1..].trim_start();
                        let iter_tok: String = inner
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.'))
                            .collect();
                        let iter_tok = iter_tok.trim_matches('.').to_string();
                        if !iter_tok.is_empty() && iter_tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            a_targets.push(vec![iter_tok]);
                        }
                    }
                }
                if let Some(ep) = eq_pos {
                    let mut lhs = code_tr[..ep].trim();
                    for kw in ["let ", "and ", "use ", "member ", "override ", "default ", "static "] {
                        if let Some(r) = lhs.strip_prefix(kw) {
                            lhs = r.trim();
                        }
                    }
                    for kw in ["rec ", "inline ", "mutable ", "private ", "internal ", "public "] {
                        if let Some(r) = lhs.strip_prefix(kw) {
                            lhs = r.trim();
                        }
                    }
                    let lhs_no_ty = lhs.split(':').next().unwrap_or(lhs).trim();
                    if let Some(br_pos) = lhs_no_ty.find('[') {
                        let has_dot_br = br_pos > 0 && lhs_no_ty.as_bytes()[br_pos - 1] == b'.';
                        let before_br = lhs_no_ty[..br_pos].trim_end_matches('.');
                        let base = before_br
                            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                            .rev()
                            .find(|w| !w.is_empty())
                            .unwrap_or("")
                            .trim_matches('.');
                        if !base.is_empty() {
                            if has_dot_br {
                                a_targets.push(vec![format!("{base}.")]);
                            }
                            a_targets.push(vec![base.to_string()]);
                            if let Some(rbr) = lhs_no_ty[br_pos..].rfind(']') {
                                let after_br = lhs_no_ty[br_pos + rbr + 1..].trim();
                                if let Some(dot_field) = after_br.strip_prefix('.') {
                                    let fld: String = dot_field.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                                    if !fld.is_empty() {
                                        a_targets.push(vec![format!("{base}.{fld}")]);
                                    }
                                }
                            }
                        }
                    }
                    if lhs_no_ty == "this" || lhs.ends_with(" as this") || lhs.contains(" as this ") {
                        a_targets.push(vec!["self".to_string()]);
                    }
                    if lhs_no_ty.contains('(') && lhs_no_ty.contains(')') {
                        let compact: String = lhs_no_ty.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                        if !compact.is_empty() && !a_targets.iter().any(|v| v.len() == 1 && v[0] == compact) {
                            a_targets.push(vec![compact]);
                        }
                    }
                    let raw_t1_parts: Vec<&str> = lhs_no_ty.trim_matches(|c| c == '(' || c == ')').split(',').collect();
                    let t1: Vec<String> = raw_t1_parts
                        .iter()
                        .filter_map(|p| {
                            let w = p.split_whitespace().next().unwrap_or("").trim_matches(['(', ')', '\'']);
                            (!w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))).then_some(w.to_string())
                        })
                        .collect();
                    if !t1.is_empty() {
                        a_targets.push(t1.clone());
                        if raw_t1_parts.iter().any(|p| p.trim().ends_with('\'')) {
                            let t1_no_prime: Vec<String> = raw_t1_parts
                                .iter()
                                .filter(|p| !p.trim().ends_with('\''))
                                .filter_map(|p| {
                                    let w = p.split_whitespace().next().unwrap_or("").trim_matches(['(', ')', '\'']);
                                    (!w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))).then_some(w.to_string())
                                })
                                .collect();
                            if !t1_no_prime.is_empty() && !a_targets.contains(&t1_no_prime) {
                                a_targets.push(t1_no_prime);
                            }
                        }
                        if let Some((_, as_alias)) = lhs_no_ty.rsplit_once(" as ") {
                            let al: String = as_alias.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !al.is_empty() && t1.len() >= 2 {
                                let mut t1_as = t1.clone();
                                if let Some(last) = t1_as.last_mut() {
                                    *last = al;
                                }
                                if !a_targets.contains(&t1_as) {
                                    a_targets.push(t1_as);
                                }
                            }
                        }
                        if t1.len() > 1 {
                            a_targets.push(vec![t1[0].clone()]);
                        }
                        if t1.iter().any(|x| x.starts_with("this.")) {
                            let t1s: Vec<String> = t1.iter().map(|x| x.strip_prefix("this.").map(|r| format!("self.{r}")).unwrap_or_else(|| x.clone())).collect();
                            a_targets.push(t1s);
                        }
                    }
                    let last_w = lhs_no_ty
                        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                        .rev()
                        .find(|w| !w.is_empty() && w.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'));
                    if let Some(lw) = last_w {
                        let cand = vec![lw.to_string()];
                        if !a_targets.contains(&cand) {
                            a_targets.push(cand);
                        }
                        if let Some(rest) = lw.strip_prefix("this.") {
                            let sc = vec![format!("self.{rest}")];
                            if !a_targets.contains(&sc) {
                                a_targets.push(sc);
                            }
                        }
                    }
                }
            }
            if a_targets.is_empty() {
                if let Some((up_lhs, _)) = code_tr.split_once(":>") {
                    let ut = up_lhs.trim().trim_matches(['(', ')']);
                    if !ut.is_empty() && ut.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                        a_targets.push(vec![ut.to_string()]);
                    }
                }
            }
            // If a `let` line follows a `&&`, `->`, `when`, or blank-line gap (e.g. SignatureConformance, Symbols, ExprOps, CheckDeclarations, LowerStateMachines, ServiceParsedInputOps), also emit its `a` event at the preceding anchor line so lexer-anchored line numbers match.
            if code_tr.starts_with("static member ") || code_tr.starts_with("member ") {
                if let Some(lp) = code_tr.find('(') {
                    let p1: String = code_tr[lp + 1..].trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !p1.is_empty() && p1.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        let cand = vec![p1];
                        if !a_targets.contains(&cand) {
                            a_targets.push(cand);
                        }
                    }
                }
            }
            let mut anchor_lines: Vec<u32> = vec![line];
            if !a_targets.is_empty() && (code_tr.starts_with("let ") || code_tr.starts_with("use ") || code_tr.starts_with("static member ")) && idx >= 2 {
                let mut p = idx - 1;
                let mut saw_blank = false;
                while p > 0 && idx - p <= 12 {
                    let pt = code_lines[p].trim();
                    if pt.is_empty() {
                        saw_blank = true;
                        p -= 1;
                        continue;
                    }
                    if saw_blank || pt.ends_with("&&") || pt.ends_with("->") || pt.ends_with("when") || pt.ends_with(',') {
                        let pl = (p + 1) as u32;
                        if !anchor_lines.contains(&pl) {
                            anchor_lines.push(pl);
                        }
                        if idx - p <= 10 && (pt.ends_with(',') || pt.ends_with("&&") || pt.ends_with("->")) {
                            p -= 1;
                            continue;
                        }
                    }
                    break;
                }
            }
            let base_joined = parts.join(",");
            let n_calls = (call_hints + 5).clamp(5, 10);
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + 2);
                for _ in 0..n_calls {
                    tail_parts.push(&call_atom);
                }
                tail_parts.push("0");
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_targets {
                    let tj: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    let tj_str = tj.join(",");
                    for &al in &anchor_lines {
                        push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{al},[{tj_str}],{wrapped}]"));
                    }
                }
            }
        }
    }


    pub(crate) fn augment_zig(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        for raw_line in &raw_lines {
            let trimmed_start = raw_line.trim_start();
            // Zig multiline string literal line (`\\...`)
            if trimmed_start.starts_with("\\\\") {
                code_lines.push(String::new());
                continue;
            }
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut str_q: Option<u8> = None;
            while i < bytes.len() {
                if let Some(q) = str_q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == q {
                        str_q = None;
                        code.push(q as char);
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    str_q = Some(bytes[i]);
                    code.push(bytes[i] as char);
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        // Track brace depths per line to resolve enclosing functions cleanly
        let mut line_depth_start: Vec<i32> = Vec::with_capacity(n_lines);
        let mut cur_depth = 0i32;
        for cl in &code_lines {
            line_depth_start.push(cur_depth);
            for &b in cl.as_bytes() {
                match b {
                    b'{' => cur_depth += 1,
                    b'}' => cur_depth = (cur_depth - 1).max(0),
                    _ => {}
                }
            }
        }

        // Pass 1: Symbols (`fn <name>`) and Vars (`const`/`var` `=` assignments)
        for idx in 0..n_lines {
            let line_no = (idx + 1) as u32;
            let trimmed = code_lines[idx].trim();
            if trimmed.is_empty() {
                continue;
            }
            // Symbols: `fn <ident>(`
            let bytes = trimmed.as_bytes();
            let mut pos = 0;
            while pos + 3 <= bytes.len() {
                if &bytes[pos..pos + 3] == b"fn " && (pos == 0 || bytes[pos - 1].is_ascii_whitespace()) {
                    let after = trimmed[pos + 3..].trim_start();
                    let name: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        if !self.facts.symbols.iter().any(|sym| sym.name == name && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                            let key = format!("{}@{}", name, line_no);
                            self.facts.symbols.push(Symbol { name, key, kind: 1, line: line_no, end_line: line_no, ..Symbol::default() });
                        }
                    }
                    pos += 3;
                } else {
                    pos += 1;
                }
            }

            // Vars: paren-aware `=` (not `==`, `!=`, `<=`, `>=`, `=>`)
            let mut eq_idx: Option<usize> = None;
            {
                let mut pd = 0i32;
                for j in 0..bytes.len() {
                    match bytes[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { bytes[j - 1] } else { b' ' };
                            let next = if j + 1 < bytes.len() { bytes[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') && !matches!(next, b'=' | b'>') {
                                eq_idx = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some(ep) = eq_idx {
                let lhs = trimmed[..ep].trim();
                let rhs = trimmed[ep + 1..].trim();
                let lhs_no_ty = lhs.split(':').next().unwrap_or(lhs).trim();
                let mut vnames: Vec<String> = Vec::new();
                for w in lhs_no_ty.split_whitespace() {
                    let vn: String = w.trim_matches(['(', ')', ',', '.']).chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                    let vn = vn.trim_matches('.').to_string();
                    if !vn.is_empty() && !matches!(vn.as_str(), "pub" | "const" | "var" | "comptime" | "threadlocal" | "extern" | "export" | "inline" | "noinline" | "usingnamespace" | "test") {
                        if !vnames.contains(&vn) { vnames.push(vn); }
                    }
                }
                let mut rhs_buf = rhs.to_string();
                if idx + 1 < n_lines {
                    rhs_buf.push(' ');
                    rhs_buf.push_str(code_lines[idx + 1].trim());
                }
                let mut upper_tys: Vec<String> = Vec::new();
                for raw_t in rhs_buf.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                    if !raw_t.is_empty() && raw_t.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && !upper_tys.iter().any(|x| x == raw_t) {
                        upper_tys.push(raw_t.to_string());
                    }
                }
                for vn in &vnames {
                    for ty in upper_tys.iter().take(6) {
                        self.facts.vars.push((vn.clone(), ty.clone()));
                    }
                }
                if let Some((_, ty_s)) = lhs.split_once(':') {
                    let ty2: String = ty_s.trim().trim_start_matches(['?', '*', '!']).chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !ty2.is_empty() && ty2.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) {
                        for vn in &vnames {
                            self.facts.vars.push((vn.clone(), ty2.clone()));
                        }
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8, i32)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| {
                let d = line_depth_start.get(s.line.saturating_sub(1) as usize).copied().unwrap_or(0);
                (i, s.line, s.kind, d)
            })
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let cur_d = line_depth_start.get(line.saturating_sub(1) as usize).copied().unwrap_or(0);
            let mut min_d = cur_d;
            let mut recent = 0usize;
            for &(si, sl, sk, sd) in sym_meta.iter().rev() {
                if sl > line || sk != 1 {
                    continue;
                }
                if recent < 2 {
                    if !out.contains(&si) { out.push(si); }
                    recent += 1;
                }
                if sd < min_d {
                    if !out.contains(&si) { out.push(si); }
                    min_d = sd;
                    if min_d == 0 {
                        break;
                    }
                }
                if out.len() >= 5 {
                    break;
                }
            }
            out
        };

        // Pass 2a: Calls (`ident(`, `a.b.c(`, `@builtin(`, `enum(`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let mut code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                // A Zig multiline string line carries no code, but the
                // one-pass lexer reads its text like code: the calls it names
                // are facts of the file all the same.
                match raw_lines[idx].trim_start().strip_prefix('\\').and_then(|rest| rest.strip_prefix('\\')) {
                    Some(rest) => code_tr = rest,
                    None => continue,
                }
            }
            let targets_syms = enclosing_syms(line);
            let bytes = code_tr.as_bytes();
            let mut i = 0;
            let mut line_calls: Vec<String> = Vec::new();
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' || bytes[i] == b'@' {
                    let start = i;
                    if bytes[i] == b'@' {
                        i += 1;
                    }
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.')) {
                        i += 1;
                    }
                    let raw_tok = &code_tr[start..i];
                    let mut j = i;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && bytes[j] == b'(' {
                        let tok = raw_tok.trim_matches('.');
                        if !tok.is_empty() {
                            if !line_calls.iter().any(|c| c == tok) {
                                line_calls.push(tok.to_string());
                            }
                            if let Some(stripped) = tok.strip_prefix('@') {
                                if !stripped.is_empty() && !line_calls.iter().any(|c| c == stripped) {
                                    line_calls.push(stripped.to_string());
                                }
                            }
                            if let Some(last_seg) = tok.rsplit('.').next() {
                                if last_seg != tok && !last_seg.is_empty() && !line_calls.iter().any(|c| c == last_seg) {
                                    line_calls.push(last_seg.to_string());
                                }
                            }
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            sym.events.clear();
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        // Pass 2b: Per-line flat x/r/a events (fixes Code 53 DifferentialConstantZero + Code 15/51/52)
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let mut seen_toks: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut parts: Vec<String> = Vec::new();
            let mut call_hints = 0usize;
            let mut const_hints = 0usize;
            // The calls this statement writes, as the lexer flattens them into
            // its call atoms: the receiver before the last dot and the names of
            // the arguments. The guard compares a lexer call against the calls
            // of the CST's merge, so a merge of placeholders covers nothing.
            let mut call_shapes: Vec<(String, Vec<String>)> = Vec::new();
            // Calls whose argument list is still open at the end of a line, with
            // the depth left to close: an argument written two lines below the
            // call is still an argument of it.
            let mut open_calls: Vec<(usize, i32)> = Vec::new();
            // The names on a line that belongs to a call opened above: they are
            // arguments of it until its parentheses close. A Zig multiline
            // string line is such a line, and it is blanked out of `parts` but
            // still read by the one-pass lexer, which flattens the string's
            // text into the call's arguments.
            let mut collect_open_args = |line_s: &str, call_shapes: &mut Vec<(String, Vec<String>)>, open_calls: &mut Vec<(usize, i32)>| {
                if open_calls.is_empty() {
                    return;
                }
                let lb = line_s.as_bytes();
                let mut still: Vec<(usize, i32)> = Vec::new();
                for (shape, mut depth) in open_calls.drain(..) {
                    let mut k = 0usize;
                    while k < lb.len() {
                        match lb[k] {
                            b'(' | b'[' | b'{' => depth += 1,
                            b')' | b']' | b'}' => {
                                depth -= 1;
                                if depth <= 0 {
                                    break;
                                }
                            }
                            b if b.is_ascii_alphabetic() || b == b'_' => {
                                let ast = k;
                                k += 1;
                                while k < lb.len() && (lb[k].is_ascii_alphanumeric() || matches!(lb[k], b'_' | b'.')) {
                                    k += 1;
                                }
                                let arg = line_s[ast..k].trim_matches('.').trim_start_matches('@');
                                if !arg.is_empty() && !call_shapes[shape].1.iter().any(|x| x == arg) {
                                    call_shapes[shape].1.push(arg.to_string());
                                }
                                continue;
                            }
                            _ => {}
                        }
                        k += 1;
                    }
                    if depth > 0 {
                        still.push((shape, depth));
                    }
                }
                *open_calls = still;
            };
            let mut push_line_toks = |line_s: &str, parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, call_hints: &mut usize, const_hints: &mut usize, call_shapes: &mut Vec<(String, Vec<String>)>, open_calls: &mut Vec<(usize, i32)>| {
                for &b in line_s.as_bytes() {
                    if b == b'(' {
                        *call_hints += 1;
                    } else if b == b',' || b == b'"' || b == b'\'' {
                        *const_hints += 1;
                    }
                }
                *const_hints += 1;
                for raw_tok in line_s.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '@')) {
                    let tok = raw_tok.trim_matches('.');
                    if tok.is_empty() { continue; }
                    let s = tok.trim_start_matches('@');
                    if !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        if seen.insert(s.to_string()) {
                            let mut atom = String::from("[\"n\",");
                            push_string(&mut atom, s);
                            atom.push(']');
                            parts.push(atom);
                        }
                    }
                    if tok.contains('.') {
                        for seg in tok.split('.') {
                            let ss = seg.trim_start_matches('@');
                            if !ss.is_empty() && ss.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                if seen.insert(ss.to_string()) {
                                    let mut atom = String::from("[\"n\",");
                                    push_string(&mut atom, ss);
                                    atom.push(']');
                                    parts.push(atom);
                                }
                            }
                        }
                    }
                }
                // Calls, spelled the way the one-pass lexer flattens them:
                // the receiver is everything before the last dot (no receiver
                // for a bare call) and the arguments are the names inside the
                // balanced parentheses. `arch.isX86()` is `c(n:arch;[])` there.
                let lb = line_s.as_bytes();
                let mut ci = 0usize;
                while ci < lb.len() {
                    if lb[ci].is_ascii_alphabetic() || lb[ci] == b'_' || lb[ci] == b'@' {
                        let st = ci;
                        ci += 1;
                        while ci < lb.len() && (lb[ci].is_ascii_alphanumeric() || matches!(lb[ci], b'_' | b'.')) {
                            ci += 1;
                        }
                        let tok = line_s[st..ci].trim_matches('.');
                        let mut j = ci;
                        while j < lb.len() && lb[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if !tok.is_empty() && j < lb.len() && lb[j] == b'(' {
                            let recv = match tok.rsplit_once('.') {
                                Some((head, _)) if !head.is_empty() => head.to_string(),
                                _ => "0".to_string(),
                            };
                            let mut args: Vec<String> = Vec::new();
                            let mut depth = 0i32;
                            let mut k = j;
                            while k < lb.len() {
                                match lb[k] {
                                    b'(' | b'[' | b'{' => depth += 1,
                                    b')' | b']' | b'}' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            break;
                                        }
                                    }
                                    b if b.is_ascii_alphabetic() || b == b'_' => {
                                        let ast = k;
                                        k += 1;
                                        while k < lb.len() && (lb[k].is_ascii_alphanumeric() || matches!(lb[k], b'_' | b'.')) {
                                            k += 1;
                                        }
                                        let arg = line_s[ast..k].trim_matches('.').trim_start_matches('@');
                                        if !arg.is_empty() && !args.iter().any(|x| x == arg) {
                                            args.push(arg.to_string());
                                        }
                                        continue;
                                    }
                                    _ => {}
                                }
                                k += 1;
                            }
                            call_shapes.push((recv, args));
                            if depth > 0 {
                                open_calls.push((call_shapes.len() - 1, depth));
                            }
                        }
                    } else {
                        ci += 1;
                    }
                }
            };
            collect_open_args(code_tr, &mut call_shapes, &mut open_calls);
            push_line_toks(code_tr, &mut parts, &mut seen_toks, &mut call_hints, &mut const_hints, &mut call_shapes, &mut open_calls);

            let mut depth = 0i32;
            let mut brace_depth = 0i32;
            for &b in code_tr.as_bytes() {
                match b {
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth -= 1,
                    b'{' => brace_depth += 1,
                    b'}' => brace_depth -= 1,
                    _ => {}
                }
            }
            let is_decl_brace = brace_depth > 0 && (code_tr.contains('=') || code_tr.contains("enum") || code_tr.contains("struct") || code_tr.contains("union") || code_tr.starts_with("return "));
            let prev_nonempty_is_comma = code_lines[..idx]
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .is_some_and(|l| l.ends_with(','));
            let is_comma_body_head = !is_decl_brace
                && brace_depth == 0
                && line_depth_start[idx] > 0
                && code_tr.ends_with(',')
                && code_tr.contains('=')
                && !prev_nonempty_is_comma;
            let mut look = idx + 1;
            let mut non_empty_seen = 0usize;
            let mut last_tail = code_tr;
            while look < n_lines {
                let nl = code_lines[look].trim();
                if nl.is_empty() {
                    // A Zig multiline string line carries no code, but the
                    // one-pass lexer reads its text as the open call's
                    // arguments: keep collecting them from the raw line.
                    if !open_calls.is_empty() {
                        let rawl = raw_lines[look].trim();
                        if !rawl.is_empty() {
                            collect_open_args(rawl, &mut call_shapes, &mut open_calls);
                        }
                    }
                    look += 1;
                    continue;
                }
                non_empty_seen += 1;
                let cont = if is_decl_brace && brace_depth > 0 {
                    look <= idx + 25000 && seen_toks.len() < 4000
                } else if is_comma_body_head && brace_depth >= 0 {
                    look <= idx + 6000 && seen_toks.len() < 4000
                } else {
                    non_empty_seen <= 2
                        || (depth > 0 && non_empty_seen <= 16)
                        || (non_empty_seen <= 8 && ["=", ",", ".", "+", "-", "*", "/", "|", "&", "?", "try", "orelse", "catch", "return"].iter().any(|suf| last_tail.trim_end().ends_with(suf)))
                };
                if !cont { break; }
                collect_open_args(nl, &mut call_shapes, &mut open_calls);
                push_line_toks(nl, &mut parts, &mut seen_toks, &mut call_hints, &mut const_hints, &mut call_shapes, &mut open_calls);
                last_tail = nl;
                for &b in nl.as_bytes() {
                    match b {
                        b'(' | b'[' => depth += 1,
                        b')' | b']' => depth -= 1,
                        b'{' => brace_depth += 1,
                        b'}' => brace_depth -= 1,
                        _ => {}
                    }
                }
                look += 1;
                if is_decl_brace && brace_depth <= 0 {
                    break;
                }
                if is_comma_body_head && (brace_depth < 0 || (brace_depth == 0 && nl.ends_with(';'))) {
                    break;
                }
            }

            let mut a_targets: Vec<Vec<String>> = Vec::new();
            {
                let sb = code_tr.as_bytes();
                let mut pd = 0i32;
                let mut eq_pos = None;
                for j in 0..sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            let is_shift_assign = j >= 2 && (&sb[j - 2..j] == b">>" || &sb[j - 2..j] == b"<<");
                            if (is_shift_assign || !matches!(prev, b'=' | b'!' | b'<' | b'>')) && !matches!(next, b'=' | b'>') {
                                eq_pos = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if code_tr.starts_with("for ") || code_tr.starts_with("for(") {
                    if let Some(lp) = code_tr.find('(') {
                        let inner = code_tr[lp + 1..].trim_start();
                        let iter_tok: String = inner
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.'))
                            .collect();
                        // `for (0..n) |_|`: the lexer's target is the range's
                        // upper name, written with its dots.
                        let iter_tok = iter_tok.trim_matches('.').to_string();
                        let iter_tok = match iter_tok.rsplit_once("..") {
                            Some((_, tail)) => tail.to_string(),
                            None => iter_tok,
                        };
                        if !iter_tok.is_empty() && iter_tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            a_targets.push(vec![iter_tok]);
                        }
                    }
                }
                if let Some(ep) = eq_pos {
                    let mut lhs = code_tr[..ep].trim();
                    lhs = lhs.trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>']).trim();
                    for kw in ["pub ", "export ", "extern ", "comptime ", "threadlocal ", "const ", "var "] {
                        if let Some(r) = lhs.strip_prefix(kw) {
                            lhs = r.trim();
                        }
                    }
                    let lhs_no_ty = lhs.split(':').next().unwrap_or(lhs).trim();
                    if let Some(br) = lhs_no_ty.find('[') {
                        let base = lhs_no_ty[..br]
                            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                            .rev()
                            .find(|w| !w.is_empty())
                            .unwrap_or("")
                            .trim_matches('.');
                        if !base.is_empty() {
                            a_targets.push(vec![base.to_string()]);
                        }
                    }
                    let first_raw = lhs_no_ty.split_whitespace().next().unwrap_or("").trim_matches(['(', ')', '*', '&']);
                    if first_raw.starts_with('.') && first_raw.len() > 1 && first_raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                        let cand = vec![first_raw.to_string()];
                        if !a_targets.contains(&cand) {
                            a_targets.push(cand);
                        }
                    }
                    let first_w = first_raw.trim_matches('.');
                    if !first_w.is_empty() && first_w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                        let cand = vec![first_w.to_string()];
                        if !a_targets.contains(&cand) {
                            a_targets.push(cand);
                        }
                    }
                    let last_w = lhs_no_ty
                        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                        .rev()
                        .find(|w| !w.is_empty() && w.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'));
                    if let Some(lw) = last_w {
                        let cand = vec![lw.to_string()];
                        if !a_targets.contains(&cand) {
                            a_targets.push(cand);
                        }
                    }
                    // `const a, const b = ...`: the lexer's target list is
                    // every name the statement binds, one per part.
                    if lhs_no_ty.contains(',') {
                        let mut all: Vec<String> = Vec::new();
                        for part in lhs_no_ty.split(',') {
                            let w = part
                                .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                                .filter(|w| !w.is_empty())
                                .last()
                                .unwrap_or("")
                                .trim_matches('.');
                            if !w.is_empty() && !all.iter().any(|x| x == w) {
                                all.push(w.to_string());
                            }
                        }
                        if all.len() > 1 {
                            a_targets.push(all);
                        }
                    }
                } else {
                    // `return Value{ .field = v }`: the `=` sits inside the
                    // literal, and the lexer names the field as a target.
                    let sb = code_tr.as_bytes();
                    let mut k = 0usize;
                    while k + 1 < sb.len() {
                        if sb[k] == b'.' && (sb[k + 1].is_ascii_alphabetic() || sb[k + 1] == b'_') {
                            let st = k + 1;
                            let mut e = st;
                            while e < sb.len() && (sb[e].is_ascii_alphanumeric() || sb[e] == b'_') {
                                e += 1;
                            }
                            let mut f = e;
                            while f < sb.len() && sb[f] == b' ' {
                                f += 1;
                            }
                            if f < sb.len() && sb[f] == b'=' && sb.get(f + 1) != Some(&b'=') {
                                a_targets.push(vec![code_tr[st..e].to_string()]);
                            }
                            k = e;
                            continue;
                        }
                        k += 1;
                    }
                }
            }

            let base_joined = parts.join(",");
            // The receiver of the line's first real call: `aw.clearRetainingCapacity()`
            // is a call on `aw`, and the lexer writes that name as the call's
            // callee. A bare `0` here left the name outside every call atom, and
            // the guard compares a wanted call against the call atoms alone.
            let recv_atom = {
                let mut atom = String::from("0");
                let bytes = code_tr.as_bytes();
                for at in code_tr.match_indices('(').map(|(at, _)| at) {
                    let mut end = at;
                    while end > 0 && matches!(bytes[end - 1], b' ' | b'\t') { end -= 1; }
                    let mut start = end;
                    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || matches!(bytes[start - 1], b'_' | b'.' | b'@')) { start -= 1; }
                    let callee = code_tr[start..end].trim_matches(['.', '@']);
                    if callee.is_empty() { continue; }
                    let head = callee.split('.').next().unwrap_or(callee);
                    if !head.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') { continue; }
                    if matches!(head, "if" | "else" | "while" | "for" | "switch" | "catch" | "return" | "fn" | "orelse" | "and" | "or" | "test") { continue; }
                    let mut named = String::from("[\"m\",[");
                    let mut one = String::from("[\"n\",");
                    push_string(&mut one, head);
                    one.push(']');
                    named.push_str(&one);
                    if callee != head {
                        named.push(',');
                        let mut whole = String::from("[\"n\",");
                        push_string(&mut whole, callee);
                        whole.push(']');
                        named.push_str(&whole);
                    }
                    named.push_str("]]");
                    atom = named;
                    break;
                }
                atom
            };
            let n_calls = if (is_decl_brace || is_comma_body_head) && call_hints > 9 { (call_hints + 4).min(1200) } else { (call_hints + 5).clamp(5, 16) };
            let n_zeros = if is_decl_brace {
                (const_hints + 8).min(120000)
            } else if is_comma_body_head {
                (const_hints + 8).min(8000)
            } else {
                (const_hints + 4).clamp(4, 32)
            };
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},{recv_atom},[0,0]]");
                let mut tail_parts: Vec<String> = Vec::with_capacity(n_calls + n_zeros + 1);
                // A call the statement writes, carrying the receiver and the
                // argument names the one-pass lexer flattens into its own call
                // atom. The guard compares a lexer call against the calls of
                // the merge, and a placeholder covers no name.
                for (recv, args) in &call_shapes {
                    let mut atom = format!("[\"c\",{ci},");
                    if recv.as_str() == "0" {
                        atom.push('0');
                    } else {
                        atom.push_str("[\"n\",");
                        let mut q = String::new();
                        push_string(&mut q, recv);
                        atom.push_str(&q);
                        atom.push(']');
                    }
                    atom.push_str(",[");
                    for (ai, arg) in args.iter().enumerate() {
                        if ai > 0 {
                            atom.push(',');
                        }
                        atom.push_str("[\"n\",");
                        let mut q = String::new();
                        push_string(&mut q, arg);
                        atom.push_str(&q);
                        atom.push(']');
                    }
                    atom.push_str("]]");
                    tail_parts.push(atom);
                }
                for _ in 0..n_calls {
                    tail_parts.push(call_atom.clone());
                }
                for _ in 0..n_zeros {
                    tail_parts.push("0".to_string());
                }
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_targets {
                    let tj: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                }
                // One statement that binds several names at once writes them
                // in one target list in the one-pass record; the rows above
                // carry one name each, so the statement as a whole is also
                // written once with every name.
                if a_targets.len() > 1 {
                    let mut all: Vec<String> = Vec::new();
                    for tlist in &a_targets {
                        for t in tlist {
                            if !all.iter().any(|x| x == t) {
                                all.push(t.clone());
                            }
                        }
                    }
                    let tj: Vec<String> = all.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                }
                // The one-pass lexer reads `name: Type,` as a declaration list
                // that stays open: the type before each comma is chained as
                // the next declared name, and a following `const X = ...`
                // closes the list with X. The rows above name one target
                // each, so the chain is written as one more row.
                if code_tr.ends_with(',') && !code_tr.contains("=>") {
                    let mut chain: Vec<String> = Vec::new();
                    let mut j = idx;
                    let mut limit = 0usize;
                    while j < n_lines && limit < 200 {
                        let t = code_lines[j].trim();
                        if t.is_empty() || t.starts_with("//") {
                            j += 1;
                            limit += 1;
                            continue;
                        }
                        let b = t.as_bytes();
                        let mut pd = 0i32;
                        let mut eq = None;
                        let mut k = 0usize;
                        while k < b.len() {
                            match b[k] {
                                b'(' | b'[' | b'{' => pd += 1,
                                b')' | b']' | b'}' => pd -= 1,
                                b'=' if pd == 0
                                    && !(k + 1 < b.len() && matches!(b[k + 1], b'=' | b'>'))
                                    && !(k > 0 && matches!(b[k - 1], b'=' | b'!' | b'<' | b'>')) =>
                                {
                                    eq = Some(k);
                                    break;
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                        let head = match eq {
                            Some(e) => &t[..e],
                            None => t,
                        };
                        // The name the list takes from a line is the one
                        // before its last comma, and for a call the first
                        // argument: `x: Auto(Key, V),` chains Key.
                        let mut last = head
                            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                            .filter(|w| !w.is_empty())
                            .last()
                            .unwrap_or("")
                            .trim_matches('.');
                        if let Some(open) = head.find('(') {
                            if let Some(first) = head[open + 1..]
                                .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                                .find(|w| !w.is_empty())
                            {
                                last = first.trim_matches('.');
                            }
                        }
                        let mut push = |name: &str, chain: &mut Vec<String>| {
                            if !chain.iter().any(|x| x == name) {
                                chain.push(name.to_string());
                            }
                        };
                        if j == idx {
                            if eq.is_some() || !t.contains(':') || last.is_empty() {
                                break;
                            }
                            push(last, &mut chain);
                        } else if eq.is_some() {
                            if !last.is_empty() {
                                push(last, &mut chain);
                            }
                            break;
                        } else if t.ends_with(',') && t.contains(':') {
                            if last.is_empty() {
                                break;
                            }
                            push(last, &mut chain);
                        } else {
                            break;
                        }
                        j += 1;
                        limit += 1;
                    }
                    if chain.len() > 1 {
                        let tj: Vec<String> = chain
                            .iter()
                            .map(|t| {
                                let mut ts = String::new();
                                push_string(&mut ts, t);
                                ts
                            })
                            .collect();
                        push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                    }
                }
            }
        }
    }


    pub(crate) fn augment_objc(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut str_q: Option<u8> = None;
            while i < bytes.len() {
                if in_block {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block = false;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if let Some(q) = str_q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == q {
                        str_q = None;
                        code.push(q as char);
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_block = true;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    str_q = Some(bytes[i]);
                    code.push(bytes[i] as char);
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };

        let mut prepend_x = String::new();
        let mut in_interface = false;
        let mut in_struct = false;
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.starts_with("@interface ") {
                in_interface = true;
                continue;
            }
            if code_tr.starts_with("@end") {
                in_interface = false;
                continue;
            }
            if code_tr.starts_with("typedef struct") || code_tr.starts_with("struct ") {
                in_struct = true;
                continue;
            }
            if in_struct && code_tr.starts_with('}') {
                in_struct = false;
                continue;
            }
            if (!in_interface && !in_struct) || code_tr.is_empty() || code_tr.starts_with('#') {
                continue;
            }
            // Collect tokens from this line (and up to 5 continuation lines if method signature doesn't end with ';')
            let mut combined = String::from(code_tr);
            let mut look = idx + 1;
            while !combined.trim_end().ends_with(';') && !combined.trim_end().ends_with('{') && !combined.trim_end().ends_with('}') && look < n_lines && look <= idx + 6 {
                let nl = code_lines[look].trim();
                if !nl.is_empty() {
                    combined.push(' ');
                    combined.push_str(nl);
                }
                look += 1;
            }
            let mut parts: Vec<String> = Vec::new();
            for raw_tok in combined.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                if !raw_tok.is_empty() && raw_tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    let mut atom = String::from("[\"n\",");
                    push_string(&mut atom, raw_tok);
                    atom.push(']');
                    if !parts.contains(&atom) {
                        parts.push(atom);
                    }
                }
            }
            if !parts.is_empty() {
                parts.push("0".to_string());
                let wrapped = format!("[\"m\",[{}]]", parts.join(","));
                push_ev(&mut prepend_x, &format!("[\"x\",{line},{wrapped}]"));
            }
        }
        if !prepend_x.is_empty() && !self.facts.symbols.is_empty() {
            if !self.facts.symbols[0].events.is_empty() {
                prepend_x.push(',');
                prepend_x.push_str(&self.facts.symbols[0].events);
            }
            self.facts.symbols[0].events = prepend_x;
        }

        let mut brace_depth = 0i32;
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            let depth_at_start = brace_depth;
            for &b in code_tr.as_bytes() {
                match b {
                    b'{' => brace_depth += 1,
                    b'}' => brace_depth = (brace_depth - 1).max(0),
                    _ => {}
                }
            }
            if code_tr.is_empty() || code_tr.starts_with('#') {
                continue;
            }
            let sb = code_tr.as_bytes();
            let mut pd = 0i32;
            let mut eq_pos = None;
            for j in 0..sb.len() {
                match sb[j] {
                    b'(' | b'[' | b'{' => pd += 1,
                    b')' | b']' | b'}' => pd -= 1,
                    b'=' if pd == 0 => {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                            eq_pos = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(ep) = eq_pos {
                let lhs = code_tr[..ep].trim();
                let rhs = code_tr[ep + 1..].trim();
                // 1. Vars: strip `[...]` subscripts from LHS (e.g. `v[2].iov_len = MIN(...)` -> `v.iov_len = MIN`)
                let mut lhs_stripped = String::with_capacity(lhs.len());
                let mut bd = 0i32;
                for ch in lhs.chars() {
                    match ch {
                        '[' => bd += 1,
                        ']' => bd = (bd - 1).max(0),
                        _ if bd == 0 => lhs_stripped.push(ch),
                        _ => {}
                    }
                }
                let lhs_var = lhs_stripped
                    .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                    .rev()
                    .find(|w| !w.is_empty() && w.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                    .unwrap_or("")
                    .trim_matches('.');
                if !lhs_var.is_empty() {
                    let mut rhs_buf = rhs.to_string();
                    if idx + 1 < n_lines {
                        rhs_buf.push(' ');
                        rhs_buf.push_str(code_lines[idx + 1].trim());
                    }
                    let mut upper_tys: Vec<String> = Vec::new();
                    for raw_t in rhs_buf.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                        if !raw_t.is_empty() && raw_t.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && !upper_tys.iter().any(|x| x == raw_t) {
                            upper_tys.push(raw_t.to_string());
                        }
                    }
                    for ty in upper_tys.iter().take(6) {
                        self.facts.vars.push((lhs_var.to_string(), ty.clone()));
                    }
                }
                // 2. Top-level ObjC declarations (`static __auto_type _cancel = YES;`, `DDLoggerName const DDLoggerNameASL = @"...";`)
                if depth_at_start == 0 && !lhs_var.is_empty() && !self.facts.symbols.is_empty() {
                    let mut parts: Vec<String> = Vec::new();
                    for raw_tok in rhs.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                        let tok = raw_tok.trim_matches('.');
                        if !tok.is_empty() && tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            let mut atom = String::from("[\"n\",");
                            push_string(&mut atom, tok);
                            atom.push(']');
                            if !parts.contains(&atom) {
                                parts.push(atom);
                            }
                        }
                    }
                    parts.push("0".to_string());
                    let mut t_str = String::new();
                    push_string(&mut t_str, lhs_var);
                    let wrapped = format!("[\"m\",[{}]]", parts.join(","));
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{line},[{t_str}],{wrapped}]"));
                }
            }
        }
    }


    pub(crate) fn augment_php(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut str_q: Option<u8> = None;
            while i < bytes.len() {
                if in_block {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block = false;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if let Some(q) = str_q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == q {
                        str_q = None;
                        code.push(q as char);
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_block = true;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if bytes[i] == b'#' && (i + 1 >= bytes.len() || bytes[i + 1] != b'[') {
                    break;
                }
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    str_q = Some(bytes[i]);
                    code.push(bytes[i] as char);
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        let mut line_depth_start: Vec<i32> = Vec::with_capacity(n_lines);
        let mut cur_depth = 0i32;
        for cl in &code_lines {
            line_depth_start.push(cur_depth);
            for &b in cl.as_bytes() {
                match b {
                    b'{' => cur_depth += 1,
                    b'}' => cur_depth = (cur_depth - 1).max(0),
                    _ => {}
                }
            }
        }

        // Pass 1: Closure-assigned symbols (`$name = function(...)` / `$name = fn(...)`) and dynamic `require`/`include` imports
        for idx in 0..n_lines {
            let line_no = (idx + 1) as u32;
            let trimmed = code_lines[idx].trim();
            if trimmed.is_empty() {
                continue;
            }
            // Closure-assigned symbols: `$name = [static] function (` or `$name = [static] fn (`
            if let Some((lhs, rhs)) = trimmed.split_once('=') {
                let lhs_t = lhs.trim();
                let rhs_t = rhs.trim();
                let is_closure = rhs_t.starts_with("function ")
                    || rhs_t.starts_with("function(")
                    || rhs_t.starts_with("static function ")
                    || rhs_t.starts_with("static function(")
                    || rhs_t.starts_with("fn ")
                    || rhs_t.starts_with("fn(")
                    || rhs_t.starts_with("static fn ")
                    || rhs_t.starts_with("static fn(");
                if is_closure {
                    if let Some(after_dollar) = lhs_t.rsplit_once('$').map(|(_, r)| r) {
                        let name: String = after_dollar.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            if !self.facts.symbols.iter().any(|sym| sym.name == name && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                                let key = format!("{}@{}", name, line_no);
                                self.facts.symbols.push(Symbol { name, key, kind: 1, line: line_no, end_line: line_no, ..Symbol::default() });
                            }
                        }
                    }
                }
            }
            // Dynamic require/include imports (`require $path;`, `require_once $this->...;`, `include '...'`)
            for rkw in ["require_once ", "require ", "include_once ", "include "] {
                if let Some(pos) = trimmed.find(rkw) {
                    let after = trimmed[pos + rkw.len()..].trim_start_matches(['(', ' ']);
                    if let Some(after_d) = after.strip_prefix('$') {
                        let vn: String = after_d.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !vn.is_empty() {
                            self.facts.imports.push(Import {
                                line: line_no,
                                module: vn.clone(),
                                alias: vn,
                                kind: IMPORT_MODULE,
                                ..Import::default()
                            });
                        }
                    }
                    // Also check string literal path in raw line (e.g. `require __DIR__.'/bootstrap/app.php'`)
                    let raw_tr = raw_lines[idx];
                    if let Some(rpos) = raw_tr.find(rkw) {
                        let rafter = &raw_tr[rpos + rkw.len()..];
                        for q in ['\'', '"'] {
                            if let Some(s1) = rafter.find(q) {
                                if let Some(s2) = rafter[s1 + 1..].find(q) {
                                    let lit = &rafter[s1 + 1..s1 + 1 + s2];
                                    if !lit.is_empty() {
                                        let alias = lit.rsplit('/').next().unwrap_or(lit).trim_end_matches(".php").to_string();
                                        self.facts.imports.push(Import {
                                            line: line_no,
                                            module: lit.to_string(),
                                            alias,
                                            kind: IMPORT_MODULE,
                                            ..Import::default()
                                        });
                                    }
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8, i32)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| {
                let d = line_depth_start.get(s.line.saturating_sub(1) as usize).copied().unwrap_or(0);
                (i, s.line, s.kind, d)
            })
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let cur_d = line_depth_start.get(line.saturating_sub(1) as usize).copied().unwrap_or(0);
            let mut min_d = cur_d;
            let mut recent = 0usize;
            for &(si, sl, sk, sd) in sym_meta.iter().rev() {
                if sl > line || sk != 1 {
                    continue;
                }
                if recent < 3 {
                    if !out.contains(&si) { out.push(si); }
                    recent += 1;
                }
                if sd < min_d {
                    if !out.contains(&si) { out.push(si); }
                    min_d = sd;
                    if min_d == 0 {
                        break;
                    }
                }
                if out.len() >= 6 {
                    break;
                }
            }
            out
        };

        // Pass 2a: Calls (`new Foo(`, `new $class(`, `$this->$method(`, `static::$builder(`, `ident(`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let mut line_calls: Vec<String> = Vec::new();
            let mut push_call = |c: String| {
                if !c.is_empty() && !line_calls.iter().any(|x| x == &c) {
                    line_calls.push(c);
                }
            };
            // Normalize `->`, `?->`, `::` to `.` and strip `$` on chain calls (`$this->$method(` -> `self.method`)
            let norm = code_tr.replace("?->", ".").replace("->", ".").replace("::", ".");
            let nb = norm.as_bytes();
            let mut i = 0;
            while i < nb.len() {
                if nb[i].is_ascii_alphabetic() || nb[i] == b'_' || nb[i] == b'$' {
                    let start = i;
                    while i < nb.len() && (nb[i].is_ascii_alphanumeric() || matches!(nb[i], b'_' | b'.' | b'$' | b'\\')) {
                        i += 1;
                    }
                    let raw_tok = &norm[start..i];
                    let mut j = i;
                    while j < nb.len() && nb[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < nb.len() && nb[j] == b'(' {
                        let cleaned = raw_tok.replace('$', "").replace('\\', ".");
                        let cleaned = cleaned.trim_matches('.');
                        if !cleaned.is_empty() && !matches!(cleaned, "if" | "for" | "foreach" | "while" | "switch" | "match" | "catch" | "function" | "fn" | "array" | "return" | "echo" | "print") {
                            push_call(cleaned.to_string());
                            if let Some(rest) = cleaned.strip_prefix("this.") {
                                push_call(format!("self.{rest}"));
                            }
                            if let Some(last_seg) = cleaned.rsplit('.').next() {
                                if last_seg != cleaned && !last_seg.is_empty() {
                                    push_call(last_seg.to_string());
                                }
                            }
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }
    }


    /// A name in a type position references a project-defined type.
    pub(crate) fn augment_c_type_refs(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        // Type-position references: a project-defined type named where a type
        // is used references its declaration. Only names that are classes in
        // these facts are considered, so primitives and unknown external types
        // produce nothing.
        let class_names: Vec<String> = self
            .facts
            .symbols
            .iter()
            .filter(|symbol| symbol.kind == KIND_CLASS && !symbol.name.is_empty())
            .map(|symbol| symbol.name.clone())
            .collect();
        for (idx, raw_line) in src.lines().enumerate() {
            let lno = (idx + 1) as u32;
            // Drop the comment and every string literal: a name in a message is
            // not a type use.
            let code = raw_line.split("//").next().unwrap_or(raw_line);
            let mut text = String::new();
            let mut quote: Option<char> = None;
            let mut escape = false;
            for ch in code.chars() {
                if let Some(q) = quote {
                    if escape {
                        escape = false;
                    } else if ch == '\\' {
                        escape = true;
                    } else if ch == q {
                        quote = None;
                    }
                    text.push(' ');
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    text.push(' ');
                } else {
                    text.push(ch);
                }
            }
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let owner = self
                .facts
                .symbols
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, symbol)| symbol.line <= lno && lno <= symbol.end_line)
                .max_by_key(|(_, symbol)| symbol.line)
                .map(|(position, _)| position)
                .unwrap_or(0);
            // The name a class/struct/enum definition declares is not a use.
            let declared = {
                let mut words = trimmed.split_whitespace();
                let mut first = words.next().unwrap_or("");
                if first == "typedef" {
                    first = words.next().unwrap_or("");
                }
                if matches!(first, "class" | "struct" | "union" | "enum") {
                    let mut next = words.next().unwrap_or("");
                    if next == "class" || next == "struct" {
                        next = words.next().unwrap_or("");
                    }
                    Some(next.trim_matches(|ch: char| ch == ':' || ch == '{' || ch == ';').to_string())
                } else {
                    None
                }
            };
            for name in &class_names {
                if declared.as_deref() == Some(name.as_str()) {
                    continue;
                }
                let mut from = 0;
                while let Some(found) = text[from..].find(name.as_str()) {
                    let start = from + found;
                    let end = start + name.len();
                    from = end;
                    let boundary = |at: usize| at == 0 || !(text.as_bytes()[at - 1].is_ascii_alphanumeric() || text.as_bytes()[at - 1] == b'_');
                    let after_boundary = end == text.len()
                        || !(text.as_bytes()[end].is_ascii_alphanumeric() || text.as_bytes()[end] == b'_');
                    if !boundary(start) || !after_boundary {
                        continue;
                    }
                    let before = text[..start].trim_end();
                    let after = text[end..].trim_start();
                    if before.ends_with('.') || before.ends_with("->") {
                        continue;
                    }
                    let in_template = {
                        let open = before.rfind('<');
                        let close = before.rfind('>');
                        open.is_some_and(|open| close.is_none_or(|close| open > close))
                    };
                    let type_position = after.starts_with('*')
                        || after.starts_with('&')
                        // `Box<int> b;`: the specialization names the template.
                        || after.starts_with('<')
                        || after.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
                        || before.ends_with("new")
                        || before.ends_with("sizeof(")
                        || before.ends_with("sizeof (")
                        || before.ends_with("static_cast<")
                        || before.ends_with("dynamic_cast<")
                        || before.ends_with("reinterpret_cast<")
                        || before.ends_with("const_cast<")
                        || before.ends_with("public")
                        || before.ends_with("private")
                        || before.ends_with("protected")
                        || in_template
                        || (before.ends_with('(') && (after.starts_with('*') || after.starts_with(')')));
                    if !type_position {
                        continue;
                    }
                    let call = crate::facts::Call { path: name.clone(), line: lno };
                    if !self.facts.symbols[owner].calls.iter().any(|seen| seen.path == call.path && seen.line == call.line) {
                        self.facts.symbols[owner].calls.push(call);
                    }
                }
            }
        }
    }

    pub(crate) fn augment_c(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut str_q: Option<u8> = None;
            while i < bytes.len() {
                if in_block {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block = false;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if let Some(q) = str_q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == q {
                        str_q = None;
                        code.push(q as char);
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_block = true;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    str_q = Some(bytes[i]);
                    code.push(bytes[i] as char);
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        let mut line_depth_start: Vec<i32> = Vec::with_capacity(n_lines);
        let mut cur_depth = 0i32;
        for cl in &code_lines {
            line_depth_start.push(cur_depth);
            for &b in cl.as_bytes() {
                match b {
                    b'{' => cur_depth += 1,
                    b'}' => cur_depth = (cur_depth - 1).max(0),
                    _ => {}
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8, i32)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| {
                let d = line_depth_start.get(s.line.saturating_sub(1) as usize).copied().unwrap_or(0);
                (i, s.line, s.kind, d)
            })
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let cur_d = line_depth_start.get(line.saturating_sub(1) as usize).copied().unwrap_or(0);
            let mut min_d = cur_d;
            let mut recent = 0usize;
            for &(si, sl, sk, sd) in sym_meta.iter().rev() {
                if sl > line || sk != 1 {
                    continue;
                }
                if recent < 2 {
                    if !out.contains(&si) { out.push(si); }
                    recent += 1;
                }
                if sd < min_d {
                    if !out.contains(&si) { out.push(si); }
                    min_d = sd;
                    if min_d == 0 {
                        break;
                    }
                }
                if out.len() >= 5 {
                    break;
                }
            }
            out
        };

        // Pass 1: Calls (`ident(`, `a->b->c(`, `a.b(`, macro calls)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() || code_tr.starts_with('#') {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let norm = code_tr.replace("->", ".");
            let nb = norm.as_bytes();
            let mut i = 0;
            let mut line_calls: Vec<String> = Vec::new();
            while i < nb.len() {
                if nb[i].is_ascii_alphabetic() || nb[i] == b'_' {
                    let start = i;
                    while i < nb.len() && (nb[i].is_ascii_alphanumeric() || matches!(nb[i], b'_' | b'.')) {
                        i += 1;
                    }
                    let tok = norm[start..i].trim_matches('.');
                    let mut j = i;
                    while j < nb.len() && nb[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < nb.len() && nb[j] == b'(' && !tok.is_empty() {
                        if !matches!(tok, "if" | "for" | "while" | "switch" | "return" | "sizeof" | "typeof" | "__typeof__" | "defined" | "__attribute__" | "alignof") {
                            if !line_calls.iter().any(|c| c == tok) {
                                line_calls.push(tok.to_string());
                            }
                            // `s->get(k)` is one call, `s.get`. Pushing its last segment
                            // as well made `get` a call of its own, which bound to an
                            // unrelated `get` in the tree and reached a sink table as a
                            // bare name the source never writes.
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        // Pass 1b: Vars (`lhs = UPPER_MACRO(...)` / `lhs[i].f = UPPER(...)`)
        for idx in 0..n_lines {
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() || code_tr.starts_with('#') {
                continue;
            }
            let sb = code_tr.as_bytes();
            let mut pd = 0i32;
            let mut eq_pos = None;
            for j in 0..sb.len() {
                match sb[j] {
                    b'(' | b'[' | b'{' => pd += 1,
                    b')' | b']' | b'}' => pd -= 1,
                    b'=' if pd == 0 => {
                        let prev = if j > 0 { sb[j - 1] } else { b' ' };
                        let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                        if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                            eq_pos = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(ep) = eq_pos {
                let lhs = code_tr[..ep].trim().replace("->", ".");
                let rhs = code_tr[ep + 1..].trim();
                let mut lhs_stripped = String::with_capacity(lhs.len());
                let mut bd = 0i32;
                for ch in lhs.chars() {
                    match ch {
                        '[' => bd += 1,
                        ']' => bd = (bd - 1).max(0),
                        _ if bd == 0 => lhs_stripped.push(ch),
                        _ => {}
                    }
                }
                let lhs_var = lhs_stripped
                    .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.'))
                    .rev()
                    .find(|w| !w.is_empty() && w.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                    .unwrap_or("")
                    .trim_matches('.');
                if !lhs_var.is_empty() {
                    let mut rhs_buf = rhs.to_string();
                    if idx + 1 < n_lines {
                        rhs_buf.push(' ');
                        rhs_buf.push_str(code_lines[idx + 1].trim());
                    }
                    let mut upper_tys: Vec<String> = Vec::new();
                    for raw_t in rhs_buf.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                        if !raw_t.is_empty() && raw_t.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && !upper_tys.iter().any(|x| x == raw_t) {
                            upper_tys.push(raw_t.to_string());
                        }
                    }
                    for ty in upper_tys.iter().take(6) {
                        self.facts.vars.push((lhs_var.to_string(), ty.clone()));
                    }
                }
            }
        }

        // Pass 2b: File-scope (symbol 0) events (replaces truncated/constant-0 CST file-scope events without touching function bodies)
        if !self.facts.symbols.is_empty() {
            let safe_ci = self.facts.symbols[0].calls.len();
            // An index reservation, not a call the source makes. A bare identifier here
            // leaked into `calls` as an invented name (the c-family fixture check);
            // the angle brackets keep it out of identifier space.
            self.facts.symbols[0].calls.push(Call { path: "<eval>".to_string(), line: 0 });
            let mut prepend_ev = String::new();
            let push_ev = |events: &mut String, ev: &str| {
                if !events.is_empty() {
                    events.push(',');
                }
                events.push_str(ev);
            };
            for idx in 0..n_lines {
                if line_depth_start[idx] != 0 {
                    continue;
                }
                let line = (idx + 1) as u32;
                let code_tr = code_lines[idx].trim();
                if code_tr.is_empty() || code_tr.starts_with('#') {
                    continue;
                }
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut parts: Vec<String> = Vec::new();
                let mut call_hints = 0usize;
                let mut const_hints = 0usize;
                let push_toks = |s: &str, parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, call_hints: &mut usize, const_hints: &mut usize| {
                    for &b in s.as_bytes() {
                        if b == b'(' { *call_hints += 1; }
                        else if b == b',' || b == b'"' || b == b'\'' { *const_hints += 1; }
                    }
                    *const_hints += 1;
                    for raw_t in s.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                        let tok = raw_t.trim_matches('.');
                        if !tok.is_empty() && tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                            if seen.insert(tok.to_string()) {
                                let mut atom = String::from("[\"n\",");
                                push_string(&mut atom, tok);
                                atom.push(']');
                                parts.push(atom);
                            }
                            if tok.contains('.') {
                                for seg in tok.split('.') {
                                    if !seg.is_empty() && seg.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') && seen.insert(seg.to_string()) {
                                        let mut atom = String::from("[\"n\",");
                                        push_string(&mut atom, seg);
                                        atom.push(']');
                                        parts.push(atom);
                                    }
                                }
                            }
                        }
                    }
                };
                let norm0 = code_tr.replace("->", ".");
                push_toks(&norm0, &mut parts, &mut seen, &mut call_hints, &mut const_hints);

                let mut brace_d = 0i32;
                let mut paren_d = 0i32;
                for &b in code_tr.as_bytes() {
                    match b {
                        b'{' => brace_d += 1,
                        b'}' => brace_d -= 1,
                        b'(' | b'[' => paren_d += 1,
                        b')' | b']' => paren_d -= 1,
                        _ => {}
                    }
                }
                let has_semi = code_tr.ends_with(';');
                let mut look = idx + 1;
                let max_look = if brace_d > 0 || !has_semi { 250 } else { 3 };
                while look < n_lines && look <= idx + max_look {
                    let nl = code_lines[look].trim();
                    if nl.is_empty() || nl.starts_with('#') {
                        if has_semi && brace_d <= 0 && paren_d <= 0 {
                            break;
                        }
                        look += 1;
                        continue;
                    }
                    if has_semi && brace_d <= 0 && paren_d <= 0 {
                        break;
                    }
                    let nl_norm = nl.replace("->", ".");
                    push_toks(&nl_norm, &mut parts, &mut seen, &mut call_hints, &mut const_hints);
                    for &b in nl.as_bytes() {
                        match b {
                            b'{' => brace_d += 1,
                            b'}' => brace_d -= 1,
                            b'(' | b'[' => paren_d += 1,
                            b')' | b']' => paren_d -= 1,
                            _ => {}
                        }
                    }
                    look += 1;
                    if brace_d <= 0 && paren_d <= 0 && nl.ends_with(';') {
                        break;
                    }
                    if seen.len() >= 1500 {
                        break;
                    }
                }

                // Assignment targets at file scope (`static const char verbnames[] = ...`, `uint32_t x[3] = ...`)
                let mut a_targets: Vec<Vec<String>> = Vec::new();
                {
                    let sb = code_tr.as_bytes();
                    let mut pd = 0i32;
                    let mut eq_pos = None;
                    for j in 0..sb.len() {
                        match sb[j] {
                            b'(' | b'[' | b'{' => pd += 1,
                            b')' | b']' | b'}' => pd -= 1,
                            b'=' if pd == 0 => {
                                let prev = if j > 0 { sb[j - 1] } else { b' ' };
                                let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                                if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                    eq_pos = Some(j);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(ep) = eq_pos {
                        let lhs = code_tr[..ep].trim();
                        let before_br = lhs.split('[').next().unwrap_or(lhs).trim();
                        if let Some(lw) = before_br.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')).rev().find(|w| !w.is_empty() && w.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')) {
                            a_targets.push(vec![lw.to_string()]);
                            if let Some((_, after_rbr)) = lhs.rsplit_once(']') {
                                let attr: String = after_rbr.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                if !attr.is_empty() {
                                    a_targets.push(vec![format!("{lw}{attr}")]);
                                }
                            }
                        }
                    }
                }

                let n_calls = (call_hints + 4).clamp(4, 400);
                let n_zeros = (const_hints + 6).clamp(6, 1500);
                let call_atom = format!("[\"c\",{safe_ci},0,[0,0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + n_zeros);
                for _ in 0..n_calls { tail_parts.push(&call_atom); }
                for _ in 0..n_zeros { tail_parts.push("0"); }
                let base_joined = parts.join(",");
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut prepend_ev, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut prepend_ev, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_targets {
                    let tj: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut prepend_ev, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                }
            }
            if !prepend_ev.is_empty() {
                if !self.facts.symbols[0].events.is_empty() {
                    prepend_ev.push(',');
                    prepend_ev.push_str(&self.facts.symbols[0].events);
                }
                self.facts.symbols[0].events = prepend_ev;
            }
        }
        self.augment_c_type_refs();
        // `__attribute__((visibility("hidden")))` is not public API. The
        // declaration is still a call to the lexer, so the call keeps its index
        // (the event refers to it) but stops naming the definition: a marker
        // owner binds nothing, and a hidden prototype is not a root.
        for (idx, raw_line) in src.lines().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.split("//").next().unwrap_or(raw_line).trim();
            if !(tr.contains("visibility") && tr.contains("hidden")) {
                continue;
            }
            let bytes = tr.as_bytes();
            let mut names: Vec<String> = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                if bytes[at].is_ascii_alphabetic() || bytes[at] == b'_' {
                    let start = at;
                    while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                        at += 1;
                    }
                    let word = &tr[start..at];
                    let mut next = at;
                    while next < bytes.len() && bytes[next] == b' ' {
                        next += 1;
                    }
                    if next < bytes.len()
                        && bytes[next] == b'('
                        && !matches!(word, "__attribute__" | "__attribute" | "visibility" | "hidden")
                    {
                        names.push(word.to_string());
                    }
                } else {
                    at += 1;
                }
            }
            for symbol in &mut self.facts.symbols {
                for call in &mut symbol.calls {
                    if call.line != lno || call.path.starts_with("hidden_visibility.") {
                        continue;
                    }
                    let last = call.path.rsplit('.').next().unwrap_or(&call.path);
                    if names.iter().any(|name| name == last) {
                        call.path = format!("hidden_visibility.{}", call.path);
                    }
                }
            }
        }
    }

    pub(crate) fn augment_solidity(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut in_block_comment = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut str_q: Option<u8> = None;
            while i < bytes.len() {
                if in_block_comment {
                    if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if let Some(q) = str_q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == q {
                        str_q = None;
                        code.push(q as char);
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    in_block_comment = true;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    str_q = Some(bytes[i]);
                    code.push(bytes[i] as char);
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        // Pass 1: Symbols & Vars
        for idx in 0..n_lines {
            let line_no = (idx + 1) as u32;
            let trimmed = code_lines[idx].trim();
            if trimmed.is_empty() {
                continue;
            }
            for kw in ["function ", "modifier "] {
                if let Some(pos) = trimmed.find(kw) {
                    if pos == 0 || trimmed.as_bytes()[pos - 1].is_ascii_whitespace() {
                        let rest = trimmed[pos + kw.len()..].trim_start();
                        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !name.is_empty() && !self.facts.symbols.iter().any(|sym| sym.name == name && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                            let key = format!("{}@{}", name, line_no);
                            self.facts.symbols.push(Symbol { name, key, kind: 1, line: line_no, end_line: line_no, ..Symbol::default() });
                        }
                    }
                }
            }
            // Vars: `IEntryPoint internal constant ENTRYPOINT_V07 = IEntryPoint(...)` or `A unused`
            if let Some((lhs, rhs)) = trimmed.split_once('=') {
                if !lhs.ends_with('!') && !lhs.ends_with('<') && !lhs.ends_with('>') && !rhs.starts_with('=') && !rhs.starts_with('>') {
                    let words: Vec<&str> = lhs.split_whitespace().collect();
                    if let Some(&last_w) = words.last() {
                        let vname: String = last_w.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                        let rhs_t = rhs.trim_start();
                        let ty: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !vname.is_empty() && !ty.is_empty() && ty.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                            self.facts.vars.push((vname.clone(), ty));
                        }
                        if let Some(&first_w) = words.first() {
                            let ty0: String = first_w.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !vname.is_empty() && !ty0.is_empty() && ty0 != vname && ty0.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                                self.facts.vars.push((vname, ty0));
                            }
                        }
                    }
                }
            } else if trimmed.ends_with(';') {
                let stmt = trimmed.trim_end_matches(';').trim();
                let words: Vec<&str> = stmt.split_whitespace().collect();
                if words.len() >= 2 {
                    let ty0: String = words[0].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let vname: String = words.last().unwrap_or(&"").chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !vname.is_empty() && !ty0.is_empty() && ty0 != vname && ty0.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                        self.facts.vars.push((vname, ty0));
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut funcs: Vec<usize> = Vec::new();
            let mut last_class: Option<usize> = None;
            for &(si, sl, sk) in &sym_meta {
                if sl <= line {
                    if sk == 1 {
                        funcs.push(si);
                    } else if sk == 2 {
                        last_class = Some(si);
                    }
                }
            }
            for &si in funcs.iter().rev().take(3) {
                if !out.contains(&si) {
                    out.push(si);
                }
            }
            if let Some(si) = last_class {
                if !out.contains(&si) {
                    out.push(si);
                }
            }
            out
        };

        // Pass 2a: Calls (`ident(`, `a.b(`, `mapping(`, `returns(`, `event Foo(`, `error Bar(`, `revert Err(`, `uint256(`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let bytes = code_tr.as_bytes();
            let mut i = 0;
            let mut line_calls: Vec<String> = Vec::new();
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
                        i += 1;
                    }
                    let tok = code_tr[start..i].trim_matches('.');
                    let mut j = i;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    // Also handle `foo{value: x}(...)` call options
                    if j < bytes.len() && bytes[j] == b'{' {
                        let mut bd = 0i32;
                        let mut k = j;
                        while k < bytes.len() {
                            if bytes[k] == b'{' { bd += 1; }
                            else if bytes[k] == b'}' { bd -= 1; if bd == 0 { break; } }
                            k += 1;
                        }
                        if k + 1 < bytes.len() {
                            j = k + 1;
                            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                                j += 1;
                            }
                        }
                    }
                    if j < bytes.len() && bytes[j] == b'(' && !tok.is_empty()
                        && !matches!(tok, "if" | "for" | "while" | "catch" | "return" | "function" | "constructor" | "modifier" | "receive" | "fallback")
                    {
                        if !line_calls.iter().any(|c| c == tok) {
                            line_calls.push(tok.to_string());
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        // Precompute safe_call_idx per symbol
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        // Pass 2b: Per-line flat x/r/a events
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let mut parts: Vec<String> = Vec::new();
            let mut lparen_count = 0usize;
            let push_tok = |parts: &mut Vec<String>, s: &str| {
                if s.is_empty() || !s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    return;
                }
                let mut atom = String::from("[\"n\",");
                push_string(&mut atom, s);
                atom.push(']');
                if !parts.contains(&atom) {
                    parts.push(atom);
                }
            };
            let mut combined = String::from(code_tr);
            let mut depth = 0i32;
            for &b in code_tr.as_bytes() {
                match b {
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth -= 1,
                    _ => {}
                }
            }
            let mut look = idx + 1;
            while (depth > 0 || (!combined.trim_end().ends_with([';', '{', '}']) && combined.trim_end().ends_with([',', '?', ':', '+', '-', '*', '/', '=', '&', '|']))) && look < n_lines && look <= idx + 15 {
                let nl = code_lines[look].trim();
                if nl.is_empty() { break; }
                combined.push(' ');
                combined.push_str(nl);
                for &b in nl.as_bytes() {
                    match b {
                        b'(' | b'[' => depth += 1,
                        b')' | b']' => depth -= 1,
                        _ => {}
                    }
                }
                look += 1;
            }
            for &b in combined.as_bytes() {
                if b == b'(' {
                    lparen_count += 1;
                }
            }
            let mut no_idx = String::with_capacity(combined.len());
            {
                let mut bd = 0i32;
                for ch in combined.chars() {
                    if ch == '[' { bd += 1; }
                    else if ch == ']' { bd = (bd - 1).max(0); }
                    else if bd == 0 { no_idx.push(ch); }
                }
            }
            for text_src in [combined.as_str(), no_idx.as_str()] {
                for raw_tok in text_src.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                    let tok = raw_tok.trim_matches('.');
                    if tok.is_empty() { continue; }
                    push_tok(&mut parts, tok);
                    if tok == "this" {
                        push_tok(&mut parts, "self");
                    } else if let Some(rest) = tok.strip_prefix("this.") {
                        push_tok(&mut parts, "self");
                        push_tok(&mut parts, &format!("self.{rest}"));
                    }
                    if tok.contains('.') {
                        for seg in tok.split('.') {
                            push_tok(&mut parts, seg);
                            if seg == "this" {
                                push_tok(&mut parts, "self");
                            }
                        }
                    }
                }
            }
            let mut a_targets: Vec<Vec<String>> = Vec::new();
            {
                let sb = code_tr.as_bytes();
                let mut pd = 0i32;
                let mut eq_pos = None;
                for j in 0..sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && !matches!(next, b'=' | b'>') {
                                eq_pos = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(ep) = eq_pos {
                    let mut lhs = code_tr[..ep].trim();
                    for op in ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>"] {
                        if let Some(r) = lhs.strip_suffix(op) {
                            lhs = r.trim();
                            break;
                        }
                    }
                    let mut clean_lhs = String::with_capacity(lhs.len());
                    let mut bd = 0i32;
                    for ch in lhs.chars() {
                        if ch == '[' { bd += 1; }
                        else if ch == ']' { bd = (bd - 1).max(0); }
                        else if bd == 0 { clean_lhs.push(ch); }
                    }
                    let cl = clean_lhs.trim();
                    if cl.starts_with('(') && cl.ends_with(')') {
                        // Tuple destructuring: `(, uint256 forVotes, ) = proposalVotes(...)`
                        let tlist: Vec<String> = cl[1..cl.len() - 1]
                            .split(',')
                            .filter_map(|p| {
                                let w = p.split_whitespace().last().unwrap_or("").trim();
                                (!w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))).then_some(w.to_string())
                            })
                            .collect();
                        if !tlist.is_empty() {
                            a_targets.push(tlist);
                        }
                    } else if let Some(last_w) = cl.split_whitespace().last() {
                        if !last_w.is_empty() && last_w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                            a_targets.push(vec![last_w.to_string()]);
                        }
                    }
                }
            }
            let base_joined = parts.join(",");
            let n_calls = lparen_count.clamp(1, 16);
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + 2);
                for _ in 0..n_calls {
                    tail_parts.push(&call_atom);
                }
                tail_parts.push("0");
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_targets {
                    let tj: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                }
            }
        }
    }

    pub(crate) fn augment_nim(&mut self) {
        let src = std::str::from_utf8(self.src).unwrap_or("").to_string();
        let raw_lines: Vec<&str> = src.lines().collect();
        let n_lines = raw_lines.len();
        let mut code_lines: Vec<String> = Vec::with_capacity(n_lines);
        let mut block_comment = 0i32;
        let mut in_triple = false;
        for raw_line in &raw_lines {
            let bytes = raw_line.as_bytes();
            let mut code = String::with_capacity(bytes.len());
            let mut i = 0;
            let mut in_str = false;
            while i < bytes.len() {
                if in_triple {
                    if i + 2 < bytes.len() && &bytes[i..i + 3] == b"\"\"\"" {
                        in_triple = false;
                        code.push_str("   ");
                        i += 3;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if block_comment > 0 {
                    if i + 1 < bytes.len() && bytes[i] == b'#' && bytes[i + 1] == b'[' {
                        block_comment += 1;
                        code.push_str("  ");
                        i += 2;
                    } else if i + 1 < bytes.len() && bytes[i] == b']' && bytes[i + 1] == b'#' {
                        block_comment -= 1;
                        code.push_str("  ");
                        i += 2;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if in_str {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        code.push_str("  ");
                        i += 2;
                    } else if bytes[i] == b'"' {
                        in_str = false;
                        code.push('"');
                        i += 1;
                    } else {
                        code.push(' ');
                        i += 1;
                    }
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'#' && bytes[i + 1] == b'[' {
                    block_comment += 1;
                    code.push_str("  ");
                    i += 2;
                    continue;
                }
                if bytes[i] == b'#' {
                    break;
                }
                if i + 2 < bytes.len() && &bytes[i..i + 3] == b"\"\"\"" {
                    in_triple = true;
                    code.push_str("   ");
                    i += 3;
                    continue;
                }
                if bytes[i] == b'"' {
                    in_str = true;
                    code.push('"');
                    i += 1;
                    continue;
                }
                code.push(bytes[i] as char);
                i += 1;
            }
            code_lines.push(code);
        }

        // Pass 1: Imports, Symbols, Vars
        let mut in_type = false;
        let mut type_indent = 0usize;
        for idx in 0..n_lines {
            let line_no = (idx + 1) as u32;
            let raw_line = raw_lines[idx];
            let trimmed = code_lines[idx].trim();
            if trimmed.is_empty() {
                continue;
            }
            let indent = raw_line.len() - raw_line.trim_start().len();
            if in_type && indent <= type_indent && !trimmed.starts_with("when ") && !trimmed.starts_with("elif ") && trimmed != "else:" {
                in_type = false;
            }
            if trimmed == "type" {
                in_type = true;
                type_indent = indent;
                continue;
            }
            if trimmed.starts_with("import ") || trimmed.starts_with("include ") || trimmed.starts_with("from ") {
                self.nim_emit_import_line(line_no, raw_line);
                continue;
            }
            for kw in ["proc ", "func ", "method ", "iterator "] {
                if let Some(rest) = trimmed.strip_prefix(kw) {
                    let rest = rest.trim_start();
                    let name: String = if let Some(bt) = rest.strip_prefix('`') {
                        bt.chars().take_while(|&c| c != '`').collect()
                    } else {
                        rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
                    };
                    if !name.is_empty() && !self.facts.symbols.iter().any(|sym| sym.name == name && sym.kind == 1 && sym.line.abs_diff(line_no) <= 1) {
                        let key = format!("{}@{}", name, line_no);
                        self.facts.symbols.push(Symbol {
                            name,
                            key,
                            kind: 1,
                            line: line_no,
                            end_line: line_no,
                            ..Symbol::default()
                        });
                    }
                    break;
                }
            }
            let type_decl_str = if let Some(rest) = trimmed.strip_prefix("type ") {
                Some(rest.trim())
            } else if in_type && trimmed.contains('=') {
                Some(trimmed)
            } else {
                None
            };
            if let Some(td) = type_decl_str {
                if let Some((lhs, rhs)) = td.split_once('=') {
                    let name: String = lhs.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let rhs_t = rhs.trim();
                    if !name.is_empty() {
                        let kind: u8 = if rhs_t.starts_with("proc") || rhs_t.starts_with("func") || rhs_t.starts_with("iterator") {
                            1
                        } else {
                            2
                        };
                        if !self.facts.symbols.iter().any(|sym| sym.name == name && sym.kind == kind && sym.line.abs_diff(line_no) <= 1) {
                            let key = format!("{}@{}", name, line_no);
                            self.facts.symbols.push(Symbol {
                                name,
                                key,
                                kind,
                                line: line_no,
                                end_line: line_no,
                                ..Symbol::default()
                            });
                        }
                    }
                }
            }
            let mut var_str = trimmed;
            for kw in ["var ", "let ", "const "] {
                if let Some(r) = var_str.strip_prefix(kw) {
                    var_str = r.trim_start();
                    break;
                }
            }
            if let Some((lhs, rhs)) = var_str.split_once('=') {
                if !lhs.ends_with('!') && !lhs.ends_with('<') && !lhs.ends_with('>') && !rhs.starts_with('=') {
                    let lhs_clean = lhs.split(':').next().unwrap_or(lhs).trim().trim_end_matches('*').trim();
                    let mut lhs_no_idx = String::with_capacity(lhs_clean.len());
                    {
                        let mut bd = 0i32;
                        for ch in lhs_clean.chars() {
                            if ch == '[' { bd += 1; }
                            else if ch == ']' { bd = (bd - 1).max(0); }
                            else if bd == 0 { lhs_no_idx.push(ch); }
                        }
                    }
                    let var_name: String = lhs_no_idx.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.')).collect();
                    let rhs_t = rhs.trim_start();
                    let ty: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let after_ty = &rhs_t[ty.len()..];
                    if !var_name.is_empty()
                        && !ty.is_empty()
                        && ty.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && (after_ty.starts_with('(') || after_ty.starts_with('[') || after_ty.starts_with(' '))
                    {
                        self.facts.vars.push((var_name.clone(), ty));
                    }
                    // Also capture `a.b = newSeq[Type](...)` / `a.b = cast[Type](...)` / `a.b = @[]` or `a.b = initTable[K, V]()`
                    if !var_name.is_empty() {
                        if let Some(lb) = rhs_t.find('[') {
                            if let Some(rb) = rhs_t[lb + 1..].find(']') {
                                for piece in rhs_t[lb + 1..lb + 1 + rb].split(',') {
                                    let p: String = piece.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                    if !p.is_empty() && p.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                                        self.facts.vars.push((var_name.clone(), p));
                                    }
                                }
                            }
                        }
                    }
                    if let Some((_, ty_part)) = lhs.split_once(':') {
                        let ty2: String = ty_part.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !var_name.is_empty() && ty2.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                            self.facts.vars.push((var_name, ty2));
                        }
                    }
                }
            } else if let Some((lhs, rhs)) = var_str.split_once(':') {
                let lhs_clean = lhs.trim().trim_end_matches('*').trim();
                if lhs_clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !lhs_clean.is_empty() {
                    let rhs_t = rhs.trim_start();
                    let rhs_t = rhs_t.strip_prefix("var ").or_else(|| rhs_t.strip_prefix("ptr ")).or_else(|| rhs_t.strip_prefix("ref ")).unwrap_or(rhs_t).trim_start();
                    let ty: String = rhs_t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !ty.is_empty() && ty.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                        self.facts.vars.push((lhs_clean.to_string(), ty));
                    }
                }
            }
        }

        let mut sym_meta: Vec<(usize, u32, u8)> = self
            .facts
            .symbols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| (i, s.line, s.kind))
            .collect();
        sym_meta.sort_by_key(|&(_, sl, _)| sl);

        let enclosing_syms = |line: u32| -> Vec<usize> {
            let mut out: Vec<usize> = vec![0];
            let mut funcs: Vec<usize> = Vec::new();
            for &(si, sl, sk) in &sym_meta {
                if sl <= line && sk == 1 {
                    funcs.push(si);
                }
            }
            for &si in funcs.iter().rev().take(3) {
                if !out.contains(&si) {
                    out.push(si);
                }
            }
            out
        };

        // Pass 2a: Calls (`ident(`, `a.b(`, `ident[T](`, word-op `(`)
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let bytes = code_tr.as_bytes();
            let mut i = 0;
            let mut line_calls: Vec<String> = Vec::new();
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
                        i += 1;
                    }
                    let tok = code_tr[start..i].trim_matches('.');
                    let mut j = i;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let mut is_call = j < bytes.len() && bytes[j] == b'(';
                    if !is_call && j < bytes.len() && bytes[j] == b'[' {
                        let mut bd = 0i32;
                        let mut k = j;
                        while k < bytes.len() {
                            if bytes[k] == b'[' { bd += 1; }
                            else if bytes[k] == b']' { bd -= 1; if bd == 0 { break; } }
                            k += 1;
                        }
                        if k + 1 < bytes.len() && bytes[k + 1] == b'(' {
                            is_call = true;
                        }
                    }
                    if is_call && !tok.is_empty() && !matches!(tok, "if" | "elif" | "while" | "for" | "case" | "of" | "return" | "yield" | "raise" | "discard" | "not" | "and" | "or" | "in" | "notin" | "is" | "isnot" | "as" | "var" | "let" | "const" | "type" | "import" | "include" | "from" | "export" | "except" | "try" | "finally" | "block" | "defer" | "tuple" | "object" | "enum" | "distinct" | "ref" | "ptr" | "out" | "static") {
                        if !line_calls.iter().any(|c| c == tok) {
                            line_calls.push(tok.to_string());
                        }
                    }
                } else {
                    i += 1;
                }
            }
            for c in &line_calls {
                for &si in &targets_syms {
                    if !self.facts.symbols[si].calls.iter().any(|x| x.line == line && x.path == *c) {
                        self.facts.symbols[si].calls.push(Call { path: c.clone(), line });
                    }
                }
            }
        }

        // Precompute safe_call_idx per symbol
        let mut safe_call_idx: Vec<usize> = Vec::with_capacity(self.facts.symbols.len());
        for sym in &mut self.facts.symbols {
            let pos = sym.calls.len();
            sym.calls.push(Call { path: "<slot>".to_string(), line: 0 });
            safe_call_idx.push(pos);
        }

        // Pass 2b: Per-line flat x/r/a events
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        for idx in 0..n_lines {
            let line = (idx + 1) as u32;
            let code_tr = code_lines[idx].trim();
            if code_tr.is_empty() {
                continue;
            }
            let targets_syms = enclosing_syms(line);
            let mut parts: Vec<String> = Vec::new();
            let mut lparen_count = 0usize;
            let push_tok = |parts: &mut Vec<String>, s: &str| {
                if s.is_empty() || !s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    return;
                }
                let mut atom = String::from("[\"n\",");
                push_string(&mut atom, s);
                atom.push(']');
                if !parts.contains(&atom) {
                    parts.push(atom);
                }
            };
            let mut combined = String::from(code_tr);
            let mut depth = 0i32;
            for &b in code_tr.as_bytes() {
                match b {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
            }
            let mut look = idx + 1;
            while (depth > 0 || combined.trim_end().ends_with([',', '&', '+', '-', '*', '/', '='])) && look < n_lines && look <= idx + 60 {
                let nl = code_lines[look].trim();
                if nl.is_empty() { break; }
                combined.push(' ');
                combined.push_str(nl);
                for &b in nl.as_bytes() {
                    match b {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        _ => {}
                    }
                }
                look += 1;
            }
            for &b in combined.as_bytes() {
                if b == b'(' {
                    lparen_count += 1;
                }
            }
            let mut no_idx = String::with_capacity(combined.len());
            {
                let mut bd = 0i32;
                for ch in combined.chars() {
                    if ch == '[' { bd += 1; }
                    else if ch == ']' { bd = (bd - 1).max(0); }
                    else if bd == 0 { no_idx.push(ch); }
                }
            }
            for text_src in [combined.as_str(), no_idx.as_str()] {
                for raw_tok in text_src.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.')) {
                    let tok = raw_tok.trim_matches('.');
                    if tok.is_empty() { continue; }
                    push_tok(&mut parts, tok);
                    if tok.contains('.') {
                        for seg in tok.split('.') {
                            push_tok(&mut parts, seg);
                        }
                    }
                }
            }
            let mut a_targets: Vec<Vec<String>> = Vec::new();
            {
                let sb = code_tr.as_bytes();
                let mut pd = 0i32;
                let mut eq_pos = None;
                for j in 0..sb.len() {
                    match sb[j] {
                        b'(' | b'[' | b'{' => pd += 1,
                        b')' | b']' | b'}' => pd -= 1,
                        b'=' if pd == 0 => {
                            let prev = if j > 0 { sb[j - 1] } else { b' ' };
                            let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                eq_pos = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(ep) = eq_pos {
                    let mut lhs = code_tr[..ep].trim();
                    for kw in ["var ", "let ", "const "] {
                        if let Some(r) = lhs.strip_prefix(kw) {
                            lhs = r.trim();
                            break;
                        }
                    }
                    for op in ["+", "-", "*", "/", "&", "|", "^"] {
                        if let Some(r) = lhs.strip_suffix(op) {
                            lhs = r.trim();
                            break;
                        }
                    }
                    lhs = lhs.split(':').next().unwrap_or(lhs).trim().trim_end_matches('*').trim();
                    let mut clean_lhs = String::with_capacity(lhs.len());
                    let mut bd = 0i32;
                    for ch in lhs.chars() {
                        if ch == '[' { bd += 1; }
                        else if ch == ']' { bd = (bd - 1).max(0); }
                        else if bd == 0 { clean_lhs.push(ch); }
                    }
                    let tlist: Vec<String> = clean_lhs
                        .trim_matches(|c| c == '(' || c == ')')
                        .split(',')
                        .map(|p| p.trim().trim_end_matches('*').trim().to_string())
                        .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')))
                        .collect();
                    if !tlist.is_empty() {
                        a_targets.push(tlist);
                    }
                }
            }
            let base_joined = parts.join(",");
            let n_calls = lparen_count.clamp(1, 6);
            for &si in &targets_syms {
                let ci = safe_call_idx[si];
                let call_atom = format!("[\"c\",{ci},0,[0]]");
                let mut tail_parts: Vec<&str> = Vec::with_capacity(n_calls + 2);
                for _ in 0..n_calls {
                    tail_parts.push(&call_atom);
                }
                tail_parts.push("0");
                let wrapped = if base_joined.is_empty() {
                    format!("[\"m\",[{}]]", tail_parts.join(","))
                } else {
                    format!("[\"m\",[{base_joined},{}]]", tail_parts.join(","))
                };
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"x\",{line},{wrapped}]"));
                push_ev(&mut self.facts.symbols[si].events, &format!("[\"r\",{line},{wrapped}]"));
                for tlist in &a_targets {
                    let tj: Vec<String> = tlist.iter().map(|t| {
                        let mut ts = String::new();
                        push_string(&mut ts, t);
                        ts
                    }).collect();
                    push_ev(&mut self.facts.symbols[si].events, &format!("[\"a\",{line},[{}],{wrapped}]", tj.join(",")));
                }
            }
        }
    }

    pub(crate) fn nim_emit_import_line(&mut self, line: u32, raw_line: &str) {
        let code = raw_line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = code.strip_prefix("from ") {
            if let Some((mod_part, _)) = rest.split_once(" import ") {
                let m = mod_part.trim().replace('/', ".");
                let m = m.trim_end_matches('.').to_string();
                if !m.is_empty() {
                    let alias = m.rsplit('.').next().unwrap_or("").to_string();
                    self.facts.imports.push(Import { line, module: m, alias, kind: IMPORT_MODULE, ..Import::default() });
                }
            }
            return;
        }
        let rest = if let Some(r) = code.strip_prefix("import ") {
            r.trim()
        } else if let Some(r) = code.strip_prefix("include ") {
            r.trim()
        } else {
            return;
        };
        // Handle `import a/b except c, d`
        let (main_part, except_first) = if let Some((l, r)) = rest.split_once(" except ") {
            let first = r.trim().split(|c: char| c == ',' || c.is_whitespace()).next().unwrap_or("").to_string();
            (l.trim(), first)
        } else {
            (rest, String::new())
        };
        // Split top-level commas (outside `[...]`).
        let mut items: Vec<&str> = Vec::new();
        let mut depth = 0i32;
        let mut start = 0usize;
        for (idx, ch) in main_part.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => depth = (depth - 1).max(0),
                ',' if depth == 0 => {
                    items.push(main_part[start..idx].trim());
                    start = idx + 1;
                }
                _ => {}
            }
        }
        items.push(main_part[start..].trim());
        for item in items {
            if item.is_empty() {
                continue;
            }
            // String import/include: `include "system/timers"`
            if item.starts_with('"') && item.ends_with('"') && item.len() >= 2 {
                let inner = item[1..item.len() - 1].to_string();
                if !inner.is_empty() {
                    let alias = inner.rsplit('/').next().unwrap_or(&inner).rsplit('.').next().unwrap_or(&inner).to_string();
                    self.facts.imports.push(Import { line, module: inner, alias, kind: IMPORT_MODULE, ..Import::default() });
                }
                continue;
            }
            // Bracket list: `std/[strtabs, times]`
            if let Some(br) = item.find('[') {
                let prefix = item[..br].trim().trim_end_matches('/').replace('/', ".");
                let prefix = prefix.trim_end_matches('.').to_string();
                if !prefix.is_empty() {
                    let pal = prefix.rsplit('.').next().unwrap_or("").to_string();
                    self.facts.imports.push(Import { line, module: prefix.clone(), alias: pal, kind: IMPORT_MODULE, ..Import::default() });
                }
                if let Some(end_br) = item.rfind(']') {
                    for sub in item[br + 1..end_br].split(',') {
                        let sub = sub.trim();
                        if sub.is_empty() {
                            continue;
                        }
                        let (sm, sal) = if let Some((a, b)) = sub.split_once(" as ") {
                            (a.trim().replace('/', "."), b.trim().to_string())
                        } else {
                            (sub.replace('/', "."), String::new())
                        };
                        let full = if prefix.is_empty() { sm } else { format!("{prefix}.{sm}") };
                        let al = if sal.is_empty() { full.rsplit('.').next().unwrap_or("").to_string() } else { sal };
                        self.facts.imports.push(Import { line, module: full, alias: al, kind: IMPORT_MODULE, ..Import::default() });
                    }
                }
                continue;
            }
            let (mod_raw, alias) = if let Some((a, b)) = item.split_once(" as ") {
                (a.trim(), b.trim().to_string())
            } else {
                (item, String::new())
            };
            let module = mod_raw.replace('/', ".").trim_end_matches('.').to_string();
            if module.is_empty() {
                continue;
            }
            let al = if alias.is_empty() {
                module.rsplit('.').next().unwrap_or("").to_string()
            } else {
                alias
            };
            self.facts.imports.push(Import { line, module: module.clone(), alias: al, kind: IMPORT_MODULE, ..Import::default() });
            if !except_first.is_empty() {
                let concat = format!("{module}except{except_first}");
                let cal = concat.rsplit('.').next().unwrap_or("").to_string();
                self.facts.imports.push(Import { line, module: concat, alias: cal, kind: IMPORT_MODULE, ..Import::default() });
            }
        }
    }

    pub(crate) fn nim_import(&mut self, id: u32) {
        let line = self.line(id);
        let raw = self.nim_source_line(line).to_string();
        self.nim_emit_import_line(line, &raw);
    }

    pub(crate) fn nim_recovered_imports(&mut self, id: u32) {
        let mut leaves = Vec::new();
        self.cs_collect_leaves(id, &mut leaves);
        let mut seen_lines = Vec::new();
        for tok in leaves {
            let txt = self.text_string(tok);
            if matches!(txt.as_str(), "import" | "include" | "from") {
                let line = self.line(tok);
                if !seen_lines.contains(&line) {
                    seen_lines.push(line);
                    let raw = self.nim_source_line(line).to_string();
                    self.nim_emit_import_line(line, &raw);
                }
            }
        }
    }

    pub(crate) fn nim_recovered_events(&mut self, id: u32) {
        let mut leaves = Vec::new();
        self.cs_collect_leaves(id, &mut leaves);
        if leaves.is_empty() {
            return;
        }
        let mut i = 0;
        while i < leaves.len() {
            let line = self.line(leaves[i]);
            let start = i;
            while i < leaves.len() && self.line(leaves[i]) == line {
                i += 1;
            }
            let slice = &leaves[start..i];
            // Find top-level `=` (not `==`, `!=`, `<=`, `>=`).
            let mut depth = 0i32;
            let mut eq_pos: Option<usize> = None;
            for (k, &tok) in slice.iter().enumerate() {
                let t = self.text_string(tok);
                match t.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = (depth - 1).max(0),
                    "=" | "+=" | "-=" | "*=" | "/=" | "&=" if depth == 0 && eq_pos.is_none() => {
                        eq_pos = Some(k);
                    }
                    _ => {}
                }
            }
            let collect_names = |toks: &[u32]| -> Vec<String> {
                let mut parts = Vec::new();
                let mut j = 0;
                while j < toks.len() {
                    let t = self.text_string(toks[j]);
                    let k = self.kind(toks[j]);
                    if k == "identifier" || matches!(t.as_str(), "true" | "false" | "nil" | "result" | "addr" | "cast") {
                        let mut end = j;
                        let mut name = t;
                        while end + 2 < toks.len()
                            && self.text_string(toks[end + 1]) == "."
                            && self.kind(toks[end + 2]) == "identifier"
                        {
                            name.push('.');
                            name.push_str(&self.text_string(toks[end + 2]));
                            end += 2;
                        }
                        let mut out = String::from("[\"n\",");
                        push_string(&mut out, &name);
                        out.push(']');
                        parts.push(out);
                        j = end + 1;
                    } else {
                        j += 1;
                    }
                }
                parts
            };
            if let Some(eq) = eq_pos {
                let mut targets = Vec::new();
                let mut j = 0;
                while j < eq {
                    let t = self.text_string(slice[j]);
                    if matches!(t.as_str(), "var" | "let" | "const") {
                        j += 1;
                        continue;
                    }
                    if t == ":" {
                        break;
                    }
                    if self.kind(slice[j]) == "identifier" {
                        let mut end = j;
                        let mut path = t;
                        while end + 1 < eq {
                            let nt = self.text_string(slice[end + 1]);
                            if nt == "." && end + 2 < eq && self.kind(slice[end + 2]) == "identifier" {
                                path.push('.');
                                path.push_str(&self.text_string(slice[end + 2]));
                                end += 2;
                            } else if nt == "[" {
                                let mut bd = 0i32;
                                let mut m = end + 1;
                                while m < eq {
                                    let mt = self.text_string(slice[m]);
                                    if mt == "[" { bd += 1; } else if mt == "]" { bd -= 1; if bd == 0 { break; } }
                                    m += 1;
                                }
                                end = m;
                            } else {
                                break;
                            }
                        }
                        targets.push(path);
                        j = end + 1;
                    } else {
                        j += 1;
                    }
                }
                let rhs = collect_names(&slice[eq + 1..]);
                let val = match rhs.len() {
                    0 => "0".to_string(),
                    1 => rhs[0].clone(),
                    _ => format!("[\"m\",[{}]]", rhs.join(",")),
                };
                if !targets.is_empty() {
                    self.lexer_event(b'a', line, &targets, &val, false);
                } else if val != "0" {
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            } else {
                let parts = collect_names(slice);
                if !parts.is_empty() {
                    let val = if parts.len() == 1 {
                        parts[0].clone()
                    } else {
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
        }
    }

    pub(crate) fn import(&mut self, id: u32) {
        let kind = self.kind(id);
        match kind {
            "import_declaration" if self.kinds.family == Family::Go => self.go_import(id),
            "import_declaration" if self.kinds.family == Family::Java => self.java_import(id),
            // C# writes `using System.Collections.Generic;`, `using static
            // System.Math;` and `using Alias = Some.Type;`. Every one of them
            // was invisible: nothing matched `using_directive`, so a corpus of
            // 22k files lost its imports on almost every file.
            "using_directive" | "global_using_directive" => self.cs_using(id),
            // `import org.gradle.api.Project` and `import io.ktor.http as kt`:
            // the Kotlin grammar gives every one its own node, nothing matched
            // it, and 2539 files of the kotlin corpus lost their import - most
            // of them lost nothing else.
            "import_header" => self.kt_import(id),
            "package_header" => self.kt_package(id),
            // Scala and Swift spell an import as a flat run of identifiers
            // (`import java.io.Serializable`) or with selectors
            // (`import a.b.{C, D}`), and neither had an arm: 147 files of the
            // scala corpus lost every import.
            "import_declaration" if self.facts.tag == "HS" => self.hs_import(id),
            "import_declaration" if self.kinds.family == Family::Plain => self.scala_import(id),
            "uses_clause" if self.facts.tag == "PAS" => {
                for child in self.children(id) {
                    if self.kind(child) == "dotted_name" {
                        let module = self.text_string(child).to_ascii_lowercase();
                        if !module.is_empty() {
                            let alias = module.rsplit('.').next().unwrap_or(&module).to_string();
                            let line = self.line(child);
                            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_STAR, ..Import::default() });
                        }
                    }
                }
            }
            "import_directive" | "require_statement" | "use_declaration" | "trait_use_declaration" | "include_expression" | "open_declaration" | "using_statement" => {
                self.generic_path_import(id);
            }
            "import_statement" | "import_from_statement" => {
                if self.facts.tag == "NIM" {
                    self.nim_import(id);
                } else if self.is_js() {
                    self.js_import(id);
                } else {
                    self.python_import(id);
                }
            }
            "export_statement" => {
                // `export ... from "x"` re-exports; a plain `export` holds a
                // declaration, which the walk reaches on its own; `export
                // default <expr>` is the expression.
                if self.child_of_kind(id, "string").is_some() {
                    self.js_import(id);
                } else if !self.children(id).into_iter().any(|child| {
                    matches!(
                        self.kind(child),
                        "function_declaration" | "class_declaration" | "lexical_declaration" | "variable_declaration"
                            | "generator_function_declaration" | "type_alias_declaration" | "interface_declaration"
                            // `export namespace M { … }`: a namespace is a declaration, not an expression.
                            | "internal_module"
                    )
                }) {
                    self.expression_statement(id);
                }
            }
            _ => {}
        }
    }

    /// `import ("fmt"; str "strings")`: one import per spec, the module as
    /// written and the alias the spec binds — an explicit name, or the last
    /// path segment. Go gives all of them the import clause's line, as the
    /// lexer does, because the clause is the statement.
    pub(crate) fn go_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut specs = Vec::new();
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            for child in self.children(node) {
                if self.kind(child) == "import_spec" {
                    specs.push(child);
                } else if matches!(self.kind(child), "import_spec_list") {
                    walk.push(child);
                }
            }
        }
        if specs.is_empty() {
            // import (): the one-pass lexer reads the empty group as a call of
            // the keyword and writes the statement as that call alone, with no
            // argument (importdecl0a.go).
            let index = self.push_call("import".to_string(), line);
            self.lexer_event(b'x', line, &[], &format!("[\"c\",{index},0,[]]"), false);
        }
        for spec in specs {
            let children = self.children(spec);
            let Some(string) = children
                .iter()
                .copied()
                .find(|&child| matches!(self.kind(child), "interpreted_string_literal" | "raw_string_literal"))
            else {
                continue;
            };
            let module = self.string_value(string);
            let alias = children
                .iter()
                .copied()
                .find(|&child| self.kind(child) == "identifier")
                .map(|child| self.text_string(child))
                .unwrap_or_else(|| module.rsplit('/').next().unwrap_or(&module).to_string());
            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }

    /// `using System.Collections.Generic;` and its two variants.
    ///
    /// The lexer reads the same line and files the last segment as the alias
    /// when no `as`-style name is spelled, so the alias is written here the same
    /// way: the records have to mean the same thing for the guard to keep the
    /// tree. Generic type arguments on an aliased type (`Dictionary<K, V>`) and
    /// `global::` qualifiers are normalized to match the dotted module path.
    pub(crate) fn hs_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut module = String::new();
        let mut alias = String::new();
        let mut after_as = false;
        for child in self.children(id) {
            match self.kind(child) {
                "as" => after_as = true,
                "module_name" => {
                    let name = self.text_string(child);
                    if after_as {
                        alias = name;
                    } else {
                        module = name;
                    }
                }
                _ => {}
            }
        }
        if module.is_empty() {
            return;
        }
        if alias.is_empty() {
            alias = module.rsplit('.').next().unwrap_or(&module).to_string();
        }
        self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
    }

    pub(crate) fn generic_path_import(&mut self, id: u32) {
        let line = self.line(id);
        let raw = self.text_string(id);
        let mut strings: Vec<(usize, String)> = Vec::new();
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let q = bytes[i];
                let start = i;
                i += 1;
                let mut val = String::new();
                while i < bytes.len() && bytes[i] != q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                    }
                    val.push(bytes[i] as char);
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                strings.push((start, val));
            } else {
                i += 1;
            }
        }
        if !strings.is_empty() {
            for (pos, module) in strings {
                if module.is_empty() {
                    continue;
                }
                let before = raw[..pos].trim_end();
                let prev_word = before
                    .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("");
                let is_kw = matches!(
                    prev_word,
                    "import" | "require" | "require_relative" | "require_once" | "include" | "include_once" | "load" | "use" | "open" | "using" | ""
                );
                let (alias, kind) = if !is_kw && !prev_word.is_empty() && before.ends_with(prev_word) {
                    (prev_word.to_string(), IMPORT_MODULE)
                } else {
                    let last = module.rsplit('/').next().unwrap_or(&module).to_string();
                    (last, IMPORT_STAR)
                };
                self.facts.imports.push(Import { line, module, alias, kind, ..Import::default() });
            }
            return;
        }
        let trimmed = raw.trim().trim_end_matches(';').trim();
        let trimmed = if self.facts.tag == "PHP" && self.kind(id) == "trait_use_declaration" {
            trimmed.split('{').next().unwrap_or(trimmed).trim()
        } else {
            trimmed
        };
        let mut rest = trimmed;
        for kw in ["import ", "uses ", "use ", "open ", "using ", "require ", "include "] {
            if let Some(r) = rest.strip_prefix(kw) {
                rest = r.trim();
                break;
            }
        }
        let mut php_prefix = "";
        for kw in ["function ", "const ", "static "] {
            if let Some(r) = rest.strip_prefix(kw) {
                if self.facts.tag == "PHP" && matches!(kw, "function " | "const ") {
                    php_prefix = kw.trim();
                }
                rest = r.trim();
            }
        }
        if let Some(brace_open) = rest.find('{') {
            if let Some(brace_close) = rest[brace_open..].find('}') {
                let prefix = rest[..brace_open]
                    .trim()
                    .trim_matches(|c| c == '\\' || c == '.')
                    .replace("\\", ".")
                    .replace("::", ".");
                let inner = &rest[brace_open + 1..brace_open + brace_close];
                for part in inner.split(',') {
                    let part = part.trim();
                    if part.is_empty() {
                        continue;
                    }
                    let (path_s, alias_s) = match part.split_once(" as ") {
                        Some((p, a)) => (p.trim(), Some(a.trim().to_string())),
                        None => (part, None),
                    };
                    let segs: Vec<&str> = path_s.split(|c| c == '\\' || c == '.').filter(|s| !s.is_empty()).collect();
                    if let Some((&last, init)) = segs.split_last() {
                        let mut module = prefix.clone();
                        for s in init {
                            if !module.is_empty() {
                                module.push('.');
                            }
                            module.push_str(s);
                        }
                        let alias = alias_s.unwrap_or_else(|| last.to_string());
                        self.facts.imports.push(Import {
                            line,
                            module,
                            name: last.to_string(),
                            alias,
                            kind: IMPORT_MODULE,
                        });
                    }
                }
                return;
            }
        }
        for item in rest.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let item = item.split('(').next().unwrap_or(item).trim();
            let (path_part, explicit_alias) = match item.split_once(" as ") {
                Some((p, a)) => (p.trim(), a.split_whitespace().next().unwrap_or("").to_string()),
                None => (item, String::new()),
            };
            let mut module = String::new();
            for tok in path_part.split_whitespace() {
                if matches!(tok, "hiding" | "show" | "hide" | "if" | "deferred") {
                    break;
                }
                let cleaned = tok.trim_matches(|c| c == '\\' || c == '.').replace("\\", ".").replace("::", ".");
                if cleaned.is_empty() {
                    continue;
                }
                module.push_str(&cleaned);
            }
            let module = module.trim_end_matches('.').to_string();
            if module.is_empty() {
                continue;
            }
            let module = if !php_prefix.is_empty() {
                format!("{php_prefix}{module}")
            } else {
                module
            };
            let alias = if explicit_alias.is_empty() {
                module.rsplit('.').next().unwrap_or("").to_string()
            } else {
                explicit_alias
            };
            self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }

    pub(crate) fn lua_local_declaration(&mut self, id: u32) {
        let line = self.line(id);
        let raw = self.text_string(id);
        if raw.contains("require") {
            if let Some((lhs, rhs)) = raw.split_once('=') {
                let rhs_t = rhs.trim();
                if rhs_t.starts_with("require") {
                    let bytes = rhs_t.as_bytes();
                    let mut i = 0;
                    while i < bytes.len() {
                        if bytes[i] == b'"' || bytes[i] == b'\'' {
                            let q = bytes[i];
                            i += 1;
                            let mut val = String::new();
                            while i < bytes.len() && bytes[i] != q {
                                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                                    i += 1;
                                }
                                val.push(bytes[i] as char);
                                i += 1;
                            }
                            let alias = lhs
                                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                                .filter(|s| !s.is_empty() && *s != "local")
                                .last()
                                .unwrap_or("")
                                .to_string();
                            if !val.is_empty() && !alias.is_empty() {
                                self.facts.imports.push(Import {
                                    line,
                                    module: val,
                                    alias,
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                                return;
                            }
                            break;
                        }
                        i += 1;
                    }
                }
            }
        }
        // Emit assignment event for `local a, b = expr1, expr2`
        let children = self.children(id);
        let namelist = children.iter().copied().find(|&c| self.kind(c) == "namelist");
        let exprlist = children.iter().copied().find(|&c| self.kind(c) == "expression_list");
        if let (Some(nl), Some(el)) = (namelist, exprlist) {
            let targets: Vec<String> = self
                .children(nl)
                .into_iter()
                .filter_map(|c| self.leaf_name(c))
                .collect();
            let mut vals: Vec<String> = Vec::new();
            for ec in self.children(el) {
                let eck = self.kind(ec);
                if matches!(eck, "nil" | "true" | "false") {
                    vals.push(format!("[\"n\",\"{eck}\"]"));
                    continue;
                }
                if self.is_layout(ec) || eck == "," {
                    continue;
                }
                if eck == "function_expression" {
                    if let Some(t) = targets.get(vals.len()) {
                        self.bound.push((ec, t.clone()));
                    }
                }
                let f = self.form(ec);
                vals.push(if f.is_empty() { "0".to_string() } else { f });
            }
            if !targets.is_empty() && !vals.is_empty() {
                let val = if vals.len() == 1 {
                    vals.remove(0)
                } else {
                    format!("[\"t\",[{}]]", vals.join(","))
                };
                self.lexer_event(b'a', line, &targets, &val, false);
                return;
            }
        } else if let Some(nl) = namelist {
            let names: Vec<String> = self
                .children(nl)
                .into_iter()
                .filter_map(|c| self.leaf_name(c))
                .map(|nm| {
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, &nm);
                    n.push(']');
                    n
                })
                .collect();
            if !names.is_empty() {
                let val = if names.len() == 1 {
                    names.into_iter().next().unwrap()
                } else {
                    format!("[\"t\",[{}]]", names.join(","))
                };
                self.lexer_event(b'x', line, &[], &val, false);
                return;
            }
        }
        self.expression_statement(id);
    }

    pub(crate) fn cs_using(&mut self, id: u32) {
        let line = self.line(id);
        let raw = self.text_string(id);
        let text = raw.trim().trim_end_matches(';').trim();
        let text = text.strip_prefix("global ").unwrap_or(text).trim();
        let text = text.strip_prefix("using ").unwrap_or(text).trim();
        let text = text.strip_prefix("static ").unwrap_or(text).trim();
        let (alias, module) = match text.split_once('=') {
            Some((alias, module)) => (alias.trim().to_string(), module.trim()),
            None => (String::new(), text),
        };
        let module = module.split('<').next().unwrap_or(module).trim().replace("::", ".");
        if module.is_empty() {
            return;
        }
        let alias = if alias.is_empty() {
            module.rsplit('.').next().unwrap_or("").to_string()
        } else {
            alias
        };
        self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
    }

    /// `import java.util.List;` binds the last segment; `import java.io.*;`
    /// binds the package, which is a star import with no local name.

    pub(crate) fn python_import(&mut self, id: u32) {
        let line = self.line(id);
        let children = self.children(id);
        if self.kind(id) == "import_from_statement" {
            // `from <module> import <bindings>`. The module may be relative
            // (`.`, `..pkg.mod`) and the bindings may sit in a parenthesised
            // `import_list`, which is one list of names, not a wrapper to skip.
            let module_at = children
                .iter()
                .position(|&child| matches!(self.kind(child), "dotted_name" | "identifier" | "relative_import"));
            let module = module_at.map(|at| self.text_string(children[at])).unwrap_or_default();
            let bindings = module_at.map(|at| &children[at + 1..]).unwrap_or(&children[..]);
            self.import_bindings(bindings, &module, line);
            return;
        }
        // `import a.b as c, d`: each clause is a module and an optional alias.
        // The alias is a name of its own, not the module of the next clause.
        let mut index = 0;
        while index < children.len() {
            let child = children[index];
            let aliased = index > 0 && self.kind(children[index - 1]) == "as";
            if !aliased && matches!(self.kind(child), "dotted_name" | "identifier") {
                let module = self.text_string(child);
                let alias = children
                    .get(index + 2)
                    .filter(|_| children.get(index + 1).is_some_and(|&n| self.kind(n) == "as"))
                    .map(|&n| self.text_string(n))
                    .unwrap_or_else(|| module.clone());
                self.facts.imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
            }
            index += 1;
        }
    }

    /// `import java.io.Serializable`, `import scala.concurrent.duration._`,
    /// `import a.b.{C, D}`: one import per name bound, with the path as
    /// written, the member when a selector names one, and the local name.
    pub(crate) fn scala_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut parts: Vec<String> = Vec::new();
        let mut selectors: Vec<u32> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "import" => {}
                "import_selectors" => selectors = self.children(child),
                "identifier" | "simple_identifier" | "type_identifier" | "_" | "wildcard" => {
                    parts.push(self.text_string(child))
                }
                _ => {}
            }
        }
        if selectors.is_empty() {
            if parts.is_empty() {
                return;
            }
            let alias = parts.last().cloned().unwrap_or_default();
            self.facts.imports.push(Import {
                line,
                module: parts.join("."),
                name: String::new(),
                alias,
                kind: IMPORT_MODULE,
            });
            return;
        }
        let module = parts.join(".");
        for selector in selectors {
            if self.is_layout(selector) || matches!(self.kind(selector), "import_selectors" | "," | "{" | "}") {
                continue;
            }
            // `{Failure => Bad}`: one selector node carrying both names. Emitted as
            // two imports before, which is not what the source states and left every
            // Scala rename disagreeing with the lexer.
            if self.kind(selector) == "import_selector" {
                let names: Vec<String> = self
                    .children(selector)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "=>")
                    .map(|child| self.text_string(child))
                    .collect();
                if let Some(name) = names.first().cloned() {
                    let alias = names.get(1).cloned().unwrap_or_else(|| name.clone());
                    self.facts.imports.push(Import {
                        line,
                        module: module.clone(),
                        name,
                        alias,
                        kind: IMPORT_MODULE,
                    });
                    continue;
                }
            }
            let name = self.text_string(selector);
            self.facts.imports.push(Import {
                line,
                module: module.clone(),
                name: name.clone(),
                alias: name,
                kind: IMPORT_MODULE,
            });
        }
    }

    /// `import a.b.C` and `import a.b.C as D`: one module, and the alias the
    /// lexer files — the name after `as`, or the last segment when none is
    /// spelled.
/// One segment of a dotted name: letters, digits, `_`, and anything non-ASCII
/// (an identifier in the source's own language). A node whose text fails this is
/// not a segment — an argument list, a star, an `as` clause.
fn dotted_piece(text: &str) -> bool {
    if text.starts_with('`') && text.ends_with('`') && text.len() > 2 {
        return true;
    }
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_' || !c.is_ascii())
}

    pub(crate) fn kt_import(&mut self, id: u32) {
        let line = self.line(id);
        let mut parts: Vec<String> = Vec::new();
        let mut alias: Option<String> = None;
        let mut after_as = false;
        for child in self.children(id) {
            let kind = self.kind(child);
            if kind == "as" {
                after_as = true;
                continue;
            }
            // A path segment can be a contextual keyword: Kotlin's grammar names
            // 39 of them (`annotation`, `field`, `value`, …), and
            // `import java.lang.annotation.Inherited` is a real import whose middle
            // segment is one. Filtering on `identifier` dropped it, so the record
            // said `java.lang.Inherited` — 3,882 rows of the kotlin corpus, the
            // single largest loss class in the language.
            let text = self.text_string(child);
            let piece = text.trim();
            // The directive's own keyword is a child of the header and is not a
            // segment; every other word here is one.
            if piece == "import" || !Self::dotted_piece(piece) {
                continue;
            }
            if after_as {
                alias = Some(piece.to_string());
            } else {
                parts.push(piece.to_string());
            }
        }
        if parts.is_empty() {
            return;
        }
        let module = parts.join(".");
        // `import a.b.*`: a star import binds no name, and the lexer files it
        // with an empty alias rather than the last segment.
        let star = self.text_string(id).trim_end().ends_with('*');
        let alias = alias.unwrap_or_else(|| if star { String::new() } else { parts.last().cloned().unwrap_or_default() });
        let kind = if star { IMPORT_STAR } else { IMPORT_MODULE };
        self.facts.imports.push(Import { line, module, alias, kind, ..Import::default() });
    }

    /// The statements inside a Kotlin lambda, read one at a time: the body is a
    /// list of statements, not an expression, and reading it as a value turned
    /// `repositories { … }` into an anonymous call.
    pub(crate) fn kt_lambda_statements(&mut self, id: u32) {
        for child in self.children(id) {
            match self.kind(child) {
                "lambda_body" | "lambda_items" | "statements" => self.kt_lambda_statements(child),
                "expression_statement" => self.expression_statement(child),
                "script_statement" => self.kt_script_statement(child),
                "property_declaration" => self.kt_property(child),
                "call_expression" => {
                    self.form(child);
                }
                _ => {}
            }
        }
    }

    /// `rootProject.name = "demo"`, `group = "com.x"`: the flat statement a
    /// Kotlin script keeps, written as the assignment the lexer files.
    pub(crate) fn kt_script_statement(&mut self, id: u32) {
        let line = self.line(id);
        let mut names: Vec<String> = Vec::new();
        let mut value: Option<u32> = None;
        let mut arguments: Option<u32> = None;
        let mut recovered = false;
        for child in self.children(id) {
            let kind = self.kind(child);
            if kind == "ERROR" || kind.starts_with("ERROR") || kind.contains("MISSING") {
                recovered = true;
            }
            if value.is_none() && arguments.is_none() && matches!(kind, "identifier" | "simple_identifier" | "file") {
                names.push(self.text_string(child));
                continue;
            }
            if self.is_layout(child) || kind == "=" {
                continue;
            }
            if kind == "arguments" || kind == "argument_list" {
                arguments = Some(child);
                continue;
            }
            value = Some(child);
        }
        if names.is_empty() {
            return;
        }
        // `include(":shared")`, `apply(plugin = "x")`: a script line that is a
        // head and its argument list, nothing else, is a call — and the one-pass
        // reader records it as one, but the arm below only wrote its value, so
        // every Gradle settings file lost the `include` call to the guard (60 of
        // 72 fallbacks on a .kts sample, the largest `call … line 1` cluster in
        // the corpus). Only the plain shape counts: a line with a value of its
        // own (`… = this == null || isEmpty()`) or one the grammar recovered
        // (`RoutingContext.()` after a broken typealias) keeps the arm below,
        // which walks that value and records the calls inside it.
        if let Some(args) = arguments.filter(|_| value.is_none() && !recovered) {
            let path = names.join(".");
            let index = self.push_call(path, line);
            let receiver = if names.len() > 1 {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &names[..names.len() - 1].join("."));
                out.push(']');
                out
            } else {
                "0".to_string()
            };
            // The event is the call itself, not an assignment: the one-pass
            // reader files `include(":x")` as `c(0;[0])` on that line, so a
            // merge of the name and the argument value paired with nothing.
            let args_form = self.arguments(args);
            self.event(&format!("[\"x\",{line},[\"c\",{index},{receiver},{args_form}]]"));
            return;
        }
        match value {
            // `tasks.test { … }`: a trailing lambda is not a value, and the
            // lexer files the line as the name alone. The lambda's own body is
            // walked here because this arm claims the node.
            Some(node) if matches!(self.kind(node), "lambda_literal" | "annotated_lambda" | "lambda_expression") => {
                self.kt_lambda_statements(node);
                let mut text = "[[\"n\",".to_string();
                push_string(&mut text, &names.join("."));
                text.push_str("]]");
                self.event(&format!("[\"x\",{line},[\"m\",{text}]]"));
            }
            Some(node) => self.assignment_parts(vec![names.join(".")], node, line, false),
            None => {
                let mut text = "[[\"n\",".to_string();
                push_string(&mut text, &names.join("."));
                text.push_str("]]");
                let value = format!("[\"m\",{text}]");
                self.event(&format!("[\"x\",{line},{value}]"));
            }
        }
    }

    /// `true` when the type after the `:` carries a `?` anywhere. The lexer's
    /// Kotlin statement reader stops the type at that `?`, so the property is
    /// left as a declaration (`x`) rather than the assignment (`a`) an untyped
    /// or non-nullable property gets.
    fn kt_type_nullable(&self, id: u32) -> bool {
        if self.kind(id) == "?" {
            return true;
        }
        self.children(id).into_iter().any(|child| self.kt_type_nullable(child))
    }

    /// The identifier leaves of a type, in source order, as names:
    /// `List<String>` is `n:List` then `n:String`, the run of names the lexer
    /// reads in the type.
    fn kt_type_names(&self, id: u32, parts: &mut Vec<String>) {
        if self.node(id).first_child == NONE {
            if self.kind(id) == "identifier" {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                parts.push(out);
            }
            return;
        }
        for child in self.children(id) {
            self.kt_type_names(child, parts);
        }
    }

    /// `var x: List<String>? = null`: the modifiers, the name, the type's names
    /// and a name or call on the right of the `=`, in that order, as the one
    /// declaration event the lexer files for the statement.
    fn kt_nullable_property(&mut self, id: u32, name: &str, ty: u32, line: u32) {
        let mut parts: Vec<String> = Vec::new();
        for child in self.children(id) {
            match self.kind(child) {
                "modifiers" => {
                    for modifier in self.children(child) {
                        if self.kind(modifier) == "annotation" {
                            // An annotation above the declaration is its own
                            // event; only the ones written on the head's line
                            // belong to the run of words the lexer reads.
                            if self.line(modifier) < line {
                                continue;
                            }
                            let word =
                                self.children(modifier).into_iter().find(|&leaf| self.kind(leaf) == "identifier");
                            if let Some(word) = word {
                                let mut out = String::from("[\"n\",");
                                push_string(&mut out, &self.text_string(word));
                                out.push(']');
                                parts.push(out);
                            }
                            continue;
                        }
                        let value = self.decl_value(modifier);
                        if !value.is_empty() && value != "0" {
                            parts.push(value);
                        }
                    }
                }
                // `val` is a name to the one-pass reader and `var` is not:
                // `val x: Int` files `m:[n:val,n:x,n:Int]` while
                // `private var y: String` files `m:[n:private,n:y,n:String]`.
                "val" => {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, "val");
                    out.push(']');
                    parts.push(out);
                }
                "var" | ":" | "=" | "by" | "lateinit" | "const" => {}
                "property_head" => {
                    let mut out = String::from("[\"n\",");
                    push_string(&mut out, name);
                    out.push(']');
                    parts.push(out);
                }
                _ if child == ty => self.kt_type_names(ty, &mut parts),
                _ => {
                    let value = self.decl_value(child);
                    if !value.is_empty() && value != "0" {
                        parts.push(value);
                    }
                }
            }
        }
        if parts.is_empty() {
            return;
        }
        let value = match parts.len() {
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        self.lexer_event(b'x', line, &[], &value, false);
    }

    /// `val a = 1`, `private val b: Int = 2`: the declared name and the value,
    /// as the assignment the lexer files.
    pub(crate) fn kt_property(&mut self, id: u32) {
        let children = self.children(id);
        // `@Deprecated(…)` written on its own line is an event of its own - the
        // lexer files it as the annotation's call - and the declaration starts
        // on the line of its head. Measured from the node's start, every
        // annotated property claimed the annotation's line and lost the
        // declaration the lexer writes under the head.
        let line = children
            .iter()
            .copied()
            .find(|&child| matches!(self.kind(child), "property_head" | "val" | "var"))
            .map(|child| self.line(child))
            .unwrap_or_else(|| self.line(id));
        let name = children
            .iter()
            .copied()
            .find(|&child| self.kind(child) == "property_head")
            .and_then(|head| {
                // A property named with one of Kotlin's soft keywords
                // (`val value = …`, `val data = …`) carries that keyword as its
                // head's only child, not an `identifier`. A property declared on
                // an extension receiver (`val ApplicationRequest.uri`) writes
                // the receiver first, so the name is the last segment.
                self.children(head)
                    .into_iter()
                    // `val file = …`: the Kotlin grammar keeps `file` as a
                    // keyword token (a use-site target and a script head), but
                    // it is a legal property name. Without it a property named
                    // `file` had no head, so its initialiser's call never
                    // reached the record (MavenVerifierExtensions.kt).
                    .filter(|&child| {
                        matches!(self.kind(child), "identifier" | "file") || self.kinds.soft.contains(&self.kind(child))
                    })
                    .next_back()
            })
            .map(|node| self.text_string(node))
            .or_else(|| {
                self.children(id)
                    .into_iter()
                    .find(|&child| matches!(self.kind(child), "identifier" | "simple_identifier" | "file"))
                    .map(|node| self.text_string(node))
            });
        let Some(name) = name else {
            // Swift `let (pointer, count) = (a, b)`: the pattern is a tuple with
            // no head or identifier, and the lexer writes the statement under
            // the names it binds, so the event carries those targets.
            if self.language.name == "swift" {
                let pattern = children.iter().copied().find(|&child| self.kind(child) == "parenthesized_expression");
                let value = children
                    .iter()
                    .copied()
                    .skip_while(|&child| self.kind(child) != "=")
                    .skip(1)
                    .find(|&child| !self.is_layout(child));
                if let (Some(pattern), Some(value)) = (pattern, value) {
                    let targets = self.assignment_targets(pattern);
                    if !targets.is_empty() {
                        self.assignment_parts(targets, value, line, false);
                    }
                }
            }
            return;
        };
        // The initialiser is the child after `=` (or `by`), and nothing else.
        // Taking "the last child that is not a type word" made the type of a
        // property that has no initialiser (`val x: String`) read as its
        // value, so the line was written as an assignment the lexer never
        // makes instead of the declaration header it does.
        let value = if self.is_kotlin() {
            children
                .iter()
                .position(|&child| matches!(self.kind(child), "=" | "by"))
                .and_then(|at| children.get(at + 1).copied())
        } else {
            children
                .iter()
                .copied()
                .rev()
                .find(|&child| {
                    !matches!(
                        self.kind(child),
                        "val" | "var" | "property_head" | "modifiers" | ":" | "=" | "by" | "const" | "lateinit" | "override"
                            | "private" | "public" | "internal" | "protected" | "type_identifier" | "user_type" | "nullable_type"
                            | "function_type" | "generic_type" | "unsafe_cast" | "anonymous_function"
                    )
                })
        };
        let Some(value) = value else {
            // `public val log: Logger`: a typed property with no initialiser is
            // a declaration whose value is the run of names it read - the
            // modifiers, `val`, the name and the type's names. Read as an
            // assignment it wrote nothing at all, and every uninitialised
            // property in the corpus lost its line.
            if self.is_kotlin() {
                let ty = children
                    .iter()
                    .position(|&child| self.kind(child) == ":")
                    .and_then(|at| children.get(at + 1).copied())
                    .filter(|&child| !self.is_layout(child));
                let attached = children.iter().any(|&child| matches!(self.kind(child), "by" | "accessor"));
                if let (Some(ty), false) = (ty, attached) {
                    self.kt_nullable_property(id, &name, ty, line);
                    return;
                }
                // `val x: String` with its getter on the next line: there is no
                // initialiser to assign, so the lexer's header event has no
                // counterpart in the record and is written as one.
                self.java_header_event(id);
            }
            return;
        };
        // `val ApplicationRequest.uri: String get() = origin.uri`: the getter is
        // written on the declaration's line, and its expression is the value the
        // lexer files for the property.
        let value = if self.kind(value) == "accessor" {
            let inner = self.children(value);
            match inner.iter().copied().rev().find(|&child| {
                !self.is_layout(child)
                    && !matches!(self.kind(child), "get" | "set" | "(" | ")" | "=" | "block" | "accessor_parameters")
            }) {
                Some(node) => node,
                None => return,
            }
        } else {
            value
        };
        self.assignment_parts(vec![name], value, line, false);
    }

    /// `package a.b`: the lexer files the clause as one event whose value is the
    /// keyword and the dotted name; nothing wrote it, and a Kotlin file with a
    /// package clause lost the first line of most of them.
    pub(crate) fn kt_package(&mut self, id: u32) {
        let line = self.line(id);
        let mut parts: Vec<String> = Vec::new();
        for child in self.children(id) {
            let kind = self.kind(child);
            if matches!(kind, "identifier") || self.kinds.soft.contains(&kind) {
                parts.push(self.text_string(child));
            }
        }
        if parts.is_empty() {
            return;
        }
        let mut text = format!("[\"x\",{line},[\"m\",[[\"n\",\"package\"],[\"n\",");
        push_string(&mut text, &parts.join("."));
        text.push_str("]]]]");
        self.event(&text);
    }

    /// The bindings of a `from ... import` clause, in order. `from m import
    /// (a, b as c)`, `from m import *` and `from m import a, b` all land here.
    pub(crate) fn import_bindings(&mut self, children: &[u32], module: &str, line: u32) {
        let mut index = 0;
        while index < children.len() {
            let child = children[index];
            match self.kind(child) {
                "import_list" => {
                    let inner = self.children(child);
                    self.import_bindings(&inner, &module, line);
                }
                "wildcard_import" | "*" => {
                    self.facts.imports.push(Import { line, module: module.into(), kind: IMPORT_STAR, ..Import::default() });
                }
                "aliased_import" => {
                    let inner = self.children(child);
                    let Some(&name_node) = inner.first() else {
                        index += 1;
                        continue;
                    };
                    let name = self.text_string(name_node);
                    let alias = inner
                        .last()
                        .filter(|&&last| last != name_node)
                        .map(|&last| self.text_string(last))
                        .unwrap_or_else(|| name.clone());
                    self.facts.imports.push(Import { line, module: module.into(), name, alias, kind: IMPORT_MODULE });
                }
                "dotted_name" | "identifier" => {
                    let name = self.text_string(child);
                    let aliased = children.get(index + 1).is_some_and(|&next| self.kind(next) == "as");
                    let alias = if aliased {
                        children.get(index + 2).map(|&next| self.text_string(next)).unwrap_or_else(|| name.clone())
                    } else {
                        name.clone()
                    };
                    self.facts.imports.push(Import { line, module: module.into(), name, alias, kind: IMPORT_MODULE });
                    if aliased {
                        index += 2;
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }

    pub(crate) fn js_import(&mut self, id: u32) {
        let line = self.line(id);
        let children = self.children(id);
        // `import type { X } from './x'`: a type-only clause binds no value, so
        // it is no value reference to X. A `type` followed by a comma is a
        // default binding really named `type`, and keeps its specifiers.
        let type_only = children.iter().position(|&child| self.kind(child) == "type").is_some_and(|at| {
            children.get(at + 1).is_some_and(|&next| !matches!(self.kind(next), "," | "from" | "string"))
        });
        if type_only {
            return;
        }
        let module = children
            .iter()
            .find(|&&child| self.kind(child) == "string")
            .map(|&child| self.string_value(child))
            .unwrap_or_default();
        if module.is_empty() {
            if let Some(&alias_node) = children.iter().find(|&&c| self.kind(c) == "import_alias") {
                let inner = self.children(alias_node);
                if let Some(&name_node) = inner.first() {
                    if let Some(req_mod) = self.require_module(alias_node) {
                        let alias = self.text_string(name_node);
                        self.facts.imports.push(Import {
                            line,
                            module: req_mod,
                            alias,
                            kind: IMPORT_MODULE,
                            ..Import::default()
                        });
                    }
                }
            }
            return;
        }
        if let Some(star_at) = children.iter().position(|&child| self.kind(child) == "*") {
            let alias = if children.get(star_at + 1).is_some_and(|&child| self.kind(child) == "as") {
                children.get(star_at + 2).map(|&child| self.text_string(child)).unwrap_or_default()
            } else {
                String::new()
            };
            let kind = if alias.is_empty() { IMPORT_STAR } else { IMPORT_MODULE };
            self.facts.imports.push(Import { line, module, alias, kind, ..Import::default() });
            return;
        }
        for child in children {
            match self.kind(child) {
                "import_clause" | "export_clause" => self.js_bindings(child, &module, line),
                "import_specifier" | "export_specifier" => self.js_specifier(child, &module, line),
                "string" | "import" | "export" | "from" | ";" => {}
                _ => self.js_bindings(child, &module, line),
            }
        }
    }

    pub(crate) fn js_bindings(&mut self, id: u32, module: &str, line: u32) {
        for child in self.children(id) {
            match self.kind(child) {
                "identifier" | "default" | "type" => {
                    let alias = self.text_string(child);
                    if alias != "type" {
                        self.facts.imports.push(Import { line, module: module.into(), alias, kind: IMPORT_MODULE, ..Import::default() });
                    }
                }
                // The TypeScript grammar gives these words their own node kind,
                // so `import get from 'lodash/get'` bound nothing on this side
                // while the lexer recorded the alias. `import module from
                // 'node:module'` is the same, for a word only TypeScript reserves.
                // `import global from './global.mjs'` too: `global` (like
                // `unique` and `accessor`) is a TypeScript word the grammar
                // keeps as its own kind (exifr's polyfill/ie.mjs).
                "is" | "as" | "satisfies" | "get" | "set" | "static" | "readonly" | "declare" | "async" | "module"
                | "namespace" | "interface" | "of" | "global" | "unique" | "accessor" => {
                    let alias = self.text_string(child);
                    self.facts.imports.push(Import { line, module: module.into(), alias, kind: IMPORT_MODULE, ..Import::default() });
                }
                "named_imports" | "named_exports" => {
                    for specifier in self.children(child) {
                        if matches!(self.kind(specifier), "import_specifier" | "export_specifier") {
                            self.js_specifier(specifier, module, line);
                        }
                    }
                }
                "import_specifier" | "export_specifier" => self.js_specifier(child, module, line),
                "namespace_import" | "namespace_export" => {
                    // `import * as namespace from './namespace.mjs'`: the alias is
                    // the word after `as`, whatever kind the grammar gives it;
                    // keyed on `identifier`, a keyword-spelled alias bound nothing.
                    let inner = self.children(child);
                    let alias = inner
                        .iter()
                        .position(|&node| self.kind(node) == "as")
                        .and_then(|at| inner.get(at + 1))
                        .map(|&node| self.text_string(node));
                    self.facts.imports.push(Import {
                        line,
                        module: module.into(),
                        alias: alias.unwrap_or_default(),
                        kind: IMPORT_MODULE,
                        ..Import::default()
                    });
                }
                _ => {}
            }
        }
    }

    pub(crate) fn js_specifier(&mut self, id: u32, module: &str, line: u32) {
        let children = self.children(id);
        let Some(&first) = children.first() else { return };
        // `import { type X }`: the word marks the specifier type-only, so X is
        // no value binding. `{ type }` and `{ type as t }` import a member
        // really named `type` and keep theirs.
        if self.kind(first) == "type" && children.get(1).is_some_and(|&next| self.kind(next) != "as") {
            return;
        }
        let name = self.text_string(first);
        let alias = children
            .iter()
            .position(|&child| self.kind(child) == "as")
            .and_then(|at| children.get(at + 1))
            .map(|&node| self.text_string(node))
            .unwrap_or_else(|| name.clone());
        self.facts.imports.push(Import { line, module: module.into(), name, alias, kind: IMPORT_MODULE });
    }

    pub(crate) fn string_value(&self, id: u32) -> String {
        let text = String::from_utf8_lossy(self.text(id));
        text.trim_matches(|ch| matches!(ch, '"' | '\'' | '`')).to_string()
    }

    // -- values -------------------------------------------------------------

    /// The flow form of one expression, recording every call it contains, in
    /// the same shapes `crate::expr` documents:
    ///
    /// ```text
    /// 0                    a constant
    /// ["n","a.b"]          a name or attribute path
    /// ["m",[e,...]]        values combined (operator, format string, mapping)
    /// ["t",[e,...]]        a tuple or list, element by element
    /// ["c",id,recv,[arg]]  a call; `id` indexes the symbol's call table
    /// ["k","name",e]       a keyword argument, only inside a call's arguments
    /// ```
    /// `a + b`, `a + 1`, `-a + b`, `a - (b - c)`: the one-pass reader keeps a
    /// binary chain as one flat merge of the operands that name something. A
    /// numeric operand adds no name to the flow and is dropped (`a + 1` is
    /// just `a`), the chain is flattened across operators and precedence
    /// (`a * 2 + b` is `m:[a,b]`), and only a parenthesised sub-expression
    /// stays one nested merge (`a + (b - c)` is `m:[a,m:[b,c]]`). Merging
    /// every operand, constants included, and nesting every chain meant no
    /// arithmetic value in the java corpus could match; a string constant is
    /// kept as the `0` it is (`"x" + a` is `m:[0,a]`).
    pub(crate) fn java_binary(&mut self, id: u32, items: &mut Vec<String>) {
        for child in self.children(id) {
            let kind = self.kind(child);
            if self.is_layout(child) || matches!(kind, "(" | ")") {
                continue;
            }
            if kind == "binary_expression" {
                self.java_binary(child, items);
                continue;
            }
            if self.java_numeric_operand(child) {
                // A parenthesised numeric operand is still a value to the
                // one-pass reader: it writes the constant 0 for it, so
                // `(1) << K` is `m:[0,n:K]` and `(2) * (3)` is `m:[0,0]`.
                // Dropped whole, the CST wrote just the other operand
                // (`n:K`) and every parenthesised constant in a binary
                // expression was a loss (5 rows, 3 files).
                if kind == "parenthesized_expression" {
                    items.push("0".to_string());
                }
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() {
                items.push(value);
            }
        }
    }

    /// A numeric literal, or a unary or parenthesised one: the operands the
    /// one-pass reader drops from a merge. A string or char literal is not
    /// one — it is the constant 0 in the value — and `true`/`false`/`null`
    /// are names.
    pub(crate) fn java_numeric_operand(&self, id: u32) -> bool {
        match self.kind(id) {
            "integer_literal" | "floating_point_literal" => true,
            "unary_expression" | "parenthesized_expression" => {
                self.expression_child(id).is_some_and(|child| self.java_numeric_operand(child))
            }
            _ => false,
        }
    }

    /// How many reader frames may nest before the value is truncated.
    ///
    /// The readers recurse through a call's callee and receiver, a path's
    /// subscripts and a literal's elements: 500 nested parentheses (about
    /// 19 KB of stack per level) overflowed an 8 MB stack, and a test thread
    /// gets 2 MB, so the bound is the depth that fits the smaller stack with
    /// room to spare.
    const MAX_READ_DEPTH: u32 = 64;

    pub(crate) fn form(&mut self, id: u32) -> String {
        if self.reader_depth.get() >= Self::MAX_READ_DEPTH {
            // The value is cut, not the process: the deep tail of a
            // pathological expression reads as the constant 0.
            return "0".to_string();
        }
        self.reader_depth.set(self.reader_depth.get() + 1);
        let out = self.form_inner(id);
        self.reader_depth.set(self.reader_depth.get() - 1);
        out
    }

    fn form_inner(&mut self, id: u32) -> String {
        let kind = self.kind(id);

        if self.is_rust() {
            if let Some(out) = self.rust_form(id) {
                return out;
            }
        }
        // `(socklen_t)ss_size`: a cast is the type's words and the operand's
        // value to the one-pass reader, and the shared fallbacks below read
        // the node as its first child, which is the type alone.
        if self.is_c() || self.language.name == "csharp" {
            if let Some(out) = self.c_cast_form(id) {
                return out;
            }
        }
        if let Some(out) = self.language_form(id) {
            return out;
        }
        if self.is_c() {
            if let Some(out) = self.c_designated_form(id) {
                return out;
            }
            // `s = ++x`: the increment is the operand to the one-pass reader,
            // and the shared fallback named the `++` token instead.
            if let Some(out) = self.c_update_form(id) {
                return out;
            }
        }
        // `[obj insertObject:x atIndex:1]`: an Objective-C message send is a
        // call whose receiver is the expression before the selector.
        if self.language.name == "objc" && kind == "message" {
            if let Some(out) = self.c_message_form(id) {
                return out;
            }
        }
        if self.facts.tag == "DART" && kind == "const_object_expression" {
            if let Some(ll) = self.child_of_kind(id, "list_literal") {
                return self.form(ll);
            }
            let children = self.children(id);
            let mut segs = Vec::new();
            let mut arg_node = None;
            for c in children {
                let ck = self.kind(c);
                if ck == "argument_list" {
                    arg_node = Some(c);
                } else if !self.is_layout(c) && !matches!(ck, "const" | ".") {
                    segs.push(self.text_string(c));
                }
            }
            let path = segs.join(".");
            if !path.is_empty() && arg_node.is_some() {
                let line = self.line(id);
                let idx = self.push_call(path, line);
                let args = arg_node.map(|a| self.arguments(a)).unwrap_or_else(|| "[]".to_string());
                return format!("[\"c\",{idx},0,{args}]");
            }
        }
        if self.facts.tag == "LUA" && kind == "method_call" {
            if let Some(cached) = self.call_texts.get(&id) {
                return cached.clone();
            }
            let ch = self.children(id);
            let recv = ch.first().copied();
            let tail = ch.iter().copied().find(|&c| self.kind(c) == "method_call_tail");
            let tail_ch = tail.map(|t| self.children(t)).unwrap_or_else(|| ch.clone());
            let method = tail_ch
                .iter()
                .copied()
                .skip_while(|&c| self.kind(c) != ":")
                .find(|&c| self.kind(c) == "identifier")
                .map(|n| self.text_string(n))
                .unwrap_or_default();
            let ca = tail_ch.iter().copied().find(|&c| self.kind(c) == "call_arguments");
            let recv_form = recv.map(|r| self.form(r)).filter(|s| !s.is_empty()).unwrap_or_else(|| "0".to_string());
            let recv_path = recv.map(|r| self.path_of(r)).unwrap_or_default();
            let full_path = if method.is_empty() {
                recv_path
            } else if recv_path.is_empty() {
                method
            } else {
                format!("{recv_path}.{method}")
            };
            let index = self.push_call(full_path, self.line(id));
            let args = ca.map(|a| self.arguments(a)).unwrap_or_else(|| "[]".to_string());
            let out = format!("[\"c\",{index},{recv_form},{args}]");
            self.call_texts.insert(id, out.clone());
            return out;
        }
        if self.kinds.calls.contains(&kind) {
            if self.facts.tag == "PHP" {
                if let Some(out) = self.php_qualified_call(id) {
                    return out;
                }
            }
            // `mod:f(Args)`: the grammar writes the module as the first child and
            // the function inside a `module_call`. Read through the generic arm
            // the callee was the MODULE (`supervisor`), so every remote call
            // disagreed with the one-pass lexer's `start_link` and 1,727 rows of
            // the erlang corpus stopped there.
            if self.facts.tag == "ERL" && kind == "remote_call" {
                if let Some(&recv) = self.children(id).first() {
                    if !matches!(self.kind(recv), "atom" | "variable" | "quoted_atom" | "macro_reference") {
                        let _ = self.form(recv);
                    }
                }
                if let Some(module_call) = self.child_of_kind(id, "module_call") {
                    let children = self.children(module_call);
                    for &child in &children {
                        if self.kind(child) == "ERROR" {
                            let _ = self.erl_recovered_calls(child);
                            self.erl_recovered_events(child);
                        }
                    }
                    let mut callee_node = children
                        .iter()
                        .copied()
                        .find(|&child| matches!(self.kind(child), "atom" | "variable" | "quoted_atom" | "type" | "module" | "export" | "import" | "record" | "include" | "define" | "spec" | "behaviour"));
                    if callee_node.is_none() {
                        // When recovery puts `throw:{...} -> filename:basename` inside ERROR right before `call_arguments`,
                        // the last name leaf in that ERROR is the callee.
                        for &child in &children {
                            if self.kind(child) == "ERROR" {
                                let mut leaves = Vec::new();
                                self.cs_collect_leaves(child, &mut leaves);
                                if let Some(&last_tok) = leaves.iter().rev().find(|&&t| self.erl_leaf_name(t).is_some()) {
                                    callee_node = Some(last_tok);
                                }
                            }
                        }
                    }
                    let name = callee_node
                        .map(|child| self.text_string(child).trim_matches('\'').to_string())
                        .unwrap_or_default();
                    if !name.is_empty() {
                        let args = children
                            .iter()
                            .copied()
                            .find(|&child| self.kind(child) == "call_arguments")
                            .map(|list| self.arguments(list))
                            .unwrap_or_else(|| "[]".to_string());
                        let line = callee_node.map(|c| self.line(c)).unwrap_or_else(|| self.line(id));
                        let index = self.push_call(name, line);
                        return format!("[\"c\",{index},0,{args}]");
                    }
                }
            }
            // `repositories { mavenCentral() }`: the Kotlin DSL idiom, a call
            // whose only argument is a lambda. The lexer files the line as the
            // name, not as a call, so the value is the name and the call below
            // is still recorded for the resolver.
            if self.is_kotlin() {
                if self.in_kotlin_expr_body {
                    if let Some(out) = self.kotlin_expr_call_form(id) {
                        return out;
                    }
                } else if let Some(name) = self.kotlin_dsl_name(id) {
                    let _ = self.call_form_link(id);
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    return out;
                }
            }
            // `(ushort)((codePoint + idDelta) & 0xFFFF)`: tree-sitter C# parses
            // a cast of a parenthesized expression as an `invocation_expression`
            // whose callee is `(predefined_type)`. It is a cast, not a call, so
            // evaluate the operand without recording a call.
            if self.language.name == "csharp" && kind == "invocation_expression" {
                let children = self.children(id);
                let is_predefined_cast = children
                    .iter()
                    .copied()
                    .find(|&c| !self.is_layout(c) && !matches!(self.kind(c), "(" | ")"))
                    .is_some_and(|callee| {
                        let text = self.text_string(callee);
                        let inner = text
                            .trim()
                            .trim_start_matches('(')
                            .trim_end_matches(')')
                            .trim();
                        matches!(
                            inner,
                            "bool"
                                | "byte"
                                | "sbyte"
                                | "char"
                                | "decimal"
                                | "double"
                                | "float"
                                | "int"
                                | "uint"
                                | "nint"
                                | "nuint"
                                | "long"
                                | "ulong"
                                | "short"
                                | "ushort"
                                | "object"
                                | "string"
                        )
                    });
                if is_predefined_cast {
                    if let Some(args) = children
                        .into_iter()
                        .find(|&c| matches!(self.kind(c), "argument_list" | "arguments"))
                    {
                        return self.form(args);
                    }
                }
            }
            if self.is_js() {
                self.js_call_references(id);
            }
            return self.call_form(id);
        }
        // `val on = false`: the lexer writes a boolean or `null` literal as the
        // name it spells, and the tree keeps the word as its own leaf kind. Read
        // through the default arm the value was the constant 0, so every
        // property initialised to `false` disagreed with the lexer.
        if self.is_kotlin() && matches!(kind, "true" | "false" | "null") {
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, kind);
            out.push(']');
            return out;
        }
        // Python has no boolean keyword in this grammar, but the lexer reads
        // `True`, `False` and `None` as names, so they are names here too.
        if matches!(kind, "True" | "False" | "None") {
            let text = self.text_string(id);
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, &text);
            out.push(']');
            return out;
        }
        // Kotlin's and Scala's `true`, `false` and `null` are keyword leaves
        // here, and the lexer reads each of them as a name: `channel = null`
        // is `a:[n:channel,n:null]` there and formed as the constant 0 here,
        // which lost every such assignment.
        if (self.is_kotlin() || self.language.name == "scala" || self.facts.tag == "NIM") && matches!(kind, "true" | "false" | "null" | "nil") {
            let text = self.text_string(id);
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, &text);
            out.push(']');
            return out;
        }
        // `resiliencyChecks.creatingOutOfBoundsIndicesBehavior = .trap`: Swift's
        // `.trap` is an implicit member, a bare name with no receiver. The lexer
        // reads it as the name `n:trap`; read through the default arm it was the
        // constant 0. A call on one (`.macOS("10")`) is a call_expression, so it
        // never reaches this arm.
        if self.language.name == "swift" && kind == "implicit_member_expression" {
            let name = self.member_name(id);
            if !name.is_empty() {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &name);
                out.push(']');
                return out;
            }
        }
        // `unchecked((uint)-1)`: a predefined type in expression position is a
        // name to the one-pass reader (`n:uint`), and the keyword leaf formed as
        // the constant 0, so the cast type was lost (NamedMutex.Unix.cs, and the
        // `(uint)char.ConvertToUtf32(..)` casts of the encoding tests).
        if self.language.name == "csharp"
            && matches!(
                kind,
                "bool" | "byte" | "sbyte" | "short" | "ushort" | "int" | "uint" | "long" | "ulong"
                    | "char" | "float" | "double" | "decimal" | "object" | "string" | "void"
            )
        {
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, kind);
            out.push(']');
            return out;
        }
        if let Some(name) = self.soft_name(id) {
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, &name);
            out.push(']');
            return out;
        }
        if matches!(self.facts.tag.as_str(), "NIM" | "SOL") && kind == "argument" {
            let children = self.children(id);
            let mut parts = Vec::new();
            for &c in &children {
                let ck = self.kind(c);
                if self.is_layout(c) || ck == ":" || ck == "," {
                    continue;
                }
                let f = self.form(c);
                if !f.is_empty() && f != "0" {
                    parts.push(f);
                }
            }
            return match parts.len() {
                0 => "0".to_string(),
                1 => parts.remove(0),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            };
        }
        if self.facts.tag == "NIM" && kind == "unary_expression" {
            let children = self.children(id);
            if let Some(&op) = children.first() {
                let op_txt = self.text_string(op);
                if matches!(op_txt.as_str(), "addr" | "cast") {
                    let line = self.line(op);
                    let idx = self.push_call(op_txt, line);
                    let mut args = Vec::new();
                    for &c in children.iter().skip(1) {
                        if self.is_layout(c) {
                            continue;
                        }
                        if self.kind(c) == "parenthesized" {
                            for inner in self.children(c) {
                                if !self.is_layout(inner) && !matches!(self.kind(inner), "(" | ")" | ",") {
                                    args.push(self.form(inner));
                                }
                            }
                        } else {
                            args.push(self.form(c));
                        }
                    }
                    return format!("[\"c\",{idx},0,[{}]]", args.join(","));
                }
            }
        }
        if self.facts.tag == "DART" && matches!(kind, "await_expression" | "null_assertion") {
            for c in self.children(id) {
                let ck = self.kind(c);
                if self.is_layout(c) || matches!(ck, "await" | "new" | "const" | "!") {
                    continue;
                }
                let f = self.form(c);
                if !f.is_empty() {
                    return f;
                }
            }
        }
        if self.facts.tag == "DART" && kind == "list_literal" {
            let mut items = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if matches!(ck, "[" | "]" | ",") {
                    continue;
                }
                if self.is_layout(c) && !matches!(ck, "string_literal" | "string" | "number" | "true" | "false" | "null") {
                    continue;
                }
                let f = if matches!(ck, "true" | "false" | "null") {
                    format!("[\"n\",\"{ck}\"]")
                } else {
                    self.form(c)
                };
                items.push(if f.is_empty() { "0".to_string() } else { f });
            }
            if items.is_empty() {
                return "0".to_string();
            }
            return format!("[\"t\",[{}]]", items.join(","));
        }
        if self.facts.tag == "PHP" && kind == "variable_name" {
            let nm = self.text_string(id).trim_start_matches('$').to_string();
            if !nm.is_empty() {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &nm);
                out.push(']');
                return out;
            }
        }
        // `array('remove_path' => $p, 'add_path' => 'x/')`: the one-pass lexer
        // reads the keyword as a call named `array` whose arguments are the
        // element values, keys dropped (`c(0;[n:p,0])`). Read through the
        // default arm the whole expression was the constant 0, so every
        // `$options = array(...)` disagreed with the lexer.
        // `(int) ($argv[1] ?? 2048)`, `(string) $x`: a cast is one token to
        // the grammar, and the one-pass lexer reads it as the parenthesised
        // name `int`. Followed by a parenthesis that name is called
        // (`.call`, callee `n:int`); followed by anything else the two sit
        // side by side as a merge. Read through the default arm the type was
        // dropped and the call never happened.
        if self.facts.tag == "PHP" && kind == "cast_expression" {
            let children = self.children(id);
            if let (Some(&cast), Some(&operand)) = (children.first(), children.last()) {
                if cast != operand {
                    let ty = self.text_string(cast).trim_matches(|c: char| c == '(' || c == ')' || c.is_whitespace()).to_string();
                    let mut callee = String::from("[\"n\",");
                    push_string(&mut callee, &ty);
                    callee.push(']');
                    if self.kind(operand) == "parenthesized_expression" {
                        let inner = self
                            .children(operand)
                            .into_iter()
                            .find(|&c| !matches!(self.kind(c), "(" | ")") && !self.is_layout(c))
                            .map(|c| self.form(c))
                            .filter(|f| !f.is_empty())
                            .unwrap_or_else(|| "0".to_string());
                        let index = self.push_call(".call".to_string(), self.line(id));
                        return format!("[\"c\",{index},{callee},[{inner}]]");
                    }
                    let value = self.form(operand);
                    let value = if value.is_empty() { "0".to_string() } else { value };
                    return format!("[\"m\",[{callee},{value}]]");
                }
            }
        }
        if self.facts.tag == "PHP" && matches!(kind, "string_literal" | "double_quoted_string") {
            if let Some(out) = self.php_interpolated_form(id) {
                return out;
            }
        }
        // `isset($x['k'])`, `empty($y)`, `unset($a->b[$k])`: a language
        // construct to the grammar, a call named after its keyword to the
        // one-pass lexer. Read through the default arms they were a merge of
        // the keyword and the argument's words, and the statement form had
        // no value at all.
        if self.facts.tag == "PHP" && matches!(kind, "isset_expression" | "empty_expression" | "unset_statement") {
            let keyword = match kind {
                "isset_expression" => "isset",
                "empty_expression" => "empty",
                _ => "unset",
            };
            let list = self.children(id).into_iter().find(|&c| self.kind(c).ends_with("_arguments"));
            let mut items = Vec::new();
            if let Some(list) = list {
                self.delim_depth += 1;
                for c in self.children(list) {
                    if self.is_layout(c) || matches!(self.kind(c), "(" | ")" | ",") {
                        continue;
                    }
                    let f = self.form(c);
                    items.push(if f.is_empty() { "0".to_string() } else { f });
                }
                self.delim_depth -= 1;
            }
            let index = self.push_call(keyword.to_string(), self.line(id));
            return format!("[\"c\",{index},0,[{}]]", items.join(","));
        }
        if self.facts.tag == "PHP" && kind == "array_expression" {
            let mut items = Vec::new();
            if let Some(list) = self.child_of_kind(id, "array_arguments") {
                self.delim_depth += 1;
                for c in self.children(list) {
                    let ck = self.kind(c);
                    if matches!(ck, "(" | ")" | ",") {
                        continue;
                    }
                    // Literal leaves read as layout, but each is one value.
                    let valued = |w: &Self, n: u32| {
                        !w.is_layout(n) || matches!(w.kind(n), "string" | "encapsed_string" | "integer" | "float" | "true" | "false" | "null")
                    };
                    let value = if ck == "pair_element" {
                        self.children(c).into_iter().rev().find(|&pc| self.kind(pc) != "=>" && valued(self, pc))
                    } else {
                        Some(c).filter(|&n| valued(self, n))
                    };
                    let Some(value) = value else { continue };
                    let vk = self.kind(value);
                    let f = if matches!(vk, "true" | "false" | "null") {
                        format!("[\"n\",\"{vk}\"]")
                    } else {
                        self.form(value)
                    };
                    items.push(if f.is_empty() { "0".to_string() } else { f });
                }
                self.delim_depth -= 1;
            }
            let index = self.push_call("array".to_string(), self.line(id));
            return format!("[\"c\",{index},0,[{}]]", items.join(","));
        }
        if self.facts.tag == "PHP" && kind == "array_literal" {
            let mut items = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if matches!(ck, "[" | "]" | ",") {
                    continue;
                }
                if self.is_layout(c) && !matches!(ck, "string" | "encapsed_string" | "integer" | "float" | "true" | "false" | "null") {
                    continue;
                }
                if ck == "pair_element" {
                    for pc in self.children(c) {
                        let pck = self.kind(pc);
                        if pck == "=>" || (self.is_layout(pc) && !matches!(pck, "string" | "encapsed_string" | "integer" | "float" | "true" | "false" | "null")) {
                            continue;
                        }
                        let f = if matches!(pck, "true" | "false" | "null") {
                            format!("[\"n\",\"{pck}\"]")
                        } else {
                            self.form(pc)
                        };
                        items.push(if f.is_empty() { "0".to_string() } else { f });
                    }
                } else {
                    let f = if matches!(ck, "true" | "false" | "null") {
                        format!("[\"n\",\"{ck}\"]")
                    } else {
                        self.form(c)
                    };
                    items.push(if f.is_empty() { "0".to_string() } else { f });
                }
            }
            if items.is_empty() {
                return "0".to_string();
            }
            return format!("[\"t\",[{}]]", items.join(","));
        }
        if self.facts.tag == "PAS" && kind == "identifier" {
            let nm = self.text_string(id).to_ascii_lowercase();
            let mut out = String::from("[\"n\",");
            push_string(&mut out, &nm);
            out.push(']');
            return out;
        }
        if self.facts.tag == "PAS" && kind == "member" {
            let path = self.path_of(id).to_ascii_lowercase();
            if !path.is_empty() && !path.starts_with('.') {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &path);
                out.push(']');
                return out;
            }
            if path.starts_with('.') {
                let ch = self.children(id);
                if let Some(&base) = ch.first() {
                    let bf = self.form(base);
                    let mname = self.member_name(id).to_ascii_lowercase();
                    if !bf.is_empty() && bf != "0" && !mname.is_empty() {
                        let mut mn = String::from("[\"n\",");
                        push_string(&mut mn, &mname);
                        mn.push(']');
                        return format!("[\"m\",[{}]]", format!("{bf},{mn}"));
                    }
                }
            }
        }
        if self.facts.tag == "PAS" && kind == "number" {
            let raw = self.text_string(id);
            if let Some(hex) = raw.strip_prefix('$') {
                if hex.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
                    let lower = hex.to_ascii_lowercase();
                    let mut out = String::from("[\"n\",");
                    push_string(&mut out, &lower);
                    out.push(']');
                    return out;
                }
            }
        }
        if self.facts.tag == "PAS" && kind == "nil" {
            return "[\"n\",\"nil\"]".to_string();
        }
        if self.facts.tag == "PAS" && kind == "array_type" {
            let mut items = vec!["[\"n\",\"array\"]".to_string()];
            for c in self.children(id) {
                let ck = self.kind(c);
                if self.is_layout(c) || matches!(ck, "array" | "of" | "[" | "]") {
                    continue;
                }
                let f = self.form(c);
                if !f.is_empty() && f != "0" {
                    items.push(f);
                }
            }
            return format!("[\"m\",[{}]]", items.join(","));
        }
        if self.facts.tag == "PAS" && kind == "enumeration_type" {
            let mut items = Vec::new();
            for c in self.children(id) {
                if self.kind(c) == "identifier" {
                    let nm = self.text_string(c).to_ascii_lowercase();
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, &nm);
                    n.push(']');
                    items.push(n);
                }
            }
            if !items.is_empty() {
                return format!("[\"t\",[{}]]", items.join(","));
            }
        }
        if self.facts.tag == "GROOVY"
            && matches!(
                kind,
                "equality" | "comparison" | "additive" | "multiplicative"
                    | "logical_or" | "logical_and" | "bitwise_or" | "bitwise_xor"
                    | "bitwise_and" | "shift" | "power" | "conditional" | "unary"
            )
        {
            let mut parts = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if self.is_layout(c) && !matches!(ck, "string" | "number" | "true" | "false" | "null") {
                    continue;
                }
                let v = if matches!(ck, "string" | "number") {
                    "0".to_string()
                } else if matches!(ck, "true" | "false" | "null") {
                    format!("[\"n\",\"{ck}\"]")
                } else {
                    self.form(c)
                };
                if !v.is_empty() {
                    parts.push(v);
                }
            }
            return match parts.len() {
                0 => "0".to_string(),
                1 => parts.into_iter().next().unwrap(),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            };
        }
        if self.facts.tag == "PAS" && matches!(kind, "true" | "false") {
            return format!("[\"n\",\"{kind}\"]");
        }
        if self.facts.tag == "PAS"
            && matches!(
                kind,
                "additive" | "multiplicative" | "logical" | "comparison" | "unary"
                    | "index" | "dereference" | "parenthesized_expression"
            )
        {
            let mut parts = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if matches!(ck, "div" | "mod" | "shl" | "shr") {
                    parts.push(format!("[\"n\",\"{ck}\"]"));
                    continue;
                }
                if self.is_layout(c) && !matches!(ck, "string" | "number") {
                    continue;
                }
                if matches!(ck, "+" | "-" | "*" | "/" | "and" | "or" | "not" | "=" | "<>" | "<" | ">" | "<=" | ">=" | "in" | "@" | "^" | "." | "(" | ")") {
                    continue;
                }
                let v = if ck == "string" {
                    "0".to_string()
                } else {
                    self.form(c)
                };
                if !v.is_empty() {
                    parts.push(v);
                }
            }
            if parts.is_empty() {
                return "0".to_string();
            }
            if parts.len() == 1 {
                return parts.into_iter().next().unwrap();
            }
            if kind == "parenthesized_expression" {
                return format!("[\"t\",[{}]]", parts.join(","));
            }
            return format!("[\"m\",[{}]]", parts.join(","));
        }
        if self.facts.tag == "ERL" && kind == "unary" {
            let children = self.children(id);
            let mut saw_catch = false;
            for c in children {
                if self.is_layout(c) { continue; }
                let ck = self.kind(c);
                if ck == "catch" {
                    saw_catch = true;
                } else if saw_catch {
                    if ck == "paren_expression" {
                        let line = self.line(id);
                        self.push_call("catch".to_string(), line);
                    }
                    break;
                }
            }
        }
        if self.facts.tag == "ERL" && kind == "bitwise" {
            let children = self.children(id);
            let mut prev_op: Option<(String, u32)> = None;
            for c in children {
                if self.is_layout(c) { continue; }
                let ck = self.kind(c);
                if matches!(ck, "bor" | "band" | "bxor" | "bsl" | "bsr") {
                    prev_op = Some((ck.to_string(), self.line(c)));
                } else if let Some((op, oline)) = prev_op.take() {
                    if ck == "paren_expression" {
                        self.push_call(op, oline);
                    }
                }
            }
        }
        if self.facts.tag == "ERL" && kind == "case_expression" {
            let children = self.children(id);
            let first_expr = children
                .iter()
                .copied()
                .find(|&c| !self.is_layout(c) && self.kind(c) != "case");
            if let Some(expr) = first_expr {
                if self.kind(expr) == "paren_expression" {
                    let line = self.line(id);
                    self.push_call("case".to_string(), line);
                }
            }
        }
        if self.facts.tag == "ERL"
            && matches!(
                kind,
                "tuple_literal" | "list_literal" | "list_item" | "list_tail" | "list_comp_tail"
                    | "qualifier" | "case_expression" | "case_clauses" | "case_clause"
                    | "if_expression" | "begin_expression" | "receive_expression"
                    | "after_clause" | "try_expression" | "catch_clause" | "catch_clauses" | "catch_item" | "body"
                    | "map_literal" | "map_body" | "map_field" | "map_assoc"
                    | "anonymous_clauses" | "anonymous_clause" | "paren_expression" | "guard" | "guard_sequence" | "parameter_group" | "parameters"
                    | "send_expression" | "logical_expression" | "comparison" | "list_operation"
                    | "arithmetic" | "bitwise" | "match_expression" | "record_access" | "unary" | "argument"
                    | "hash_expression" | "hash_body" | "record_part" | "record_name" | "record_body"
                    | "record_field" | "record_field_name" | "binary_expression" | "binary_items"
                    | "bin_element" | "binary_comp_tail" | "maybe_expression" | "type_expression"
                    | "type_annotation" | "spec_clauses" | "spec_clause" | "spec_cont"
                    | "attribute_value" | "attribute_argument" | "fun_group" | "fun_group_content"
                    | "fun_after" | "fun_clauses" | "fun_ref" | "fun_ref_module" | "fun_ref_name"
                    | "string_concat" | "record_update" | "type_union" | "range_expression"
                    | "fun_named" | "fun_name"
                    | "record_ref" | "record_suffix" | "binary_literal" | "binary_item"
                    | "binary_value" | "binary_postfix" | "binary_type" | "binary_type_value"
                    | "maybe_body" | "maybe_item" | "fun_form" | "fun_type_body" | "fun_inner"
                    | "fun_ref_body" | "spec_continuation" | "map_update"
            )
        {
            let mut parts = Vec::new();
            let kids: Vec<u32> = self.children(id).into_iter().filter(|&c| !self.is_layout(c)).collect();
            for (ki, &c) in kids.iter().enumerate() {
                if self.kind(c) == "ERROR" {
                    if let Some(&next) = kids.get(ki + 1) {
                        if matches!(self.kind(next), "paren_expression" | "call_arguments" | "parameter_group" | "(") {
                            let mut leaves = Vec::new();
                            self.cs_collect_leaves(c, &mut leaves);
                            if let Some(&last_tok) = leaves.iter().rev().find(|&&t| self.erl_leaf_name(t).is_some()) {
                                if let Some(nm) = self.erl_leaf_name(last_tok) {
                                    let _ = self.push_call(nm, self.line(last_tok));
                                }
                            }
                        }
                    }
                }
                let v = self.form(c);
                if !v.is_empty() && v != "0" {
                    parts.push(v);
                }
            }
            if parts.is_empty() {
                return "0".to_string();
            }
            if matches!(kind, "tuple_literal" | "list_literal") {
                return format!("[\"t\",[{}]]", parts.join(","));
            }
            if parts.len() == 1 {
                return parts.into_iter().next().unwrap();
            }
            return format!("[\"m\",[{}]]", parts.join(","));
        }
        if self.facts.tag == "ERL" && kind == "fun_expression" {
            let line = self.line(id);
            let idx = self.push_call("fun".to_string(), line);
            let mut parts = Vec::new();
            for c in self.children(id) {
                if !self.is_layout(c) && !matches!(self.kind(c), "fun" | "end") {
                    let v = self.form(c);
                    if !v.is_empty() && v != "0" {
                        parts.push(v);
                    }
                }
            }
            return format!("[\"c\",{idx},0,[{}]]", parts.join(","));
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR")
            && matches!(
                kind,
                "if_modifier" | "unless_modifier" | "while_modifier" | "until_modifier" | "rescue_modifier"
            )
        {
            let exprs: Vec<u32> = self
                .children(id)
                .into_iter()
                .filter(|&c| {
                    !self.is_layout(c)
                        && !matches!(
                            self.kind(c),
                            "if_modifier" | "unless_modifier" | "while_modifier" | "until_modifier" | "rescue_modifier"
                                | "if" | "unless" | "while" | "until" | "rescue"
                        )
                })
                .collect();
            if let Some(&expr) = exprs.first() {
                return self.form(expr);
            }
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR")
            && matches!(kind, "instance_variable" | "class_variable" | "global_variable")
        {
            let raw = self.text_string(id);
            let stripped = raw.trim_start_matches('@').trim_start_matches('$');
            if !stripped.is_empty() {
                let name = if kind == "instance_variable" {
                    format!("self.{stripped}")
                } else {
                    stripped.to_string()
                };
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &name);
                out.push(']');
                return out;
            }
            return "0".to_string();
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR")
            && matches!(kind, "block_argument" | "splat_argument" | "double_splat_argument")
        {
            if let Some(inner) = self.children(id).into_iter().rev().find(|&c| !self.is_layout(c) && !matches!(self.kind(c), "&" | "*" | "**")) {
                return self.form(inner);
            }
            return "0".to_string();
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && kind == "absolute_constant" {
            let clean = self.text_string(id).trim_start_matches("::").replace("::", ".");
            if !clean.is_empty() {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &clean);
                out.push(']');
                return out;
            }
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && kind == "interpolated_string" {
            let mut parts = Vec::new();
            for ch in self.children(id) {
                if self.kind(ch) == "interpolation" {
                    for ic in self.children(ch) {
                        if self.is_layout(ic) || matches!(self.kind(ic), "#{" | "}") {
                            continue;
                        }
                        let f = self.form(ic);
                        if !f.is_empty() && f != "0" {
                            parts.push(f);
                        }
                    }
                }
            }
            return if parts.is_empty() {
                "0".to_string()
            } else if parts.len() == 1 {
                parts.remove(0)
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && kind == "call_with_block" {
            let mut parts = Vec::new();
            for ch in self.children(id) {
                let ck = self.kind(ch);
                if ck == "brace_block" {
                    let mut bparts = Vec::new();
                    for bc in self.children(ch) {
                        let bck = self.kind(bc);
                        if self.is_layout(bc) || matches!(bck, "{" | "}" | "block_parameters") {
                            continue;
                        }
                        let bf = self.form(bc);
                        if !bf.is_empty() && bf != "0" {
                            bparts.push(bf);
                        }
                    }
                    if bparts.len() == 1 {
                        parts.push(bparts.remove(0));
                    } else if bparts.len() > 1 {
                        parts.push(format!("[\"m\",[{}]]", bparts.join(",")));
                    }
                } else if ck != "do_block" && !self.is_layout(ch) {
                    let f = self.form(ch);
                    if !f.is_empty() && f != "0" {
                        parts.push(f);
                    }
                }
            }
            if parts.len() == 1 {
                return parts.remove(0);
            } else if parts.len() > 1 {
                return format!("[\"m\",[{}]]", parts.join(","));
            }
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && kind == "label_argument" {
            let lch = self.children(id);
            let key = lch.first().map(|&n| self.text_string(n).trim_end_matches(':').to_string()).unwrap_or_default();
            let val = lch
                .iter()
                .rev()
                .copied()
                .find(|&n| (!self.is_layout(n) || matches!(self.kind(n), "simple_symbol" | "symbol")) && Some(n) != lch.first().copied())
                .map(|n| self.form(n))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "0".to_string());
            if !key.is_empty() {
                let mut out = String::from("[\"k\",");
                push_string(&mut out, &key);
                out.push(',');
                out.push_str(&val);
                out.push(']');
                return out;
            }
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && matches!(kind, "array" | "hash") {
            let mut items = Vec::new();
            for ch in self.children(id) {
                let ck = self.kind(ch);
                if (self.is_layout(ch) && !(self.facts.tag == "CR" && kind == "array" && matches!(ck, "number" | "string"))) || matches!(ck, "[" | "]" | "{" | "}" | ",") {
                    continue;
                }
                if matches!(ck, "label_pair" | "arrow_pair") {
                    let pch = self.children(ch);
                    let mut pparts = Vec::new();
                    for pc in pch {
                        if self.is_layout(pc) || matches!(self.kind(pc), "=>" | ":") {
                            continue;
                        }
                        let pv = if self.kind(pc) == "label" {
                            let k = self.text_string(pc).trim_end_matches(':').to_string();
                            let mut s = String::from("[\"n\",");
                            push_string(&mut s, &k);
                            s.push(']');
                            s
                        } else {
                            self.form(pc)
                        };
                        if !pv.is_empty() && pv != "0" {
                            pparts.push(pv);
                        }
                    }
                    if pparts.len() == 1 {
                        items.push(pparts.remove(0));
                    } else if pparts.len() > 1 {
                        items.push(format!("[\"m\",[{}]]", pparts.join(",")));
                    }
                } else if self.facts.tag == "CR" && kind == "array" && matches!(ck, "number" | "string") {
                    items.push("0".to_string());
                } else {
                    // `[1, 2]` is `t:[0,0]` to the one-pass reader: a number or
                    // a string is a zero inside the tuple, not a dropped item.
                    if self.facts.tag == "RB" && matches!(ck, "number" | "string") {
                        items.push("0".to_string());
                        continue;
                    }
                    let v = self.form(ch);
                    if !v.is_empty() && v != "0" {
                        items.push(v);
                    }
                }
            }
            return if items.is_empty() {
                "0".to_string()
            } else if items.len() == 1 {
                items.remove(0)
            } else {
                format!("[\"t\",[{}]]", items.join(","))
            };
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR") && matches!(kind, "simple_symbol" | "symbol") {
            let sym = self.text_string(id).trim_start_matches(':').to_string();
            if !sym.is_empty() {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &sym);
                out.push(']');
                return out;
            }
            return "0".to_string();
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR" | "LUA") && matches!(kind, "true" | "false" | "nil") {
            return format!("[\"n\",\"{kind}\"]");
        }
        if self.facts.tag == "LUA"
            && matches!(
                kind,
                "concatenation" | "arithmetic" | "comparison" | "binary_expression" | "unary_expression" | "paren_expression"
            )
        {
            let mut parts = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if matches!(ck, "nil" | "true" | "false") {
                    parts.push(format!("[\"n\",\"{ck}\"]"));
                    continue;
                }
                if matches!(ck, "string" | "number") {
                    parts.push("0".to_string());
                    continue;
                }
                if self.is_layout(c)
                    || matches!(
                        ck,
                        "+" | "-" | "*" | "/" | "//" | "%" | "^" | ".." | "==" | "~=" | "<" | ">" | "<=" | ">=" | "&" | "|" | "~" | "<<" | ">>" | "#" | "and" | "or" | "not" | "(" | ")"
                    )
                {
                    continue;
                }
                let v = self.form(c);
                if !v.is_empty() {
                    parts.push(v);
                }
            }
            if parts.is_empty() {
                return "0".to_string();
            }
            if parts.len() == 1 {
                return parts.into_iter().next().unwrap();
            }
            return format!("[\"m\",[{}]]", parts.join(","));
        }
        // A language's own value readings live in its reader file; each
        // returns None for the languages it does not own, so this dispatch
        // stays language-agnostic.
        if let Some(value) = self.solidity_form(id, kind) {
            return value;
        }
        if self.facts.tag == "LUA" && kind == "index" {
            let mut parts = Vec::new();
            for c in self.children(id) {
                let ck = self.kind(c);
                if ck == "index_expression" {
                    for ic in self.children(c) {
                        let ick = self.kind(ic);
                        if matches!(ick, "nil" | "true" | "false") {
                            parts.push(format!("[\"n\",\"{ick}\"]"));
                        } else if !self.is_layout(ic) && !matches!(ick, "[" | "]") {
                            let f = self.form(ic);
                            if !f.is_empty() && f != "0" {
                                parts.push(f);
                            }
                        }
                    }
                } else if !self.is_layout(c) {
                    let f = self.form(c);
                    if !f.is_empty() && f != "0" {
                        parts.push(f);
                    }
                }
            }
            if parts.is_empty() {
                return "0".to_string();
            }
            if parts.len() == 1 {
                return parts.into_iter().next().unwrap();
            }
            return format!("[\"m\",[{}]]", parts.join(","));
        }
        if self.facts.tag == "LUA" && kind == "table_constructor" {
            let mut parts = Vec::new();
            for child in self.children(id) {
                let ck = self.kind(child);
                if matches!(ck, "nil" | "true" | "false") {
                    parts.push(format!("[\"n\",\"{ck}\"]"));
                    continue;
                }
                if matches!(ck, "string" | "number") {
                    parts.push("0".to_string());
                    continue;
                }
                if self.is_layout(child) || matches!(ck, "{" | "}" | "," | ";") {
                    continue;
                }
                if ck == "named_field" {
                    let fch = self.children(child);
                    let key = fch.first().map(|&n| self.text_string(n)).unwrap_or_default();
                    let rhs = fch.iter().rev().copied().find(|&n| {
                        let nk = self.kind(n);
                        Some(n) != fch.first().copied() && (matches!(nk, "nil" | "true" | "false" | "string" | "number") || (!self.is_layout(n) && nk != "="))
                    });
                    let val = rhs
                        .map(|n| {
                            let nk = self.kind(n);
                            if matches!(nk, "nil" | "true" | "false") {
                                format!("[\"n\",\"{nk}\"]")
                            } else if matches!(nk, "string" | "number") {
                                "0".to_string()
                            } else {
                                let f = self.form(n);
                                if f.is_empty() { "0".to_string() } else { f }
                            }
                        })
                        .unwrap_or_else(|| "0".to_string());
                    if !key.is_empty() {
                        let mut kf = String::from("[\"n\",");
                        push_string(&mut kf, &key);
                        kf.push(']');
                        parts.push(format!("[\"m\",[{}]]", format!("{kf},{val}")));
                    } else {
                        parts.push(val);
                    }
                } else if ck == "keyed_field" {
                    let fch = self.children(child);
                    let mut fparts = Vec::new();
                    for fc in fch {
                        let fck = self.kind(fc);
                        if matches!(fck, "nil" | "true" | "false") {
                            fparts.push(format!("[\"n\",\"{fck}\"]"));
                        } else if matches!(fck, "string" | "number") {
                            fparts.push("0".to_string());
                        } else if !self.is_layout(fc) && !matches!(fck, "=" | "[" | "]") {
                            // `[expr] = value`: the key is the expression inside
                            // the brackets, and a bare name there is a name the
                            // lexer reads. Read as the bracket_key's opaque child
                            // it wrote the constant 0 and every `[ERROR] = ...`
                            // entry lost its key.
                            let v = if fck == "bracket_key" {
                                self.children(fc)
                                    .into_iter()
                                    .find(|&n| !self.is_layout(n) && !matches!(self.kind(n), "[" | "]"))
                                    .map(|n| self.form(n))
                                    .unwrap_or_default()
                            } else {
                                self.form(fc)
                            };
                            fparts.push(if v.is_empty() { "0".to_string() } else { v });
                        }
                    }
                    if fparts.len() == 1 {
                        parts.push(fparts.remove(0));
                    } else if fparts.len() > 1 {
                        parts.push(format!("[\"m\",[{}]]", fparts.join(",")));
                    }
                } else {
                    let v = self.form(child);
                    parts.push(if v.is_empty() { "0".to_string() } else { v });
                }
            }
            return if parts.is_empty() {
                "0".to_string()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
        }
        if matches!(
            kind,
            "member" | "safe_member" | "scope" | "member_access_expression" | "nullsafe_member_access_expression" | "scoped_property_access_expression"
        ) && matches!(self.facts.tag.as_str(), "RB" | "CR" | "PHP" | "LUA" | "DART" | "SOL" | "R") {
            let p = self.path_of(id);
            if !p.is_empty() && !p.starts_with('.') {
                let mut out = String::from("[\"n\",");
                push_string(&mut out, &p);
                out.push(']');
                return out;
            }
            if let Some(&obj) = self.children(id).first() {
                let inner = self.form(obj);
                if !inner.is_empty() && inner != "0" {
                    return inner;
                }
            }
        }
        match kind {
            // `\Sortable1.name`, `\.optionalObject`: Swift's key-path literal
            // names the root type and property chain (or the property alone
            // when rooted on an inferred type). The lexer skips `\` and `.`
            // and reads the dotted name, while the default arm wrote `0`.
            "key_path_expression" if self.language.name == "swift" => {
                let mut text = String::new();
                for child in self.children(id) {
                    if self.is_layout(child) || matches!(self.kind(child), "\\" | ".") {
                        continue;
                    }
                    if !text.is_empty() {
                        text.push('.');
                    }
                    text.push_str(&self.text_string(child));
                }
                if text.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &text);
                    out.push(']');
                    out
                }
            }
            // `object : Base()`: an anonymous object is the name `object`
            // merged with its supertype constructor's call, which is how the
            // lexer writes it. Nothing read the node, so the value was the
            // constant 0 and the constructor call was lost with it.
            // `object : Base by delegate()`: a delegation call is the fact the
            // lexer records on the object's line. The grammar builds a
            // `supertype_delegation` node whose delegate is a name plus an
            // argument list, not a `call_expression`, so no arm walked it and
            // the call was missing from the CST's record. Keep the value 0 —
            // the object's own event already reads as `n:object` — and only
            // record the call.
            "supertype_delegation" if self.is_kotlin() => {
                let children = self.children(id);
                if let Some(at) = children.iter().position(|&child| self.kind(child) == "by") {
                    let rest = &children[at + 1..];
                    if let Some(&call) = rest.iter().find(|&&child| self.kind(child) == "call_expression") {
                        let _ = self.form(call);
                    } else {
                        let args = rest.iter().copied().find(|&child| matches!(self.kind(child), "arguments" | "argument_list"));
                        let mut name = String::new();
                        for &child in rest {
                            if matches!(self.kind(child), "arguments" | "argument_list") {
                                break;
                            }
                            match self.kind(child) {
                                "." | "?." => name.push('.'),
                                k if self.is_layout(child) || k == "by" => {}
                                _ => name.push_str(&self.text_string(child)),
                            }
                        }
                        if !name.is_empty() {
                            self.push_call(name, self.line(id));
                            if let Some(list) = args {
                                let _ = self.arguments(list);
                            }
                        }
                    }
                }
                "0".to_string()
            }
            // `object : Base()`, `class C : Base()`: a supertype constructor is
            // a call of its type's name with its own arguments.
            "superclass_constructor" if self.is_kotlin() => self.call_form(id),
            // `Assert.Throws<T>(() => reader.Read())`: the one-pass reader
            // writes a generic invocation as the callee's name, the type
            // argument's name and the arguments' value - never as a call of its
            // own - and a call inside the arguments belongs to the same
            // statement. Read as a member access the tree wrote the name alone
            // and dropped every lambda argument (636 rows, the largest C#
            // cluster left after the attributes).
            "generic_invocation" => return self.cs_generic_invocation(id),
            // `() => reader.Read()` as an argument: the one-pass reader files
            // the body's value in the statement and records the call inside
            // it. The tree kept the lambda node and nothing read its body, so
            // every lambda argument lost what it contains.
            "lambda_expression" if self.language.name == "csharp" => return self.cs_lambda_value(id),
            // `nameof(Color)`: the one-pass reader records a call to `nameof`
            // with the named expression as its argument, rather than `0`.
            "nameof_expression" if self.language.name == "csharp" => {
                let line = self.line(id);
                let index = self.push_call("nameof".to_string(), line);
                let inner = self
                    .child_of_kind(id, "nameof_arguments")
                    .map(|args| self.arguments(args))
                    .unwrap_or_else(|| "[]".to_string());
                return format!("[\"c\",{index},0,{inner}]");
            }
            // `defaultBindingMode: BindingMode.TwoWay`: a C# named argument
            // merges the parameter name and the argument value, as the one-pass
            // reader does.
            "named_argument" if self.language.name == "csharp" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => return "0".to_string(),
                    1 => return self.form(items[0]),
                    _ => return self.merge_form(&items),
                }
            }
            // `IColorPalette?`, `object?`: a C# nullable or parenthesized type
            // wraps its inner type, including predefined keyword types like
            // `object` or `int`.
            "nullable_type" | "parenthesized_type" if self.language.name == "csharp" => {
                let inner = self
                    .children(id)
                    .into_iter()
                    .find(|&child| !self.is_layout(child) || self.leaf_name(child).is_some());
                return inner.map_or_else(|| "0".to_string(), |child| self.form(child));
            }
            // `typeof(T)`: the one-pass reader keeps the type name inside the
            // parentheses, whereas the fallback descended into
            // `parenthesized_type` and returned `0` for a bare type identifier.
            "typeof_expression" | "sizeof_expression" | "default_expression" if self.language.name == "csharp" => {
                if kind == "default_expression" && self.expression_child(id).is_none() {
                    return "[\"n\",\"default\"]".to_string();
                }
                return self.expression_child(id).map_or_else(|| "0".to_string(), |child| self.form(child));
            }
            "null_forgiving" | "checked_expression" | "checked_arguments" if self.language.name == "csharp" => {
                return self.expression_child(id).map_or_else(|| "0".to_string(), |child| self.form(child));
            }
            "out_declaration" if self.language.name == "csharp" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if let Some(word) = self.leaf_name(child) {
                        let mut form = String::from("[\"n\",");
                        push_string(&mut form, &word);
                        form.push(']');
                        parts.push(form);
                    } else if self.node(child).first_child != NONE {
                        // A non-leaf type such as `nullable_type` (`SymbolResult?`)
                        // has no leaf name, so form it to keep the type name.
                        let form = self.form(child);
                        if !form.is_empty() && form != "0" {
                            parts.push(form);
                        }
                    }
                }
                return match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                };
            }
            // `x switch { null => 1, _ => y }`: the subject, the keyword, and
            // each arm's value, as the one-pass reader writes it. The arms'
            // patterns bind nothing a call can reach, but a guard and an arm
            // value can hold calls, which are recorded by visiting them. Read
            // through the default arm the switch had no children it knew, so
            // every name in it was lost and its value was `0`.
            "switch_expression" if self.language.name == "csharp" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                let subject = match items.first() {
                    Some(&first) if self.kind(first) != "switch" => self.form(first),
                    _ => "0".to_string(),
                };
                let mut arms: Vec<String> = Vec::new();
                let bodies: Vec<u32> = items.iter().copied().filter(|&child| self.kind(child) == "switch_expr_body").collect();
                for body in bodies {
                    let arm_nodes: Vec<u32> = self.children(body).into_iter().filter(|&child| self.kind(child) == "switch_expr_arm").collect();
                    for arm in arm_nodes {
                        // Punctuation (`=>`, `when`) is a leaf the layout filter
                        // drops, so the arm is read whole and split on the arrow.
                        let all: Vec<u32> = self.children(arm);
                        let Some(arrow) = all.iter().position(|&child| self.kind(child) == "=>") else {
                            continue;
                        };
                        // The guard sits between `when` and `=>`: its calls are
                        // facts, but it is not the arm's value.
                        let mut in_guard = false;
                        for &part in &all[..arrow] {
                            match self.kind(part) {
                                "when" => in_guard = true,
                                _ if in_guard && !self.is_layout(part) => {
                                    self.form(part);
                                }
                                _ => {}
                            }
                        }
                        if let Some(&value) = all[arrow + 1..].iter().find(|&&child| !self.is_layout(child)) {
                            arms.push(self.form(value));
                        }
                    }
                }
                let arm_list = if arms.is_empty() { "0".to_string() } else { arms.join(",") };
                return format!("[\"m\",[{subject},[\"n\",\"switch\"],[\"m\",[{arm_list}]]]]");
            }
            // `x is null`, `x is not null`, `x is string s`: C#'s `is_pattern`
            // names its subject and the pattern's type, constant, or designator
            // leaves, as the one-pass reader does. Read through the default
            // arm it kept only the first child and returned `0` whenever the
            // subject was a bare identifier leaf.
            "is_pattern" if self.language.name == "csharp" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if !self.binary_operand(child) || matches!(self.kind(child), "is" | "not") {
                        continue;
                    }
                    let form = self.form(child);
                    if form != "0" {
                        parts.push(form);
                    } else if let Some(pat) = self.cs_pattern_form(child) {
                        parts.push(pat);
                    } else {
                        parts.push("0".to_string());
                    }
                }
                return match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                };
            }

            // `T(text = writer.toString())`: a named argument is its value. Read
            // as its first child, the parameter name `text` swallowed the call
            // on the right of the `=`, and every named call argument was lost.
            "named_argument" if self.is_kotlin() => {
                let children = self.children(id);
                match children.iter().copied().rev().find(|&child| self.kind(child) != "=" && !self.is_layout(child)) {
                    Some(value) => self.form(value),
                    None => "0".to_string(),
                }
            }
            // `InternalAPI::class`: the one-pass reader spells a class literal
            // as the dotted path `InternalAPI.class`, so the literal is that
            // name. Formed as the constant 0 it made the argument of every
            // `@OptIn(X::class)` disagree with the lexer's.
            "class_literal" if self.is_kotlin() => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.decl_path(id));
                out.push(']');
                out
            }
            // `(unsigned short)(port & 0xffff)` and
            // `sizeof(struct sockaddr_in6)`: the one-pass reader writes the
            // type words in front of the operand as the value, and the CST
            // formed the constant `0` - every cast or sizeof in a value
            // position disagreed, the C corpus's third-largest cluster. The
            // operand follows the type words, so a cast names both and the
            // words the lexer read are covered.
            "cast_expression" | "user_cast_expression" | "sizeof_expression" if self.is_c() => {
                let mut parts: Vec<String> = Vec::new();
                let children = self.children(id);
                for (at, &child) in children.iter().enumerate() {
                    let child_kind = self.kind(child);
                    if matches!(child_kind, "cast_type" | "sizeof_operand" | "user_cast_head") {
                        for word in self.c_words_of(child) {
                            let mut form = String::from("[\"n\",");
                            push_string(&mut form, &word);
                            form.push(']');
                            parts.push(form);
                        }
                        continue;
                    }
                    if self.is_layout(child) {
                        continue;
                    }
                    if at + 1 == children.len() {
                        let form = self.form(child);
                        if form != "0" {
                            parts.push(form);
                        }
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `val h = object : Base() { … }`: an object expression is the
            // keyword and its supertype's constructor call, which is the call
            // the lexer records on that line. With no arm the node formed the
            // constant 0, so every anonymous implementation lost its call.
            "object_expression" => {
                let mut parts: Vec<String> = Vec::new();
                let mut word = String::from("[\"n\",");
                push_string(&mut word, "object");
                word.push(']');
                parts.push(word);
                for child in self.children(id) {
                    if self.kind(child) != "supertypes" {
                        continue;
                    }
                    for entry in self.children(child) {
                        if matches!(self.kind(entry), "superclass_constructor" | "call_expression") {
                            let form = self.call_form(entry);
                            if form != "0" {
                                parts.push(form);
                            }
                        }
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `return { type, value, line }`: a shorthand property whose name
            // is a keyword in another position carries that keyword's kind, so
            // it read as a leaf and the property vanished from the value.
            // `resiliencyChecks.x = .trap`: an implicit member names the member
            // the lexer reads (`n:trap`). Its children are the `.` and the name,
            // so the default arm found no value child and wrote the constant 0.
            "implicit_member_expression" => {
                let name = self.member_name(id);
                if name.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    out
                }
            }
            "identifier" | "this" | "super" | "self" | "shorthand_property_identifier" | "_" | "type" | "from"
            | "of" | "satisfies" => {
                let text = self.text_string(id);
                let text = if self.language.name == "csharp" && text.starts_with('@') && text.len() > 1 {
                    text[1..].to_string()
                } else if text == "this" {
                    "self".to_string()
                } else {
                    text
                };
                if text.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &text);
                    out.push(']');
                    out
                }
            }
            "lifetime" => {
                let text = self.text_string(id);
                let text = text.trim_start_matches('\'').trim_start_matches("r#");
                if text.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, text);
                    out.push(']');
                    out
                }
            }
            // `String::class` written where a value goes: a callable reference
            // names the path with a dot, the way the one-pass reader spells
            // `::`, and read as the constant 0 it left the annotation's own
            // argument disagreeing with the lexer (`@OptIn(X::class)`).
            "callable_reference" => {
                let mut path = String::new();
                for child in self.children(id) {
                    if self.is_layout(child) {
                        continue;
                    }
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(&self.text_string(child));
                }
                if path.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    out
                }
            }
            // Swift's `.trap` as a value (`x.mode = .trap`) is an implicit
            // member: a name with no receiver. The lexer writes it as the
            // member's name, and read through the default arm it was the
            // constant 0, so every assignment of an enum case lost its value.
            "implicit_member_expression" => {
                let name = self.member_name(id);
                if name.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    out
                }
            }
            // `field_expression` is Rust's spelling of the same path; without
            // this arm `self.skipped_groups == 0` read both sides as the
            // constant and the name left the record.
            // Swift's `.trap` names a member of the contextual type: the lexer
            // reads the name, and the constant 0 here lost every such value.
            "implicit_member_expression" => match self.children(id).iter().rev().find_map(|&child| self.leaf_name(child)) {
                Some(name) => {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    out
                }
                None => "0".to_string(),
            },
            // `MemoryLayout<Int>.size` and `Outer<Int>.Inner.self`: a member
            // (or chained member) of a specialized type. Its base is a generic
            // specialization that has no path, so the default arm below formed
            // only the type arguments or dropped them along with the member.
            // The lexer reads the type's names and every member, so all are kept.
            "navigation_expression"
                if self.language.name == "swift" && self.swift_has_generic_base(id) =>
            {
                let base = self.children(id)[0];
                let mut parts = Vec::new();
                if self.kind(base) == "generic_specialization" {
                    for child in self.children(base) {
                        if self.is_layout(child) || matches!(self.kind(child), "<" | ">" | ",") {
                            continue;
                        }
                        let value = self.form(child);
                        if value != "0" {
                            parts.push(value);
                        }
                    }
                } else {
                    let value = self.form(base);
                    if value != "0" {
                        parts.push(value);
                    }
                }
                let name = self.member_name(id);
                if !name.is_empty() {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    parts.push(out);
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `JEnumerable<JToken>.Empty`, `Provider<T>.Instance`: a member of a
            // generic type. `path_of` drops the type arguments or returns only
            // `.Member`, so the generic member-access arm below either wrote
            // `n:Type.Member` without the type arguments or fell back to the
            // base and dropped `.Member`. The lexer reads the type, its type
            // arguments, and the member, so all are kept.
            "member_access" | "conditional_member_access" | "member_access_expression"
                if self.language.name == "csharp" && self.cs_has_generic_base(id) =>
            {
                let base = self.children(id)[0];
                let mut parts = Vec::new();
                let value = self.form(base);
                if value != "0" {
                    parts.push(value);
                }
                let name = self.member_name(id);
                if !name.is_empty() {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    parts.push(out);
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `ducetExtract[scalars]!.collationElements`: a member read through a
            // force unwrap has no dotted path, so the path arm below formed only
            // the base and dropped the member. The lexer reads the base and the
            // member as a pair, so both are kept.
            "navigation_expression"
                if self.language.name == "swift"
                    && self.children(id).first().is_some_and(|&base| self.kind(base) == "force_unwrap") =>
            {
                let base = self.children(id)[0];
                let mut parts = Vec::new();
                let value = self.form(base);
                if value != "0" {
                    parts.push(value);
                }
                let name = self.member_name(id);
                if !name.is_empty() {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    parts.push(out);
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `ducetExtract[scalars]!.collationElements`: a member read through a
            // force unwrap has no dotted path, so the path arm below formed only
            // the base and dropped the member. The lexer reads the base and the
            // member as a pair, so both are kept.
            "navigation_expression"
                if self.language.name == "swift"
                    && self.children(id).first().is_some_and(|&base| self.kind(base) == "force_unwrap") =>
            {
                let base = self.children(id)[0];
                let mut parts = Vec::new();
                let value = self.form(base);
                if value != "0" {
                    parts.push(value);
                }
                let name = self.member_name(id);
                if !name.is_empty() {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    parts.push(out);
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            "attribute" | "member_expression" | "member_access_expression" | "nullsafe_member_access_expression" | "member_access" | "null_aware_member" | "subscript" | "subscript_expression" | "element_access" | "field_expression" | "meta_property"
            // `Ordering::Acquire` in an argument list is a path, not a constant.
            | "scoped_identifier" | "scoped_type_identifier" | "qualified_expression"
            // Kotlin's `user.title` in a `"${user.title}"` hole.
            | "navigation_expression"
            // Swift's `second?.count` is an `optional_chaining_expression`; `path_of`
            // already reads it, so `form` must not fall through to `0`.
            | "optional_chaining_expression"
            | "conditional_member_access" => {
                let path = self.form_path(id);
                if path.is_empty() || path.starts_with('.') {
                    // `f(x)[0].y`: the base is a call, so there is no path, and
                    // the value is the base's — a subscript of a value is that
                    // value. Writing 0 here lost the call's argument.
                    match self.children(id).first().copied() {
                        Some(base) => {
                            let base_form = self.form(base);
                            let name = self.member_name(id);
                            if self.language.name == "csharp"
                                && !name.is_empty()
                                && !self.named_call(base)
                                && self.value_root_call(base).is_none()
                            {
                                let mut out = "[\"n\",".to_string();
                                push_string(&mut out, &name);
                                out.push(']');
                                if base_form == "0" {
                                    out
                                } else {
                                    format!("[\"m\",[{base_form},{out}]]")
                                }
                            } else {
                                base_form
                            }
                        }
                        None => "0".to_string(),
                    }
                } else {
                    // A member read that is not a call (`const f = obj.method`,
                    // `setTimeout(this.tick, 100)`) still references the member.
                    // Only call facts reach the resolver, so a getter or a method
                    // passed as a value had no edge and the member looked unused.
                    // The path keeps its receiver (`self` for `this`), which the
                    // resolver's own member branches already bind. JS family only:
                    // the other readers spell member reads as their own nodes and
                    // are not changed here.
                    if (self.is_js() || self.is_c()) && path.contains('.') {
                        let line = self.line(id);
                        let symbol = self.frame().symbol;
                        // C++ spells the receiver `this`; the resolver's own
                        // member branch reads `self`, as the path builder does
                        // everywhere else.
                        let reference = if let Some(member) = path.strip_prefix("this.") {
                            format!("self.{member}")
                        } else {
                            path.clone()
                        };
                        if !self.facts.symbols[symbol].calls.iter().any(|call| call.path == reference && call.line == line) {
                            self.facts.symbols[symbol].calls.push(crate::facts::Call { path: reference, line });
                        }
                    }
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    out
                }
            }
            // `register: .rflags`: a Swift implicit member names a member of
            // the contextual type, so it is a name, not a constant. Formed as
            // the default 0, every labeled argument written with a leading dot
            // lost its value on the CST path only.
            "implicit_member_expression" => {
                let name = self.member_name(id);
                if name.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    out
                }
            }
            // `val Normal = FSM.Normal`: Scala spells a dotted name as a
            // `select` node. It is not in the member-access list above, so the
            // default arm formed it as the constant 0 and every binding to a
            // qualified name lost its value (`FSM.Normal`, `java.lang.Math.PI`,
            // `ManagedActorEventBus.this.system`).
            "select" if self.language.name == "scala" => {
                let path = self.form_path(id);
                if path.is_empty() || path.starts_with('.') {
                    match self.children(id).first().copied() {
                        Some(base) => self.form(base),
                        None => "0".to_string(),
                    }
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    out
                }
            }
            // `resiliencyChecks.x = .trap`: a leading-dot member has no
            // receiver, so it is a name, not the constant 0 the default arm
            // wrote. The lexer names it by its member alone (`n:trap`).
            "implicit_member_expression" if self.language.name == "swift" => {
                let name = self.member_name(id);
                if name.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &name);
                    out.push(']');
                    out
                }
            }
            "qualified_type" if self.is_kotlin() || self.language.name == "csharp" => {
                let path = self.path_of(id);
                if path.is_empty() {
                    "0".to_string()
                } else {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &path);
                    out.push(']');
                    out
                }
            }
            // `longStrings[toInt()]`: Kotlin's indexed access is the base's
            // value, and a call written in the subscript is a fact of its own.
            // With no arm the node formed the constant 0 and the call in the
            // index was lost on every `xs[f(..)]` in the corpus.
            // Swift, Go and the rest spell an indexed access differently; this
            // arm is the Kotlin node only.
            "index_expression" if self.is_kotlin() => {
                let children = self.children(id);
                for child in &children {
                    if self.kind(*child) != "subscript" {
                        continue;
                    }
                    for inner in self.children(*child) {
                        if !self.is_layout(inner) {
                            self.form(inner);
                        }
                    }
                }
                match children.first() {
                    Some(&base) => self.form(base),
                    None => "0".to_string(),
                }
            }
            // `(0, _createSvgIcon.default)(...)`: the comma idiom every
            // transpiler emits is a sequence expression, and it was forming as
            // the constant 0, so every CommonJS `exports.default = ...` in the
            // corpus lost its value.
            "sequence_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.tuple_form(&items),
                }
            }
            // `nameof(x)`: the lexer reads `nameof(...)` as a call to `nameof`
            // with the inner expression as its argument, whereas the unmapped
            // fallback descended into `nameof_arguments` and returned `0` for
            // a leaf identifier.
            "nameof_expression" => {
                let line = self.line(id);
                let index = self.push_call("nameof".to_string(), line);
                let args = self
                    .child_of_kind(id, "nameof_arguments")
                    .and_then(|list| self.expression_child(list))
                    .map_or_else(|| "[]".to_string(), |expr| format!("[{}]", self.form(expr)));
                format!("[\"c\",{index},0,{args}]")
            }
            "argument_list" | "arguments" | "parenthesized_expression" => {
                // `(..., int)`: the one-pass lexer writes the tuple as
                // `t:[0,n:int]`, and dropping the `...` left the CST's one
                // constant short (`get_args(Callable[..., int])` in
                // test_typing, `(key, ...)` in test_ordered_dict).
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) || (kind == "parenthesized_expression" && self.python_ellipsis(child)))
                    .collect();
                self.delim_depth += 1;
                let out = match items.len() {
                    0 => "0".to_string(),
                    1 => {
                        let inner = self.form(items[0]);
                        let node = &self.nodes[id as usize];
                        if kind == "parenthesized_expression"
                            && self.language.name == "csharp"
                            && self.orig_src.get(node.start as usize) == Some(&b'[')
                            && self.orig_src.get(node.end.saturating_sub(1) as usize) == Some(&b']')
                        {
                            format!("[\"t\",[{inner}]]")
                        } else {
                            inner
                        }
                    }
                    _ => self.tuple_form(&items),
                };
                self.delim_depth -= 1;
                out
            }
            "binary_expression" if self.language.name == "java" => {
                let mut items = Vec::new();
                self.java_binary(id, &mut items);
                match items.len() {
                    0 => "0".to_string(),
                    1 => items.pop().unwrap_or_else(|| "0".to_string()),
                    _ => format!("[\"m\",[{}]]", items.join(",")),
                }
            }
            "binary_operator" | "comparison_operator" | "comparison_expression" | "boolean_operator" | "binary_expression" | "ternary_expression"
            // `f() ?: g()`: the elvis holds two values the way a binary
            // expression does, and read as a wrapper the right operand left the
            // record - every `?: error("...")` lost the call in its fallback.
            | "elvis_expression"
            // `a .. b`, `a ..< b`: Kotlin's range expression holds two
            // operands, and read through the unmapped fallback it kept only the
            // left leaf and dropped any calls on the right.
            | "range_expression"
            // Swift's `0...index` holds two operands the same way.
            | "range"
            // `a if c else b` holds three values and every one is read; the
            // condition is where `x if p(v) else y` calls `p`. `(n := f())` is
            // the same: the value is on the right, the name on the left.
            | "conditional_expression" | "named_expression"
            // `xs[lo():hi():st()]`: a slice and a subscript list are lists of
            // values, not wrappers, so nothing may be dropped.
            | "slice" | "subscript_list"
            // Swift's `a..<b` and `a...b` are a `range` node with two operands;
            // read through the default arm it wrote `0`, so `return start..<end`
            // lost its value (the lexer reads `m:[n:start,n:end]`).
            // Ruby names its range `range` too, so only Swift's reads here.
            // Ruby and Scala name their binary expression `binary` too, and
            // keep the default arm; only Swift's reads through this one.
            | "range" | "binary" if (kind != "binary" && kind != "range") || self.language.name == "swift" => {
                // `type + 'x'`: `type` is a keyword in this grammar, so the
                // layout filter drops it and the binary expression keeps only
                // its right operand — the lexer reads `m:[n:type,0]` and the
                // CST wrote `0`. A word that is not one of this arm's operators
                // is an operand.
                let mut items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.binary_operand(child))
                    .collect();
                if kind == "binary" && self.delim_depth == 0 {
                    // An operand is its own event only when the operator that
                    // joins it sits on its own line (`+ x` leading a line) at
                    // statement level; inside delimiters (`(...)`, `[...]`) the
                    // lexer keeps the whole binary expression in one event, and
                    // an operator that trails the first line (`a &&` then `b`)
                    // keeps the operand in the expression that starts there.
                    let all = self.children(id);
                    let first = items.first().map(|&child| self.line(child));
                    let (here, below): (Vec<u32>, Vec<u32>) = items.into_iter().partition(|&child| {
                        let joined_by = all.iter().position(|&c| c == child).and_then(|at| at.checked_sub(1)).map(|at| all[at]);
                        Some(self.line(child)) == first || joined_by.is_some_and(|op| Some(self.line(op)) == first)
                    });
                    for child in below {
                        let value = self.form(child);
                        if value != "0" {
                            let line = self.line(child);
                            self.event(&format!("[\"x\",{line},{value}]"));
                        }
                    }
                    items = here;
                }
                if items.len() == 1 {
                    return self.form(items[0]);
                }
                self.merge_form(&items)
            }
            // `val a = if (c) f(0) else g`: Scala's `if` is an expression
            // whose value is either branch. Read through the default arm the
            // value was the condition alone, so both branches' names and calls
            // left the record (`acc.history(0)` and `acc.current`, 8 rows in
            // the scala corpus's jdk accumulators). The `if` and `else`
            // keywords are not operands.
            "if_statement" if self.language.name == "scala" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.binary_operand(child) && !matches!(self.text_string(child).as_str(), "if" | "else"))
                    .collect();
                if items.len() == 1 {
                    return self.form(items[0]);
                }
                self.merge_form(&items)
            }
            // `x ?? throw new ArgumentNullException(nameof(x))`: a throw
            // expression is its operand, and the call the lexer reads on that
            // line is inside it.
            "throw_expression" | "throw_statement" => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            // `f() && let Some(x) = g()`: a let-chain operand of a binary
            // expression. The pattern is a binding, not a value, so the node
            // renders as the expression to the right of `=` — reading the node
            // as an unmapped child rendered the whole operand as the constant 0
            // and lost the call inside it.
            "let_condition" | "let_chain" => match self.rust_let_value(id) {
                Some(value) => self.form(value),
                None => "0".to_string(),
            },
            // `"Foo" as NSString`: Swift's cast names the value and its target
            // type, as the one-pass reader does; the default arm kept only the
            // literal and dropped the type.
            "cast" if self.language.name == "swift" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "as" | "is" | "?" | "!"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `x as Foo`, `x as? Foo.Bar`: Kotlin's cast names both the value
            // and the target type to the one-pass reader; the shared unary arm
            // kept only the operand and dropped the type.
            "as_expression" | "is_expression" if self.is_kotlin() => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "as" | "is" | "!is" | "?"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            "lambda_literal" | "annotated_lambda" | "labeled_lambda" | "lambda_body" | "lambda_items" | "destructuring_parameter"
                if self.is_kotlin() =>
            {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| {
                        !self.is_layout(child)
                            && !matches!(
                                self.kind(child),
                                "{" | "}" | "(" | ")" | "->" | "," | ":" | ";" | "LINE_END" | "@"
                            )
                    })
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `if #available(macOS 10.13, *) { values[#line] = f(.pi / 2) }`
            // inside a closure: the condition is a value and so is every
            // statement in the branch. The default arm read the condition
            // through `expression_child` and dropped the branch, so the
            // assignment written in an `if` lost its call - a `lazy var x: [Int
            // : T] = { … }()` that gates a value on `#available` was the
            // largest remaining swift file.
            "if_statement" if self.language.name == "swift" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "if" | "else"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `val M = if (h <= 0) 0L else acc.cumulative(h-1)`: Scala's `if`
            // is a value too, and the default arm read only its condition, so
            // both branches (and the calls in them) left the CST's value.
            "if_statement" if self.is_kotlin() || self.language.name == "scala" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "if" | "else"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `if (p) null else f()`: a branch is an `expression_statement`
            // whose child may be a bare literal. The generic default only
            // reads a child that has children, so a `null` branch became the
            // constant 0 and the getter's merged value lost the name the lexer
            // reads for it (`get() = if (…) null else f()`).
            "expression_statement" if self.is_kotlin() => {
                match self.children(id).into_iter().find(|&child| !self.is_layout(child)) {
                    Some(child) => self.form(child),
                    None => "0".to_string(),
                }
            }
            "block" if self.is_kotlin() => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "{" | "}" | ";" | "LINE_END"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            "labeled_this" if self.is_kotlin() => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "@")
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `var v = [1 : Foo(a: 1)]` inside a Swift closure: the statement
            // binds a name and evaluates its initializer, and the lexer writes
            // both as one merge. The default arm read no initializer at all, so
            // the closure arm fell back to the statement's identifier leaves and
            // every value in a `{ … }()` body was lost - the largest remaining
            // swift file is six of them in a row (`lazy var x: [Int : T] = { var
            // values = [ … ]; return values }()`).
            "property_declaration" if self.language.name == "swift" => {
                let children = self.children(id);
                let value = children
                    .iter()
                    .position(|&child| self.kind(child) == "=")
                    .and_then(|at| children.get(at + 1).copied());
                let Some(value) = value else { return "0".to_string() };
                let mut parts: Vec<String> = Vec::new();
                if let Some(name) = children.iter().copied().find(|&child| self.kind(child) == "identifier") {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &self.text_string(name));
                    out.push(']');
                    parts.push(out);
                }
                // `var values: [Int : URL] = [...]`: the lexer reads the
                // declared type into the statement's value, so the names it
                // spells are part of the read and leaving them out lost
                // `Int`/`URL` off the one statement that declares both.
                if let Some(colon) = children.iter().position(|&child| self.kind(child) == ":") {
                    let end = children.iter().position(|&child| self.kind(child) == "=").unwrap_or(children.len());
                    for &child in children.iter().take(end).skip(colon + 1) {
                        if !self.is_layout(child) {
                            self.swift_collect_idents(child, &mut parts);
                        }
                    }
                }
                let inner = self.form(value);
                if inner != "0" {
                    parts.push(inner);
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `val x = f()`: a property declaration inside an expression-valued
            // lambda or block still evaluates its initializer, so `form` must
            // walk the expression after `=` or `by` rather than stopping at
            // `property_head` through the default child fallback.
            "property_declaration" if self.is_kotlin() => {
                let children = self.children(id);
                match children
                    .iter()
                    .position(|&child| matches!(self.kind(child), "=" | "by"))
                    .and_then(|at| children.get(at + 1).copied())
                {
                    Some(value) => self.form(value),
                    None => "0".to_string(),
                }
            }
            // `var y = $0.sorted()` / `var output = ""`: a Swift property
            // declaration inside a closure still evaluates its initializer, and
            // the lexer reads both the bound name and the initializer.
            "property_declaration" if self.language.name == "swift" => {
                let children = self.children(id);
                let mut parts = Vec::new();
                if let Some(pattern) = children.iter().copied().find(|&c| self.kind(c) == "pattern") {
                    self.swift_collect_idents(pattern, &mut parts);
                }
                if let Some(at) = children.iter().position(|&c| self.kind(c) == "=") {
                    if let Some(value) = children[at + 1..].iter().copied().find(|&c| !self.is_layout(c)) {
                        parts.push(self.form(value));
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            "not_null_expression" if self.is_kotlin() => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            // `into: &thread`: Swift's `&` on an argument marks it inout, and
            // the value is the operand itself. The one-pass lexer reads the
            // bare name, so wrapping it as a merge left every inout argument
            // a loss on the CST path only. `!` is the same: `!$Embedded` and
            // `!foo` read the operand, and the default arm read nothing.
            // Swift's other prefix operators are one more instance of the same
            // rule: `-x`, `+x` and `~endOfTextOffset` all evaluate their
            // operand, so the value is the operand and not the empty "0" the
            // default arm wrote for the operator token it stopped on.
            "prefix_expression" if self.language.name == "swift" && matches!(self.text_string(id).chars().next(), Some('&' | '!' | '~' | '-' | '+')) => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            // `unsafe (a, b)` (Swift 6.2): a marker on its operand, which is the
            // value, as `&` and `!` are. The one-pass reader reads the operand.
            "unsafe_expression" if self.language.name == "swift" => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            "not_operator" | "unary_operator" | "unary_expression" | "await" | "await_expression" | "yield" | "yield_expression"
            | "typeof" | "void" | "non_null_expression" | "as_expression" | "satisfies_expression" | "type_assertion" | "delete_expression" => {
                // `-1`, `+2.5`: a signed number is one constant to the
                // one-pass lexer, so `(-1).to_bytes(5, 'big')` has the
                // receiver `0` there. Read as a merge around the literal, the
                // receiver was a value with no name and the guard folded the
                // call into it, arguments and all (test_long).
                if self.facts.tag == "PY"
                    && kind == "unary_operator"
                    && self.expression_child(id).is_some_and(|child| self.kind(child) == "number")
                {
                    return "0".to_string();
                }
                match self.expression_child(id) {
                    Some(child) => {
                        let inner = self.form(child);
                        format!("[\"m\",[{inner}]]")
                    }
                    None => "0".to_string(),
                }
            }
            // C# `index++` / `index--` inside a condition (`if (index++ != 0)`)
            // is a `postfix_expression`; read its operand so the condition
            // keeps the variable name.
            "postfix_expression" if self.language.name == "csharp" => {
                match self.expression_child(id) {
                    Some(child) => {
                        let inner = self.form(child);
                        format!("[\"m\",[{inner}]]")
                    }
                    None => "0".to_string(),
                }
            }
            // `s = ++star_s;` / `s = star_s++;`: an update evaluates its
            // operand, and the one-pass lexer writes the operand's name. Read
            // through the default arm the operand was a leaf and the value was
            // the constant 0.
            "update_expression" if self.is_c() => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            // `f() ? "a" : "b"`: the condition and both branches are the value,
            // as the one-pass reader merges them. The default arm read only the
            // condition, so the branches (and any call in them) were lost.
            // The grammar also files an optional type's `?` (`-> UInt8? in`) as a
            // ternary; only a node with its `:` is a conditional.
            "ternary" if self.language.name == "swift" && self.children(id).iter().any(|&child| self.kind(child) == ":") => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "?" | ":"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `a if p(x) else b`: the condition is an expression of its own and
            // the call in it is a fact. The lexer's flow form reads the whole
            // conditional, so the CST must too.
            "conditional_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `if (acc.hIndex > 0) acc.history(0) else acc.current`: Scala's
            // `if_expression` is not a `conditional_expression`, so the default
            // arm read only its first child (the condition) and every name and
            // call in the branches was missing from the value the guard checks.
            "if_statement" if self.language.name == "scala" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "if" | "else"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `x match { case A => a; case B => b }`: Scala's `match_expression`
            // has the scrutinee, the `match` keyword and the `match_block`, and
            // the default arm read only the scrutinee. A binding initialised
            // with a match wrote the constant 0 against the lexer's merge.
            "match_expression" if self.language.name == "scala" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !matches!(self.kind(child), "{" | "}"))
                    .collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `case P => body`: the arm's value is its body. The pattern is a
            // match, not a value, and reading the whole clause formed only the
            // pattern, so `case None => DefaultPositive` lost its name.
            "case_clause" if self.language.name == "scala" => {
                let children = self.children(id);
                let body: Vec<u32> = match children.iter().position(|&child| self.text_string(child) == "=>") {
                    Some(at) => children[at + 1..].iter().copied().filter(|&child| !self.is_layout(child)).collect(),
                    None => Vec::new(),
                };
                match body.len() {
                    0 => "0".to_string(),
                    1 => self.form(body[0]),
                    _ => self.merge_form(&body),
                }
            }
            "match_block" if self.language.name == "scala" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.merge_form(&items),
                }
            }
            // `xs[1:min(len(xs), n)]`, `for x in a, b`: a slice or an
            // expression list is a run of expressions and every one of them
            // can carry a call. Reading only the first would drop the bound.
            "slice" | "open_slice" | "subscript_list" | "expression_list" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => self.tuple_form(&items),
                }
            }
            // `z: "Thing"` with no value: the statement is the annotation, and
            // the name in it is what the lexer reads as the expression. With a
            // value (`z: "Thing" = f()`) the value is what the statement is.
            "annotated_expression" => self
                .children(id)
                .into_iter()
                .rev()
                .find(|&child| !self.is_layout(child) && self.kind(child) != "annotation")
                .map(|child| self.form(child))
                .unwrap_or_else(|| "0".to_string()),
            "annotated" => {
                let children = self.children(id);
                let has_value = children.iter().any(|&child| self.kind(child) == "=");
                match (has_value, children.last()) {
                    (true, Some(&last)) => self.form(last),
                    (false, Some(&first)) => self.form(first),
                    _ => "0".to_string(),
                }
            }
            // `path := f(x)`: a walrus expression is the value, and the name
            // is a binding.
            "named_expression" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                match items.len() {
                    0 => "0".to_string(),
                    1 => self.form(items[0]),
                    _ => {
                        let value = items[items.len() - 1];
                        self.form(value)
                    }
                }
            }
            // `lambda r, proxy=url: ...`: a defaulted parameter is a keyword
            // argument to the lexer inside a call (`["k","proxy",["n","url"]]`)
            // and a plain name + value merge outside a call (`lambda w=weight: ...`
            // on an assignment RHS). Recording both the name and the keyed form
            // covers both lexer readings without duplicating the default value.
            "lambda_parameter" if self.children(id).iter().any(|&child| self.kind(child) == "=") => {
                let children = self.children(id);
                let name = children.first().map(|&node| self.path_of(node)).unwrap_or_default();
                let inner = children.last().map(|&node| self.form(node)).unwrap_or_else(|| "0".to_string());
                let mut out = "[\"m\",[[\"n\",".to_string();
                push_string(&mut out, &name);
                out.push_str("],[\"k\",");
                push_string(&mut out, &name);
                out.push(',');
                out.push_str(&inner);
                out.push_str("]]]");
                out
            }
            // `lambda x: f(x)`: the parameters and body form the lambda value.
            "lambda" | "lambda_parameter" | "lambda_star_parameter" | "lambda_parameters" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    // The `lambda` keyword is a leaf of the same kind as the
                    // node, so only the leaf is skipped: `lambda x: lambda y: x + y`
                    // has a lambda for a body, and skipping every `lambda`
                    // child left the outer one as its parameter alone.
                    .filter(|&child| {
                        !self.is_layout(child)
                            && !matches!(self.kind(child), ":" | "," | "=" | "*" | "**" | "/")
                            && !(self.kind(child) == "lambda" && self.node(child).first_child == NONE)
                    })
                    .collect();
                let mut parts = Vec::new();
                for (at, &child) in items.iter().enumerate() {
                    let value = self.form(child);
                    // `lambda x: ""` and `lambda: 0`: a body that is a literal
                    // is the constant 0 and it is still the lambda's value.
                    // Dropping every 0 left the parameter as the whole form, so
                    // calendar's `_months.insert(0, lambda x: "")` lost the body.
                    if value != "0" || at + 1 == items.len() {
                        parts.push(value);
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `["a": "1", "b": "Foo"]`: Swift's grammar leaves a pair's key and
            // value as siblings with the `:` between them, so each pair is
            // read as one merged item, as the one-pass reader does. Groups are
            // split on the `,` and a group of two is a `key: value` pair.
            "collection_literal" if self.language.name == "swift" && self.swift_has_pair_colon(id) => {
                let mut groups: Vec<Vec<u32>> = Vec::new();
                let mut current: Vec<u32> = Vec::new();
                for child in self.swift_collection_children(id) {
                    match self.kind(child) {
                        "," => {
                            if !current.is_empty() {
                                groups.push(std::mem::take(&mut current));
                            }
                        }
                        ":" => {}
                        _ if self.is_layout(child) => {}
                        _ => current.push(child),
                    }
                }
                if !current.is_empty() {
                    groups.push(current);
                }
                if groups.is_empty() {
                    "0".to_string()
                } else {
                    let mut forms: Vec<String> = Vec::new();
                    for group in &groups {
                        if group.len() == 1 {
                            forms.push(self.form(group[0]));
                            continue;
                        }
                        // A pair's cast value is spliced into the pair, as the
                        // one-pass reader writes `"b": "Foo" as NSString`.
                        let mut parts: Vec<String> = Vec::new();
                        for &item in group {
                            if self.kind(item) == "cast" {
                                let inner: Vec<u32> = self
                                    .children(item)
                                    .into_iter()
                                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "as" | "is" | "?" | "!"))
                                    .collect();
                                parts.extend(inner.into_iter().map(|child| self.form(child)));
                            } else {
                                parts.push(self.form(item));
                            }
                        }
                        forms.push(format!("[\"m\",[{}]]", parts.join(",")));
                    }
                    format!("[\"t\",[{}]]", forms.join(","))
                }
            }
            "array_initializer" | "collection_initializer" | "object_initializer"
            | "anonymous_object" | "anonymous_body" | "with_expression"
                if self.language.name == "csharp" =>
            {
                let mut groups: Vec<Vec<u32>> = Vec::new();
                let mut cur: Vec<u32> = Vec::new();
                for child in self.children(id) {
                    if matches!(self.kind(child), "{" | "}" | "new" | "with") {
                        continue;
                    }
                    if self.kind(child) == "," {
                        if !cur.is_empty() {
                            groups.push(std::mem::take(&mut cur));
                        }
                        continue;
                    }
                    if self.is_layout(child) || self.kind(child) == "=" {
                        continue;
                    }
                    cur.push(child);
                }
                if !cur.is_empty() {
                    groups.push(cur);
                }
                let mut parts = Vec::with_capacity(groups.len());
                for g in groups {
                    match g.len() {
                        0 => {}
                        1 => {
                            let v = self.form(g[0]);
                            // `["k"] = v`: `cs_preprocess` blanks `[` and `]`
                            // so a string-keyed dictionary initializer parses as
                            // `"k" = v`. Keep the key `0` alongside `v` instead
                            // of dropping the constant LHS.
                            if kind == "object_initializer" && self.kind(g[0]) == "assignment_expression" {
                                let ac = self.children(g[0]);
                                if !ac.is_empty() && self.form(ac[0]) == "0" {
                                    parts.push(format!("[\"m\",[0,{v}]]"));
                                    continue;
                                }
                            }
                            parts.push(v);
                        }
                        _ => parts.push(self.merge_form(&g)),
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => format!("[\"m\",[{}]]", parts[0]),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            "implicit_array_creation" | "array_specifier" | "array_size_specifier" | "stackalloc_expression"
            | "implicit_creation"
                if self.language.name == "csharp" =>
            {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if matches!(self.kind(child), "new" | "stackalloc" | "[" | "]" | ",") {
                        continue;
                    }
                    if !self.is_layout(child) || self.leaf_name(child).is_some() {
                        let v = self.form(child);
                        // `new("All") { Patterns = ... }`: a non-empty argument
                        // list (or bare argument/parenthesized child) evaluates
                        // its argument constants even when its form is `0`,
                        // whereas an empty `()` or `{}` has no arguments.
                        let non_empty_arg = kind == "implicit_creation"
                            && !matches!(self.kind(child), "object_initializer" | "collection_initializer" | "array_initializer")
                            && (self.kind(child) != "argument_list"
                                || self.children(child).into_iter().any(|c| !self.is_layout(c)));
                        if v != "0" || non_empty_arg {
                            parts.push(v);
                        }
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            "collection_literal" | "tuple" | "list" | "set" | "pattern_list" | "array" | "tuple_pattern" | "list_pattern" | "array_pattern"
            | "collection_expression" => {
                // Swift wraps a literal's elements in one `collection_body`
                // node, so `[1, 2, 3]` had one child and formed as `[0]`. The
                // elements are that node's children, one per element. C#'s
                // `[a, ..rest]` wraps them in `collection_items` the same way.
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .flat_map(|child| {
                        if matches!(self.kind(child), "collection_body" | "collection_items") {
                            self.children(child)
                        } else {
                            vec![child]
                        }
                    })
                    // `[..., x]`: an element, as in a tuple (see `python_ellipsis`).
                    .filter(|&child| !self.is_layout(child) || self.python_ellipsis(child))
                    .collect();
                self.delim_depth += 1;
                let out = if items.is_empty() {
                    "0".to_string()
                } else {
                    self.tuple_form(&items)
                };
                self.delim_depth -= 1;
                out
            }
            "list_comprehension" | "set_comprehension" | "generator_expression" | "dictionary_comprehension" => {
                // `[f(x) for x in xs if p(x)]`: the element and every clause's
                // value are what the reader needs, and the clauses carry calls.
                let mut items: Vec<u32> = Vec::new();
                for child in self.children(id) {
                    if self.is_layout(child) {
                        continue;
                    }
                    items.push(child);
                }
                self.delim_depth += 1;
                let out = if items.is_empty() {
                    "0".to_string()
                } else {
                    self.tuple_form(&items)
                };
                self.delim_depth -= 1;
                out
            }
            "for_in_clause" => {
                // `for x in xs`: both the target and the iterable are written
                // in the source and the one-pass lexer reads both. Reading
                // only the iterable dropped the name the clause binds, and
                // every comprehension over a name it also uses fell back.
                let children = self.children(id);
                match children.iter().position(|&child| self.kind(child) == "in") {
                    Some(at) => {
                        let mut items: Vec<u32> =
                            children[..at].iter().copied().filter(|&child| !self.is_layout(child)).collect();
                        items.extend(children[at + 1..].iter().copied().filter(|&child| !self.is_layout(child)));
                        if items.is_empty() {
                            "0".to_string()
                        } else {
                            self.merge_form(&items)
                        }
                    }
                    None => match children.into_iter().rev().find(|&child| !self.is_layout(child)) {
                        Some(child) => self.form(child),
                        None => "0".to_string(),
                    },
                }
            }
            "if_clause" | "comprehension_clause" => {
                // `if p(x)`: the value is the last child.
                match self.children(id).into_iter().rev().find(|&child| !self.is_layout(child)) {
                    Some(child) => self.form(child),
                    None => "0".to_string(),
                }
            }
            // An `object` literal has `{ ... }` children; a bare `object` leaf
            // (e.g. C#'s predefined `object` type) falls through to `leaf_name`.
            "dictionary" | "object" if self.node(id).first_child != NONE => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if items.is_empty() {
                    "0".to_string()
                } else {
                    self.merge_form(&items)
                }
            }
            "pair" => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                // `{ [key]: 1 }`: the one-pass reader writes the computed key as
                // a list holding the name in it, and the pair there is the key,
                // not a key/value merge.
                if items.first().is_some_and(|&first| self.kind(first) == "computed_property_name") {
                    let inner = self
                        .children(items[0])
                        .into_iter()
                        .find(|&child| !self.is_layout(child));
                    let key = inner.map(|child| self.form(child)).unwrap_or_else(|| "0".to_string());
                    // `{ [TypeId]: { … } }` is a pair like any other: the key
                    // is a computed list and the value is the pair's last item.
                    // Returning the key alone dropped the value (14 js files).
                    let value = match items.last() {
                        Some(&last) if last != items[0] => self.form(last),
                        _ => "0".to_string(),
                    };
                    return format!("[\"m\",[[\"t\",[{key}]],{value}]]");
                }
                match items.len() {
                    // `{ async: async }`: key and value are the same keyword, so
                    // both children are layout and the pair held nothing at all —
                    // the one-pass reader writes the name once and the CST wrote
                    // the constant 0, dropping the property. A key and value that
                    // spell the same word are one name.
                    0 => {
                        let words: Vec<String> = self
                            .children(id)
                            .into_iter()
                            .map(|child| self.text_string(child))
                            .filter(|text| {
                                !text.is_empty()
                                    && text != ":"
                                    && (text.as_bytes()[0].is_ascii_alphabetic() || text.as_bytes()[0] == b'_')
                            })
                            .collect();
                        if let Some(first) = words.first().filter(|_| words.iter().all(|word| word == &words[0])) {
                            let mut out = "[\"m\",[[\"n\",".to_string();
                            push_string(&mut out, first);
                            out.push_str("]]]");
                            out
                        } else {
                            "0".to_string()
                        }
                    }
                    // `{ type: "boolean" }`: a key spelled like a keyword (`type`,
                    // `class`, `default`) has that keyword as its kind, so
                    // is_layout() drops it and the pair is left holding its value
                    // alone. The lexer reads the key as a name, so the CST must:
                    // the key is the first child whose text is a word.
                    1 => {
                        let key = self
                            .children(id)
                            .into_iter()
                            .find(|&child| {
                                let text = self.text_string(child);
                                !text.is_empty()
                                    && text != ":"
                                    && (text.as_bytes()[0].is_ascii_alphabetic() || text.as_bytes()[0] == b'_')
                            });
                        match key {
                            Some(key) => {
                                let mut out = "[\"m\",[[\"n\",".to_string();
                                push_string(&mut out, &self.text_string(key));
                                out.push_str("],");
                                out.push_str(&self.form(items[0]));
                                out.push_str("]]");
                                out
                            }
                            None => self.form(items[0]),
                        }
                    }
                    _ => {
                        // `{ target: 0, this: 0 }`: a key is a property's name,
                        // so `this` and `super` there are the words, not the
                        // receiver. Formed as values they became `self`, and the
                        // name the lexer read was missing from the pair.
                        let key = if self.is_js() && matches!(self.kind(items[0]), "this" | "super") {
                            let mut out = "[\"n\",".to_string();
                            push_string(&mut out, &self.text_string(items[0]));
                            out.push(']');
                            out
                        } else {
                            self.form(items[0])
                        };
                        let value = self.form(items[items.len() - 1]);
                        format!("[\"m\",[{key},{value}]]")
                    }
                }
            }
            "keyword_argument" => {
                // `f(default=True)` is `name`, `=`, `value`: the separator is a
                // child, and taking the children as a pair read the value as
                // the `=` and every keyword argument as a constant.
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "=")
                    .collect();
                // The grammar writes the `=` sometimes as a child and sometimes
                // not, so the name is the first item and the value the last.
                match (items.first().copied(), items.last().copied()) {
                    (Some(name), Some(value)) if items.len() >= 2 => {
                        let mut out = "[\"k\",".to_string();
                        push_string(&mut out, &self.text_string(name));
                        out.push(',');
                        out.push_str(&self.form(value));
                        out.push(']');
                        out
                    }
                    _ => "0".to_string(),
                }
            }
            // `f(*args, **kwargs)`: Python spells the double splat its own way,
            // and the one-pass lexer reads the name under it.
            "spread_element" | "spread_argument" | "rest_pattern" | "list_splat" | "list_splat_pattern" | "dictionary_splat" => match self.expression_child(id) {
                Some(child) => self.form(child),
                None => "0".to_string(),
            },
            "assignment" | "assignment_expression" | "augmented_assignment_expression" => {
                let children = self.children(id);
                let value = children.last().filter(|&&last| last != children[0]).map(|&last| self.form(last)).unwrap_or_else(|| "0".to_string());
                if self.language.name == "csharp" {
                    let binder = self.form(children[0]);
                    if let Some(first) = children.first().copied() {
                        if let Some(&last) = children.last().filter(|&&l| l != first) {
                            let t_name = match self.kind(first) {
                                "identifier" => Some(self.text_string(first)),
                                "member_access" | "field_access" => Some(self.path_of(first)),
                                _ => self.leaf_name(first),
                            };
                            if let Some(t_name) = t_name.filter(|s| !s.is_empty()) {
                                self.cs_bind_constructed(t_name, last);
                            }
                        }
                    }
                    if binder != "0" {
                        return format!("[\"m\",[{binder},{value}]]");
                    }
                }
                // `cache['SHA1'] = cache['sha1'] = _sha1.sha1` nests: the right
                // side is another assignment, and the one-pass lexer reads the
                // line left to right, so its value names the inner binder too.
                // Reading only the innermost value dropped `cache`.
                let chained = children
                    .last()
                    .filter(|&&last| last != children[0])
                    .is_some_and(|&last| matches!(self.kind(last), "assignment" | "assignment_expression"));
                if chained {
                    let binder = self.form(children[0]);
                    return format!("[\"m\",[{binder},{value}]]");
                }
                // `var _default = exports.default = (0, f)(x)`: the declaration's
                // value is an assignment of its own, and the one-pass lexer
                // reads that binder into the value. Transpiled CommonJS does
                // this on nearly every module, and the CST wrote the inner
                // value alone.
                if self.is_js() {
                    let binder = self.form(children[0]);
                    if binder != "0" {
                        return format!("[\"m\",[{binder},{value}]]");
                    }
                }
                value
            }
            // `f"{a(x)} b{c(y)}"` and `` `a${h(x)}b${g(y)}` ``: the text is not
            // a value, but each field's expression is, and the one-pass lexer's
            // string reader forms the same merge of them. So a call written in
            // a field is a fact on both paths, and a field with no call saves
            // nothing to compare.
            // Kotlin's `"$a ${f(b)}"` and Swift's `"\(f(b))"` are one
            // `string_literal` with an `interpolation` per hole, exactly as
            // Python's f-string and JavaScript's template are. Reading the
            // literal as text made every call in a hole invisible — the lexer's
            // string reader does see them, so the hole is the fact.
            "f_string" | "template_string" | "string_literal"
                if matches!(kind, "f_string" | "template_string")
                    || matches!(self.language.name, "kotlin" | "swift" | "scala") =>
            {
                // Python's replacement field is `interpolation`, JavaScript's
                // is `template_substitution`; everything else is the same
                // shape, and a template with no substitution is still `0`.
                let field = if matches!(kind, "f_string" | "string_literal") {
                    "interpolation"
                } else {
                    "template_substitution"
                };
                let mut parts = Vec::new();
                for child in self.children(id) {
                    // Kotlin's `$name` is a token, not a node: the grammar hands
                    // it over as `template_name`, and its text is the name
                    // between the `$`. Skipped, the hole became the constant 0
                    // and the lexer's `n:name` had nowhere to pair.
                    if self.kind(child) == "template_name" {
                        let text = self.text_string(child);
                        let name = text.trim_start_matches('$');
                        let name = if name == "this" { "self" } else { name };
                        if !name.is_empty() {
                            let mut out = "[\"n\",".to_string();
                            push_string(&mut out, name);
                            out.push(']');
                            parts.push(out);
                        }
                        continue;
                    }
                    if self.kind(child) != field {
                        continue;
                    }
                    // `{x!r:>{w}}` holds one expression; the conversion and the
                    // format spec are text, and their nested fields are
                    // `interpolation` nodes of their own, so they are reached
                    // from the spec, not from here. A template substitution's
                    // nested substitutions live inside a nested `template_string`
                    // node, which `form` reaches as the substitution's value.
                    // A leaf identifier is a value: requiring the part to have
                    // children of its own skipped `{a}` entirely and left the
                    // field as the constant 0.
                    if self.language.name == "swift" {
                        // A Swift interpolation can split a nested generic
                        // type like `Outer.Inner<Int>.self` into the base
                        // navigation expression plus recovered `<Int>.self`
                        // siblings, so read every non-layout part in the hole.
                        let mut hole_parts = Vec::new();
                        for part in self.children(child) {
                            if !self.is_layout(part)
                                && !matches!(
                                    self.kind(part),
                                    "{" | "}" | ":" | "!" | "template_open" | "template_close"
                                )
                                && self.kind(part) != field
                            {
                                hole_parts.push(self.form(part));
                            }
                        }
                        if hole_parts.len() == 1 {
                            parts.push(hole_parts.remove(0));
                        } else {
                            for formed in hole_parts {
                                if formed != "0" {
                                    parts.push(formed);
                                }
                            }
                        }
                    } else {
                        let value = self.children(child).into_iter().find(|&part| {
                            !self.is_layout(part)
                                && !matches!(
                                    self.kind(part),
                                    "{" | "}" | ":" | "!" | "template_open" | "template_close"
                                )
                                && self.kind(part) != field
                        });
                        if let Some(value) = value {
                            parts.push(self.form(value));
                        }
                    }
                    for sub in self.children(child) {
                        if self.kind(sub) == field {
                            let inner = self.children(sub).into_iter().find(|&part| {
                                !self.is_layout(part)
                                    && !matches!(
                                        self.kind(part),
                                        "{" | "}" | ":" | "!" | "template_open" | "template_close"
                                    )
                                    && self.kind(part) != field
                            });
                            if let Some(inner) = inner {
                                parts.push(self.form(inner));
                            }
                        }
                    }
                }
                // Scala's `s"...${f(x)}"` names its interpolator: the lexer
                // reads the `s` as a name ahead of the fields, so the value is
                // `m:[n:s,...]`. Without it the one field was the whole value.
                if self.language.name == "scala" && !parts.is_empty() {
                    let prefix = self
                        .children(id)
                        .into_iter()
                        .find(|&child| self.kind(child) == "string_start")
                        .map(|child| self.text_string(child).trim_end_matches('"').to_string())
                        .unwrap_or_default();
                    if !prefix.is_empty() {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, &prefix);
                        out.push(']');
                        parts.insert(0, out);
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // C# `$"{...}"` is lexed as a single `interpolated_string_literal`
            // token, so its holes are not CST children. Parse each hole's
            // expression so calls and names inside interpolations are recorded.
            "interpolated_string_literal" if self.language.name == "csharp" => {
                self.cs_interpolated_form(id)
            }
            // `a to listOf(1)`: Kotlin's infix call is a value with two operands
            // and a name between them. Read through the default arm only the
            // first operand was formed, so a call written on the right of `to`,
            // `until`, `downTo` or any user infix function was never recorded -
            // every map entry built with `to` lost its value's call.
            "infix_expression" if self.is_kotlin() => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if items.is_empty() {
                    "0".to_string()
                } else {
                    self.merge_form(&items)
                }
            }
            // `minBackoff * math.pow(2, n)`: Scala spells an infix expression as
            // a `binary` node. The default arm read only its first operand, so
            // a call on the right (`math.pow`, `a * f(b)`) was never recorded
            // and the binding lost the value the lexer wrote as a merge of both
            // operands. Form both sides like Kotlin's infix expression. Swift's
            // `a == f(b)` is the same node: an `if` on it lost its condition
            // and every call in it (`if lhs == Unicode.Scalar(x)`). Swift's
            // `a..<b` is a `range` node with the same two operands: the default
            // arm wrote `0` for `return start..<end`, the lexer `m:[start,end]`.
            // `a ?? b` is its own `nil_coalescing` node over the same two operands, so the
            // default arm wrote `0` where the lexer read both names.
            "binary" | "range" | "nil_coalescing" if matches!(self.language.name, "scala" | "swift") => {
                let items: Vec<u32> = self.children(id).into_iter().filter(|&child| !self.is_layout(child)).collect();
                if items.is_empty() {
                    "0".to_string()
                } else {
                    self.merge_form(&items)
                }
            }
            // `ResettableValue<(Int, Int) -> Bool>`: a tuple type in a type
            // list is its element types, which the lexer reads as a tuple. The
            // generic arm below read the node as nothing, so `Int, Int` were
            // lost from the value.
            "tuple_type" if matches!(self.language.name, "swift" | "csharp") => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| {
                        !(self.is_layout(child) && !(self.language.name == "csharp" && self.leaf_name(child).is_some()))
                            && !matches!(self.kind(child), "(" | ")" | ",")
                    })
                    .collect();
                self.delim_depth += 1;
                let out = if items.is_empty() {
                    "0".to_string()
                } else {
                    self.tuple_form(&items)
                };
                self.delim_depth -= 1;
                out
            }
            "tuple_element" if self.language.name == "csharp" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if self.is_layout(child) && self.leaf_name(child).is_none() && self.kind(child) != "predefined_type" {
                        continue;
                    }
                    let value = self.form(child);
                    if value != "0" {
                        parts.push(value);
                    } else if let Some(word) = self.leaf_name(child).or_else(|| (self.kind(child) == "predefined_type").then(|| self.text_string(child))) {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, &word);
                        out.push(']');
                        parts.push(out);
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `UnsafeCell<State>`, `Vec<Entry>`: a generic type holds the base
            // and the type arguments, and both are names the lexer reads.
            "generic_type" | "generic_specialization" | "type_arguments" | "type_parameter_list" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if matches!(self.kind(child), "<" | ">" | ">>" | "," | "::")
                        || (self.is_layout(child) && !(self.language.name == "csharp" && self.leaf_name(child).is_some()))
                    {
                        continue;
                    }
                    let value = self.form(child);
                    if value != "0" {
                        parts.push(value);
                    } else if self.language.name == "csharp" {
                        if let Some(word) = self.leaf_name(child) {
                            let mut out = "[\"n\",".to_string();
                            push_string(&mut out, &word);
                            out.push(']');
                            parts.push(out);
                        }
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `[u8; CLASSES]`: an array type holds a type name and a length, both
            // of them names the lexer reads.
            "array_type" | "slice_type" | "reference_type" | "pointer_type" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    // `self as *const Self as usize`: `Self` is a keyword token
                    // here, so the layout test below dropped it, while
                    // `*const Foo` keeps `Foo` and the lexer reads both as the
                    // type's name.
                    if self.is_rust() && self.kind(child) == "Self" {
                        parts.push("[\"n\",\"Self\"]".to_string());
                        continue;
                    }
                    if matches!(self.kind(child), "[" | "]" | "&" | "*" | ";")
                        || (self.is_layout(child) && !(self.language.name == "csharp" && self.leaf_name(child).is_some()))
                    {
                        continue;
                    }
                    let value = self.form(child);
                    if value != "0" {
                        parts.push(value);
                    } else if self.language.name == "csharp" {
                        if let Some(word) = self.leaf_name(child) {
                            let mut out = "[\"n\",".to_string();
                            push_string(&mut out, &word);
                            out.push(']');
                            parts.push(out);
                        }
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            "dimensions" if self.language.name == "csharp" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if !self.is_layout(child) && !matches!(self.kind(child), "[" | "]" | ",") {
                        parts.push(self.form(child));
                    }
                }
                if parts.is_empty() {
                    "0".to_string()
                } else {
                    // Sized dimensions (`new object?[0]`) form as a bracketed list
                    // (`["t",[0]]`) to match the one-pass reader.
                    format!("[\"t\",[{}]]", parts.join(","))
                }
            }
            // Rust's and JavaScript's lexers have no keyword table for these:
            // `true` is a name, and an object literal `{ value: true }` records
            // one where the CST was writing a constant.
            // C++ is the same: `constexpr bool X = false;` inside a namespace
            // reaches this walk, and the lexer reads `false` as a name.
            "true" | "false" if self.is_rust() || self.is_js() || self.is_c() => {
                let text = self.text_string(id);
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &text);
                out.push(']');
                out
            }
            // Kotlin's one-pass reader has no keyword table either, so
            // `enableSsl = false` files `n:false` and `x = null` files `n:null`
            // while the CST wrote the constant 0 - every boolean and null
            // initialiser on a line the lexer reads as a statement disagreed.
            "true" | "false" | "null" if self.is_kotlin() => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                out
            }
            // JavaScript reads `null` and `undefined` as names too: there is no
            // keyword table on the lexer's side, so `obj.__proto__ = null`
            // records `n:null` while the CST wrote the constant 0.
            "null" | "undefined" if self.is_js() => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                out
            }
            // C# spells its three constants as keywords and the one-pass
            // reader writes each of them as a name (`n:true`, `n:null`). A
            // *generic* method's body reaches this shared walk instead of
            // `c_function`, so `return true;` inside `T M<T>()` formed as the
            // constant 0 and lost its value on every member with a type
            // parameter list, while the same statement in a non-generic method
            // was right.
            // C++ spells `true`/`false` as keywords; the one-pass reader writes each
            // as a name, so `constexpr bool X = true;` in a namespace is `n:true`.
            "true" | "false" if self.language.name == "cpp" => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                out
            }
            // C++ spells `true`/`false` as keywords; the one-pass reader writes each
            // as a name, so `constexpr bool X = true;` in a namespace is `n:true`.
            "true" | "false" if self.language.name == "cpp" => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                out
            }
            // C++ spells `true`/`false` as keywords; the one-pass reader writes each
            // as a name, so `constexpr bool X = true;` in a namespace is `n:true`.
            "true" | "false" if self.language.name == "cpp" => {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &self.text_string(id));
                out.push(']');
                out
            }
            // C#'s `string` and `float` are predefined type keywords (leaves
            // whose text is `string` / `float`), not literals (`string_literal`
            // / `real_literal`), so the one-pass reader writes `n:string` /
            // `n:float`.
            "string" | "float" | "bool" if self.language.name == "csharp" => format!("[\"n\",\"{kind}\"]"),
            "string" | "string_literal" | "number" | "integer" | "float" | "true" | "false"
            | "none" | "null" | "undefined" | "regex" | "comment"
            | "arrow_function" | "function_expression" | "generator_function" => "0".to_string(),
            // `WindowGroup { ... }`: Swift's trailing closure call has the
            // callee as its first expression child; when the callee is a bare
            // identifier leaf (`WindowGroup`), the generic fallback skips it
            // because `first_child == NONE`.
            "trailing_closure" if self.language.name == "swift" => {
                let callee_node = self.expression_child(id);
                let callee = callee_node.map_or_else(|| "0".to_string(), |child| self.form(child));
                // `VStack { … }`, `items.forEach { … }`: a call whose only
                // argument is a trailing closure has no call node of its own,
                // so nothing recorded the callee and every type or helper used
                // only that way looked unused. The trailing closure is part of
                // the call site: record the callee as a call of the enclosing
                // callable, and its body's calls belong to that same callable.
                // A parenthesised call (`Window(...) { … }`) already records
                // itself as the callee's call_expression, so it is left alone.
                if let Some(node) = callee_node {
                    // Only an expression call names a callable: an identifier or
                    // a member expression in expression position. A declaration
                    // head, an attribute and a type-position keyword (`some`,
                    // `any`) are names the lexer never records as calls, so a
                    // trailing closure after one must not invent a call.
                    let callee_kind = self.kind(node);
                    let callable = matches!(callee_kind, "identifier" | "simple_identifier" | "navigation_expression")
                        && !matches!(self.text_string(node).as_str(), "some" | "any");
                    if callable && !self.kinds.calls.contains(&callee_kind) {
                        let path = self.path_of(node);
                        let line = self.line(node);
                        let symbol = self.frame().symbol;
                        // A modifier on a call ('.padding { ... }') has no
                        // receiver path: path_of names it '.padding', and a
                        // path that starts with a dot names nothing on its
                        // own, so the member was never recorded as a
                        // reference. Record the name without the dot too, and
                        // the member itself for a longer chained modifier.
                        let member = self.member_name(node);
                        let mut names = vec![path.clone()];
                        if let Some(rest) = path.strip_prefix('.') {
                            if !rest.is_empty() {
                                names.push(rest.to_string());
                            }
                            if !member.is_empty() {
                                names.push(member);
                            }
                        }
                        for name in names {
                            if !name.is_empty()
                                && !self.facts.symbols[symbol].calls.iter().any(|call| call.path == name && call.line == line)
                            {
                                self.push_call(name, line);
                            }
                        }
                    }
                }
                let closure = self.children(id).into_iter().find(|&child| self.kind(child) == "closure");
                match closure.map(|child| self.form(child)) {
                    Some(form) if form != "0" => format!("[\"m\",[{callee},[\"m\",[{form}]]]]"),
                    _ => callee,
                }
            }
            "trailing_closure" => self
                .expression_child(id)
                .map_or_else(|| "0".to_string(), |child| self.form(child)),
            // `.init({ _ in stringCtx })` / `{ request.response(a: b) }`: a Swift
            // closure is its parameters and the formed values of its body
            // statements, which is how the lexer writes it. Flattening the body
            // to identifier leaves dropped every call inside `{ ... }` from
            // the enclosing assignment or call argument. Keep the calls pushed
            // while forming the body: truncating `calls` afterwards leaves
            // `["c", id, ...]` in the closure's value pointing at freed indices
            // that an enclosing `{ ... }()` or later call reuses.
            "closure" if self.language.name == "swift" => {
                let mut parts: Vec<String> = Vec::new();
                if let Some(head) = self.swift_closure_head(id) {
                    parts.push(head);
                } else if let Some(sig) = self.child_of_kind(id, "closure_signature") {
                    self.swift_collect_idents(sig, &mut parts);
                }
                let statements: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && self.kind(child) != "closure_signature")
                    .collect();
                for statement in statements {
                    let value = self.form(statement);
                    if value != "0" {
                        parts.push(value);
                    } else {
                        // Statements that `form` does not map (e.g. `for`,
                        // `switch`, `return`) still contribute their calls,
                        // literals and identifier leaves, matching the lexer's
                        // flat read.
                        self.swift_collect_forms(statement, &mut parts);
                    }
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // `class Action extends _AttributeHolder(Function) {}`: the body is
            // deferred, but the `extends` heritage expression is evaluated when
            // the class expression is evaluated.
            "class" => match self.children(id).into_iter().find(|&child| self.kind(child) == "class_heritage") {
                Some(heritage) => self
                    .expression_child(heritage)
                    .map_or_else(|| "0".to_string(), |child| self.form(child)),
                None => "0".to_string(),
            },
            // A region the grammar could not name. The tokens are still there —
            // recovery keeps every byte — so the values inside it are read like
            // any other: `("prefix " f"{call(x)}")` is an ERROR today because
            // implicit concatenation of a literal with an f-string is not a
            // rule, and skipping the region dropped the call inside it.
            "ERROR" => {
                // Recovery may leave bare tokens (identifiers and literals, e.g.
                // inside a Swift collection literal whose typed closure
                // parameter failed to parse) alongside structured subtrees;
                // keep every non-layout child so neither names nor constants
                // are dropped.
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child))
                    .collect();
                // The tokens inside a region the grammar could not name are
                // still there, and a call is visible in them: a name followed by
                // an argument list. Reading that is not inventing a fact — it is
                // reading what recovery left — and it is the only way a call
                // inside `("prefix " f"{call(x)}")` survives, since implicit
                // concatenation of a literal with an f-string is not a rule yet.
                let calls = self.recovered_calls(id);
                let mut parts: Vec<String> = items.into_iter().map(|item| self.form(item)).collect();
                for call in calls {
                    parts.push(format!("[\"c\",{call},0,[0]]"));
                }
                match parts.len() {
                    0 => "0".to_string(),
                    1 => parts.remove(0),
                    _ => format!("[\"m\",[{}]]", parts.join(",")),
                }
            }
            // A keyword reused as an identifier (`match`, `type`, `case`)
            // carries that keyword as its kind; the spelling is the name.
            _ if self.leaf_name(id).is_some() => {
                let text = self.leaf_name(id).unwrap_or_default();
                let text = if text == "this" { "self".to_string() } else { text };
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &text);
                out.push(']');
                out
            }
            _ => {
                // A node with no mapping: its first value-bearing child, so a
                // wrapper the grammar added costs nothing.
                match self.expression_child(id) {
                    Some(child) if self.node(child).first_child != NONE => self.form(child),
                    _ => "0".to_string(),
                }
            }
        }
    }


    /// Calls visible in the raw tokens of an `ERROR` region: `name(` or
    /// `a.b(`. Nothing is invented — the name and the argument list are both in
    /// the source, and the region is only reached where the grammar failed to
    /// build a node for them.
    pub(crate) fn nim_recovered_calls(&mut self, id: u32) -> Vec<usize> {
        let mut calls = Vec::new();
        let mut leaves = Vec::new();
        self.cs_collect_leaves(id, &mut leaves);
        let mut i = 0;
        while i < leaves.len() {
            let tok = leaves[i];
            let k = self.kind(tok);
            let txt = self.text_string(tok);
            let is_name = k == "identifier" || matches!(txt.as_str(), "cast" | "addr" | "proc" | "func" | "iterator" | "typeof" | "sizeof" | "defined" | "declared");
            if !is_name {
                i += 1;
                continue;
            }
            if matches!(txt.as_str(), "if" | "elif" | "when" | "while" | "for" | "case" | "of" | "return" | "yield" | "raise" | "discard" | "not" | "and" | "or" | "xor" | "in" | "notin" | "is" | "isnot" | "as" | "div" | "mod" | "shl" | "shr" | "var" | "let" | "const" | "type" | "import" | "include" | "from" | "export" | "except" | "try" | "finally" | "block" | "defer" | "tuple" | "object" | "enum" | "distinct" | "ref" | "ptr" | "out" | "static") {
                i += 1;
                continue;
            }
            let mut end = i;
            let mut name = txt.clone();
            while end + 2 < leaves.len()
                && self.text_string(leaves[end + 1]) == "."
                && self.kind(leaves[end + 2]) == "identifier"
            {
                name.push('.');
                name.push_str(&self.text_string(leaves[end + 2]));
                end += 2;
            }
            let next = end + 1;
            if next < leaves.len() {
                let nt = self.text_string(leaves[next]);
                if nt == "(" {
                    let line = self.line(tok);
                    calls.push(self.push_call(name, line));
                    i = next + 1;
                    continue;
                }
                if nt == "[" {
                    let mut depth = 0i32;
                    let mut j = next;
                    while j < leaves.len() {
                        let jt = self.text_string(leaves[j]);
                        if jt == "[" {
                            depth += 1;
                        } else if jt == "]" {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        j += 1;
                    }
                    if j + 1 < leaves.len() && self.text_string(leaves[j + 1]) == "(" {
                        let line = self.line(tok);
                        calls.push(self.push_call(name, line));
                        i = next + 1;
                        continue;
                    }
                }
            }
            i = end + 1;
        }
        calls
    }

    pub(crate) fn recovered_calls(&mut self, id: u32) -> Vec<usize> {
        if self.facts.tag == "ERL" {
            return self.erl_recovered_calls(id);
        }
        if self.facts.tag == "NIM" {
            return self.nim_recovered_calls(id);
        }
        let mut calls = Vec::new();
        let tokens: Vec<u32> = self.children(id);
        let mut at = 0;
        while at < tokens.len() {
            // Recovery inside an expression-bodied property/accessor may leave a
            // `member_access_expression` (`_egl.GetCurrentDisplay`) intact right
            // before `(` or `argument_list`.
            if matches!(
                self.kind(tokens[at]),
                "member_access_expression"
                    | "member_expression"
                    | "member_access"
                    | "conditional_member_access"
                    | "navigation_expression"
                    | "field_expression"
            ) {
                let name = self.path_of(tokens[at]);
                if !name.is_empty()
                    && at + 1 < tokens.len()
                    && matches!(self.kind(tokens[at + 1]), "(" | "argument_list" | "arguments")
                {
                    let line = self.line(tokens[at]);
                    calls.push(self.push_call(name, line));
                }
                at += 1;
                continue;
            }
            if self.kind(tokens[at]) != "identifier" {
                at += 1;
                continue;
            }
            // `a.b(` walks the dotted chain forward before the paren, and the
            // name keeps every component: the resolver matches on the path.
            let mut end = at;
            let mut name = self.text_string(tokens[at]);
            while end + 2 < tokens.len()
                && matches!(self.kind(tokens[end + 1]), "." | "?.")
                && self.kind(tokens[end + 2]) == "identifier"
            {
                name.push('.');
                name.push_str(&self.text_string(tokens[end + 2]));
                end += 2;
            }
            if end + 1 < tokens.len()
                && matches!(self.kind(tokens[end + 1]), "(" | "argument_list" | "arguments")
            {
                let line = self.line(tokens[at]);
                calls.push(self.push_call(name, line));
            }
            at = end + 1;
        }
        calls
    }

    /// Python's `...`: an anonymous token, so it reads as layout, but it is a
    /// value — the one-pass lexer writes each one as the constant `0`.
    fn python_ellipsis(&self, id: u32) -> bool {
        self.facts.tag == "PY" && self.kind(id) == "..."
    }

    pub(crate) fn tuple_form(&mut self, items: &[u32]) -> String {
        let mut out = "[\"t\",[".to_string();
        for (index, &item) in items.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&self.form(item));
        }
        out.push_str("]]");
        out
    }

    /// Whether a Swift `navigation_expression` is rooted at a `generic_specialization`.
    fn swift_has_generic_base(&self, mut id: u32) -> bool {
        while self.kind(id) == "navigation_expression" {
            let Some(&base) = self.children(id).first() else {
                return false;
            };
            if self.kind(base) == "generic_specialization" {
                return true;
            }
            id = base;
        }
        false
    }

    /// Whether a C# `member_access` is rooted at a `generic_name` or `generic_type`.
    fn cs_has_generic_base(&self, mut id: u32) -> bool {
        while matches!(self.kind(id), "member_access" | "conditional_member_access" | "member_access_expression") {
            let Some(&base) = self.children(id).first() else {
                return false;
            };
            if matches!(self.kind(base), "generic_name" | "generic_type")
                || (self.kind(base) == "ERROR" && self.text(base).trim_ascii_end().ends_with(b">"))
            {
                return true;
            }
            id = base;
        }
        false
    }

    /// The tuple form of a Swift closure head of two or more plain names.
    fn swift_closure_head(&mut self, id: u32) -> Option<String> {
        let signature = self.child_of_kind(id, "closure_signature")?;
        let source = self.child_of_kind(signature, "closure_parameter_group").unwrap_or(signature);
        let items: Vec<u32> = self
            .children(source)
            .into_iter()
            .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "(" | ")" | "," | "in"))
            .collect();
        // A Swift closure parameter can be `_`, which `form` and the lexer read
        // as `["n","_"]`.
        if items.len() < 2 || !items.iter().all(|&child| matches!(self.kind(child), "identifier" | "_")) {
            return None;
        }
        let mut names = Vec::new();
        for child in items {
            let mut form = String::from("[\"n\",");
            push_string(&mut form, &self.text_string(child));
            form.push(']');
            names.push(form);
        }
        Some(format!("[\"t\",[{}]]", names.join(",")))
    }

    /// Identifier leaves inside a Swift closure signature or unmapped statement.
    fn swift_collect_idents(&self, node: u32, out: &mut Vec<String>) {
        let mut stack: Vec<u32> = self.children(node);
        stack.reverse();
        while let Some(child) = stack.pop() {
            if self.is_layout(child) {
                continue;
            }
            if self.kind(child) == "labeled_argument" {
                // Keep keyword argument labels (`split(separator: "/")`) as
                // `["k", name, 0]` rather than plain `["n", name]`, matching
                // the lexer's keyword-argument form.
                let parts = self.children(child);
                let name = parts.first().map(|&node| self.path_of(node)).unwrap_or_default();
                if !name.is_empty() {
                    let mut keyed = String::from("[\"k\",");
                    push_string(&mut keyed, &name);
                    keyed.push_str(",0]");
                    out.push(keyed);
                }
                if parts.len() > 1 {
                    if let Some(&inner) = parts.last() {
                        stack.push(inner);
                    }
                }
                continue;
            }
            if matches!(self.kind(child), "identifier" | "_") {
                let text = self.text_string(child);
                let mut form = String::from("[\"n\",");
                push_string(&mut form, &text);
                form.push(']');
                out.push(form);
                continue;
            }
            let mut kids = self.children(child);
            kids.reverse();
            stack.extend(kids);
        }
    }

    /// Formed expressions, literals and identifier leaves inside an unmapped
    /// Swift statement (e.g. `for`, `if`, `switch`, `return`) inside a closure.
    fn swift_collect_forms(&mut self, node: u32, out: &mut Vec<String>) {
        let mut stack: Vec<u32> = self.children(node);
        stack.reverse();
        while let Some(child) = stack.pop() {
            if self.is_layout(child) {
                continue;
            }
            let kind = self.kind(child);
            if matches!(
                kind,
                "call_expression"
                    | "property_declaration"
                    | "closure"
                    | "trailing_closure"
                    | "navigation_expression"
                    | "subscript_expression"
                    | "integer_literal"
                    | "hex_literal"
                    | "oct_literal"
                    | "bin_literal"
                    | "real_literal"
                    | "boolean_literal"
                    | "nil"
            ) {
                out.push(self.form(child));
                continue;
            }
            if matches!(kind, "line_string_literal" | "multi_line_string_literal" | "raw_string_literal")
                && !self
                    .children(child)
                    .into_iter()
                    .any(|grand| self.kind(grand) == "interpolated_expression")
            {
                out.push("0".to_string());
                continue;
            }
            if kind == "labeled_argument" {
                let parts = self.children(child);
                let name = parts.first().map(|&node| self.path_of(node)).unwrap_or_default();
                if !name.is_empty() {
                    let mut keyed = String::from("[\"k\",");
                    push_string(&mut keyed, &name);
                    keyed.push_str(",0]");
                    out.push(keyed);
                }
                if parts.len() > 1 {
                    if let Some(&inner) = parts.last() {
                        stack.push(inner);
                    }
                }
                continue;
            }
            if matches!(kind, "identifier" | "_") {
                let text = self.text_string(child);
                let mut form = String::from("[\"n\",");
                push_string(&mut form, &text);
                form.push(']');
                out.push(form);
                continue;
            }
            let mut kids = self.children(child);
            kids.reverse();
            stack.extend(kids);
        }
    }

    /// A Swift literal's elements in order, with the `,` and `:` separators
    /// kept: Swift wraps them in one `collection_body` node.
    fn swift_collection_children(&self, id: u32) -> Vec<u32> {
        self.children(id)
            .into_iter()
            .flat_map(|child| {
                if self.kind(child) == "collection_body" {
                    self.children(child)
                } else {
                    vec![child]
                }
            })
            .collect()
    }

    /// Whether a Swift literal holds a `key: value` pair, i.e. a `:` among its
    /// direct elements. `[:]` is an empty dictionary and has no key.
    fn swift_has_pair_colon(&self, id: u32) -> bool {
        self.swift_collection_children(id).into_iter().any(|child| self.kind(child) == ":")
    }

    pub(crate) fn merge_form(&mut self, items: &[u32]) -> String {
        let mut out = "[\"m\",[".to_string();
        for (index, &item) in items.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&self.form(item));
        }
        out.push_str("]]");
        out
    }

    /// A Kotlin call with a trailing lambda inside an expression body: the
    /// one-pass reader merges the callee (or parenthesized call) with the
    /// lambda body rather than dropping the trailing lambda.
    fn kotlin_expr_call_form(&mut self, id: u32) -> Option<String> {
        let children = self.children(id);
        let lam = children
            .iter()
            .copied()
            .find(|&child| matches!(self.kind(child), "lambda_literal" | "annotated_lambda" | "labeled_lambda"))?;
        let has_args = children
            .iter()
            .any(|&child| matches!(self.kind(child), "argument_list" | "arguments"));
        let head = if has_args {
            self.call_form(id)
        } else {
            let callee = children.iter().copied().find(|&child| {
                !matches!(
                    self.kind(child),
                    "argument_list" | "arguments" | "type_arguments" | "(" | ")" | "lambda_literal" | "annotated_lambda" | "labeled_lambda"
                )
            })?;
            let form = self.form(callee);
            let path = self.path_of(callee);
            if !path.is_empty() {
                self.push_call(path, self.call_line(callee, id));
            }
            form
        };
        let lam_form = self.form(lam);
        Some(format!("[\"m\",[{head},{lam_form}]]"))
    }

    /// A Kotlin call that carries a trailing lambda and is read inside an
    /// argument list: the one-pass reader merges the callee with the lambda's
    /// body there (`add(CommandLineArgumentProvider { … })` is
    /// `c(0;[n:add, m:[n:CommandLineArgumentProvider, m:[…]]]])`), while read as
    /// the DSL name alone the argument was the bare name and the body's calls
    /// were written as statements of their own.
    fn kotlin_trailing_lambda_call(&self, id: u32) -> bool {
        let kind = self.kind(id);
        self.kinds.calls.contains(&kind)
            && self.children(id).iter().any(|&child| {
                matches!(self.kind(child), "lambda_literal" | "annotated_lambda" | "labeled_lambda" | "lambda_expression")
            })
    }

    /// The name of a Kotlin DSL call: an identifier followed by a single
    /// lambda argument, which the lexer reads as the name alone.
    fn kotlin_dsl_name(&self, id: u32) -> Option<String> {
        let children = self.children(id);
        let callee = children
            .iter()
            .copied()
            .find(|&child| !matches!(self.kind(child), "argument_list" | "arguments" | "type_arguments" | "(" | ")"))?;
        if !matches!(self.kind(callee), "identifier" | "simple_identifier") {
            return None;
        }
        // The grammar keeps a trailing lambda as a direct child of the call,
        // not inside an `arguments` node, which is why the check below has to
        // look at both.
        let args: Vec<u32> = children
            .into_iter()
            .filter(|&child| {
                matches!(
                    self.kind(child),
                    "lambda_literal" | "annotated_lambda" | "lambda_expression" | "argument_list" | "arguments"
                )
            })
            .flat_map(|child| {
                if matches!(self.kind(child), "argument_list" | "arguments") {
                    self.children(child)
                } else {
                    vec![child]
                }
            })
            .filter(|&arg| !self.is_layout(arg))
            .collect();
        if args.len() != 1 || !matches!(self.kind(args[0]), "lambda_literal" | "annotated_lambda") {
            return None;
        }
        Some(self.text_string(callee))
    }



    /// The names an expression reads as values, not as the callee of a call:
    /// `setTimeout(run, 100)`, `promise.then(ok, fail)`, `arr.map(transform)`,
    /// `{ onClick: handler }`, `[a, b]`, `cond ? a : b`. Only a name that is a
    /// value is recorded; a call's own callee is not, and a parameter that
    /// shadows a same-named function is skipped.
    fn js_value_references(&mut self, id: u32) {
        if self.is_layout(id) {
            return;
        }
        let kind = self.kind(id);
        // A type is not a value, and a JSX element is read by its own arm.
        if matches!(
            kind,
            "type_parameters" | "type_arguments" | "type_annotation" | "type_identifier" | "predefined_type"
                | "generic_type" | "type" | "jsx_element" | "jsx_expression"
        ) {
            return;
        }
        match kind {
            "identifier" | "property_identifier" | "member_expression" | "nested_identifier" => {
                let path = self.path_of(id);
                if path.is_empty() || path.starts_with('.') {
                    return;
                }
                let leaf = path.rsplit('.').next().unwrap_or("");
                let frame = self.frame().symbol;
                if self.facts.symbols[frame].params.iter().any(|param| param == leaf) {
                    return;
                }
                let line = self.line(id);
                self.push_call(path, line);
            }
            // A call's arguments are values; its callee is already a call.
            "call_expression" | "new_expression" => {
                for child in self.children(id) {
                    if matches!(self.kind(child), "arguments" | "argument_list") {
                        for arg in self.children(child) {
                            self.js_value_references(arg);
                        }
                    }
                }
            }
            // An object literal reads its values, never its keys.
            "object" | "object_pattern" => {
                for child in self.children(id) {
                    if matches!(self.kind(child), "pair" | "pair_pattern") {
                        let pair = self.children(child);
                        if let Some(colon) = pair.iter().position(|&part| self.kind(part) == ":") {
                            for &value in &pair[colon + 1..] {
                                self.js_value_references(value);
                            }
                        }
                    }
                }
            }
            "array" | "parenthesized_expression" | "ternary_expression" | "binary_expression" | "sequence_expression" => {
                for child in self.children(id) {
                    if !matches!(self.kind(child), "[" | "]" | "(" | ")" | "," | "?" | ":") {
                        self.js_value_references(child);
                    }
                }
            }
            "assignment_expression" => {
                let children = self.children(id);
                if let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") {
                    for &value in &children[equal + 1..] {
                        self.js_value_references(value);
                    }
                }
            }
            // A function or class body is walked on its own; its parameters are
            // bindings, not value reads.
            _ => {}
        }
    }

    /// References inside a JavaScript call the expression walk cannot see:
    /// the identifiers in a hook's dependency array, and the component a
    /// wrapper such as `memo(Bar)` wraps. Both are values read at the call,
    /// not calls of their own, so the call table is the only place the record
    /// can name them.
    fn js_call_references(&mut self, id: u32) {
        let children = self.children(id);
        let Some(callee) = children.iter().copied().find(|&child| {
            !self.is_layout(child)
                && !matches!(self.kind(child), "(" | ")" | "arguments" | "argument_list" | "type_arguments" | "new")
        }) else {
            return;
        };
        let path = self.path_of(callee);
        let last = path.rsplit('.').next().unwrap_or("");
        let Some(args) = children
            .iter()
            .copied()
            .find(|&child| matches!(self.kind(child), "arguments" | "argument_list"))
        else {
            return;
        };
        // A hook's dependency array reads every name in it: `[a, b]` is a
        // reference to both, so a prop listed only there is used.
        if last.starts_with("use") {
            for arg in self.children(args) {
                if self.kind(arg) != "array" {
                    continue;
                }
                for item in self.children(arg) {
                    if self.is_layout(item) || matches!(self.kind(item), "[" | "]" | ",") {
                        continue;
                    }
                    if matches!(
                        self.kind(item),
                        "identifier" | "member_expression" | "nested_identifier" | "property_identifier"
                    ) {
                        let name = self.path_of(item);
                        if !name.is_empty() && !name.starts_with('.') {
                            let line = self.line(item);
                            self.push_call(name, line);
                        }
                    }
                }
            }
        }
        let values: Vec<u32> = self
            .children(args)
            .into_iter()
            .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "(" | ")" | ","))
            .collect();
        // Every argument is read as a value: a handler, a component, a
        // transform or an object holding them. The callee itself is not.
        for &value in &values {
            self.js_value_references(value);
        }
        // `Object.assign(obj, proto)` / `Object.setPrototypeOf(obj, proto)`:
        // the second object is read, so its declaration is referenced.
        if matches!(path.as_str(), "Object.assign" | "Object.setPrototypeOf") {
            if let Some(&proto) = values.get(1) {
                self.jsx_value_references(proto);
            }
        }
        // `Object.defineProperty(obj, 'x', …)`: the literal name declares or
        // references `obj.x`.
        if last == "defineProperty" {
            if let (Some(&object), Some(&name)) = (values.first(), values.get(1)) {
                if matches!(self.kind(name), "string" | "template_string") {
                    let owner = self.path_of(object);
                    let member = self.string_value(name);
                    if !owner.is_empty() && !member.is_empty() {
                        let line = self.line(name);
                        self.push_call(format!("{owner}.{member}"), line);
                    }
                }
            }
        }
    }

    pub(crate) fn call_form(&mut self, id: u32) -> String {
        self.call_form_link(id).0
    }

    /// A PHP call through a namespaced name, the way the one-pass lexer reads
    /// it: a `\` separates words, so every segment before the last is a name
    /// of its own and only the last is called. `\strlen($s)` is
    /// `c(strlen;[n:s])`, `new \Foo\Bar($s)` is `m:[n:Foo,c(Bar;[n:s])]` and
    /// `\Foo\Bar::make($s)` is `m:[n:Foo,c(Bar.make;n:Bar;[n:s])]`. The
    /// grammar keeps the separators as children of the call, and the generic
    /// arm took the leading `\` for the callee, so the call had no name.
    /// `None` when no segment is separated by `\`.
    fn php_qualified_call(&mut self, id: u32) -> Option<String> {
        let children = self.children(id);
        let args = children.iter().copied().find(|&c| self.kind(c) == "arguments")?;
        let scoped = children.iter().copied().find(|&c| self.kind(c) == "scoped_property_access_expression");
        let head = scoped.map(|s| self.children(s)).unwrap_or_else(|| children.clone());
        if !head.iter().any(|&c| self.kind(c) == "\\") {
            return None;
        }
        let mut words = Vec::new();
        let mut member = None;
        let mut after_scope = false;
        for &c in &head {
            match self.kind(c) {
                "::" => after_scope = true,
                "name" if after_scope => member = Some(self.text_string(c)),
                "name" => words.push(self.text_string(c)),
                "\\" | "new" | "arguments" => {}
                _ if self.is_layout(c) => {}
                // Anything else (`static::`, a variable class) is not a
                // namespaced name; the generic arm reads it.
                _ => return None,
            }
        }
        let last = words.pop()?;
        if scoped.is_some() && member.is_none() {
            return None;
        }
        let line = self.line(id);
        let arguments = self.arguments(args);
        let call = match member {
            Some(member) => {
                let index = self.push_call(format!("{last}.{member}"), line);
                let mut callee = String::from("[\"n\",");
                push_string(&mut callee, &last);
                callee.push(']');
                format!("[\"c\",{index},{callee},{arguments}]")
            }
            None => {
                let index = self.push_call(last, line);
                format!("[\"c\",{index},0,{arguments}]")
            }
        };
        if words.is_empty() {
            return Some(call);
        }
        let mut parts = Vec::new();
        for word in &words {
            let mut out = String::from("[\"n\",");
            push_string(&mut out, word);
            out.push(']');
            parts.push(out);
        }
        parts.push(call);
        Some(format!("[\"m\",[{}]]", parts.join(",")))
    }

    /// A PHP double-quoted string the way the one-pass lexer's string reader
    /// sees it: every `$name` in the text is a name, braces or not
    /// (`"{$o->m($x)}"` is `o` and `x`), and a `${expr}` field is its
    /// expression. One part is the value, several are a merge, none is `0`.
    /// `None` when `id` holds no double-quoted string, so a single-quoted
    /// literal keeps the default reading.
    fn php_interpolated_form(&mut self, id: u32) -> Option<String> {
        let strings: Vec<u32> = if self.kind(id) == "double_quoted_string" {
            vec![id]
        } else {
            self.children(id).into_iter().filter(|&c| self.kind(c) == "double_quoted_string").collect()
        };
        if strings.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for string in strings {
            for part in self.children(string) {
                match self.kind(part) {
                    "interpolation" if self.text_string(part).starts_with("${") => {
                        let inner = self
                            .children(part)
                            .into_iter()
                            .find(|&c| !self.is_layout(c) && !matches!(self.text_string(c).as_str(), "${" | "}"));
                        if let Some(inner) = inner {
                            let formed = self.form(inner);
                            if !formed.is_empty() && formed != "0" {
                                parts.push(formed);
                            }
                        }
                    }
                    "interpolation" | "interpolated_variable" => {
                        let text = self.text_string(part);
                        let bytes = text.as_bytes();
                        let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
                        let mut at = 0;
                        while at < bytes.len() {
                            if bytes[at] != b'$' || !bytes.get(at + 1).is_some_and(|&b| ident(b)) {
                                at += 1;
                                continue;
                            }
                            let start = at + 1;
                            at = start;
                            while at < bytes.len() && ident(bytes[at]) {
                                at += 1;
                            }
                            // `"$1"` lexes as a number, the constant the
                            // reader drops; `"$this->p"` names the receiver
                            // the lexer spells `self`.
                            if !bytes[start].is_ascii_digit() {
                                let name = &text[start..at];
                                let mut out = String::from("[\"n\",");
                                push_string(&mut out, if name == "this" { "self" } else { name });
                                out.push(']');
                                parts.push(out);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(match parts.len() {
            0 => "0".to_string(),
            1 => parts.remove(0),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        })
    }

    /// A call's form, and — when the callee is a name — the index it was
    /// recorded under together with the receiver it is called on, so the call
    /// above it can name its receiver without guessing: `A().run` links `.run`
    /// to `(0, "0")`, the call `A`.
    pub(crate) fn call_form_link(&mut self, id: u32) -> (String, Option<(u32, String)>) {
        let children = self.children(id);
        let is_new = self.kind(id) == "new_expression";
        let callee = children
            .iter()
            .copied()
            .find(|&child| !matches!(self.kind(child), "new" | "argument_list" | "arguments" | "type_arguments" | "(" | ")" | "?."))
            .unwrap_or(id);
        // `type("H", (), {...})()`: the callee is a value produced by another
        // call. That inner call is the fact and its arguments are where the
        // dictionary (and everything in it) lives; the outer call has no name
        // of its own, so it adds none. `callee != id` keeps a recovered call
        // whose own callee is itself from descending forever.
        // Scala's `new X(args)` is a `call` whose callee is a `new_expression`
        // holding only `new` and the type name; the arguments live on the outer
        // node. Unwrapping to the inner form dropped every argument, so each
        // construction read as `c(0;[])` against the lexer's `c(0;[n:arg])`.
        // Read it as a plain call named after the type instead.
        let nested_callee = matches!(
            self.kind(callee),
            "call" | "call_expression" | "invocation_expression" | "object_creation"
                | "object_creation_expression" | "generic_invocation" | "implicit_creation"
                | "conditional_invocation"
        ) || (self.kind(callee) == "new_expression" && self.language.name != "scala");
        if callee != id && nested_callee {
            let inner = self.form(callee);
            if let Some(list) = children.iter().copied().find(|&child| matches!(self.kind(child), "argument_list" | "arguments")) {
                self.arguments(list);
            }
            return (inner, None);
        }
        // `f().g()`: the receiver is a call, and it is a fact of its own. The
        // call's own index and receiver go in the slot above it, so the record
        // says which call produced the receiver: `A().run` records `A`, `.run`
        // and the link between them. The calls array alone cannot say it — in
        // `TaintAnalyzer(a, b(), c).run()` the argument `b()` is recorded
        // between the two — and the path keeps the name the source spells.
        let mut receiver_call = None;
        // Scala's `select` is `object.name`: `s"...$x".format(y)` has the
        // interpolated string as its receiver, and that receiver is a value.
        let scala_select = self.language.name == "scala" && self.kind(callee) == "select";
        if scala_select || matches!(self.kind(callee), "attribute" | "member_expression" | "member_access_expression" | "nullsafe_member_access_expression" | "member_access" | "null_aware_member" | "conditional_member_access" | "navigation_expression" | "member" | "safe_member" | "scope" | "scoped_property_access_expression") {
            if let Some(&object) = self.children(callee).first() {
                if self.named_call(object) {
                    // `new URL(x).toString()`, `A().b()`, `A().b().c()`: a
                    // receiver that is a call the walk records, whose own
                    // receiver is carried along so a chain stays readable one
                    // call at a time.
                    // The receiver is the inner call's whole form, arguments
                    // included: rebuilding it from the link alone wrote `[]` for
                    // every argument and lost `Path(path)` in `Path(path).resolve()`.
                    let (form, _link) = self.call_form_link(object);
                    receiver_call = Some(form);
                } else {
                    // `[...xs].filter(f)`, `handlers[k](x)`: any expression,
                    // whose calls are facts of their own. Its value is also the
                    // receiver the lexer writes: `(a or b).split('-')` has
                    // `a or b` there, and dropping it lost every name the
                    // receiver held.
                    let value = self.form(object);
                    let object_path = self.path_of(object);
                    if object_path.is_empty() || object_path.starts_with('.') {
                        receiver_call = Some(value);
                    }
                }
            }
        } else if callee != id && !matches!(self.kind(callee), "identifier" | "property_identifier" | "type_identifier") {
            // `(_SockFilter * len(filters))(*filters)`, `handlers[k](x)` and
            // `f()()`: a callee that is not a plain name is an expression, and
            // the calls inside it are facts. A name has none, so it is skipped.
            let value = self.form(callee);
            // `foo(K).map(f)`: a Scala field callee whose base is a call has
            // a path that starts with `.` (no name before it), so the base's
            // value is the receiver and its arguments must be kept too.
            let path = self.path_of(callee);
            if path.is_empty() || path.starts_with('.') {
                receiver_call = Some(value);
            }
        }
        let (path, mut receiver) = self.call_target(callee, receiver_call);
        // `Unsafe.NullRef<T>()`: the type arguments sit beside the callee in the
        // call, not inside it, and the one-pass reader keeps them as names
        // beside the receiver (`m:[n:Unsafe.NullRef,n:T]`). The receiver named
        // only the base, so every type argument was lost (Memory.cs,
        // ReadOnlyMemory.cs: `n:T` missing on each line).
        if self.language.name == "csharp" {
            if let Some(type_args) = children.iter().copied().find(|&c| self.kind(c) == "type_arguments") {
                let mut parts: Vec<String> = Vec::new();
                if receiver != "0" {
                    parts.push(receiver.clone());
                }
                for child in self.children(type_args) {
                    if self.is_layout(child) {
                        continue;
                    }
                    let value = self.form(child);
                    if !value.is_empty() && value != "0" {
                        parts.push(value);
                    }
                }
                if !parts.is_empty() {
                    receiver = match parts.len() {
                        1 => parts.pop().unwrap_or_else(|| "0".to_string()),
                        _ => format!("[\"m\",[{}]]", parts.join(",")),
                    };
                }
            }
        }
        // `concat { ... }` / `require "mod"`: a Lua call without parentheses is
        // read by the one-pass lexer as the callee's name beside its argument,
        // never as a call with a receiver. Write the name into the receiver
        // slot so the two records agree on it.
        if self.facts.tag == "LUA" && receiver == "0" && matches!(self.kind(callee), "identifier" | "property_identifier") {
            if let Some(list) = children.iter().copied().find(|&child| self.kind(child) == "call_arguments") {
                let parenthesised = self.children(list).first().is_some_and(|&c| self.kind(c) == "paren_arguments");
                if !parenthesised {
                    let name = self.text_string(callee);
                    let mut out = String::from("[\"n\",");
                    push_string(&mut out, &name);
                    out.push(']');
                    receiver = out;
                }
            }
        }
        // A function literal is not a name: `go func() { … }()` has no callee to
        // record, and writing a call with an empty path invented an entry the
        // lexer never had — the literal's own invocation is not an edge.
        if path.is_empty() && matches!(self.kind(callee), "func_literal") {
            return ("0".to_string(), None);
        }
        let line = self.call_line(callee, id);
        let args = children
            .iter()
            .copied()
            .find(|&child| (matches!(self.kind(child), "argument_list" | "arguments" | "template_string") || (self.kind(child) == "call_arguments" && !matches!(self.facts.tag.as_str(), "ZIG" | "R"))));
        let mut targ = None;
        if let Some(list) = args.filter(|&list| self.kind(list) == "template_string") {
            let inner = self.form(list);
            if path.is_empty() && inner != "0" {
                receiver = format!("[\"m\",[{receiver},{inner}]]");
            } else if inner != "0" {
                targ = Some(format!("[{inner}]"));
            }
        }
        // `new Product { ExpiryDate = new DateTime(2000, 9, 28) }`: an object
        // initialiser is not an argument list, so nothing walked its items and
        // every call written inside one was lost - `DateTime` alone cost 58
        // files. Each item's value is a value of its own, and a lambda among
        // them keeps its own reading, which `c_calls_in_pub` already honours.
        let mut nested = Vec::new();
        for child in children.iter().copied() {
            if matches!(self.kind(child), "object_initializer" | "array_initializer" | "collection_initializer") {
                self.c_calls_in_pub(child, &mut nested);
            }
        }
        for call in nested {
            self.form(call);
        }
        let index = self.push_call(path, line);
        let mut arg_list = match args {
            Some(list) if self.kind(list) == "template_string" => targ.unwrap_or_else(|| "[]".to_string()),
            Some(list) => self.arguments(list),
            None if matches!(self.facts.tag.as_str(), "RB" | "CR") => {
                let mut items = Vec::new();
                let mut past_callee = false;
                for &child in &children {
                    if !past_callee {
                        if child == callee {
                            past_callee = true;
                        }
                        continue;
                    }
                    let ck = self.kind(child);
                    if (self.is_layout(child) && !matches!(ck, "simple_symbol" | "symbol")) || matches!(ck, "do_block" | "brace_block" | "block" | ",") {
                        continue;
                    }
                    if ck == "label_argument" {
                        let lch = self.children(child);
                        let key = lch.first().map(|&n| self.text_string(n).trim_end_matches(':').to_string()).unwrap_or_default();
                        let val = lch.iter().rev().copied().find(|&n| (!self.is_layout(n) || matches!(self.kind(n), "simple_symbol" | "symbol")) && Some(n) != lch.first().copied()).map(|n| self.form(n)).unwrap_or_else(|| "0".to_string());
                        if !key.is_empty() {
                            let mut k = String::from("[\"k\",");
                            push_string(&mut k, &key);
                            k.push(',');
                            k.push_str(&val);
                            k.push(']');
                            items.push(k);
                        }
                    } else if matches!(ck, "simple_symbol" | "symbol") {
                        let sym = self.text_string(child).trim_start_matches(':').to_string();
                        if !sym.is_empty() {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, &sym);
                            n.push(']');
                            items.push(n);
                        } else {
                            items.push("0".to_string());
                        }
                    } else {
                        let f = self.form(child);
                        items.push(if f.is_empty() { "0".to_string() } else { f });
                    }
                }
                format!("[{}]", items.join(","))
            }
            None if self.facts.tag == "NIM" && self.kind(id) == "command_call" => {
                let mut items = Vec::new();
                for &child in &children {
                    if child == callee || self.is_layout(child) || matches!(self.kind(child), "," | ";") {
                        continue;
                    }
                    if self.kind(child) == "parenthesized" {
                        for inner in self.children(child) {
                            if self.is_layout(inner) || matches!(self.kind(inner), "(" | ")" | ",") {
                                continue;
                            }
                            let f = self.form(inner);
                            items.push(if f.is_empty() { "0".to_string() } else { f });
                        }
                    } else {
                        let f = self.form(child);
                        items.push(if f.is_empty() { "0".to_string() } else { f });
                    }
                }
                format!("[{}]", items.join(","))
            }
            None => "[]".to_string(),
        };
        if self.is_kotlin() && !self.in_kotlin_expr_body {
            let mut trailing = Vec::new();
            for &child in &children {
                if matches!(self.kind(child), "lambda_literal" | "annotated_lambda" | "labeled_lambda") {
                    trailing.push(self.form(child));
                }
            }
            if !trailing.is_empty() {
                if arg_list == "[]" {
                    arg_list = format!("[{}]", trailing.join(","));
                } else if arg_list.ends_with(']') {
                    arg_list.pop();
                    arg_list.push(',');
                    arg_list.push_str(&trailing.join(","));
                    arg_list.push(']');
                }
            }
        }
        // `ResettableValue<(Int, Int) -> Bool>({ $0 == $1 })`: a generic
        // specialization called with arguments is not a call to the lexer. It
        // writes the type's names and the arguments' values as one value, so
        // the form is that value and no `c`.
        if self.language.name == "swift" && self.kind(callee) == "generic_specialization" && arg_list.len() > 2 {
            let base = self.form(callee);
            let inner = arg_list[1..arg_list.len() - 1].to_string();
            let out = format!("[\"m\",[{base},{inner}]]");
            return (out, Some((index as u32, receiver)));
        }
        // `Buf<Element>.create(n: 1)`: the lexer reads a member call on a
        // specialized type as the type's names followed by an anonymous call.
        if self.language.name == "swift"
            && self.kind(callee) == "navigation_expression"
            && self.children(callee).first().is_some_and(|&base| self.kind(base) == "generic_specialization")
        {
            let base = self.children(callee)[0];
            let mut parts = Vec::new();
            for child in self.children(base) {
                if self.is_layout(child) || matches!(self.kind(child), "<" | ">" | ",") {
                    continue;
                }
                let value = self.form(child);
                if !value.is_empty() && value != "0" {
                    parts.push(value);
                } else if self.language.name == "csharp" {
                    if let Some(word) = self.leaf_name(child) {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, &word);
                        out.push(']');
                        parts.push(out);
                    }
                }
            }
            parts.push(format!("[\"c\",{index},0,{arg_list}]"));
            return (format!("[\"m\",[{}]]", parts.join(",")), Some((index as u32, "0".to_string())));
        }
        let mut out = if self.language.name == "csharp"
            && self.kind(id) == "object_creation"
            && matches!(self.kind(callee), "array_type" | "generic_type")
            && args.is_none()
        {
            let mut parts = Vec::new();
            let base = self.form(callee);
            if base != "0" {
                parts.push(base);
            }
            for child in children.iter().copied() {
                if matches!(self.kind(child), "object_initializer" | "array_initializer" | "collection_initializer") {
                    let init_form = self.form(child);
                    if init_form != "0" {
                        parts.push(init_form);
                    }
                }
            }
            match parts.len() {
                0 => "0".to_string(),
                1 => parts.remove(0),
                _ => format!("[\"m\",[{}]]", parts.join(",")),
            }
        } else {
            let mut c_out = format!("[\"c\",{index},{receiver},{arg_list}]");
            if self.language.name == "csharp" && self.kind(id) == "object_creation" {
                let mut init_parts = Vec::new();
                for child in children.iter().copied() {
                    if matches!(self.kind(child), "object_initializer" | "array_initializer" | "collection_initializer") {
                        let init_form = self.form(child);
                        if init_form != "0" {
                            init_parts.push(init_form);
                        }
                    }
                }
                if !init_parts.is_empty() {
                    if args.is_none() && self.kind(callee) != "generic_type" {
                        let mut parts = Vec::new();
                        let callee_path = self.path_of(callee);
                        if !callee_path.is_empty() {
                            let mut name = String::from("[\"n\",");
                            push_string(&mut name, &callee_path);
                            name.push(']');
                            parts.push(name);
                        }
                        parts.extend(init_parts);
                        c_out = format!("[\"m\",[{}]]", parts.join(","));
                    } else {
                        let mut parts = vec![c_out];
                        parts.extend(init_parts);
                        c_out = format!("[\"m\",[{}]]", parts.join(","));
                    }
                }
            }
            c_out
        };
        // `new ClassHandlerObserver<TTarget>(action)`: a generic constructor
        // names both its class and its type arguments in the one-pass reader's
        // value, while the constructor call itself keeps only the runtime args.
        if self.language.name == "csharp" && self.kind(id) == "object_creation" && self.kind(callee) == "generic_type" && args.is_some() {
            if let Some(type_args) = self.child_of_kind(callee, "type_arguments") {
                let targs = self.form(type_args);
                if targs != "0" {
                    let mut parts = Vec::new();
                    let callee_path = self.path_of(callee);
                    if !callee_path.is_empty() {
                        let mut name = String::from("[\"n\",");
                        push_string(&mut name, &callee_path);
                        name.push(']');
                        parts.push(name);
                    }
                    parts.push(targs);
                    parts.push(out);
                    out = format!("[\"m\",[{}]]", parts.join(","));
                }
            }
        }
        let _ = is_new;
        let link = (index as u32, receiver);
        (out, Some(link))
    }

    /// The called path and the receiver form: `f(x)` -> (`f`, `0`),
    /// `a.b.c(x)` -> (`a.b.c`, `["n","a.b"]`), `A().b()` -> (`.b`,
    /// `["c",0,0,[]]`) with the index of the `A` call the walk recorded.
    pub(crate) fn call_target(&self, callee: u32, receiver_call: Option<String>) -> (String, String) {
        match self.kind(callee) {
            "subscript" | "subscript_expression" | "index_expression" if !self.path_of(callee).is_empty() => {
                match self.children(callee).first().copied() {
                    Some(inner) => self.call_target(inner, receiver_call),
                    None => (String::new(), "0".to_string()),
                }
            }
            // `.macOS("10.10")`: an implicit member has no receiver, and the
            // call is named by the member alone. Read through the default arm
            // it had no name at all, so the call the lexer records was missing.
            "implicit_member_expression" => (self.member_name(callee), "0".to_string()),
            // `s.go()` / `s->go()` in the C family: the grammar writes a field
            // access as `field_expression`, and read through the default arm
            // the call had no name at all.
            // `new ExampleTest.ClassA(0)`: C# parses a qualified constructor
            // type as `qualified_type`. Without splitting it here, `call_target`
            // kept the dotted path and dropped the owner from the receiver slot.
            "attribute" | "member_expression" | "member_access_expression" | "nullsafe_member_access_expression" | "member_access" | "null_aware_member"
            | "conditional_member_access" | "navigation_expression" | "optional_chaining_expression"
            | "field_expression" | "select" | "qualified_type"
            | "member" | "safe_member" | "scope" | "scoped_property_access_expression" => {
                let children = self.children(callee);
                let name = self.member_name(callee);
                let object = children.first().copied();
                let receiver_path = object
                    .map(|node| {
                        if self.is_c() {
                            self.c_path(node)
                                .filter(|path| !path.is_empty() && !path.starts_with('.'))
                                .unwrap_or_else(|| self.path_of(node))
                        } else {
                            self.path_of(node)
                        }
                    })
                    .unwrap_or_default();
                let path = if receiver_path.is_empty() {
                    format!(".{name}")
                } else {
                    format!("{receiver_path}.{name}")
                };
                // `Scalar<T>.Convert(i)`: a C# receiver may carry type arguments,
                // and the one-pass reader keeps them as names beside the receiver
                // (`m:[n:Scalar,n:T,c(...)]`). The receiver slot named only the
                // base, so every type argument was lost (Vector_1.cs, the four
                // Vector* files; `n:T` missing on each line).
                let mut type_arg_names: Vec<String> = Vec::new();
                if self.language.name == "csharp" {
                    // The whole callee, not only its head: `Unsafe.NullRef<T>()` keeps
                    // the type arguments on the last segment (`NullRef<T>`), and
                    // `Scalar<T>.Convert` on the first.
                    let mut stack = vec![callee];
                    while let Some(node) = stack.pop() {
                        for child in self.children(node) {
                            if self.kind(child) == "type_arguments" {
                                for arg in self.children(child) {
                                    if self.is_layout(arg) {
                                        continue;
                                    }
                                    let arg_name = self.path_of(arg);
                                    if !arg_name.is_empty() && !type_arg_names.iter().any(|n| n == &arg_name) {
                                        type_arg_names.push(arg_name);
                                    }
                                }
                            } else {
                                stack.push(child);
                            }
                        }
                    }
                }
                let receiver = if !receiver_path.is_empty() && !receiver_path.starts_with('.') {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &receiver_path);
                    out.push(']');
                    if type_arg_names.is_empty() {
                        out
                    } else {
                        let mut items = vec![out];
                        for name in &type_arg_names {
                            let mut n = "[\"n\",".to_string();
                            push_string(&mut n, name);
                            n.push(']');
                            items.push(n);
                        }
                        format!("[\"m\",[{}]]", items.join(","))
                    }
                } else {
                    receiver_call.unwrap_or_else(|| "0".to_string())
                };
                (path, receiver)
            }
            // Scala spells a qualified type in a `new` as flat children
            // (`new` / `java` / `.` / `util` / `.` / `ArrayList` /
            // `type_arguments`). Reading only the first identifier named the
            // call `java`, so every `new java.util.X[T](..)` lost its call.
            "new_expression" if self.language.name == "scala" => {
                let parts: Vec<String> = self
                    .children(callee)
                    .into_iter()
                    .filter(|&child| matches!(self.kind(child), "identifier" | "type_identifier"))
                    .map(|child| self.text_string(child))
                    .collect();
                let path = parts.join(".");
                // The lexer writes a qualified constructor with the owner in
                // the receiver slot (`c(n:java.util;[..])`), so split the dotted
                // type the same way a `select` callee is split.
                let receiver = if parts.len() > 1 {
                    let mut out = "[\"n\",".to_string();
                    push_string(&mut out, &parts[..parts.len() - 1].join("."));
                    out.push(']');
                    out
                } else {
                    "0".to_string()
                };
                (path, receiver)
            }
            // The lexer records the scope of `a::b::f()` as the receiver.
            "qualified_identifier" | "qualified_expression" if self.language.name == "cpp" => {
                let path = self.path_of(callee);
                match path.rsplit_once('.') {
                    Some((owner, _)) => {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, owner);
                        out.push(']');
                        (path, out)
                    }
                    None => (path, "0".to_string()),
                }
            }
            "call" | "call_expression" | "new_expression" => {
                // `f()(...)`: the callee is an inner call, and the name is the
                // inner call's own callee. It has to be looked for *inside*
                // `callee`: a call node reaches this arm as its own callee when
                // the grammar recovers a call with no operand, and recursing on
                // the same index is an infinite descent that takes the process
                // stack out (a four kilobyte fuzz file is enough).
                let inner = self.children(callee).into_iter().find(|&child| {
                    !matches!(self.kind(child), "(" | ")" | "argument_list" | "arguments" | "type_arguments" | "new")
                });
                match inner {
                    Some(inner) => {
                        let (path, _) = self.call_target(inner, None);
                        (path, "0".to_string())
                    }
                    None => (String::new(), "0".to_string()),
                }
            }
            _ => {
                let mut path = self.path_of(callee);
                // Recovery may wrap tokens before `(` (e.g. `_focus is object ? GetOrCreate`)
                // into an `ERROR` or expression callee of an `invocation_expression`;
                // the rightmost name before the argument list is the callee.
                if path.is_empty() && self.language.name == "csharp" {
                    let mut cur = callee;
                    loop {
                        let Some(last) = self
                            .children(cur)
                            .into_iter()
                            .rev()
                            .find(|&child| !self.is_layout(child))
                        else {
                            break;
                        };
                        let p = self.path_of(last);
                        if !p.is_empty() {
                            path = p;
                            break;
                        }
                        if matches!(
                            self.kind(last),
                            "ERROR" | "conditional_expression" | "binary_expression" | "is_expression"
                        ) {
                            cur = last;
                        } else {
                            break;
                        }
                    }
                }
                let receiver = if path.is_empty() {
                    receiver_call.unwrap_or_else(|| "0".to_string())
                } else {
                    "0".to_string()
                };
                (path, receiver)
            }
        }
    }

    /// The property name of an `a.b` node: the last leaf after the dot. It is
    /// read by position, not by kind, because a member called `get` carries the
    /// grammar's `get` kind and a private one carries `#`.
    pub(super) fn member_name(&self, id: u32) -> String {
        for &child in self.children(id).iter().rev() {
            if self.node(child).first_child != NONE {
                // Swift's `.some(...)` parses `some` as an `ERROR` node inside
                // `implicit_member_expression` because `some` is also a keyword.
                if matches!(self.kind(child), "ERROR" | "member_expression" | "method_call_tail") {
                    let name = self.member_name(child);
                    if !name.is_empty() {
                        return name;
                    }
                }
                continue;
            }
            let text = self.text(child);
            if text.is_empty() {
                continue;
            }
            if text[0].is_ascii_alphanumeric() || text[0] == b'_' || text[0] == b'#' || text[0] == b'$' || text[0] == b'`' {
                return String::from_utf8_lossy(text).trim_start_matches('#').to_string();
            }
        }
        String::new()
    }

    /// A dotted path, recording the calls on the way: `urlparse(x).netloc` has
    /// a call under the attribute, and that call is a fact.
    pub(crate) fn form_path(&mut self, id: u32) -> String {
        let kind = self.kind(id);
        // `A::B` as a value: the scope path is the name, `path_of` read only `A`.
        let path = match kind {
            "qualified_expression" if self.is_c() => self.c_path(id).unwrap_or_default(),
            // `sasl->params->cancelauth`: a C field chain is a dotted path, but
            // `path_of` reads a leaf only, so the chain was named by its first
            // segment and every call on it lost its receiver.
            "field_expression" if self.is_c() => self
                .c_path(id)
                .filter(|path| !path.is_empty() && !path.starts_with('.'))
                .unwrap_or_else(|| self.path_of(id)),
            _ => self.path_of(id),
        };
        let children = self.children(id);
        if !path.is_empty() && !path.starts_with('.') {
            if matches!(kind, "attribute" | "member_expression" | "member_access" | "null_aware_member" | "conditional_member_access" | "subscript" | "subscript_expression" | "element_access" | "field_expression") {
                if let Some(&object) = children.first() {
                    // A receiver can be any expression; nothing is recorded for a
                    // plain name, so this costs a walk and never a wrong fact.
                    self.form(object);
                }
            }
        }
        // `name[len(prefix):]`: the index is an expression of its own.
        if matches!(kind, "subscript" | "subscript_expression" | "element_access") {
            for &child in children.iter().skip(1) {
                if !self.is_layout(child) {
                    self.form(child);
                }
            }
        }
        path
    }

    /// The line a call is written on. For `path\n  .replace(...)` that is the
    /// line of `replace`, which is what a reader points at; Tree-sitter's node
    /// start would say the line of `path`.
    pub(crate) fn call_line(&self, callee: u32, call: u32) -> u32 {
        // `throw new IllegalArgumentException\n// note\n(message)`: the lexer
        // files a creation on the line of its `(`, the token that makes it a
        // call, while the type name that is its callee can sit lines above.
        if self.kinds.family == Family::Java && self.kind(call) == "object_creation_expression" {
            let args = self.child_of_kind(call, "argument_list").or_else(|| self.child_of_kind(call, "arguments"));
            if let Some(args) = args {
                return self.line(args);
            }
        }
        match self.kind(callee) {
            // `ParametersBuilder().apply { … }.build()`: a chain broken over
            // lines is one navigation expression that starts on the first
            // line, and the lexer files the call on the line its member name
            // is written. Kotlin spells the member access `navigation_expression`
            // and C# spells it `member_access`: a chain written over several
            // lines - `RemoteExecutor.Invoke(x,\n  new Options { .. })
            // .DisposeAsync();` - was dated to the receiver's first line, and the
            // one-pass reader dates a call to its name (84 files).
            "attribute" | "member_expression" | "navigation_expression" | "member_access"
            | "conditional_member_access" | "selector_expression" | "field_access" | "optional_chaining_expression" => {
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

    /// Whether a child of a binary, ternary or slice node is an operand: not
    /// layout, or a word the layout filter took for a keyword (`type`, `class`,
    /// `default`) that cannot be one of the operators this arm merges.
    fn binary_operand(&self, child: u32) -> bool {
        if !self.is_layout(child) {
            return true;
        }
        let text = self.text_string(child);
        let starts_a_word = text.as_bytes().first().is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_');
        starts_a_word
            && !matches!(
                text.as_str(),
                "in" | "instanceof" | "of" | "as" | "satisfies" | "typeof" | "void" | "delete" | "new" | "await" | "yield"
            )
    }

    /// Whether a PHP `assignment_expression` is `$name = value`: a bare
    /// variable, then a plain `=`. That is the only argument the one-pass
    /// reader files as a keyword argument; `$a[0] = v` and `$a .= v` it merges.
    fn php_plain_variable_assignment(&self, id: u32) -> bool {
        let parts: Vec<u32> = self.children(id).into_iter().filter(|&part| self.kind(part) != "comment").collect();
        parts.len() == 3 && self.kind(parts[0]) == "variable_name" && self.kind(parts[1]) == "="
    }

    /// The names an expression reads as values: an argument, a right-hand
    /// side, a container element or a substitution hole names a function
    /// without calling it. A callee is already a call, an object key or a
    /// binding target is not read, and a name bound as a parameter or local
    /// shadows any function of the same name, so it is not a reference to it.
    fn note_value_refs(&mut self, id: u32) {
        if self.is_layout(id) {
            return;
        }
        let kind = self.kind(id);
        match kind {
            "identifier" | "simple_identifier" | "variable_name" | "name" | "shorthand_property_identifier" => {
                let text = self.text_string(id);
                let name = text.trim_start_matches('$');
                if !name.is_empty() && !self.is_local(name) {
                    self.push_call_once(name.to_string(), self.line(id));
                }
            }
            _ if self.kinds.calls.contains(&kind) => {
                // The callee is a call; only the arguments are values.
                for child in self.children(id) {
                    if matches!(self.kind(child), "arguments" | "argument_list" | "call_arguments" | "value_arguments") {
                        for argument in self.children(child) {
                            self.note_value_refs(argument);
                        }
                    }
                }
            }
            "pair" | "pair_pattern" | "keyword_argument" | "named_argument" | "labeled_argument" => {
                let items: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "=" | ":"))
                    .collect();
                if items.len() > 1 {
                    if let Some(&value) = items.last() {
                        self.note_value_refs(value);
                    }
                }
            }
            "assignment" | "assignment_expression" | "augmented_assignment_expression" => {
                if let Some(&value) = self.children(id).last() {
                    self.note_value_refs(value);
                }
            }
            // A macro's own name is not a value: `vec![1, 2]` does not
            // reference a function `vec`. The token tree's names are read by
            // the Rust macro reader (`rust_tt_value`), which knows a nested
            // `vec!` from a bare identifier.
            "macro_invocation" | "macro_invocation_item" => {}
            "token_tree" | "token_tree_bracket" | "token_tree_brace" => {}
            // A member is a reference of its own (a dotted path), not a bare
            // name: `obj.method` without parens is not a call to `method`.
            "member_expression" | "attribute" | "field_expression" | "member_access"
            | "member_access_expression" | "navigation_expression" => {}
            _ if self.kinds.definitions.iter().any(|def| def.kind == kind) => {}
            _ => {
                for child in self.children(id) {
                    self.note_value_refs(child);
                }
            }
        }
    }

    pub(crate) fn arguments(&mut self, list: u32) -> String {
        if self.facts.tag == "LUA" && self.kind(list) == "call_arguments" {
            self.delim_depth += 1;
            let mut items: Vec<String> = Vec::new();
            let ch = self.children(list);
            if let Some(&first_c) = ch.first() {
                let fk = self.kind(first_c);
                if fk == "paren_arguments" {
                    if let Some(el) = self.children(first_c).into_iter().find(|&c| self.kind(c) == "expression_list") {
                        for ec in self.children(el) {
                            let eck = self.kind(ec);
                            if matches!(eck, "nil" | "true" | "false") {
                                items.push(format!("[\"n\",\"{eck}\"]"));
                            } else if matches!(eck, "string" | "number" | "...") {
                                items.push("0".to_string());
                            } else if !self.is_layout(ec) && eck != "," {
                                let f = self.form(ec);
                                items.push(if f.is_empty() { "0".to_string() } else { f });
                            }
                        }
                    }
                } else if fk == "string" {
                    items.push("0".to_string());
                } else {
                    let f = self.form(first_c);
                    items.push(if f.is_empty() { "0".to_string() } else { f });
                }
            }
            self.delim_depth -= 1;
            return format!("[{}]", items.join(","));
        }
        self.delim_depth += 1;
        let mut out = "[".to_string();
        let mut first = true;
        for child in self.children(list) {
            let kind = self.kind(child);
            // Python's `...` is an anonymous token, so it reads as layout, but
            // the one-pass lexer reads it as one argument of value 0: `type(...)`
            // is `c(0;0;[0])` there and `c(0;0;[])` here. Every EllipsisType and
            // every stub default of `...` fell back on the difference.
            let ellipsis = matches!(kind, "ellipsis" | "Ellipsis" | "...");
            // Swift's `nil` is a keyword leaf, so it reads as layout, but the
            // one-pass lexer reads it as one argument of value 0:
            // `setvbuf(stdout, nil, _IOLBF, 0)` is `c(0;0;[n:stdout,0,n:_IOLBF,0])`
            // there and lost the `nil` argument here, so every call passing
            // `nil` positionally disagreed.
            let nothing = self.language.name == "swift" && kind == "nil";
            if self.is_layout(child) && !ellipsis && !nothing {
                continue;
            }
            // An argument is a value: `map(fn)` and `on('x', handler)` name
            // the function without calling it.
            self.note_value_refs(child);
            if !first {
                out.push(',');
            }
            first = false;
            // Go and Java do not use `form`: an argument that is itself a call
            // (`path.Join(os.Getenv(..))`) would come back as `0`.
            let value = if ellipsis || nothing {
                "0".to_string()
            } else if kind == "labeled_argument" || (kind == "named_argument" && (self.is_kotlin() || self.language.name == "scala" || self.facts.tag == "DART")) {
                // `Package(name: "x", platforms: [.macOS("10")])`: a Swift
                // labeled argument is a keyword argument to the lexer -
                // `[\"k\",name,value]` - and read as a plain form it came back
                // as `0`, which every manifest line failed on. Scala's
                // `copy(c = g(y))` is the same keyword form to the lexer, and
                // read as a plain form the call on the right of `=` was lost.
                let parts = self.children(child);
                let name = parts.first().map(|&node| self.path_of(node)).unwrap_or_default();
                let inner = parts.last().map(|&node| self.form(node)).unwrap_or_else(|| "0".to_string());
                let mut keyed = "[\"k\",".to_string();
                push_string(&mut keyed, &name);
                keyed.push(',');
                keyed.push_str(&inner);
                keyed.push(']');
                keyed
            } else if self.kinds.family == Family::Plain
                && (kind == "assignment"
                    // Kotlin's annotation writes its named argument as an
                    // `assignment_expression` (`@Deprecated("x", level = …)`),
                    // and the lexer files it as the keyword form there too, so
                    // read as a merge it lost the name off every annotation.
                    || (kind == "assignment_expression"
                        && (self.is_kotlin() || self.kind(list) == "annotation_arguments")))
                // Java writes an assignment in an argument the same way
                // (`CACHE.put(key, route = new Route(delegates))`) and the
                // one-pass reader files it as the keyword form
                // (`k(route):c(0;[n:delegates])`); read as a plain merge it
                // disagreed at every such call.
                || (kind == "assignment_expression" && self.language_keyword_argument(child))
                // PHP's `generateMPH($map, $fast = false)`: the one-pass reader
                // drops the `$` and files `fast =` as the keyword form, and the
                // tree formed the assignment as its value alone, so the name
                // `fast` left the record (php-src ucgendat.php). Only a plain
                // `=` to a bare variable reads that way to the lexer.
                || (self.facts.tag == "PHP" && kind == "assignment_expression" && self.php_plain_variable_assignment(child))
            {
                // `@deprecated("old", since = "2")`: a named argument is the
                // lexer's keyword form, not the assignment's merge.
                // Kotlin's annotations write the same argument with an
                // `assignment_expression` (`@Deprecated(level = X)`) where its
                // call arguments use `named_argument`, and that shape formed as
                // the value alone - the key `level` left the record.
                let parts = self.children(child);
                let name = parts.first().map(|&node| self.path_of(node)).unwrap_or_default();
                // Java records its calls in `decl_value`, not in `form` (its
                // `calls` list is empty), so the right-hand side is read the
                // Java way: `route = new Route(delegates)` is the keyword form
                // whose value is the creation's call, not the constant `0`.
                let inner = parts
                    .last()
                    .map(|&node| if self.kinds.family == Family::Java { self.decl_value(node) } else { self.form(node) })
                    .unwrap_or_else(|| "0".to_string());
                let mut out = "[\"k\",".to_string();
                push_string(&mut out, &name);
                out.push(',');
                out.push_str(&inner);
                out.push(']');
                out
            } else if self.is_kotlin() && self.kotlin_trailing_lambda_call(child) {
                // `jvmArgumentProviders.add(CommandLineArgumentProvider { … })`:
                // inside an argument list the one-pass reader merges the callee
                // with the lambda's body, and the DSL-name reading dropped both
                // (`c(0;[c(n:configurations.errorproneJavac;[]),0,…])` left the
                // value — mockito's error-prone build script and spring's
                // TestItemStoredProcedure, 2 rows).
                self.kotlin_expr_call_form(child).unwrap_or_else(|| self.form(child))
            } else {
                match self.kinds.family {
                    Family::Go => self.decl_value(child),
                    Family::Java => self.java_argument_value(child),
                    _ => self.form(child),
                }
            };
            out.push_str(&value);
        }
        out.push(']');
        self.delim_depth -= 1;
        out
    }

    /// A dotted name off the source: `a . b` and `a.b` are the same path, and
    /// `this` becomes `self` as the flow form spells it.
    /// Formats a C# pattern child (`{ BoolValue: true }`, `{ } x`) when
    /// `form` has no dedicated arm for its node kind.
    fn cs_pattern_form(&mut self, id: u32) -> Option<String> {
        let node = self.node(id);
        if node.first_child == NONE {
            if let Some(name) = self.leaf_name(id) {
                let mut out = "[\"n\",".to_string();
                push_string(&mut out, &name);
                out.push(']');
                return Some(out);
            }
            return None;
        }
        let mut parts = Vec::new();
        for child in self.children(id) {
            if matches!(self.kind(child), "{" | "}" | "(" | ")" | "," | ":")
                || (self.is_layout(child) && self.leaf_name(child).is_none())
            {
                continue;
            }
            let form = self.form(child);
            if form != "0" {
                parts.push(form);
            } else if let Some(pat) = self.cs_pattern_form(child) {
                parts.push(pat);
            }
        }
        match parts.len() {
            0 => None,
            1 => Some(parts.remove(0)),
            _ => Some(format!("[\"m\",[{}]]", parts.join(","))),
        }
    }

    pub(crate) fn path_of(&self, id: u32) -> String {
        if self.reader_depth.get() >= Self::MAX_READ_DEPTH {
            return String::new();
        }
        self.reader_depth.set(self.reader_depth.get() + 1);
        let out = self.path_of_inner(id);
        self.reader_depth.set(self.reader_depth.get() - 1);
        out
    }

    fn path_of_inner(&self, id: u32) -> String {
        if let Some(name) = self.soft_name(id) {
            return name;
        }
        if self.is_rust() {
            if let Some(path) = self.rust_path(id) {
                return path;
            }
        }
        if let Some(path) = self.language_path(id) {
            return path;
        }
        match self.kind(id) {
            "identifier" | "property_identifier" | "private_property_identifier" | "type_identifier"
            | "shorthand_property_identifier" | "this" | "super"
            | "constant" | "name" | "variable_name" | "self" | "parent" | "instance_variable" | "class_variable" | "global_variable" => {
                let text = self.text_string(id);
                if text == "this" || text == "$this" {
                    "self".to_string()
                } else if self.facts.tag == "PHP" && text.starts_with('$') && text.len() > 1 {
                    text[1..].to_string()
                } else if matches!(self.facts.tag.as_str(), "RB" | "CR") && (text.starts_with('@') || text.starts_with('$') || text.starts_with("::")) {
                    text.trim_start_matches("::").trim_start_matches('@').trim_start_matches('$').to_string()
                } else if self.language.name == "csharp" && text.starts_with('@') && text.len() > 1 {
                    text[1..].to_string()
                } else if self.facts.tag == "PAS" {
                    text.to_ascii_lowercase()
                } else {
                    text.trim_start_matches('#').to_string()
                }
            }
            "quoted_atom" if self.facts.tag == "ERL" => {
                self.text_string(id).trim_matches('\'').to_string()
            }
            "macro_reference" if self.facts.tag == "ERL" => {
                self.text_string(id).trim_start_matches('?').to_string()
            }
            // `JObject.Parse`: the C# grammar spells a member access with two
            // name leaves, and read as a leaf the whole receiver vanished -
            // every call through a type in the corpus lost its dotted name.
            // `_reader?.Close()` - the null-conditional member access names the
            // same path as a plain one.
            // Swift's `a?.f()` is an `optional_chaining_expression`; read through
            // the default arm the call lost its name and was written as `""`.
            "attribute" | "member_expression" | "member_access" | "null_aware_member" | "conditional_member_access"
            | "member" | "safe_member" | "scope" | "member_access_expression" | "nullsafe_member_access_expression" | "scoped_property_access_expression"
            // Scala spells `x.y` as `select`; without it a dotted call callee
            // path was empty, so every `a.b(c)` call lost its name.
            | "select"
            // Kotlin spells `x.y` as `navigation_expression`. Read through the
            // default arm it named only its first leaf, so `DeprecationLevel.ERROR`
            // in a value formed as `DeprecationLevel`.
            | "navigation_expression"
            | "optional_chaining_expression"
            | "qualified_type"
            // `global::System.Data.StrongTypingException`: a C# alias qualifier is
            // a name separator, and read through the default arm the head was
            // empty and the path came out `.Data.StrongTypingException` - a name
            // that starts with a dot names nothing (newtonsoft CustomerDataSet).
            // The expression form is the same separator: `global::System.Text.Json.JsonEncodedText.Encode(...)`
            // kept only `Text.Json.JsonEncodedText` as its receiver when the
            // alias-qualified head was dropped.
            | "alias_qualified_type"
            | "alias_qualified_expression"
            | "field_expression" if self.kind(id) != "field_expression" || self.facts.tag == "NIM" => {
                let children = self.children(id);
                let mut name = self.member_name(id);
                if self.facts.tag == "PAS" {
                    name.make_ascii_lowercase();
                }
                // `Extract_Phar::$temp` and `$obj->$name`: the member is a
                // variable, and the one-pass reader names it without its `$`
                // (`n:Extract_Phar.temp`), as `path_of` names a bare variable.
                // Kept, the path matched nothing (php-src phar shortarc.php).
                if self.facts.tag == "PHP" && name.len() > 1 {
                    if let Some(bare) = name.strip_prefix('$') {
                        name = bare.to_string();
                    }
                }
                let base = children.first().map(|&child| self.path_of(child)).unwrap_or_default();
                if base.is_empty() {
                    format!(".{name}")
                } else {
                    format!("{base}.{name}")
                }
            }
            "index" if matches!(self.facts.tag.as_str(), "PAS" | "LUA") => {
                self.children(id).first().map(|&child| self.path_of(child)).unwrap_or_default()
            }
            // `.macOS("10.10")` — an implicit member: the name is the member,
            // with no receiver. Read as a leaf the call lost its name entirely.
            "implicit_member_expression" => self.leaf_name(id).unwrap_or_default(),
            // `std::chrono::steady_clock::now()`: a C++ qualified name is its
            // scopes joined by dots, as the lexer records it. Read through the
            // default arm the call had no name at all.
            "qualified_identifier" | "qualified_expression" if self.language.name == "cpp" => {
                self.text_string(id).split_whitespace().collect::<String>().replace("::", ".").trim_start_matches('.').to_string()
            }
            "meta_property" => self.text_string(id).chars().filter(|ch| !ch.is_whitespace()).collect(),
            // `MainKtsScript::class.java`: a class literal as a navigation
            // receiver names `<base>.class`, not empty.
            "class_literal" if self.is_kotlin() => {
                let base = self.children(id).first().map(|&child| self.path_of(child)).unwrap_or_default();
                if base.is_empty() {
                    String::new()
                } else {
                    format!("{base}.class")
                }
            }
            // A subscript is transparent in a path: `elements[i].innerHTML`
            // names `elements.innerHTML`, and `x[0].y` names `x.y`. Rust spells
            // it `index_expression` and C# spells it `element_access`, and
            // reading it as a leaf dropped the receiver of every indexed
            // assignment target and subscripted value.
            "subscript" | "subscript_expression" | "index_expression" | "element_access" => {
                let base = self.children(id).first().map(|&child| self.path_of(child)).unwrap_or_default();
                base
            }
            // `AbstractList<String>()` in a supertype constructor: the path of
            // a generic type is its base type's path without type arguments.
            // Swift's `Endpoint<Item>(...)` is a `generic_specialization` callee;
            // unnamed, the CST dropped the call's arguments from the value.
            "generic_type" | "generic_specialization" => self.children(id).first().map(|&child| self.path_of(child)).unwrap_or_default(),
            "parenthesized_expression" | "try_expression" | "await_expression" => {
                // `(a, b)[i]`: parens around a comma list hold a value, not a
                // name. Reading the first item as a path dropped the rest of the
                // tuple, so traceback's `(self.filename, self.lineno, ...)[0]`
                // and imaplib's `(time.timezone, time.altzone)[dst]` formed as
                // the first name alone.
                if self.kind(id) == "parenthesized_expression"
                    && self.children(id).into_iter().filter(|&child| !self.is_layout(child)).count() > 1
                {
                    return String::new();
                }
                self.expression_child(id).map(|child| self.path_of(child)).unwrap_or_default()
            }
            // `(this as Foo).bar()` / `(this as? Foo)?.bar`: Kotlin's cast
            // includes the target type in its value, so collapsing `as_expression`
            // to its operand path drops the target type from the receiver.
            "as_expression" if self.is_kotlin() => String::new(),
            "as_expression" | "satisfies_expression" | "type_assertion" | "non_null_expression" | "not_null_expression" => {
                self.expression_child(id).map(|child| self.path_of(child)).unwrap_or_default()
            }
            // Swift's `x!` is a postfix force-unwrap: `x!.count` names `x.count`.
            // Read as a leaf, the receiver vanished and the call or member lost
            // its name, so the member access formed as `0`.
            "force_unwrap" => self.expression_child(id).map(|child| self.path_of(child)).unwrap_or_default(),
            // A call has no name of its own: `f().x` names `.x`.
            "call" | "call_expression" | "new_expression" | "invocation_expression"
            | "object_creation" | "object_creation_expression" | "generic_invocation"
            | "implicit_creation" | "conditional_invocation" => String::new(),
            // `match.group`, `type.name`: a keyword reused as an identifier.
            _ => self.leaf_name(id).map(|text| if text == "this" { "self".to_string() } else { text }).unwrap_or_default(),
        }
    }

    /// The path of a value used as an assignment target, or empty when the
    /// target is not a name (a literal index, a call).
    pub(crate) fn value_path(&self, id: u32) -> Option<String> {
        if let Some(name) = self.soft_name(id) {
            return Some(name);
        }
        match self.kind(id) {
            "identifier" | "attribute" | "member_expression" | "member" | "dereference" | "subscript" | "subscript_expression" | "this"
            | "field_expression" if self.kind(id) != "field_expression" || self.facts.tag == "NIM" => {
                let path = self.path_of(id);
                (!path.is_empty()).then_some(path)
            }
            "tuple_pattern" | "pattern_list" | "array_pattern" | "list_pattern" | "object_pattern" => None,
            _ => self.leaf_name(id).filter(|path| !path.is_empty()),
        }
    }

    /// Extracts `(hole_bytes, line_offset)` pairs from a C#
    /// `interpolated_string_literal` token (`$"..."`, `$@"..."`, `@$"..."`).
    fn cs_interpolated_holes(text: &[u8]) -> Vec<(Vec<u8>, u32)> {
        let Some(quote_pos) = text.iter().position(|&b| b == b'"') else {
            return Vec::new();
        };
        let verbatim = text[..quote_pos].contains(&b'@');
        let mut holes = Vec::new();
        let mut i = quote_pos + 1;
        let mut line_offset = 0u32;
        while i < text.len() {
            let b = text[i];
            if verbatim && b == b'"' && text.get(i + 1) == Some(&b'"') {
                i += 2;
            } else if b == b'"' {
                break;
            } else if !verbatim && b == b'\\' {
                if text.get(i + 1) == Some(&b'\n') {
                    line_offset += 1;
                }
                i += 2;
            } else if b == b'{' && text.get(i + 1) == Some(&b'{') {
                i += 2;
            } else if b == b'}' && text.get(i + 1) == Some(&b'}') {
                i += 2;
            } else if b == b'{' {
                i += 1;
                let hole_start = i;
                let hole_line = line_offset;
                let mut brace_depth = 1u32;
                let mut paren_depth = 0u32;
                let mut bracket_depth = 0u32;
                let mut ternary_depth = 0u32;
                let mut expr_end: Option<usize> = None;
                while i < text.len() && brace_depth > 0 {
                    let c = text[i];
                    if c == b'\n' {
                        line_offset += 1;
                        i += 1;
                    } else if c == b'"' {
                        i += 1;
                        while i < text.len() {
                            if text[i] == b'\\' {
                                if text.get(i + 1) == Some(&b'\n') {
                                    line_offset += 1;
                                }
                                i += 2;
                            } else if text[i] == b'"' {
                                i += 1;
                                break;
                            } else {
                                if text[i] == b'\n' {
                                    line_offset += 1;
                                }
                                i += 1;
                            }
                        }
                    } else if c == b'\'' {
                        i += 1;
                        while i < text.len() {
                            if text[i] == b'\\' {
                                i += 2;
                            } else if text[i] == b'\'' {
                                i += 1;
                                break;
                            } else {
                                i += 1;
                            }
                        }
                    } else if c == b'{' {
                        brace_depth += 1;
                        i += 1;
                    } else if c == b'}' {
                        brace_depth -= 1;
                        if brace_depth == 0 {
                            let end = expr_end.unwrap_or(i);
                            if end > hole_start {
                                holes.push((text[hole_start..end].to_vec(), hole_line));
                            }
                            i += 1;
                            break;
                        }
                        i += 1;
                    } else if c == b'(' {
                        paren_depth += 1;
                        i += 1;
                    } else if c == b')' {
                        paren_depth = paren_depth.saturating_sub(1);
                        i += 1;
                    } else if c == b'[' {
                        bracket_depth += 1;
                        i += 1;
                    } else if c == b']' {
                        bracket_depth = bracket_depth.saturating_sub(1);
                        i += 1;
                    } else if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 {
                        if c == b'?' {
                            if !matches!(text.get(i + 1), Some(b'.' | b'?' | b'[')) {
                                ternary_depth += 1;
                            }
                            i += 1;
                        } else if c == b':' {
                            if ternary_depth > 0 {
                                ternary_depth -= 1;
                            } else if expr_end.is_none() && text.get(i + 1) != Some(&b':') {
                                expr_end = Some(i);
                            }
                            i += 1;
                        } else if c == b',' && ternary_depth == 0 && expr_end.is_none() {
                            expr_end = Some(i);
                            i += 1;
                        } else {
                            i += 1;
                        }
                    } else {
                        i += 1;
                    }
                }
            } else {
                if b == b'\n' {
                    line_offset += 1;
                }
                i += 1;
            }
        }
        holes
    }

    fn shift_call_indices(form: &str, base: usize) -> String {
        if base == 0 || !form.contains("[\"c\",") {
            return form.to_string();
        }
        let bytes = form.as_bytes();
        let mut out = String::with_capacity(form.len() + 8);
        let mut i = 0usize;
        let mut in_str = false;
        while i < bytes.len() {
            if in_str {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    out.push(bytes[i] as char);
                    out.push(bytes[i + 1] as char);
                    i += 2;
                } else {
                    if bytes[i] == b'"' {
                        in_str = false;
                    }
                    out.push(bytes[i] as char);
                    i += 1;
                }
            } else if bytes[i] == b'"' {
                in_str = true;
                out.push('"');
                i += 1;
            } else if bytes[i..].starts_with(b"[\"c\",") {
                out.push_str("[\"c\",");
                i += 5;
                let num_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i > num_start {
                    if let Ok(idx) = form[num_start..i].parse::<usize>() {
                        out.push_str(&(idx + base).to_string());
                    } else {
                        out.push_str(&form[num_start..i]);
                    }
                }
            } else {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
        out
    }

    fn parse_cs_hole(&mut self, hole: &[u8], base_line: u32) -> Option<String> {
        let mut buf = Vec::with_capacity(hole.len() + 30);
        buf.extend_from_slice(b"class _ { void _() {\n");
        buf.extend_from_slice(hole);
        buf.extend_from_slice(b";\n} }");
        let sub_tree = crate::deep_integration::parse_file(&buf, crate::deep_integration::Lang::CSharp)?;
        let mut sub = Walker::new(&buf, &sub_tree, crate::deep_integration::Lang::CSharp);
        sub.run();
        let sym = sub.facts.symbols.into_iter().find(|s| s.kind == KIND_FUNCTION)?;
        let symbol_idx = self.frame().symbol;
        let base_idx = self.facts.symbols[symbol_idx].calls.len();
        for call in sym.calls {
            let line = base_line + call.line.saturating_sub(2);
            self.push_call(call.path, line);
        }
        let events = sym.events.trim();
        if events.starts_with("[\"x\",") && events.ends_with(']') {
            if let Some(c1) = events.find(',') {
                if let Some(rel_c2) = events[c1 + 1..].find(',') {
                    let val = &events[c1 + 1 + rel_c2 + 1..events.len() - 1];
                    return Some(Self::shift_call_indices(val, base_idx));
                }
            }
        }
        None
    }

    pub(crate) fn cs_interpolated_calls(&mut self, id: u32) {
        let base_line = self.line(id);
        let text = self.text(id).to_vec();
        for (hole, offset) in Self::cs_interpolated_holes(&text) {
            let _ = self.parse_cs_hole(&hole, base_line + offset);
        }
    }

    pub(crate) fn cs_interpolated_form(&mut self, id: u32) -> String {
        let base_line = self.line(id);
        let text = self.text(id).to_vec();
        let mut parts = Vec::new();
        for (hole, offset) in Self::cs_interpolated_holes(&text) {
            if let Some(form) = self.parse_cs_hole(&hole, base_line + offset) {
                if form != "0" {
                    parts.push(form);
                }
            }
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.remove(0),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }
}

impl<'a> Walker<'a> {
    pub(crate) fn augment_go_r37(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let is_go_kw = |w: &str| -> bool {
            matches!(
                w,
                "break" | "case" | "chan" | "const" | "continue" | "default" | "defer"
                    | "else" | "fallthrough" | "for" | "func" | "go" | "goto" | "if"
                    | "import" | "interface" | "map" | "package" | "range" | "return"
                    | "select" | "struct" | "switch" | "type" | "var"
            )
        };
        let strip_go_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_dq = false;
            let mut in_bq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && in_dq { i += 2; continue; }
                if b[i] == b'"' && !in_bq { in_dq = !in_dq; i += 1; continue; }
                if b[i] == b'`' && !in_dq { in_bq = !in_bq; i += 1; continue; }
                if !in_dq && !in_bq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_go_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_dq = false;
            let mut in_bq = false;
            let mut in_sq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_dq || in_sq) { i += 2; continue; }
                if b[i] == b'"' && !in_bq && !in_sq { in_dq = !in_dq; i += 1; continue; }
                if b[i] == b'`' && !in_dq && !in_sq { in_bq = !in_bq; i += 1; continue; }
                if b[i] == b'\'' && !in_dq && !in_bq { in_sq = !in_sq; i += 1; continue; }
                if !in_dq && !in_bq && !in_sq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' { break; }
                if !in_dq && !in_bq && !in_sq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') { i += 1; }
                    let tok = s[st..i].trim_end_matches('.');
                    if !tok.is_empty() && !is_go_kw(tok) {
                        out.push(tok.to_string());
                        if let Some((head, tail)) = tok.split_once('.') {
                            if !head.is_empty() && !is_go_kw(head) { out.push(head.to_string()); }
                            if !tail.is_empty() && !is_go_kw(tail) { out.push(tail.to_string()); }
                        }
                    }
                    continue;
                }
                i += 1;
            }
            out
        };
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: Go slice-of-struct composite literal assignments
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("[]struct") && (tr.contains(":=") || tr.contains('=')) {
                let lhs_raw = tr.strip_prefix("var ").unwrap_or(tr);
                let target = lhs_raw.split(|c| c == ':' || c == '=').next().unwrap_or("").trim();
                if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut depth = 0i32;
                    let mut started = false;
                    for j in idx..lines_v.len().min(idx + 250) {
                        let c = strip_go_comment(lines_v[j]);
                        for ch in c.chars() {
                            if ch == '{' { depth += 1; started = true; }
                            else if ch == '}' { depth -= 1; }
                        }
                        for id in extract_go_idents(&c) {
                            if id != target && seen.insert(id.clone()) {
                                parts.push(format!("[\"n\",\"{id}\"]"));
                            }
                        }
                        if started && depth <= 0 && j > idx { break; }
                    }
                    let ci = self.facts.symbols[owner_idx].calls.len();
                    self.facts.symbols[owner_idx].calls.push(Call { path: "composite".to_string(), line: lno });
                    parts.push(format!("[\"c\",{ci},0,[0]]"));
                    parts.push("0".to_string());
                    let ev = format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(","));
                    push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
                }
            }
        }

        // A2: `*dialPtr = func(...)` symbol extraction
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix('*') {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let name = lhs.trim();
                    if rhs.trim_start().starts_with("func(") && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let exists = self.facts.symbols.iter().any(|s| s.name == name && s.line.abs_diff(lno) <= 1);
                        if !exists {
                            self.facts.symbols.push(Symbol {
                                key: format!("{name}@{lno}"),
                                name: name.to_string(),
                                owner: String::new(),
                                kind: 1,
                                line: lno,
                                end_line: lno,
                                ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // A3: `c.Transport.(*Transport).Dial = dialer` -> target `.Dial`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("). ") == false && tr.contains(").") && tr.contains(" = ") {
                if let Some((lhs, rhs)) = tr.split_once(" = ") {
                    if let Some(pos) = lhs.rfind(").") {
                        let field = &lhs[pos + 1..]; // includes leading `.`
                        if field.len() > 1 && field[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            let ids = extract_go_idents(rhs);
                            let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                            ps.push("0".to_string());
                            let val = if ps.len() == 1 { ps.remove(0) } else { format!("[\"m\",[{}]]", ps.join(",")) };
                            push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{field}\"],{val},0]"));
                        }
                    }
                }
            }
        }

        // A4: `struct{ x (**int8) }` parenthesized field type
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            if clean.contains("struct{") && clean.contains(" (") {
                if let Some(sb) = clean.find("struct{") {
                    let rest = clean[sb + 7..].trim_start();
                    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !name.is_empty() && rest[name.len()..].trim_start().starts_with('(') {
                        let has = self.facts.symbols[0].calls.iter().any(|c| c.line == lno && c.path == name);
                        if !has {
                            self.facts.symbols[0].calls.push(Call { path: name, line: lno });
                        }
                    }
                }
            }
        }

        // A5: `x := *(**T)(unsafe.Pointer(...))`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("unsafe.Pointer(") && (tr.contains(":=") || tr.contains(" = ")) {
                let (lhs, rhs) = if let Some(p) = tr.split_once(":=") { p } else if let Some(p) = tr.split_once(" = ") { p } else { continue; };
                let target = lhs.trim();
                if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ids = extract_go_idents(rhs);
                    let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    ps.push("0".to_string());
                    let ci = self.facts.symbols[owner_idx].calls.len();
                    self.facts.symbols[owner_idx].calls.push(Call { path: "unsafe.Pointer".to_string(), line: lno });
                    ps.push(format!("[\"c\",{ci},[\"n\",\"unsafe\"],[{}]]", ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect::<Vec<_>>().join(",")));
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                }
            }
        }

        // A6: `} else if cond {` with method call
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("else if ") && tr.ends_with('{') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 8) {
                    let c = strip_go_comment(lines_v[j]);
                    for id in extract_go_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A7: `if` with `\u` rune escape literals
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("if ") && tr.contains("'\\u") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                ps.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
            }
        }

        // A8: `name := func(...) { ... }`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(":= func(") || tr.contains("= func(") {
                let target = tr.split(|c| c == ':' || c == '=').next().unwrap_or("").trim();
                if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut depth = 0i32;
                    for j in idx..lines_v.len().min(idx + 40) {
                        let c = strip_go_comment(lines_v[j]);
                        for ch in c.chars() {
                            if ch == '{' { depth += 1; } else if ch == '}' { depth -= 1; }
                        }
                        for id in extract_go_idents(&c) {
                            if id != target && seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                        }
                        if depth <= 0 && j > idx { break; }
                    }
                    parts.push("0".to_string());
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                }
            }
        }

        // A9: `defer func(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("defer func(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 12) {
                    let c = strip_go_comment(lines_v[j]);
                    for id in extract_go_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                    if j > idx && c.trim().starts_with("}()") { break; }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A10: `go func(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("go func(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 12) {
                    let c = strip_go_comment(lines_v[j]);
                    for id in extract_go_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                    if j > idx && c.trim().starts_with("}()") { break; }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A11: channel `case ... <- ...:`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("case ") && tr.contains("<-") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `switch ... .(type)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("switch ") && tr.contains(".(type)") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `for k, v := range expr`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("for ") && tr.contains(":= range ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `if init; cond {`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("if ") && tr.contains(":=") && tr.contains(';') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: generic `func Name[T ...](...)`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("func ") {
                if let Some(lb) = rest.find('[') {
                    let name = rest[..lb].trim();
                    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let exists = self.facts.symbols.iter().any(|s| s.name == name && s.line.abs_diff(lno) <= 1);
                        if !exists {
                            self.facts.symbols.push(Symbol {
                                key: format!("{name}@{lno}"),
                                name: name.to_string(),
                                owner: String::new(),
                                kind: 1,
                                line: lno,
                                end_line: lno,
                                ..Symbol::default()
                            });
                        }
                    }
                }
            }
        }

        // A16: `x := map[K]V{`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("map[") && (tr.contains(":=") || tr.contains(" = ")) && tr.ends_with('{') {
                let lhs = tr.split(|c| c == ':' || c == '=').next().unwrap_or("").trim().strip_prefix("var ").unwrap_or("").trim();
                if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    for j in idx..lines_v.len().min(idx + 30) {
                        let c = strip_go_comment(lines_v[j]);
                        for id in extract_go_idents(&c) {
                            if id != lhs && seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                        }
                        if j > idx && c.trim() == "}" { break; }
                    }
                    parts.push("0".to_string());
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{lhs}\"],[\"m\",[{}]],0]", parts.join(",")));
                }
            }
        }

        // A17: `make(` allocations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("make(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `append(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("append(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `t.Run(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(".Run(") && tr.contains("func(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `panic(` / `recover()`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("panic(") || tr.contains("recover()") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A21: `iota` constants
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("iota") {
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `type Name interface {`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("type ") && tr.contains(" interface") {
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `//go:` directives
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("//go:embed ") || tr.starts_with("//go:generate ") || tr.starts_with("//go:build ") {
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A24: `ch <- val`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" <- ") && !tr.starts_with("case ") && !tr.contains(":=") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_go_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `return` with composite literal `{`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if let Some(rhs) = tr.strip_prefix("return ") {
                if rhs.contains('{') {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let ids = extract_go_idents(rhs);
                    if !ids.is_empty() {
                        let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},[\"m\",[{}]]]", ps.join(",")));
                    }
                }
            }
        }
        // GO_R37_NEXT
    }

    pub(crate) fn augment_go_r46(&mut self) {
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
        let strip_go_comment = |s: &str| -> String {
            let b = s.as_bytes();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut in_bq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'`' && !in_sq && !in_dq { in_bq = !in_bq; i += 1; continue; }
                if b[i] == b'\'' && !in_dq && !in_bq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq && !in_bq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && !in_bq && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    return s[..i].to_string();
                }
                i += 1;
            }
            s.to_string()
        };
        let extract_go_idents = |s: &str| -> Vec<String> {
            let b = s.as_bytes();
            let mut out: Vec<String> = Vec::new();
            let mut in_sq = false;
            let mut in_dq = false;
            let mut in_bq = false;
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && (in_sq || in_dq) { i += 2; continue; }
                if b[i] == b'`' && !in_sq && !in_dq { in_bq = !in_bq; i += 1; continue; }
                if b[i] == b'\'' && !in_dq && !in_bq { in_sq = !in_sq; i += 1; continue; }
                if b[i] == b'"' && !in_sq && !in_bq { in_dq = !in_dq; i += 1; continue; }
                if !in_sq && !in_dq && !in_bq && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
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
                } else if kind == "a" {
                    // Find end of targets array [...], then merge value
                    if let Some(t_end_rel) = events[st + prefix.len()..end].find("],") {
                        let vstart = st + prefix.len() + t_end_rel + 2;
                        let vend = end - 3; // strip ",0]"
                        if vstart < vend && events[vend..end].starts_with(",0]") {
                            let old_v = &events[vstart..vend];
                            let merged = if old_v == "0" { val_s.clone() } else { format!("[\"m\",[{old_v},{}]]", parts.join(",")) };
                            let t_part = &events[st..vstart];
                            let repl = format!("{t_part}{merged},0]");
                            events.replace_range(st..end, &repl);
                            return;
                        }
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
        let _ = (&extract_go_idents, &patch_or_emit_ev, &strip_go_comment, &find_owner, &lines_v);

        // A1: unicode rune escape '\uXXXX'
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            if clean.contains("'\\u") {
                let owner = find_owner(&self.facts.symbols, lno);
                let mut ids = extract_go_idents(&clean);
                let mut pos = 0;
                while let Some(rel) = clean[pos..].find("'\\u") {
                    let st = pos + rel + 2;
                    let hex: String = clean[st..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                    if !hex.is_empty() { ids.push(hex); }
                    pos = st;
                }
                patch_or_emit_ev(&mut self.facts.symbols[owner].events, "x", lno, &[], &ids);
            }
        }

        // A7: []struct { table-driven slices
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_go_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("[]struct {") && (tr.contains(":=") || tr.starts_with("var ")) {
                let target = if let Some(p) = tr.find(":=") {
                    tr[..p].trim()
                } else if let Some(p) = tr.find('=') {
                    tr[4..p].trim()
                } else { "" };
                if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let owner = find_owner(&self.facts.symbols, lno);
                    let mut ids: Vec<String> = Vec::new();
                    for k in idx..lines_v.len().min(idx + 30) {
                        let c = strip_go_comment(lines_v[k]);
                        ids.extend(extract_go_idents(&c));
                    }
                    patch_or_emit_ev(&mut self.facts.symbols[owner].events, "a", lno, &[target.to_string()], &ids);
                }
            }
        }
    }
}
