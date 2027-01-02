//! C#: what the walk reads off its tree.

use std::borrow::Cow;

use super::*;

impl<'a> Walker<'a> {
    /// C# node forms the shared arms read as something else, or `None` when
    /// they already read it right. `true`/`false`/`null` are literals the
    /// record writes as names, not as the constant a missing value becomes.
    pub(super) fn csharp_form(&mut self, id: u32) -> Option<String> {
        if self.node(id).first_child == NONE {
            return Some(match self.kind(id) {
                "interpolated_string_literal" | "raw_string_literal" => self.csharp_text(id),
                _ => match self.csharp_word_cow(id) {
                    Some(word) => {
                        let mut out = String::with_capacity(word.len() + 8);
                        out.push_str("[\"n\",");
                        push_string(&mut out, &word);
                        out.push(']');
                        out
                    }
                    None => "0".to_string(),
                },
            });
        }
        if self.csharp_is_call(id) {
            return Some(self.csharp_call(id));
        }
        Some(match self.kind(id) {
            "member_access" | "conditional_member_access" | "alias_qualified_expression" | "qualified_type"
            | "alias_qualified_type" | "element_access" => self.csharp_member(id),
            // `(name, Load(x))`, `[1, ..rest]`, `table[i, j]`: the values between
            // the commas.
            "parenthesized_expression" if self.csharp_is_tuple(id) => self.csharp_wrap_children(id, 't', true),
            "tuple_type" | "tuple_designation" | "collection_expression" | "subscript" | "dimensions"
            | "arguments" | "formal_parameters" | "indexer_parameters" => {
                let target = match self.csharp_only_operand(id) {
                    Some(list) if self.kind(list) == "collection_items" => list,
                    _ => id,
                };
                self.csharp_wrap_children(target, 't', false)
            }
            // `string[] names = { "*" };`: a list, also of one value.
            "array_initializer" => self.csharp_wrap_children(id, 'm', false),
            // The body of a block lambda is statements, which the walk files.
            "block" => "0".to_string(),
            "lambda_expression" | "typed_lambda_expression" => {
                self.csharp_last_operand(id).map_or_else(|| "0".to_string(), |body| self.form(body))
            }
            // `a + b + c + …` nests one level a term: read it as one list.
            "binary_expression" => {
                let mut items = Vec::new();
                let mut spine = id;
                while self.kind(spine) == "binary_expression" {
                    let mut first = NONE;
                    let tail_start = items.len();
                    let mut child = self.node(spine).first_child;
                    while child != NONE {
                        if self.csharp_carries_value(child) {
                            if first == NONE {
                                first = child;
                            } else {
                                items.push(child);
                            }
                        }
                        child = self.node(child).next_sibling;
                    }
                    if first == NONE {
                        break;
                    }
                    if items.len() - tail_start > 1 {
                        items[tail_start..].reverse();
                    }
                    spine = first;
                }
                items.push(spine);
                items.reverse();
                self.csharp_merge(&items)
            }
            // `from x in xs where x.Ok select x.Name`: a query is one value of
            // the words it is written in, its names and its calls.
            "query_expression" | "from_clause" | "let_clause" | "where_clause" | "join_clause" | "orderby_clause"
            | "select_clause" | "group_clause" | "query_continuation" => {
                let mut parts = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    match self.leaf_name(child) {
                        Some(word) if self.is_layout(child) => parts.push(names_value(&[word])),
                        None if self.is_layout(child) => {}
                        _ => parts.push(self.form(child)),
                    }
                    child = self.node(child).next_sibling;
                }
                merged(parts)
            }
            "modifiers" | "type_parameter_constraints" => names_value(&self.c_words_of(id)),
            "attribute_section" => match self.csharp_attribute_section(id, false) {
                text if text.is_empty() => "0".to_string(),
                text => text,
            },
            _ => self.csharp_merge_children(id),
        })
    }

    /// Read a C# node the shared arms have no reader for; `false` leaves it to
    /// them.
    pub(super) fn csharp_enter(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "field_declaration" | "event_declaration" | "local_variable_declaration" | "using_declaration" => {
                self.csharp_declaration(id)
            }
            "using_header" | "fixed_header" if self.child_of_kind(id, "=").is_some() => self.csharp_declaration(id),
            // `using (reader = new Reader(path))`
            "using_header" => {
                for value in self.csharp_operands(id) {
                    if let ("assignment_expression", [target, .., made]) = (self.kind(value), &self.csharp_operands(value)[..]) {
                        self.csharp_bind(self.path_of(*target), *made);
                    }
                }
            }
            "branch_tail" => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let next = self.node(child).next_sibling;
                    if self.csharp_carries_value(child) {
                        let line = self.line(child);
                        let form = self.form(child);
                        if form != "0" {
                            self.lexer_event(b'x', line, &[], &form, false);
                        }
                    }
                    child = next;
                }
            }
            "expression_bodied_member" => {
                self.csharp_arrow_body(id);
            }
            "lock_statement" => {
                self.condition_before(id);
                self.event("[\"b\"]");
            }
            "enum_body" => {}
            // `[assembly: Guid("..")]`: a section no declaration follows is a
            // statement of the file.
            "compilation_unit" => {
                for list in self.children(id) {
                    let sections = if self.kind(list) == "attributes" { self.children(list) } else { Vec::new() };
                    for section in sections {
                        let value = self.form(section);
                        if value != "0" {
                            self.lexer_event(b'x', self.line(section), &[], &value, false);
                        }
                    }
                }
                return false;
            }
            "method_declaration" | "constructor_declaration" | "delegate_declaration" => {
                let mut has_body = false;
                let mut has_alt = false;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    match self.kind(child) {
                        "block" | "=>" => has_body = true,
                        "member_alternative" => has_alt = true,
                        _ => {}
                    }
                    child = self.node(child).next_sibling;
                }
                if !has_body || has_alt {
                    self.csharp_header_event(id);
                }
                return false;
            }
            "indexer_declaration" | "operator_declaration" | "conversion_operator_declaration" | "property_declaration"
            | "accessor_declaration" => {
                if !self.csharp_arrow_body(id) {
                    self.csharp_header_event(id);
                }
            }
            // `public string Key { get; set; } = "a";`: the initialiser is a
            // statement behind the accessors.
            "property_tail" => {
                let children = self.children(id);
                if let (Some(&value), Some(&mark)) = (self.csharp_operands(id).last(), children.first()) {
                    let value = self.form(value);
                    self.lexer_event(b'x', self.line(mark), &[], &value, false);
                }
            }
            "expression_statement" => return self.csharp_first_operand(id).is_some_and(|value| {
                let line = self.line(id);
                self.csharp_binding(value, line)
            }),
            "closed_expression_statement" => {
                if let Some(value) = self.csharp_first_operand(id) {
                    let line = self.line(id);
                    if !self.csharp_binding(value, line) {
                        let form = self.form(value);
                        if form != "0" {
                            self.lexer_event(b'x', line, &[], &form, false);
                        }
                    }
                }
            }
            "for_statement" => {
                let header = self.child_of_kind(id, "for_header").map(|header| self.children(header)).unwrap_or_default();
                let mut parts = Vec::new();
                let first = self.csharp_split(&header, &[";"]).swap_remove(0);
                for declarator in self.csharp_split(&first, &[","]) {
                    let assignment = declarator.iter().copied().find(|&child| self.kind(child) == "assignment_expression");
                    let declarator = assignment.map_or(declarator, |assignment| self.children(assignment));
                    let Some(mark) = declarator.iter().position(|&child| self.kind(child) == "=") else { continue };
                    let target = declarator[..mark].last().map(|&target| self.path_of(target)).unwrap_or_default();
                    if let (false, Some(&value)) = (target.is_empty(), declarator[mark + 1..].last()) {
                        let value = self.form(value);
                        self.lexer_event(b'a', self.line(id), &[target], &value, false);
                    }
                }
                for piece in self.csharp_split(&header, &[",", ";"]) {
                    let items: Vec<u32> = piece.into_iter().filter(|&child| self.csharp_carries_value(child)).collect();
                    if !items.is_empty() {
                        parts.push(self.csharp_merge(&items));
                    }
                }
                if !parts.is_empty() {
                    self.lexer_event(b'x', self.line(id), &[], &format!("[\"t\",[{}]]", parts.join(",")), false);
                }
                self.event("[\"b\"]");
            }
            // `[Obsolete] Read = 1`, `Write`
            "enum_member" => {
                let children = self.children(id);
                let mark = children.iter().position(|&child| self.kind(child) == "=");
                let name = children[..mark.unwrap_or(children.len())].last().and_then(|&name| self.leaf_name(name));
                let mut parts = Vec::new();
                self.csharp_attributes(id, &mut false, &mut parts);
                match (name, mark, children.last()) {
                    (Some(name), Some(_), Some(&value)) => {
                        parts.push(self.form(value));
                        self.lexer_event(b'a', self.line(id), &[name], &merged(parts), false);
                    }
                    (Some(name), ..) => {
                        parts.push(names_value(&[name]));
                        self.lexer_event(b'x', self.line(id), &[], &merged(parts), false);
                    }
                    _ => {}
                }
            }
            // `yield return x` is read as a return, `yield break` as its words.
            "yield_statement" if self.child_of_kind(id, "break").is_some() => {
                self.lexer_event(b'x', self.line(id), &[], "[\"n\",\"break\"]", false);
            }
            "yield_statement" => self.return_statement(id),
            // `using Pair = (string Key, int Count);` names a type no file declares.
            "using_directive" => {
                let children = self.children(id);
                let mark = children.iter().position(|&child| self.kind(child) == "=");
                let named = self.csharp_operands(id).last().copied().filter(|&named| {
                    self.path_of(named).is_empty() || self.kind(named) == "generic_type"
                });
                if let (Some(mark), Some(named)) = (mark, named) {
                    let target = children[..mark].last().and_then(|&name| self.leaf_name(name));
                    let value = self.form(named);
                    self.lexer_event(b'a', self.line(id), &Vec::from_iter(target), &value, false);
                }
                return false;
            }
            // `catch (IOException e) when (Retry(e))`
            "catch_clause" => {
                let items: Vec<u32> = self.csharp_operands(id).into_iter().filter(|&child| self.kind(child) != "block").collect();
                if !items.is_empty() {
                    let value = self.csharp_merge(&items);
                    self.lexer_event(b'x', self.line(id), &[], &value, false);
                }
                self.event("[\"e\"]");
            }
            "lambda_expression" | "typed_lambda_expression" | "anonymous_method" => self.csharp_lambda(id),
            _ if self.csharp_records_calls(id) => {
                self.form(id);
            }
            _ => return false,
        }
        true
    }

    /// The name a C# definition is declared under: the word in front of its
    /// parameters, or behind the keyword of a type.
    pub(super) fn csharp_def_name(&self, id: u32) -> Option<String> {
        let mut last = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if matches!(
                self.kind(child),
                "type_parameters" | "formal_parameters" | "empty_arguments" | "class_parameters"
                    | "struct_parameters" | "record_parameters" | "base_list" | "type_parameter_constraints"
                    | "class_body" | "enum_body" | ":" | ";"
            ) {
                break;
            }
            if self.csharp_leaf_bytes(child).is_some() {
                last = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        last.and_then(|leaf| self.leaf_name(leaf))
    }

    /// `int Total(int seed) => Sum(seed);`: the body behind the arrow is the
    /// statement of the member's line, and its header is none.
    pub(super) fn csharp_arrow_body(&mut self, id: u32) -> bool {
        let mut found = false;
        let mut child = self.node(id).first_child;
        let mut waiting_value = false;
        let mut first_arm = true;
        while child != NONE {
            let next = self.node(child).next_sibling;
            let kind = self.kind(child);
            if kind == "=>" {
                found = true;
                waiting_value = true;
            } else if waiting_value && self.csharp_carries_value(child) {
                waiting_value = false;
                let line = if first_arm { self.line(id) } else { self.line(child) };
                first_arm = false;
                if !self.csharp_binding(child, line) {
                    let form = self.form(child);
                    if form != "0" {
                        self.lexer_event(b'x', line, &[], &form, false);
                    }
                }
            }
            child = next;
        }
        found
    }

    /// `private int a = 1, b = Load(x);`: one assignment to the first name, whose
    /// value lists the other declarators. A function takes the name it is bound
    /// to, and a member with no value is the statement of its own words.
    fn csharp_declaration(&mut self, id: u32) {
        let mut children = self.children(id);
        if let Some(tail) = self.child_of_kind(id, "event_tail") {
            children.pop();
            children.extend(self.children(tail));
        }
        let mut target = None;
        let mut values = Vec::new();
        let mut assigned = false;
        for declarator in self.csharp_split(&children, &[","]) {
            let mark = declarator.iter().position(|&child| self.kind(child) == "=");
            let head = &declarator[..mark.unwrap_or(declarator.len())];
            let Some(name) = head.iter().rev().find_map(|&child| self.leaf_name(child)) else { continue };
            let value = mark.and_then(|mark| declarator[mark..].iter().copied().filter(|&child| self.csharp_carries_value(child)).last());
            let mut parts = Vec::new();
            if target.is_some() {
                parts.push(names_value(&[name.clone()]));
            }
            if let Some(value) = value {
                if self.csharp_is_function(value) {
                    self.bound.push((value, name.clone()));
                } else {
                    assigned = true;
                    parts.push(self.form(value));
                    self.csharp_bind(name.clone(), value);
                }
            }
            target.get_or_insert(name);
            values.push(merged(parts));
        }
        if let Some(target) = target.filter(|_| assigned) {
            let value = if values.len() > 1 { format!("[\"t\",[{}]]", values.join(",")) } else { merged(values) };
            self.lexer_event(b'a', self.line(id), &[target], &value, false);
        } else if matches!(self.kind(id), "field_declaration" | "event_declaration") && self.child_of_kind(id, "=").is_none() {
            self.csharp_header_event(id);
        }
    }

    /// `store = new Data.Store<Row>(path)` binds the class it makes.
    fn csharp_bind(&mut self, target: String, value: u32) {
        let mut value = value;
        while !self.csharp_is_call(value) {
            let Some(first) = self.csharp_first_operand(value) else { return };
            value = first;
        }
        if self.kind(value) != "object_creation" {
            return;
        }
        let path = self.csharp_first_operand(value).map(|made| self.path_of(made)).unwrap_or_default();
        let class = path.rsplit('.').next().unwrap_or("");
        if class.starts_with(|ch: char| ch.is_uppercase()) {
            self.facts.vars.push((target, class.to_string()));
        }
    }

    /// Append a C# declaration's attribute list to its header event. Only the
    /// first section is written; every later one is record-only, because that
    /// is where the one-pass reader puts it.
    fn csharp_attributes(&mut self, id: u32, attributed: &mut bool, parts: &mut Vec<String>) {
        if matches!(self.kind(id), "attribute_section" | "attribute_list") {
            let value = self.csharp_attribute_section(id, *attributed);
            *attributed = true;
            if !value.is_empty() {
                parts.push(value);
            }
            return;
        }
        let mut section = self.node(id).first_child;
        while section != NONE {
            let next = self.node(section).next_sibling;
            if matches!(self.kind(section), "attributes" | "attribute_section" | "attribute_list") {
                self.csharp_attributes(section, attributed, parts);
            }
            section = next;
        }
    }

    /// One C# attribute section as the lexer writes it: `["t",[ … ]]` with a
    /// call per attribute that has arguments and a name per attribute that has
    /// none. `record_only` writes the calls and no value, which is what a
    /// second section on one declaration does: the lexer keeps its calls and
    /// never puts it in the header event.
    fn csharp_attribute_section(&mut self, id: u32, record_only: bool) -> String {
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
            if list.is_none() {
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
                    if self.kind(node) == "named_attribute_argument" {
                        let mut keyed = "[\"k\",".to_string();
                        push_string(&mut keyed, &name);
                        format!("{keyed},{value}]")
                    } else {
                        let mut head = "[\"n\",".to_string();
                        push_string(&mut head, &name);
                        head.push(']');
                        format!("[\"m\",[{head},{value}]]")
                    }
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

    /// `(var a, b) = Load(x)` binds every name of the tuple, a function takes
    /// the name it is assigned to, and `a = new A(x) with { B = y }` binds the
    /// class at the head of its value.
    fn csharp_binding(&mut self, id: u32, line: u32) -> bool {
        if self.kind(id) != "assignment_expression" {
            return false;
        }
        let target = self.node(id).first_child;
        if target == NONE {
            return false;
        }
        let mut value = target;
        let mut next = self.node(value).next_sibling;
        while next != NONE {
            value = next;
            next = self.node(value).next_sibling;
        }
        if self.csharp_is_tuple(target) {
            let targets = self.csharp_targets(target);
            let form = self.form(value);
            self.lexer_event(b'a', line, &targets, &form, false);
            return true;
        }
        let path = self.path_of(target);
        let name = path.rsplit('.').next().unwrap_or("");
        if self.kind(target) != "element_access" && !name.is_empty() && self.csharp_is_function(value) {
            self.form(target);
            self.bound.push((value, name.to_string()));
            return true;
        }
        if self.kind(value) == "with_expression" && !path.contains('.') {
            self.csharp_bind(path, value);
        }
        self.assignment_at(id, self.child_of_kind(id, "=").is_none(), line);
        true
    }

    fn csharp_split(&self, nodes: &[u32], marks: &[&str]) -> Vec<Vec<u32>> {
        nodes.split(|&node| marks.contains(&self.kind(node))).map(<[u32]>::to_vec).collect()
    }

    /// The names `a`, `int a` or `(a, var b)` binds.
    pub(super) fn csharp_targets(&self, id: u32) -> Vec<String> {
        match self.kind(id) {
            "var" => Vec::new(),
            _ if self.csharp_is_tuple(id) => self.csharp_operands(id).into_iter().flat_map(|child| self.csharp_targets(child)).collect(),
            "declaration_expression" => self.children(id).last().and_then(|&name| self.leaf_name(name)).into_iter().collect(),
            _ => Some(self.path_of(id)).filter(|path| !path.is_empty()).into_iter().collect(),
        }
    }

    /// `(a, b)` is a tuple, `(a)` its value in parentheses.
    fn csharp_is_tuple(&self, id: u32) -> bool {
        self.kind(id) == "tuple_designation" || (self.kind(id) == "parenthesized_expression" && self.child_of_kind(id, ",").is_some())
    }

    fn csharp_is_function(&self, id: u32) -> bool {
        matches!(self.kind(id), "lambda_expression" | "typed_lambda_expression" | "anonymous_method")
    }

    /// `Func<int, int> twice = x => x * 2;`: a function bound to a name is a
    /// symbol under that name. One that is passed along stays part of the
    /// statement it is written in.
    fn csharp_lambda(&mut self, id: u32) {
        let Some(at) = self.bound.iter().position(|&(node, _)| node == id) else { return };
        let (_, name) = self.bound.remove(at);
        let operands = self.csharp_operands(id);
        let Some((&body, heads)) = operands.split_last() else { return };
        let mut params = Vec::new();
        for &head in heads.iter().filter(|&&head| self.kind(head) != "async") {
            self.csharp_parameters(head, &mut params);
        }
        let class = self.frame().class.clone();
        let index = self.add_symbol(name, String::new(), KIND_FUNCTION, self.line(id), params);
        self.stack.push(Frame { node: id, symbol: index, class, receiver: String::new(), container: false, defines: Some(index) });
        if self.kind(body) != "block" {
            let value = self.form(body);
            self.lexer_event(b'r', self.line(body), &[], &value, false);
        }
    }

    fn csharp_parameters(&self, id: u32, params: &mut Vec<String>) {
        match self.kind(id) {
            "lambda_parameters" | "lambda_parameter_clause" | "lambda_parameter_list" | "formal_parameters" => {
                for child in self.csharp_operands(id) {
                    self.csharp_parameters(child, params);
                }
            }
            "lambda_parameter" | "parameter" => params.extend(self.csharp_parameter_name(id)),
            _ => params.extend(self.csharp_word(id)),
        }
    }

    /// `ref List<Row> rows = null` names `rows`.
    pub(super) fn csharp_parameter_name(&self, id: u32) -> Option<String> {
        let mut last = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == "=" {
                break;
            }
            if self.csharp_leaf_bytes(child).is_some() {
                last = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        last.and_then(|leaf| self.leaf_name(leaf))
    }

    /// The words, types, attributes and base calls a declaration writes in front
    /// of its body.
    pub(super) fn csharp_header_event(&mut self, id: u32) {
        let call = self.csharp_header_call(id);
        let mut parts = Vec::new();
        let mut attributed = false;
        let mut child = self.node(id).first_child;
        while child != NONE {
            let next = self.node(child).next_sibling;
            match self.kind(child) {
                "class_body" | "enum_body" | "property_body" | "property_tail" | "event_tail" | "block" => {}
                "attributes" | "attribute_section" => self.csharp_attributes(child, &mut attributed, &mut parts),
                "modifiers" | "type_parameter_constraints" => parts.extend(self.c_words_of(child).into_iter().map(|word| names_value(&[word]))),
                "base_list" => {
                    let bases = self.csharp_operands(child);
                    for (at, &base) in bases.iter().enumerate() {
                        match bases.get(at + 1).filter(|&&list| self.kind(list) == "arguments") {
                            _ if self.kind(base) == "arguments" => {}
                            Some(&list) => {
                                let index = self.push_call(self.path_of(base), self.line(base));
                                let arguments = self.csharp_arguments(list);
                                parts.push(self.form(base));
                                parts.push(format!("[\"c\",{index},0,{arguments}]"));
                            }
                            None => parts.push(self.form(base)),
                        }
                    }
                }
                "this" => parts.push(names_value(&["self".to_string()])),
                "formal_parameters" if call.is_some() => {
                    let parameters: Vec<String> = self.csharp_operands(child).into_iter().map(|parameter| self.form(parameter)).collect();
                    parts.extend(call.iter().map(|call| format!("{call},[{}]]", parameters.join(","))));
                }
                _ => match self.leaf_name(child) {
                    Some(word) => parts.push(names_value(&[word])),
                    None if self.csharp_carries_value(child) => parts.push(self.form(child)),
                    None => {}
                },
            }
            child = next;
        }
        if !parts.is_empty() {
            self.lexer_event(b'x', self.line(id), &[], &merged(parts), false);
        }
    }

    /// `void Run(int x);`, `static abstract T IShape<T>.Make();`: a member with
    /// no body reads as a call of its name, behind the interface it implements.
    fn csharp_header_call(&mut self, id: u32) -> Option<String> {
        let children = self.children(id);
        if !matches!(self.kind(id), "method_declaration" | "constructor_declaration" | "delegate_declaration") {
            return None;
        }
        let end = children.iter().position(|&child| self.kind(child) == "formal_parameters")?;
        let mut pieces = children[..end].iter().rev().filter(|&&child| !matches!(self.kind(child), "type_arguments" | "type_parameters"));
        let &named = pieces.next()?;
        let name = self.leaf_name(named)?;
        let mut owner = Vec::new();
        while pieces.next().is_some_and(|&mark| matches!(self.kind(mark), "." | "::")) {
            owner.insert(0, self.path_of(*pieces.next()?));
        }
        let receiver = if owner.is_empty() { "0".to_string() } else { names_value(&[owner.join(".")]) };
        owner.push(name);
        let index = self.push_call(owner.join("."), self.line(named));
        Some(format!("[\"c\",{index},{receiver}"))
    }

    /// The path a C# value or type is written as, empty when it is none:
    /// `node!.Next` and `rows[i].Next` are members of what they are read from,
    /// `Load(x).Next` is `.Next`.
    pub(super) fn csharp_path(&self, id: u32) -> Option<String> {
        let mut out = String::new();
        self.csharp_push_path(id, &mut out);
        Some(out)
    }

    /// Append the dotted path of `id` directly into `out`, avoiding intermediate
    /// `String` allocations per member-access dot.
    fn csharp_push_path(&self, id: u32, out: &mut String) {
        if self.node(id).first_child == NONE {
            if let Some(word) = self.csharp_word_cow(id) {
                out.push_str(&word);
            }
            return;
        }
        match self.kind(id) {
            "member_access" | "conditional_member_access" | "alias_qualified_expression" | "qualified_type"
            | "alias_qualified_type" => {
                if let Some((object, name)) = self.csharp_first_last_operand(id) {
                    self.csharp_push_path(object, out);
                    out.push('.');
                    self.csharp_push_path(name, out);
                }
            }
            "element_access" | "generic_type" | "alternative_type" | "null_forgiving" | "nullable_type" => {
                if let Some(object) = self.csharp_first_operand(id) {
                    self.csharp_push_path(object, out);
                }
            }
            "parenthesized_expression" | "parenthesized_type" | "typeof_expression" => {
                if let Some(object) = self.csharp_only_operand(id) {
                    self.csharp_push_path(object, out);
                }
            }
            "stackalloc_expression" => {
                if let Some(object) = self.csharp_second_operand(id) {
                    self.csharp_push_path(object, out);
                }
            }
            _ => {}
        }
    }

    /// Zero-allocation C# leaf identifier byte slice matching `leaf_name(id)`.
    #[inline]
    fn csharp_leaf_bytes(&self, id: u32) -> Option<&'a [u8]> {
        if self.node(id).first_child != NONE {
            return None;
        }
        let text = self.text(id);
        let text = if text.starts_with(b"@") && text.len() > 1 && text[1] != b'"' { &text[1..] } else { text };
        let first = *text.first()?;
        if !(first.is_ascii_alphabetic() || first == b'_' || first >= 0x80 || first == b'\\') {
            return None;
        }
        if !text.iter().all(|&byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80 || byte == b'\\') {
            return None;
        }
        Some(text)
    }

    /// Zero-allocation C# word lookup matching `csharp_word(id)`.
    #[inline]
    fn csharp_word_cow(&self, id: u32) -> Option<Cow<'a, str>> {
        match self.kind(id) {
            "this" => Some(Cow::Borrowed("self")),
            "bool" | "byte" | "sbyte" | "short" | "ushort" | "int" | "uint" | "long" | "ulong" | "char" | "float" | "double"
            | "decimal" | "object" | "string" | "void" | "base" | "global" | "var" | "default" | "switch" | "with" | "stackalloc" | "out" | "async"
            | "readonly" => Some(String::from_utf8_lossy(self.text(id))),
            _ if self.is_layout(id) => None,
            _ => self.csharp_leaf_bytes(id).map(String::from_utf8_lossy),
        }
    }

    /// The name a C# leaf spells. The words the one-pass reader has no table
    /// for are names to it as well.
    fn csharp_word(&self, id: u32) -> Option<String> {
        self.csharp_word_cow(id).map(Cow::into_owned)
    }

    /// Whether reading the node records calls of its own, which must happen
    /// once however many values it is part of.
    pub(crate) fn csharp_records_calls(&self, id: u32) -> bool {
        matches!(self.kind(id), "interpolated_string_literal" | "raw_string_literal") || self.csharp_is_call(id)
    }

    fn csharp_is_call(&self, id: u32) -> bool {
        match self.kind(id) {
            "invocation_expression" | "conditional_invocation" | "generic_invocation" | "nameof_expression" => true,
            // `new int[3]` makes an array and calls nothing.
            "object_creation" => self.csharp_first_operand(id).is_some_and(|made| self.kind(made) != "array_type"),
            _ => false,
        }
    }

    /// `Load(x)`, `store.Get<T>(key)`, `new Store(path) { Size = 1 }`: the call
    /// under the name it is written with, the type arguments and the initialiser
    /// beside it.
    fn csharp_call(&mut self, id: u32) -> String {
        let made = self.kind(id) == "object_creation";
        let mut callee = None;
        let mut list = None;
        let mut beside = Vec::new();
        let mut initialiser = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            let next = self.node(child).next_sibling;
            if self.csharp_carries_value(child) {
                match self.kind(child) {
                    "arguments" | "nameof_arguments" => list = Some(child),
                    "type_arguments" => beside.push(self.form(child)),
                    "object_initializer" => initialiser.push(child),
                    _ => callee = Some(child),
                }
            }
            child = next;
        }
        let path = callee.map_or_else(|| "nameof".to_string(), |callee| self.path_of(callee));
        if path.is_empty() {
            // `Make(x)(y)`, `(a ?? b)(c)`: what is called has no name.
            let mut parts: Vec<String> = callee.map(|callee| self.form(callee)).into_iter().collect();
            parts.extend(list.map(|list| self.form(list)));
            return merged(parts);
        }
        let mut within = Vec::new();
        if let Some(callee) = callee {
            self.csharp_inner_values(callee, if made { &mut beside } else { &mut within });
        }
        let line = callee.map_or_else(|| self.line(id), |callee| self.call_line(callee, id));
        let receiver = match path.rsplit_once('.') {
            Some((object, _)) if !object.is_empty() && !object.starts_with('.') => {
                within.insert(0, names_value(&[object.to_string()]));
                merged(within)
            }
            _ => merged(within),
        };
        let index = self.push_call(path.clone(), line);
        let arguments = list.map_or_else(|| "[]".to_string(), |list| self.csharp_arguments(list));
        // `new Options { Size = 1 }` and `new Options;` name the type.
        beside.push(if made && list.is_none() {
            names_value(&[path])
        } else {
            format!("[\"c\",{index},{receiver},{arguments}]")
        });
        for child in initialiser {
            beside.push(self.form(child));
        }
        merged(beside)
    }

    fn csharp_arguments(&mut self, list: u32) -> String {
        let mut out = String::new();
        let mut child = self.node(list).first_child;
        while child != NONE {
            let next = self.node(child).next_sibling;
            if self.csharp_carries_value(child) {
                if out.is_empty() {
                    out.reserve(32);
                    out.push('[');
                } else {
                    out.push(',');
                }
                // `rows.Select(Load)` names the function it passes.
                self.note_value_refs(child);
                out.push_str(&self.form(child));
            }
            child = next;
        }
        if out.is_empty() {
            "[]".to_string()
        } else {
            out.push(']');
            out
        }
    }

    /// `store.Size`, `rows[i].Next`, `Load(x).Next`: the path, and the values
    /// written inside it.
    fn csharp_member(&mut self, id: u32) -> String {
        let path = self.path_of(id);
        let mut parts = Vec::new();
        self.csharp_inner_values(id, &mut parts);
        if !path.is_empty() {
            parts.insert(0, names_value(&[path.trim_start_matches('.').to_string()]));
        }
        merged(parts)
    }

    /// The values a path is written around: the index of `rows[i].Next`, the
    /// types of `Pool<T>.Shared` and, where it starts with no name, the value it
    /// starts with.
    fn csharp_inner_values(&mut self, id: u32, values: &mut Vec<String>) {
        if self.node(id).first_child == NONE {
            if !self.csharp_has_word(id) {
                values.push(self.form(id));
            }
            return;
        }
        match self.kind(id) {
            "member_access" | "conditional_member_access" | "alias_qualified_expression" | "qualified_type"
            | "alias_qualified_type" | "element_access" | "generic_type" | "null_forgiving" | "nullable_type" => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let next = self.node(child).next_sibling;
                    if self.csharp_carries_value(child) {
                        self.csharp_inner_values(child, values);
                    }
                    child = next;
                }
            }
            "parenthesized_expression" | "parenthesized_type" if !self.path_of(id).is_empty() => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let next = self.node(child).next_sibling;
                    if self.csharp_carries_value(child) {
                        self.csharp_inner_values(child, values);
                    }
                    child = next;
                }
            }
            _ => values.push(self.form(id)),
        }
    }

    /// Zero-allocation check matching `csharp_word(id).is_some()`.
    #[inline]
    fn csharp_has_word(&self, id: u32) -> bool {
        match self.kind(id) {
            "this" | "bool" | "byte" | "sbyte" | "short" | "ushort" | "int" | "uint" | "long" | "ulong" | "char"
            | "float" | "double" | "decimal" | "object" | "string" | "void" | "base" | "global" | "var" | "default"
            | "switch" | "with" | "stackalloc" | "out" | "async" | "readonly" => true,
            _ if self.is_layout(id) => false,
            _ => self.csharp_leaf_bytes(id).is_some(),
        }
    }

    /// The children of a node that carry a value, collected in a single pass.
    fn csharp_operands(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                out.push(child);
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    #[inline]
    fn csharp_first_operand(&self, id: u32) -> Option<u32> {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                return Some(child);
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    #[inline]
    fn csharp_last_operand(&self, id: u32) -> Option<u32> {
        let mut last = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                last = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        last
    }

    #[inline]
    fn csharp_only_operand(&self, id: u32) -> Option<u32> {
        let mut found = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                if found.is_some() {
                    return None;
                }
                found = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        found
    }

    #[inline]
    fn csharp_second_operand(&self, id: u32) -> Option<u32> {
        let mut seen = 0u8;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                seen += 1;
                if seen == 2 {
                    return Some(child);
                }
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    #[inline]
    fn csharp_first_last_operand(&self, id: u32) -> Option<(u32, u32)> {
        let mut first = None;
        let mut last = None;
        let mut count = 0u32;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                if first.is_none() {
                    first = Some(child);
                }
                last = Some(child);
                count += 1;
            }
            child = self.node(child).next_sibling;
        }
        if count >= 2 { Some((first.unwrap(), last.unwrap())) } else { None }
    }

    #[inline]
    fn csharp_carries_value(&self, id: u32) -> bool {
        !self.is_layout(id) || self.csharp_has_word(id) || self.kind(id) == "raw_string_literal"
    }

    fn csharp_wrap_children(&mut self, id: u32, tag: char, keep_empty: bool) -> String {
        let mut out = String::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                if out.is_empty() {
                    out.reserve(48);
                    out.push_str("[\"");
                    out.push(tag);
                    out.push_str("\",[");
                } else {
                    out.push(',');
                }
                out.push_str(&self.form(child));
            }
            child = self.node(child).next_sibling;
        }
        if out.is_empty() {
            if keep_empty { format!("[\"{tag}\",[]]") } else { "0".to_string() }
        } else {
            out.push_str("]]");
            out
        }
    }

    fn csharp_merge_children(&mut self, id: u32) -> String {
        let mut first = NONE;
        let mut second = NONE;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.csharp_carries_value(child) {
                if first == NONE {
                    first = child;
                } else {
                    second = child;
                    break;
                }
            }
            child = self.node(child).next_sibling;
        }
        if first == NONE {
            return "0".to_string();
        }
        if second == NONE {
            return self.form(first);
        }
        let mut out = String::with_capacity(64);
        out.push_str("[\"m\",[");
        out.push_str(&self.form(first));
        out.push(',');
        out.push_str(&self.form(second));
        child = self.node(second).next_sibling;
        while child != NONE {
            if self.csharp_carries_value(child) {
                out.push(',');
                out.push_str(&self.form(child));
            }
            child = self.node(child).next_sibling;
        }
        out.push_str("]]");
        out
    }

    fn csharp_merge(&mut self, items: &[u32]) -> String {
        match items {
            [] => "0".to_string(),
            [only] => self.form(*only),
            [first, rest @ ..] => {
                let mut out = String::with_capacity(items.len() * 16 + 8);
                out.push_str("[\"m\",[");
                out.push_str(&self.form(*first));
                for &item in rest {
                    out.push(',');
                    out.push_str(&self.form(item));
                }
                out.push_str("]]");
                out
            }
        }
    }

    /// `$"{Load(x)} of {total:n0}"`: the values in the holes of a string. The
    /// text is one token to the grammar, so each hole is parsed on its own.
    fn csharp_text(&mut self, id: u32) -> String {
        let raw = self.text(id);
        if !raw.contains(&b'{') || !raw.contains(&b'$') {
            return "0".to_string();
        }
        let line = self.line(id);
        let mut parts = Vec::new();
        let mut has_complex = false;
        for (hole, _offset) in string_holes(raw) {
            if let Some(simple) = simple_hole_path(hole) {
                parts.push(names_value(&[simple.to_string()]));
            } else {
                has_complex = true;
                break;
            }
        }
        if has_complex {
            // Re-walk in source order when any hole needs full CST parsing.
            parts.clear();
            let text = self.text(id).to_vec();
            for (hole, offset) in string_holes(&text) {
                if let Some(simple) = simple_hole_path(hole) {
                    parts.push(names_value(&[simple.to_string()]));
                } else {
                    parts.extend(self.csharp_hole(hole, line + offset));
                }
            }
        }
        merged(parts)
    }

    fn csharp_hole(&mut self, hole: &[u8], line: u32) -> Option<String> {
        let lang = crate::deep_integration::Lang::CSharp;
        let mut source = Vec::with_capacity(hole.len() + 5);
        source.extend_from_slice(b"_ = ");
        source.extend_from_slice(hole);
        source.push(b';');
        let tree = crate::deep_integration::parse_file(&source, lang)?;
        let mut walker = Walker::new(&source, &tree, lang);
        let mut assignment = tree.root;
        while walker.kind(assignment) != "assignment_expression" {
            assignment = walker.children(assignment).into_iter().find(|&child| walker.node(child).first_child != NONE)?;
        }
        let value = walker.csharp_operands(assignment).last().copied()?;
        let base = self.facts.symbols[self.frame().symbol].calls.len();
        let form = walker.form(value);
        for call in std::mem::take(&mut walker.facts.symbols[0].calls) {
            self.push_call(call.path, line + call.line - 1);
        }
        Some(Self::shift_call_indices(&form, base))
    }
}

