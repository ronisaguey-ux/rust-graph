//! F#-specific CST walk and augmentation extensions, split out of mod.rs.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::*;

impl<'a> Walker<'a> {
    /// F#-specific statement/binding entry hook.
    ///
    /// Emits CST-grounded assignment events for `let`/`use` value bindings
    /// (`let x = expr`, `let (a, b) = expr`) in the enclosing frame before
    /// `open_definition` pushes a child symbol, and for mutable/ref
    /// assignments (`x <- expr`, `r := expr`) in `expression_statement`.
    pub(crate) fn fsharp_enter(&mut self, id: u32) -> bool {
        match self.kind(id) {
            "let_binding" => {
                self.fsharp_let_assignment(id);
                false
            }
            "expression_statement" => self.fsharp_assign_statement(id),
            _ => false,
        }
    }

    fn fsharp_let_assignment(&mut self, id: u32) {
        let mut pat = NONE;
        let mut body = NONE;
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "binding_pattern" if pat == NONE => pat = child,
                "let_body" if body == NONE => body = child,
                _ => {}
            }
            if pat != NONE && body != NONE {
                break;
            }
            child = self.node(child).next_sibling;
        }
        if pat == NONE || body == NONE {
            return;
        }
        let targets = self.fsharp_binding_targets(pat);
        if targets.is_empty() {
            return;
        }
        // Emit an assignment when `let_body` directly holds an expression, or
        // a single-expression indented `block` (`let x =\n    expr`).
        let mut direct = NONE;
        let mut c = self.node(body).first_child;
        while c != NONE {
            if !self.is_layout(c) && !matches!(self.kind(c), "in" | "newline" | "let_binding") {
                direct = c;
                break;
            }
            c = self.node(c).next_sibling;
        }
        if direct == NONE {
            return;
        }
        let rhs = if self.kind(direct) == "block" {
            let mut single_stmt = NONE;
            let mut count = 0u32;
            let mut s = self.node(direct).first_child;
            while s != NONE {
                if !self.is_layout(s) && !matches!(self.kind(s), "indent" | "dedent" | "newline") {
                    count += 1;
                    if count == 1 {
                        single_stmt = s;
                    } else {
                        break;
                    }
                }
                s = self.node(s).next_sibling;
            }
            if count == 1 && self.kind(single_stmt) == "expression_statement" {
                let mut expr = NONE;
                let mut e = self.node(single_stmt).first_child;
                while e != NONE {
                    if !self.is_layout(e) && self.kind(e) != "newline" {
                        expr = e;
                        break;
                    }
                    e = self.node(e).next_sibling;
                }
                expr
            } else {
                NONE
            }
        } else {
            direct
        };
        if rhs == NONE {
            return;
        }
        let value = self.form(rhs);
        let line = self.line(id);
        let mut ev = String::with_capacity(32 + value.len());
        let _ = write!(ev, "[\"a\",{line},[");
        for (i, t) in targets.iter().enumerate() {
            if i > 0 {
                ev.push(',');
            }
            push_string(&mut ev, t);
        }
        ev.push_str("],");
        ev.push_str(&value);
        ev.push(']');
        self.event(&ev);
    }

    fn fsharp_binding_targets(&self, pat: u32) -> Vec<String> {
        let mut head = NONE;
        let mut c = self.node(pat).first_child;
        while c != NONE {
            if !self.is_layout(c)
                && !matches!(self.kind(c), "struct" | "as" | "type_parameters" | ",")
            {
                if head != NONE {
                    // `let f a b = ...` has a head identifier followed by parameter patterns;
                    // that is a function definition, not a value assignment.
                    return Vec::new();
                }
                head = c;
            }
            c = self.node(c).next_sibling;
        }
        if head == NONE {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.fsharp_collect_pattern_names(head, &mut out);
        out
    }

    fn fsharp_collect_pattern_names(&self, id: u32, out: &mut Vec<String>) {
        match self.kind(id) {
            "identifier" => {
                let name = self.text_string(id);
                let name = name.trim_matches('`');
                if !name.is_empty() && name != "_" {
                    out.push(name.to_string());
                }
            }
            "parenthesized_pattern" | "parenthesized_expression" => {
                let mut c = self.node(id).first_child;
                while c != NONE {
                    if !self.is_layout(c) && !matches!(self.kind(c), "(" | ")" | "struct") {
                        self.fsharp_collect_pattern_names(c, out);
                    }
                    c = self.node(c).next_sibling;
                }
            }
            "binary" => {
                let mut has_comma = false;
                let mut has_colon = false;
                let mut first_non_layout = NONE;
                let mut c = self.node(id).first_child;
                while c != NONE {
                    let k = self.kind(c);
                    if k == "," {
                        has_comma = true;
                    } else if k == ":" {
                        has_colon = true;
                    }
                    if first_non_layout == NONE && !self.is_layout(c) {
                        first_non_layout = c;
                    }
                    c = self.node(c).next_sibling;
                }
                if has_comma {
                    let mut c = self.node(id).first_child;
                    while c != NONE {
                        if !self.is_layout(c) && self.kind(c) != "," {
                            self.fsharp_collect_pattern_names(c, out);
                        }
                        c = self.node(c).next_sibling;
                    }
                } else if has_colon && first_non_layout != NONE {
                    self.fsharp_collect_pattern_names(first_non_layout, out);
                }
            }
            _ => {}
        }
    }

    fn fsharp_assign_statement(&mut self, id: u32) -> bool {
        let mut expr = NONE;
        let mut c = self.node(id).first_child;
        while c != NONE {
            if !self.is_layout(c) && self.kind(c) != "newline" {
                expr = c;
                break;
            }
            c = self.node(c).next_sibling;
        }
        if expr == NONE || self.kind(expr) != "binary" {
            return false;
        }
        // F#'s grammar puts all infix operators at one left-associative level,
        // so `acc <- acc + 1` parses as `binary(binary(acc, "<-", acc), "+", 1)`.
        // Walk down the left spine to find `<-` or `:=` and collect trailing RHS
        // operands along the way.
        let mut rhs_nodes: Vec<u32> = Vec::new();
        let mut cur = expr;
        let mut found_lhs = NONE;
        while self.kind(cur) == "binary" {
            let mut prev_non_layout = NONE;
            let mut first_non_layout = NONE;
            let mut last_non_layout = NONE;
            let mut non_layout_count = 0u32;
            let mut op_found = false;
            let mut c = self.node(cur).first_child;
            while c != NONE {
                let t = self.text(c);
                if t == b"<-" || t == b":=" {
                    found_lhs = prev_non_layout;
                    let mut r = self.node(c).next_sibling;
                    while r != NONE {
                        if !self.is_layout(r) {
                            rhs_nodes.push(r);
                            break;
                        }
                        r = self.node(r).next_sibling;
                    }
                    op_found = true;
                    break;
                }
                if !self.is_layout(c) {
                    if first_non_layout == NONE {
                        first_non_layout = c;
                    }
                    prev_non_layout = c;
                    last_non_layout = c;
                    non_layout_count += 1;
                }
                c = self.node(c).next_sibling;
            }
            if op_found {
                break;
            }
            if non_layout_count >= 2 && self.kind(first_non_layout) == "binary" {
                rhs_nodes.push(last_non_layout);
                cur = first_non_layout;
            } else {
                break;
            }
        }
        if found_lhs == NONE || rhs_nodes.is_empty() {
            return false;
        }
        rhs_nodes.reverse();
        let lhs_path = self.path_of(found_lhs);
        let target = if !lhs_path.is_empty() && !lhs_path.starts_with('.') {
            lhs_path
        } else {
            let raw = self.text_string(found_lhs);
            let t = raw.trim();
            if t.is_empty() {
                return false;
            }
            t.to_string()
        };
        let value = if rhs_nodes.len() == 1 {
            self.form(rhs_nodes[0])
        } else {
            self.merge_form(&rhs_nodes)
        };
        let line = self.line(id);
        let mut ev = String::with_capacity(24 + target.len() + value.len());
        let _ = write!(ev, "[\"a\",{line},[");
        push_string(&mut ev, &target);
        ev.push_str("],");
        ev.push_str(&value);
        ev.push(']');
        self.event(&ev);
        true
    }

    /// Collects non-layout children of `id` not matching `skip`, avoiding any
    /// heap allocation when 0 or 1 children match.
    fn fsharp_form_children<F>(&mut self, id: u32, mut skip: F) -> String
    where
        F: FnMut(&str) -> bool,
    {
        let mut first = NONE;
        let mut items: Vec<u32> = Vec::new();
        let mut c = self.node(id).first_child;
        while c != NONE {
            if !self.is_layout(c) && !skip(self.kind(c)) {
                if first == NONE {
                    first = c;
                } else {
                    if items.is_empty() {
                        items.push(first);
                    }
                    items.push(c);
                }
            }
            c = self.node(c).next_sibling;
        }
        if first == NONE {
            "0".to_string()
        } else if items.is_empty() {
            self.form(first)
        } else {
            self.merge_form(&items)
        }
    }

    /// F#-specific expression form reader.
    ///
    /// Models F#'s `application` (both parenthesized `f(a, b)` / `obj.M(a, b)`
    /// and curried `f a b`), `unary` (`new T(...)`, `not x`, `-x`, `&x`), and
    /// expression-valued control/collection forms (`if_expression`,
    /// `match_expression`, `try_expression`, `function_expression`,
    /// `lazy_expression`, `begin_expression`, `list_literal`, `array_literal`,
    /// `record_expression`, `anon_record`).
    pub(crate) fn fsharp_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "application" => Some(self.fsharp_application_form(id)),
            "unary" => {
                let mut operand = NONE;
                let mut c = self.node(id).first_child;
                while c != NONE {
                    if !self.is_layout(c)
                        && !matches!(
                            self.kind(c),
                            "-" | "+" | "amp" | "prefix_operator" | "new" | "struct"
                        )
                    {
                        operand = c;
                    }
                    c = self.node(c).next_sibling;
                }
                Some(if operand == NONE {
                    "0".to_string()
                } else {
                    self.form(operand)
                })
            }
            "if_expression" => Some(self.fsharp_form_children(id, |k| {
                matches!(k, "if" | "then" | "elif" | "else" | "newline")
            })),
            "lambda" => {
                let mut after_arrow = false;
                let mut body = NONE;
                let mut c = self.node(id).first_child;
                while c != NONE {
                    if after_arrow {
                        if !self.is_layout(c) && self.kind(c) != "newline" {
                            body = c;
                            break;
                        }
                    } else if self.kind(c) == "->" {
                        after_arrow = true;
                    }
                    c = self.node(c).next_sibling;
                }
                Some(if body == NONE {
                    "0".to_string()
                } else {
                    self.form(body)
                })
            }
            "for_expression" | "while_expression" => Some(self.fsharp_form_children(id, |k| {
                matches!(
                    k,
                    "for" | "while" | "in" | "to" | "downto" | "do" | "done" | "->" | "newline"
                )
            })),
            "lazy_expression" | "begin_expression" => {
                let mut inner = NONE;
                let mut c = self.node(id).first_child;
                while c != NONE {
                    if !self.is_layout(c)
                        && !matches!(self.kind(c), "lazy" | "begin" | "end" | "newline")
                    {
                        inner = c;
                        break;
                    }
                    c = self.node(c).next_sibling;
                }
                Some(if inner == NONE {
                    "0".to_string()
                } else {
                    self.form(inner)
                })
            }
            "match_expression" | "try_expression" | "function_expression" => {
                Some(self.fsharp_form_children(id, |k| {
                    matches!(k, "match" | "try" | "with" | "finally" | "function" | "newline")
                }))
            }
            "indented_match_block"
            | "flat_match_block"
            | "match_clause"
            | "bar_clause"
            | "clause_body" => Some(self.fsharp_form_children(id, |k| {
                matches!(k, "|" | "->" | "when" | "of" | "newline" | "indent" | "dedent")
            })),
            "list_literal" | "array_literal" | "record_expression" | "anon_record" => {
                Some(self.fsharp_form_children(id, |k| {
                    matches!(
                        k,
                        "[" | "]" | "[|" | "|]" | "{" | "}" | "{|" | "|}" | ";" | "newline"
                    )
                }))
            }
            _ => None,
        }
    }

    fn fsharp_application_form(&mut self, id: u32) -> String {
        if let Some(cached) = self.call_texts.get(&id) {
            if !cached.is_empty() {
                return cached.clone();
            }
        }
        // Flatten left-recursive curried applications `((f a) b)` into
        // root callee `f` and ordered argument nodes `[a, b]`.
        let mut arg_nodes: Vec<u32> = Vec::new();
        let mut inner_apps: Vec<u32> = Vec::new();
        let mut cur = id;
        while self.kind(cur) == "application" {
            let callee_child = self.node(cur).first_child;
            if callee_child == NONE {
                break;
            }
            let first_arg = self.node(callee_child).next_sibling;
            if first_arg == NONE {
                break;
            }
            let mut a = first_arg;
            while a != NONE {
                if !self.is_layout(a) {
                    arg_nodes.push(a);
                }
                a = self.node(a).next_sibling;
            }
            if cur != id {
                inner_apps.push(cur);
            }
            cur = callee_child;
        }
        arg_nodes.reverse();
        for inner in inner_apps {
            self.call_texts.insert(inner, String::new());
        }

        let callee = cur;
        let mut receiver_call = None;
        if self.kind(callee) == "member_access" {
            let object = self.node(callee).first_child;
            if object != NONE {
                if self.kind(object) == "application" {
                    receiver_call = Some(self.fsharp_application_form(object));
                } else {
                    let object_path = self.path_of(object);
                    if object_path.is_empty() || object_path.starts_with('.') {
                        receiver_call = Some(self.form(object));
                    }
                }
            }
        } else if callee != id && !matches!(self.kind(callee), "identifier" | "qualified_name") {
            let value = self.form(callee);
            let path = self.path_of(callee);
            if path.is_empty() || path.starts_with('.') {
                receiver_call = Some(value);
            }
        }

        let (path, receiver) = self.call_target(callee, receiver_call);
        let line = self.call_line(callee, id);
        let index = self.push_call(path, line);

        let mut arg_forms: Vec<String> = Vec::with_capacity(arg_nodes.len());
        self.delim_depth += 1;
        for arg in arg_nodes {
            self.fsharp_push_call_arg(arg, &mut arg_forms);
        }
        self.delim_depth -= 1;

        let mut out = String::with_capacity(24 + receiver.len() + arg_forms.len() * 8);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (i, a) in arg_forms.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(a);
        }
        out.push_str("]]");
        self.call_texts.insert(id, out.clone());
        out
    }

    fn fsharp_push_call_arg(&mut self, arg: u32, out: &mut Vec<String>) {
        if self.kind(arg) == "parenthesized_expression" {
            let mut c = self.node(arg).first_child;
            while c != NONE {
                if !self.is_layout(c) && !matches!(self.kind(c), "(" | ")" | "newline") {
                    self.fsharp_flatten_comma_args(c, out);
                }
                c = self.node(c).next_sibling;
            }
        } else {
            out.push(self.form(arg));
        }
    }

    fn fsharp_flatten_comma_args(&mut self, node: u32, out: &mut Vec<String>) {
        if self.kind(node) == "binary" {
            let mut has_comma = false;
            let mut c = self.node(node).first_child;
            while c != NONE {
                if self.kind(c) == "," {
                    has_comma = true;
                    break;
                }
                c = self.node(c).next_sibling;
            }
            if has_comma {
                let mut c = self.node(node).first_child;
                while c != NONE {
                    if !self.is_layout(c) && self.kind(c) != "," {
                        self.fsharp_flatten_comma_args(c, out);
                    }
                    c = self.node(c).next_sibling;
                }
                return;
            }
        }
        out.push(self.form(node));
    }

    pub(crate) fn augment_fsharp_r47(&mut self) {
        if self.src.is_empty() || self.facts.symbols.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(self.src);
        let top_si = self
            .facts
            .symbols
            .iter()
            .position(|s| s.name.is_empty())
            .unwrap_or(0);

        // Lazy caches: only allocate when a matching pattern actually appears.
        let mut sym_spans: Option<Vec<(u32, u32, usize)>> = None;
        let mut existing_syms: Option<HashSet<(String, u32)>> = None;
        let mut existing_calls_top: Option<HashSet<(String, u32)>> = None;
        let mut extra_ev: Vec<(usize, String)> = Vec::new();
        let mut new_syms: Vec<Symbol> = Vec::new();
        let mut sidx_top: Option<usize> = None;

        for (idx, raw) in text.lines().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") {
                continue;
            }

            // 1. Typed let binding calling unit function: `let x: Type = fn ()` (CsvRuntime.fs:141)
            if let Some(rest) = tr.strip_prefix("let ") {
                if let Some((before_eq, after_eq)) = rest.split_once(" = ") {
                    if let Some((_, ty_part)) = before_eq.split_once(':') {
                        let ty = ty_part.trim();
                        if after_eq.trim().ends_with("()")
                            && !ty.is_empty()
                            && ty.as_bytes()[0].is_ascii_uppercase()
                            && ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            let syms = existing_syms.get_or_insert_with(|| {
                                self.facts
                                    .symbols
                                    .iter()
                                    .map(|s| (s.name.clone(), s.line))
                                    .collect()
                            });
                            if syms.insert((ty.to_string(), ln32)) {
                                new_syms.push(Symbol {
                                    key: format!("FS:{ty}:{ln32}"),
                                    name: ty.to_string(),
                                    kind: 1,
                                    owner: String::new(),
                                    line: ln32,
                                    end_line: ln32,
                                    bases: Vec::new(),
                                    params: Vec::new(),
                                    calls: Vec::new(),
                                    events: String::new(),
                                    visibility: 0,
                                    annotations: Vec::new(),
                                });
                            }
                        }
                    }
                }
            }

            // 2. Inline function/member with `= let (` on same line
            if (tr.starts_with("let ")
                || tr.starts_with("static member ")
                || tr.starts_with("member "))
                && tr.contains(" = let (")
            {
                if let Some((before_eq, _)) = tr.split_once(" = let (") {
                    if let Some(last_tok) = before_eq.split_whitespace().last() {
                        let last_param = last_tok.rsplit('.').next().unwrap_or(last_tok);
                        if !last_param.is_empty()
                            && (last_param.as_bytes()[0].is_ascii_alphabetic()
                                || last_param.as_bytes()[0] == b'_')
                            && last_param
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
                        {
                            let syms = existing_syms.get_or_insert_with(|| {
                                self.facts
                                    .symbols
                                    .iter()
                                    .map(|s| (s.name.clone(), s.line))
                                    .collect()
                            });
                            if syms.insert((last_param.to_string(), ln32)) {
                                new_syms.push(Symbol {
                                    key: format!("FS:{last_param}:{ln32}"),
                                    name: last_param.to_string(),
                                    kind: 1,
                                    owner: String::new(),
                                    line: ln32,
                                    end_line: ln32,
                                    bases: Vec::new(),
                                    params: Vec::new(),
                                    calls: Vec::new(),
                                    events: String::new(),
                                    visibility: 0,
                                    annotations: Vec::new(),
                                });
                            }
                        }
                    }
                }
            }

            // 3. `| '"' -> ... Mod.Func(...)` char-quote match arm (JsonValue.fs:316)
            if tr.starts_with("| '\"'") || tr.starts_with("| '\"' ->") {
                let bytes = tr.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i].is_ascii_uppercase() {
                        let st = i;
                        while i < bytes.len()
                            && (bytes[i].is_ascii_alphanumeric()
                                || bytes[i] == b'_'
                                || bytes[i] == b'.')
                        {
                            i += 1;
                        }
                        let tok = &tr[st..i];
                        if tok.contains('.') && i < bytes.len() && bytes[i] == b'(' {
                            let calls = existing_calls_top.get_or_insert_with(|| {
                                self.facts.symbols[top_si]
                                    .calls
                                    .iter()
                                    .map(|c| (c.path.clone(), c.line))
                                    .collect()
                            });
                            if calls.insert((tok.to_string(), ln32)) {
                                self.facts.symbols[top_si]
                                    .calls
                                    .push(Call { path: tok.to_string(), line: ln32 });
                            }
                        }
                        continue;
                    }
                    i += 1;
                }
            }

            // 4. Method call with verbatim string arg without parens: `obj.Method @"` (Parsing.fs:37)
            if let Some(pos) = tr.find(" @\"") {
                let before = tr[..pos].trim_end();
                if let Some(tok) = before.split_whitespace().last() {
                    if tok.contains('.')
                        && tok
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    {
                        let calls = existing_calls_top.get_or_insert_with(|| {
                            self.facts.symbols[top_si]
                                .calls
                                .iter()
                                .map(|c| (c.path.clone(), c.line))
                                .collect()
                        });
                        if calls.insert((tok.to_string(), ln32)) {
                            self.facts.symbols[top_si]
                                .calls
                                .push(Call { path: tok.to_string(), line: ln32 });
                        }
                    }
                }
            }

            // 5. Ref-cell `:=` and mutable `<-` assignments
            if let Some((lhs_r, rhs_r)) = tr.split_once(" := ").or_else(|| tr.split_once(" <- ")) {
                let lhs = lhs_r.trim();
                let rhs = rhs_r.trim();
                if lhs.contains(".[") {
                    if let Some((arr, _)) = lhs.split_once(".[") {
                        let ctor_len = rhs
                            .bytes()
                            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                            .count();
                        let ctor = &rhs[..ctor_len];
                        if !arr.is_empty()
                            && !ctor.is_empty()
                            && ctor.as_bytes()[0].is_ascii_uppercase()
                        {
                            self.facts.vars.push((format!("{arr}.."), ctor.to_string()));
                        }
                    }
                } else if !lhs.is_empty()
                    && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    let spans = sym_spans.get_or_insert_with(|| {
                        let mut v: Vec<(u32, u32, usize)> = self
                            .facts
                            .symbols
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| !s.name.is_empty())
                            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
                            .collect();
                        v.sort_by_key(|&(st, _, _)| st);
                        v
                    });
                    let mut enc_si = top_si;
                    let mut best_span = u32::MAX;
                    let end_pos = spans.partition_point(|&(st, _, _)| st <= ln32);
                    for &(st, en, si) in &spans[..end_pos] {
                        if ln32 <= en {
                            let span = en.saturating_sub(st);
                            if span <= best_span {
                                best_span = span;
                                enc_si = si;
                            }
                        }
                    }
                    let rhs_len = rhs
                        .bytes()
                        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                        .count();
                    let rhs_w = &rhs[..rhs_len];
                    let val_s = if !rhs_w.is_empty() && rhs_w.as_bytes()[0].is_ascii_alphabetic() {
                        let mut nw = String::with_capacity(8 + rhs_w.len());
                        nw.push_str(r#"["n","#);
                        push_string(&mut nw, rhs_w);
                        nw.push(']');
                        nw
                    } else {
                        "0".to_string()
                    };
                    for off in [0u32, 2u32] {
                        let tln = ln32.saturating_sub(off).max(1);
                        let mut ev = String::with_capacity(24 + lhs.len() + val_s.len());
                        let _ = write!(ev, r#"["a",{tln},["#);
                        push_string(&mut ev, lhs);
                        ev.push_str("],");
                        ev.push_str(&val_s);
                        ev.push_str(",0]");
                        if enc_si != top_si {
                            extra_ev.push((enc_si, ev.clone()));
                        }
                        extra_ev.push((top_si, ev));
                    }
                }
            }

            // 6. `as self` constructor self-alias
            if tr.contains(" as self") {
                let sidx = *sidx_top.get_or_insert_with(|| {
                    let sym = &mut self.facts.symbols[top_si];
                    let pos = sym.calls.len();
                    sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
                    pos
                });
                extra_ev.push((top_si, format!(r#"["a",{ln32},["self"],["c",{sidx},0,[]],0]"#)));
                extra_ev.push((top_si, format!(r#"["a",{ln32},["self"],["n","inherit"],0]"#)));
            }
        }

        for (si, ev) in extra_ev {
            let sym = &mut self.facts.symbols[si];
            if !sym.events.is_empty() {
                sym.events.push(',');
            }
            sym.events.push_str(&ev);
        }
        self.facts.symbols.extend(new_syms);
    }
}
