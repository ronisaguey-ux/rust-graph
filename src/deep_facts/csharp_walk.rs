//! C#: what the walk reads off its tree.

use super::kotlin::names_value;
use super::*;

impl<'a> Walker<'a> {
    /// C# node forms the shared arms read as something else, or `None` when
    /// they already read it right. `true`/`false`/`null` are literals the
    /// record writes as names, not as the constant a missing value becomes.
    pub(super) fn csharp_form(&mut self, id: u32) -> Option<String> {
        if self.node(id).first_child == NONE {
            return Some(match self.kind(id) {
                "interpolated_string_literal" | "raw_string_literal" => self.csharp_text(id),
                _ => self.csharp_word(id).map_or_else(|| "0".to_string(), |word| names_value(&[word])),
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
            "parenthesized_expression" if self.csharp_is_tuple(id) => {
                let items: Vec<String> = self.csharp_operands(id).into_iter().map(|item| self.form(item)).collect();
                format!("[\"t\",[{}]]", items.join(","))
            }
            "tuple_type" | "tuple_designation" | "collection_expression" | "subscript" | "dimensions"
            | "arguments" | "formal_parameters" | "indexer_parameters" => {
                let mut items = self.csharp_operands(id);
                if let [list] = items[..] {
                    if self.kind(list) == "collection_items" {
                        items = self.csharp_operands(list);
                    }
                }
                let items: Vec<String> = items.into_iter().map(|item| self.form(item)).collect();
                if items.is_empty() { "0".to_string() } else { format!("[\"t\",[{}]]", items.join(",")) }
            }
            // The body of a block lambda is statements, which the walk files.
            "block" => "0".to_string(),
            "lambda_expression" | "typed_lambda_expression" => {
                self.csharp_operands(id).last().map_or_else(|| "0".to_string(), |&body| self.form(body))
            }
            // `a + b + c + …` nests one level a term: read it as one list.
            "binary_expression" => {
                let mut items = Vec::new();
                let mut spine = id;
                while self.kind(spine) == "binary_expression" {
                    let mut operands = self.csharp_operands(spine);
                    if operands.is_empty() {
                        break;
                    }
                    spine = operands.remove(0);
                    items.extend(operands.into_iter().rev());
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
                for child in self.children(id) {
                    match self.leaf_name(child) {
                        Some(word) if self.is_layout(child) => parts.push(names_value(&[word])),
                        None if self.is_layout(child) => {}
                        _ => parts.push(self.form(child)),
                    }
                }
                merged(parts)
            }
            "attribute_section" => match self.csharp_attribute_section(id, false) {
                text if text.is_empty() => "0".to_string(),
                text => text,
            },
            _ => {
                let items = self.csharp_operands(id);
                self.csharp_merge(&items)
            }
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
                if !self.children(id).into_iter().any(|child| matches!(self.kind(child), "block" | "=>")) {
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
            "expression_statement" => return self.csharp_operands(id).first().is_some_and(|&value| {
                let line = self.line(id);
                self.csharp_binding(value, line)
            }),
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
                self.lexer_event(b'x', self.line(id), &[], &names_value(&["break".to_string()]), false);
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
        let children = self.children(id);
        children
            .iter()
            .take_while(|&&child| {
                !matches!(self.kind(child), "type_parameters" | "formal_parameters" | "empty_arguments" | "class_parameters"
                    | "struct_parameters" | "record_parameters" | "base_list" | "type_parameter_constraints" | "class_body"
                    | "enum_body" | ":" | ";")
            })
            .filter_map(|&child| self.leaf_name(child))
            .last()
    }

    /// `int Total(int seed) => Sum(seed);`: the body behind the arrow is the
    /// statement of the member's line, and its header is none.
    pub(super) fn csharp_arrow_body(&mut self, id: u32) -> bool {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "=>") else { return false };
        let Some(value) = children[at + 1..].iter().copied().find(|&child| self.csharp_carries_value(child)) else { return true };
        let line = self.line(id);
        if !self.csharp_binding(value, line) {
            let form = self.form(value);
            if form != "0" {
                self.lexer_event(b'x', line, &[], &form, false);
            }
        }
        true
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
}