/// The holes of an interpolated string and the line each is written on, counted
/// from the first of the string. A raw string opens a hole with as many braces
/// as it has `$` in front; every other one doubles a brace to write it.
fn string_holes(text: &[u8]) -> Vec<(&[u8], u32)> {
    let head = text.iter().position(|&byte| byte == b'"').unwrap_or(text.len());
    let dollars = text[..head].iter().filter(|&&byte| byte == b'$').count();
    let verbatim = text[..head].contains(&b'@');
    let raw = !verbatim && text[head..].starts_with(b"\"\"\"");
    let mut holes = Vec::new();
    let mut at = if dollars == 0 { text.len() } else { head + 1 };
    let mut line = 0;
    while at < text.len() {
        let run = text[at..].iter().take_while(|&&byte| byte == b'{').count();
        let opens = if raw { run >= dollars } else { run % 2 == 1 };
        at += run;
        if opens {
            let (hole, after) = hole_end(&text[at..]);
            holes.push((&text[at..at + hole], line));
            line += text[at..at + after].iter().filter(|&&byte| byte == b'\n').count() as u32;
            at += after;
        } else if run == 0 {
            line += u32::from(text[at] == b'\n');
            at += if text[at] == b'\\' && !verbatim && !raw { 2 } else { 1 };
        }
    }
    holes
}

