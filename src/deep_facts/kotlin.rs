//! Language-specific walk extensions, split out of mod.rs.

use super::*;

impl<'a> Walker<'a> {
    /// Kotlin's path spellings the shared `path_of` arms cannot name, or
    /// `None` when they already do. `this@label` is one node but names the
    /// receiver it qualifies, and the record writes `this` as `self`.
    pub(super) fn kotlin_path(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "labeled_this" => Some("self".to_string()),
            _ => None,
        }
    }
}

impl<'a> Walker<'a> {
    /// Kotlin node forms the shared arms read as something else, or `None`
    /// when they already read it right. A callable reference names its
    /// receiver and the referenced name as one path: `Foo::bar` is `Foo.bar`
    /// to the one-pass reader, while the tree writes them as two nodes.
    pub(super) fn kotlin_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "callable_reference" => {
                let first = self.node(id).first_child;
                // `Any()::toString`: what is referred to is a member of a value.
                if first != NONE && self.kind(first) == "call_expression" {
                    return Some(self.form(first));
                }
                let mut text = String::new();
                let mut child = first;
                while child != NONE {
                    let kind = self.kind(child);
                    if !self.is_layout(child) && kind != "::" {
                        if !text.is_empty() {
                            text.push('.');
                        }
                        // `this::run`: the lexer's name for the receiver itself.
                        match kind {
                            "this" | "this_expression" => text.push_str("self"),
                            _ => text.push_str(&String::from_utf8_lossy(self.text(child))),
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                if text.is_empty() {
                    Some("0".to_string())
                } else {
                    let mut out = String::with_capacity(text.len() + 8);
                    out.push_str("[\"n\",");
                    push_string(&mut out, &text);
                    out.push(']');
                    Some(out)
                }
            }
            // `get() = ::periodPatternCategory`: a bare callable reference has
            // no receiver, so the grammar files it as `absolute_reference`.
            "absolute_reference" => {
                let mut text = String::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !self.is_layout(child) && self.kind(child) != "::" {
                        text.push_str(&String::from_utf8_lossy(self.text(child)));
                    }
                    child = self.node(child).next_sibling;
                }
                if text.is_empty() {
                    Some("0".to_string())
                } else {
                    let mut out = String::with_capacity(text.len() + 8);
                    out.push_str("[\"n\",");
                    push_string(&mut out, &text);
                    out.push(']');
                    Some(out)
                }
            }
            // `object : Base()`: an anonymous object is the name `object` merged
            // with its supertype constructors' calls, which is how the lexer
            // writes it; the default arm read the node as nothing.
            "object_expression" => {
                let mut out = String::new();
                if let Some(list) = self.child_of_kind(id, "supertypes") {
                    let mut child = self.node(list).first_child;
                    while child != NONE {
                        if !self.is_layout(child) {
                            let part = self.form(child);
                            if part != "0" {
                                if out.is_empty() {
                                    out.push_str("[\"m\",[[\"n\",\"object\"]");
                                }
                                out.push(',');
                                out.push_str(&part);
                            }
                        }
                        child = self.node(child).next_sibling;
                    }
                }
                if out.is_empty() {
                    Some("[\"n\",\"object\"]".to_string())
                } else {
                    out.push_str("]]");
                    Some(out)
                }
            }
            // A `when` and its parts are one value to the lexer: the subject,
            // the conditions and the branch bodies are the names and calls the
            // record carries, so every non-layout child is merged.
            "when_statement" | "when_subject" | "when_body" | "when_entry" => {
                let mut items = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !self.is_layout(child)
                        && !matches!(
                            self.kind(child),
                            "when" | "(" | ")" | "val" | "var" | "=" | "{" | "}" | ";" | "LINE_END"
                                | "else" | "in" | "!in" | "is" | "!is" | "->" | ","
                        )
                    {
                        items.push(child);
                    }
                    child = self.node(child).next_sibling;
                }
                Some(self.kotlin_merge(&items))
            }
            // `list.map { it ?: return@map null }`: the lambda left is a name the
            // record carries beside the value handed to it.
            "return_statement" | "throw_statement" => {
                let items = self.kotlin_operands(id, &["return", "throw", "@"]);
                Some(self.kotlin_merge(&items))
            }
            // `event ?: break`: the jump is a word of the record, as it is on a
            // line of its own.
            "break_statement" | "continue_statement" => {
                let mut words = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) != "@" {
                        words.push(self.text_string(child));
                    }
                    child = self.node(child).next_sibling;
                }
                Some(names_value(&words))
            }
            // The blocks of a `try` are its value; the exception a `catch` names
            // is a declaration.
            "try_statement" | "catch_clause" | "finally_clause" => {
                let items = self.kotlin_operands(id, &["try", "catch", "finally", "catch_parameter"]);
                Some(self.kotlin_merge(&items))
            }
            // A loop or a function of its own in a block that is a value: what
            // it reads and calls is part of the block.
            "while_statement" | "do_statement" | "for_statement" | "for_header" => {
                let items = self.kotlin_operands(id, &["while", "do", "for", "in", "(", ")"]);
                Some(self.kotlin_merge(&items))
            }
            "function_declaration" => {
                let body = self.child_of_kind(id, "function_body").map(|body| self.kotlin_operands(body, &["="]));
                Some(self.kotlin_merge(&body.unwrap_or_default()))
            }
            // `object : Logger by Factory.get("x")`: the type, and the value
            // everything it declares is handed to.
            "supertype_delegation" => {
                let key = (self.frame().symbol, id);
                if let Some(text) = self.kotlin_calls.get(&key) {
                    return Some(text.clone());
                }
                let children = self.children(id);
                let by = children.iter().position(|&child| self.kind(child) == "by")?;
                let (name, delegate) = (children.first()?, &children[by + 1..]);
                let arguments = delegate.iter().position(|&child| self.kind(child) == "arguments");
                let mut path = String::new();
                for &child in &delegate[..arguments.unwrap_or(delegate.len())] {
                    match self.kind(child) {
                        "." | "?." => path.push('.'),
                        "type_arguments" => {}
                        _ => path.push_str(&String::from_utf8_lossy(self.text(child))),
                    }
                }
                let value = match arguments {
                    Some(at) => {
                        let receiver = path.rsplit_once('.').map_or_else(|| "0".to_string(), |(object, _)| names_value(&[object.to_string()]));
                        let index = self.push_call(path, self.line(id));
                        let arguments = self.arguments(delegate[at]);
                        format!("[\"c\",{index},{receiver},{arguments}]")
                    }
                    None => names_value(&[path]),
                };
                let name = self.form(*name);
                let out = format!("[\"m\",[{name},{value}]]");
                self.kotlin_calls.insert(key, out.clone());
                Some(out)
            }
            // `x as Map<K, V>?`, `it as () -> Application`: a type is the names
            // written in it.
            "nullable_type" | "generic_type" | "function_type" | "receiver_function_type" | "suspend_function_type"
            | "parenthesized_type" | "annotated_type" | "intersection_type" | "union_type" => {
                let mut names = Vec::new();
                self.kotlin_type_names(id, &mut names);
                Some(names_value(&names))
            }
            _ => None,
        }
    }

    /// `true` when `id` is a plain `.`-separated identifier or call head with no
    /// safe-call (`?.`) or subscript (`[...]`) segment. The one-pass lexer ends
    /// standalone trailing-lambda statements before `{` for these heads, while
    /// keeping the lambda body attached to `?.` and subscript chains.
    fn kotlin_plain_statement_head(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" => true,
            k if KT_SOFT.contains(&k) => true,
            "navigation_expression" => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let k = self.kind(child);
                    if k == "?." {
                        return false;
                    }
                    if !self.is_layout(child) && k != "." && k != "type_arguments" && !self.kotlin_plain_statement_head(child) {
                        return false;
                    }
                    child = self.node(child).next_sibling;
                }
                true
            }
            "call_expression" => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !self.is_layout(child) {
                        return self.kotlin_plain_statement_head(child);
                    }
                    child = self.node(child).next_sibling;
                }
                false
            }
            _ => false,
        }
    }

    /// A standalone Kotlin statement whose expression is a trailing-lambda call
    /// (`doFirst { ... }`, `configurations.all { ... }`, `tasks.register("x") { ... }`):
    /// the walk descends into the trailing lambda and reads its statements once,
    /// so the statement event records only the call head (matching
    /// `kt_script_statement` and the one-pass lexer) instead of flattening the
    /// entire nested lambda body into every enclosing statement event.
    pub(crate) fn kotlin_statement_call(&mut self, id: u32) -> bool {
        use std::fmt::Write as _;
        if self.kind(id) != "call_expression" {
            return false;
        }
        let mut first = NONE;
        let mut second = NONE;
        let mut count = 0u32;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !self.is_layout(child) && self.kind(child) != "type_arguments" {
                match count {
                    0 => first = child,
                    1 => second = child,
                    _ => return false,
                }
                count += 1;
            }
            child = self.node(child).next_sibling;
        }
        if count != 2 || !matches!(self.kind(second), "lambda_literal" | "annotated_lambda") {
            return false;
        }
        if !self.kotlin_plain_statement_head(first) {
            return false;
        }
        let line = self.line(id);
        let key = (self.frame().symbol, id);
        let first_kind = self.kind(first);
        // Matches `parser.rs::VALUE_FOLLOWS`: after these words (notably `.let { ... }`),
        // the one-pass lexer reads the `{` as a value rather than ending the statement.
        let value_follows = |word: &str| {
            matches!(word, "return" | "import" | "export" | "const" | "let" | "var" | "type")
        };
        let value = if first_kind == "identifier" || KT_SOFT.contains(&first_kind) {
            let name = self.text_string(first);
            if value_follows(&name) {
                return false;
            }
            let mut out = String::with_capacity(name.len() + 8);
            out.push_str("[\"n\",");
            push_string(&mut out, &name);
            out.push(']');
            self.push_call(name, self.line(first));
            out
        } else if first_kind == "navigation_expression" {
            let path = self.path_of(first);
            let leaf = path.rsplit('.').next().unwrap_or(&path);
            if value_follows(leaf) {
                return false;
            }
            if !path.is_empty() && !path.starts_with('.') {
                let mut out = String::with_capacity(path.len() + 8);
                out.push_str("[\"n\",");
                push_string(&mut out, &path);
                out.push(']');
                self.push_call(path, self.line(first));
                out
            } else {
                let mut recv = NONE;
                let mut c = self.node(first).first_child;
                while c != NONE {
                    if !self.is_layout(c) {
                        recv = c;
                        break;
                    }
                    c = self.node(c).next_sibling;
                }
                if recv == NONE {
                    return false;
                }
                let recv_form = self.form(recv);
                if !path.is_empty() {
                    self.push_call(path, self.line(first));
                }
                recv_form
            }
        } else if first_kind == "call_expression" {
            self.kotlin_call(first)
        } else {
            return false;
        };
        if value != "0" {
            let mut ev = String::with_capacity(value.len() + 16);
            let _ = write!(ev, "[\"x\",{line},{value}]");
            self.event(&ev);
        }
        self.kotlin_calls.insert(key, value);
        true
    }

    /// A call, recorded once however many values it is part of.
    /// `buildString { append(x) }` is the name of the function with the value
    /// of its block; a call with arguments or a receiver takes the block as its
    /// last argument.
    pub(crate) fn kotlin_call(&mut self, id: u32) -> String {
        let key = (self.frame().symbol, id);
        if let Some(text) = self.kotlin_calls.get(&key) {
            return text.clone();
        }
        let mut first = NONE;
        let mut second = NONE;
        let mut count = 0u32;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !self.is_layout(child) && self.kind(child) != "type_arguments" {
                match count {
                    0 => first = child,
                    1 => second = child,
                    _ => {
                        count = 3;
                        break;
                    }
                }
                count += 1;
            }
            child = self.node(child).next_sibling;
        }
        let out = if count == 2
            && matches!(self.kind(second), "lambda_literal" | "annotated_lambda" | "labeled_lambda")
        {
            match self.kind(first) {
                "identifier" => {
                    self.push_call(self.text_string(first), self.line(first));
                    self.merge_form(&[first, second])
                }
                // `tasks.register("x") { … }`: the block goes to the call
                // in front of it.
                "call_expression" => self.merge_form(&[first, second]),
                _ => self.call_form(id),
            }
        } else {
            self.call_form(id)
        };
        self.kotlin_calls.insert(key, out.clone());
        out
    }

    /// The children of a node that carry a value: neither layout nor one of
    /// `words`.
    fn kotlin_operands(&self, id: u32, words: &[&str]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !self.is_layout(child) && !words.contains(&self.kind(child)) {
                out.push(child);
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    fn kotlin_merge(&mut self, items: &[u32]) -> String {
        match items {
            [] => "0".to_string(),
            [item] => self.form(*item),
            _ => self.merge_form(items),
        }
    }

    /// The names a destructuring binds: neither their types nor the
    /// components they are taken from.
    pub(crate) fn kotlin_components(&self, id: u32) -> Vec<String> {
        let mut names = Vec::new();
        self.kotlin_components_into(id, &mut names);
        names
    }

    fn kotlin_components_into(&self, id: u32, names: &mut Vec<String>) {
        let mut at_name = true;
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "bracket_destructuring" | "destructuring_entry" => self.kotlin_components_into(child, names),
                "," => at_name = true,
                "annotation" | "val" | "var" | "(" | ")" | "[" | "]" => {}
                _ if at_name => {
                    names.push(self.text_string(child));
                    at_name = false;
                }
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
    }

    /// The names written in a type, `Map.Entry` as one.
    fn kotlin_type_names(&self, id: u32, names: &mut Vec<String>) {
        match self.kind(id) {
            "annotation" | "plain_annotation" => {}
            "identifier" => names.push(self.text_string(id)),
            "qualified_type" => names.push(self.decl_path(id)),
            _ => {
                let mut child = self.node(id).first_child;
                while child != NONE {
                    self.kotlin_type_names(child, names);
                    child = self.node(child).next_sibling;
                }
            }
        }
    }
}

// The language's grammar vocabulary, read by the central `kinds` table.
pub(super) const KT_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "object_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_declaration", name: &["function_head"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
];
pub(super) const KT_CALLS: &[&str] = &["call_expression"];
/// Kotlin's soft keywords: every word the grammar's `_name` rule accepts is a
/// name wherever a name can sit (`val value = f()`, `fun open() {}`), and the
/// token the tree keeps for one is the keyword itself rather than an
/// `identifier`. Without the list a property called `value`, `data` or `open`
/// read as a head with no name, so its initialiser's call never reached the
/// record — the largest kotlin cluster the guard still saw.
pub(super) const KT_SOFT: &[&str] = &[
    "abstract", "actual", "annotation", "by", "companion", "const", "constructor", "context", "crossinline",
    "data", "delegate", "dynamic", "enum", "error", "expect", "external", "field", "file", "final", "get", "infix", "init",
    "inline", "inner", "internal", "lateinit", "noinline", "open", "operator", "out", "override", "private",
    "protected", "public", "reified", "sealed", "set", "suspend", "tailrec", "value", "vararg", "where",
];
pub(super) const KT_IMPORTS: &[&str] = &["import_header", "package_header"];