/// Where the expression of a hole ends, in front of its alignment or format,
/// and where its closing brace is.
fn hole_end(text: &[u8]) -> (usize, usize) {
    let mut depth = 0u32;
    let mut conditions = 0u32;
    let mut value = None;
    let mut at = 0;
    while at < text.len() {
        match text[at] {
            b'(' | b'[' | b'{' => depth += 1,
            b'}' if depth == 0 => break,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            // A format is text: a quote in it opens nothing.
            quote @ (b'"' | b'\'') if value.is_none() => {
                at += 1;
                while at < text.len() && text[at] != quote {
                    at += if text[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'?' if depth == 0 && matches!(text.get(at + 1), Some(b'.' | b'?' | b'[')) => at += 1,
            b'?' if depth == 0 => conditions += 1,
            b':' if depth == 0 && text.get(at + 1) == Some(&b':') => at += 1,
            b':' if depth == 0 && conditions > 0 => conditions -= 1,
            b':' | b',' if depth == 0 && conditions == 0 && value.is_none() => value = Some(at),
            _ => {}
        }
        at += 1;
    }
    let at = at.min(text.len());
    (value.unwrap_or(at), at)
}

/// Several values as their merge, one as itself, none as a constant.
fn merged(mut parts: Vec<String>) -> String {
    match parts.len() {
        0 => "0".to_string(),
        1 => parts.remove(0),
        _ => format!("[\"m\",[{}]]", parts.join(",")),
    }
}


/// Fast path for interpolated string holes that are a plain ASCII identifier
/// or dotted path (`{name}`, `{obj.Prop}`), avoiding a nested CST parse.
fn simple_hole_path(hole: &[u8]) -> Option<&str> {
    let trimmed = hole.trim_ascii();
    if trimmed.is_empty() {
        return None;
    }
    for segment in trimmed.split(|&b| b == b'.') {
        if segment.is_empty() || !(segment[0].is_ascii_alphabetic() || segment[0] == b'_') {
            return None;
        }
        if !segment[1..].iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        // Defer keywords with special CST / word semantics to the full parser.
        if matches!(
            segment,
            b"this" | b"true" | b"false" | b"null" | b"new" | b"typeof" | b"sizeof"
                | b"nameof" | b"default" | b"await" | b"ref" | b"out" | b"in" | b"is"
                | b"as" | b"from" | b"throw" | b"switch" | b"stackalloc" | b"checked"
                | b"unchecked" | b"delegate" | b"async" | b"static" | b"base" | b"global"
        ) {
            return None;
        }
    }
    std::str::from_utf8(trimmed).ok()
}
