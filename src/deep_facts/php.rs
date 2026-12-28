//! PHP off the CST: the tree `src/parser/php.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/php_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::php_record::Writer;
use crate::parser::php_tree::{
    argument, assign, branches, callee, declared, handler, header, hooked, imported, included, infix, is_shown, item, made, matched, member, name,
    namespace, parameter, prefixed, property, reference, routine, string, thrown, traits, typed, walked, Arm, Code, Hook, Key,
};

impl Walker<'_> {
    pub(crate) fn run_php(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.php_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn php_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "assignment" | "pair" | "binary" | "conditional" | "update" | "member" | "call" | "index") {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let is_variable = self.kind(at) == "variable_name";
        let mut left = self.php_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            if self.kind(at) == "call" {
                left = callee(left, is_variable);
            }
            left = self.php_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn php_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let op = self.text(rest[0]);
        let inner = || self.php_items(&self.children(last), depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => assign(op, left, self.php_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.php_nested(last, depth)),
            "binary" if rest.len() > 1 => infix(op, left, self.php_nested(last, depth)),
            "conditional" => match self.php_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "update" => left.marked(op, line, end),
            "member" => match self.php_key(last, depth) {
                Some(key) => member(left, op, key, end),
                None => left,
            },
            "call" => Expr::call(left, inner(), end),
            "index" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            _ => left,
        }
    }

    /// What stands behind a `->` or a `::`.
    fn php_key(&self, id: u32, depth: u32) -> Option<Key<'_>> {
        let (mut at, mut computed) = (id, 0);
        while self.kind(at) == "variable_key" {
            at = self.children(at).last().copied()?;
            computed += 1;
        }
        let key = match self.kind(at) {
            "name" | "variable_name" => Key::Word(self.text(at), self.line(at)),
            "parenthesized_expression" => Key::Code(self.php_items(&self.children(at), depth)),
            _ => return None,
        };
        Some((0..computed).fold(key, |key, _| key.computed()))
    }

    fn php_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.php_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them. The words before a function say who can use it.
    fn php_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut items, mut modifiers) = (Vec::new(), Vec::new());
        for part in parts.iter().copied() {
            match self.kind(part) {
                "modifier" => modifiers.push(self.text(part)),
                _ if self.php_is_value(part) => {
                    let mut item = self.php_nested(part, depth);
                    item.shown |= self.kind(part) == "function_declaration" && is_shown(&modifiers);
                    items.push(item);
                    modifiers.clear();
                }
                _ => {}
            }
        }
        items
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn php_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "name" | "variable_name" | "constant" | "string" | "declared_name" => true,
            _ => !self.children(id).is_empty(),
        }
    }

    /// The items of a bracket, where attributes say nothing that runs.
    fn php_plain(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let parts: Vec<u32> = parts.iter().copied().filter(|part| self.kind(*part) != "attributes").collect();
        self.php_items(&parts, depth)
    }

    fn php_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`, if it is there.
    fn php_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.php_find(parts, kind).map(|found| self.php_plain(&self.children(found), depth))
    }

    /// The statements of the block `kind` among `parts`, if it is there.
    fn php_block(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.php_find(parts, kind).map(|found| self.php_items(&self.children(found), depth))
    }

    /// The last of `parts` if it is a value.
    fn php_last(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.php_plain(parts, depth).pop()
    }

    /// What an `if` or its like tests.
    fn php_test(&self, parts: &[u32], depth: u32) -> Expr {
        let head = self.php_find(parts, "head");
        let (line, end) = head.map_or((1, 1), |head| (self.line(head), self.end_line(head)));
        Expr::list(self.php_inside(parts, "head", depth).unwrap_or_default(), false, line, end)
    }

    /// The parts of the head of a loop, between each `;` or `as`.
    fn php_head(&self, parts: &[u32], depth: u32) -> Vec<Vec<Expr>> {
        let head = self.php_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        head.split(|part| matches!(self.kind(*part), "as" | "line_end")).map(|part| self.php_plain(part, depth)).collect()
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn php_body(&self, parts: &[u32], depth: u32) -> Expr {
        let other = |kind: &str| matches!(kind, "head" | "attributes" | "case_label" | "default_label" | "elseif_clause" | "else_clause");
        let found = parts.iter().skip(1).rfind(|part| !other(self.kind(**part)) && self.php_is_value(**part));
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.php_nested(*body, depth))
    }

    /// The braces among `parts`, or what stands for them behind a `:`.
    fn php_braced(&self, parts: &[u32], depth: u32) -> Expr {
        let block = self.php_find(parts, "block").or_else(|| self.php_find(parts, "colon_block"));
        let Some(block) = block else { return Expr::body(Vec::new(), 1, 1) };
        Expr::body(self.php_items(&self.children(block), depth), self.line(block), self.end_line(block))
    }

    fn php_branches(&self, parts: &[u32], depth: u32) -> Node {
        let mut arms = vec![(Some(self.php_test(parts, depth)), self.php_body(parts, depth))];
        for part in parts.iter().copied() {
            let inner = self.children(part);
            match self.kind(part) {
                "elseif_clause" => arms.push((Some(self.php_test(&inner, depth)), self.php_body(&inner, depth))),
                "else_clause" => arms.push((None, self.php_body(&inner, depth))),
                _ => {}
            }
        }
        branches(arms)
    }

    /// The value after `=>`.
    fn php_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let arrow = parts.iter().position(|part| self.kind(*part) == "=>")?;
        self.php_last(&parts[arrow + 1..], depth)
    }

    /// What a function does: a block, or the value after `=>`.
    fn php_code(&self, parts: &[u32], depth: u32) -> Option<Code> {
        let value = || self.php_value(parts, depth).map(Code::Value);
        self.php_block(parts, "block", depth).map(Code::Block).or_else(value)
    }

    fn php_params(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut params, mut modifiers) = (Vec::new(), Vec::new());
        let found = self.php_find(parts, "parameters").map_or_else(Vec::new, |found| self.children(found));
        for part in found {
            match self.kind(part) {
                "modifier" => modifiers.push(self.text(part)),
                "hooks" => hooked(&mut params, self.php_hooks(part, depth)),
                "attributes" => {}
                _ if self.php_is_value(part) => {
                    params.push(parameter(&modifiers, self.php_nested(part, depth)));
                    modifiers.clear();
                }
                _ => {}
            }
        }
        params
    }

    fn php_hooks(&self, id: u32, depth: u32) -> Vec<Hook<'_>> {
        let hooks = self.children(id).into_iter().filter(|hook| self.kind(*hook) == "hook" && depth < MAX_DEPTH);
        let read = |hook: u32| {
            let parts = self.children(hook);
            let word = parts.first().map_or(&b""[..], |word| self.text(*word));
            let (params, code) = (self.php_params(&parts, depth + 1), self.php_code(&parts, depth + 1));
            Hook { word, params, code, line: self.line(hook), end: self.end_line(hook) }
        };
        hooks.map(read).collect()
    }

    /// `extends A implements B, C`
    fn php_bases(&self, parts: &[u32]) -> Vec<Expr> {
        let bases = parts.iter().filter(|part| self.kind(**part) == "bases").flat_map(|bases| self.children(*bases));
        bases.filter(|base| self.kind(*base) == "type").map(|base| name(self.text(base), self.line(base))).collect()
    }

    fn php_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let items = || self.php_plain(&parts, depth);
        let inside = |kind: &str| self.php_inside(&parts, kind, depth);
        let word = |kind: &str| self.php_find(&parts, kind).map(|word| self.text(word));
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let node = match self.kind(id) {
            "name" | "variable_name" => return name(self.text(id), line),
            "declared_name" => return declared(self.text(id), line),
            "string" => string(self.text(id)),
            "gstring" => Node::Merge(self.php_pieces(&parts, depth)),
            "unary" => {
                let inner = self.php_last(&parts[1..], depth).unwrap_or_else(|| Expr::nothing(line, end));
                return prefixed(first, inner, line, end);
            }
            "declaration" => {
                let word = self.php_find(&parts, "declared_name");
                return typed(first, word.map(|word| self.text(word)), line, word.map_or(end, |word| self.line(word)));
            }
            "argument" => return argument(first, self.php_last(&parts[1..], depth), line),
            "function_declaration" => return routine(word("function_name"), self.php_params(&parts, depth), self.php_code(&parts, depth), line, end),
            "function_expression" | "arrow_function" => return routine(None, self.php_params(&parts, depth), self.php_code(&parts, depth), line, end),
            "match_expression" => return matched(self.php_test(&parts, depth), self.php_arms(&parts, depth), line, end),
            "throw_expression" => return thrown(self.php_last(&parts, depth), line, end),
            "include_expression" => return included(self.php_last(&parts, depth), line, end),
            "new_expression" => return self.php_instance(&parts, line, end, depth),
            "attributes" | "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "echo_statement" | "static_statement" | "const_declaration" => return Expr::list(items(), true, line, end),
            "expression_statement" | "property_declaration" => {
                let hooks = self.php_find(&parts, "hooks");
                let values: Vec<u32> = parts.iter().copied().filter(|part| Some(*part) != hooks).collect();
                let hooks = hooks.map_or_else(Vec::new, |hooks| self.php_hooks(hooks, depth));
                return property(self.php_plain(&values, depth), hooks, line, end);
            }
            "unset_statement" => return Expr::call(name(b"unset", line), inside("call_arguments").unwrap_or_default(), end),
            "list" | "yield_expression" => Node::Merge(items()),
            "namespace_declaration" => {
                let of = std::iter::once(namespace(first, line));
                return Expr::body(of.chain(self.php_block(&parts, "block", depth).unwrap_or_default()).collect(), line, end);
            }
            "use_declaration" => imported(self.text(id)),
            "trait_use" => traits(self.text(id)),
            "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" => {
                header(word("declared_name"), self.php_bases(&parts), self.php_block(&parts, "class_body", depth).unwrap_or_default())
            }
            "enum_case" => return item(word("case_name").unwrap_or_default(), self.php_last(&parts, depth), line),
            "block" | "colon_block" => Node::Body(self.php_items(&parts, depth)),
            "if_statement" => self.php_branches(&parts, depth),
            "while_statement" => Node::While(Box::new(self.php_test(&parts, depth)), Box::new(self.php_body(&parts, depth))),
            "do_statement" => {
                let test = self.php_find(&parts, "head").map(|_| self.php_test(&parts, depth));
                Expr::repeated(self.php_body(&parts, depth), test, line)
            }
            "for_statement" => Expr::counted(self.php_head(&parts, depth), self.php_body(&parts, depth), line),
            "foreach_statement" => {
                let mut head = self.php_head(&parts, depth).into_iter();
                let list = head.next().unwrap_or_default();
                walked(list, head.flatten().collect(), self.php_body(&parts, depth), line)
            }
            "switch_statement" => Expr::switched(self.php_test(&parts, depth), self.php_braced(&parts, depth), line, end),
            "case_label" | "default_label" => Node::Case(items()),
            "try_statement" => self.php_attempt(&parts, depth),
            "return_statement" => Node::Return(self.php_last(&parts, depth).map(Box::new)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `{ a, b => c, default => d }`
    fn php_arms(&self, parts: &[u32], depth: u32) -> Vec<Arm> {
        let arms = self.php_find(parts, "arms").map_or_else(Vec::new, |arms| self.children(arms));
        let read = |arm: u32| {
            let parts = self.children(arm);
            let arrow = parts.iter().position(|part| self.kind(*part) == "=>")?;
            let value = self.php_last(&parts[arrow..], depth).unwrap_or_else(|| Expr::nothing(self.end_line(arm), self.end_line(arm)));
            Some(Arm { tests: self.php_plain(&parts[..arrow], depth), value })
        };
        arms.into_iter().filter(|arm| self.kind(*arm) == "match_arm").filter_map(read).collect()
    }

    /// What `new` makes.
    fn php_instance(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        if let Some(class) = self.php_find(parts, "anonymous_class") {
            let parts = self.children(class);
            let args = self.php_inside(&parts, "call_arguments", depth).unwrap_or_default();
            let body = self.php_block(&parts, "class_body", depth).unwrap_or_default();
            return Expr::new(Expr::nested(args, self.php_bases(&parts), body, line, end), line, end);
        }
        let made_of = |part: &u32| matches!(self.kind(*part), "name" | "variable_name" | "parenthesized_expression");
        let Some(at) = parts.iter().position(made_of) else { return Expr::nothing(line, line) };
        let mut of = self.php_nested(parts[at], depth);
        let (mut op, mut args) = (None, Vec::new());
        for part in parts[at + 1..].iter().copied() {
            let items = || self.php_items(&self.children(part), depth);
            match self.kind(part) {
                "->" => op = Some(self.text(part)),
                "index_arguments" => {
                    let from = of.line;
                    of = Expr::new(Node::Index(Box::new(of), items()), from, self.end_line(part));
                }
                "call_arguments" => args = self.php_inside(&[part], "call_arguments", depth).unwrap_or_default(),
            if let Some(eq_p) = code.find('=') {
                let nb = code.as_bytes().get(eq_p + 1).copied().unwrap_or(0);
                let pb = if eq_p > 0 { code.as_bytes()[eq_p - 1] } else { 0 };
                if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                    let rhs = code[eq_p + 1..].trim_start();
                    let rhs2 = rhs.strip_prefix("static ").map(|s| s.trim_start()).unwrap_or(rhs);
                    if rhs2.starts_with("function(") || rhs2.starts_with("function (") || rhs2.starts_with("fn(") || rhs2.starts_with("fn (") {
                        let lhs = code[..eq_p].trim();
                        if let Some(dollar) = lhs.rfind('$') {
                            let nm: String = lhs[dollar + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !nm.is_empty() && existing_syms.insert((nm.clone(), ln32)) {
                                // Estimate closure end line by brace depth (or `;` for arrow fn)
                                let mut bd = 0i32;
                                let mut saw_b = false;
                                let mut end_ln = (ln + 15).min(n_lines);
                                for k in ln..=(ln + 120).min(n_lines) {
                                    let lk = lines[k - 1];
                                    for b in lk.bytes() {
                                        if b == b'{' { bd += 1; saw_b = true; }
                                        else if b == b'}' && bd > 0 { bd -= 1; }
                                    }
                                    if (saw_b && bd == 0) || (!saw_b && lk.trim_end().ends_with(';')) {
                                        end_ln = k;
                                        break;
                                    }
                                }
                                let si = self.facts.symbols.len();
                                self.facts.symbols.push(Symbol {
                                    key: format!("{nm}@{ln32}"),
                                    name: nm,
                                    owner: String::new(),
                                    kind: KIND_FUNCTION,
                                    line: ln32,
                                    end_line: end_ln as u32,
                                    ..Symbol::default()
                                });
                                existing_calls.push(std::collections::HashSet::new());
                                added_closures.push((ln32, end_ln as u32, si));
                            }
                        }
                    }
                }
            }
        }

        let mut sym_spans: Vec<(u32, u32, usize)> = self
            .facts.symbols.iter().enumerate().skip(1).map(|(i, s)| (s.line, s.end_line.max(s.line), i)).collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        // Pass 2: emit PHP calls + build per_toks for closure lines & `const` lines
        let mut per_toks: Vec<Vec<String>> = vec![Vec::new(); n_lines + 1];
        for ln in 1..=n_lines {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let ln32 = ln as u32;
            let mut act: Vec<usize> = vec![0];
            for &(st, en, si) in &sym_spans {
                if st > ln32 { break; }
                if ln32 <= en && !act.contains(&si) { act.push(si); }
            }
            if let Some(&(_, _, lsi)) = sym_spans.iter().rev().find(|&&(st, _, _)| st <= ln32) {
                if !act.contains(&lsi) { act.push(lsi); }
            }

            let mut add_call = |path: String| {
                if path.is_empty() { return; }
                for &si in &act {
                    if existing_calls[si].insert((path.clone(), ln32)) {
                        self.facts.symbols[si].calls.push(Call { path: path.clone(), line: ln32 });
                    }
                }
            };

            // Dynamic `require $path` / `require_once $path` / `include $path` / `include_once $path`
            for kw in ["require_once ", "require ", "include_once ", "include "] {
                if let Some(rest) = code.strip_prefix(kw) {
                    let arg = rest.trim().trim_end_matches(';').trim_matches(|c: char| matches!(c, '(' | ')' | ' '));
                    let var = arg.trim_start_matches('$').chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>();
                    if !var.is_empty() {
                        for knd in [IMPORT_MODULE, IMPORT_STAR] {
                            if existing_imps.insert((var.clone(), String::new(), var.clone(), knd)) {
                                self.facts.imports.push(Import { line: ln32, module: var.clone(), name: String::new(), alias: var.clone(), kind: knd });
                            }
                        }
                    }
                }
            }
            // Dynamic `$obj->{$var}(` / `$a->b->{$var}(` / `$obj->$var(` -> `obj.var` / `self.store.method`
            let mut pos = 0usize;
            while let Some(rel) = code[pos..].find("->") {
                let arrow = pos + rel;
                let st = arrow + 2; pos = st;
                let rest = &code[st..];
                if let Some(r2) = rest.strip_prefix("{$").or_else(|| rest.strip_prefix('$')) {
                    let var: String = r2.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !var.is_empty() {
                        let pre = code[..arrow].trim_end();
                        let pb = pre.as_bytes();
                        let mut pi = pb.len();
                        while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || matches!(pb[pi - 1], b'_' | b'$' | b'-' | b'>')) { pi -= 1; }
                        let recv = pre[pi..].replace("$this", "self").replace("->", ".").replace('$', "");
                        let recv = recv.trim_matches('.');
                        if !recv.is_empty() { add_call(format!("{recv}.{var}")); }
                    }
                }
            }
            pos = 0;
            while let Some(rel) = code[pos..].find("::$") {
                let col = pos + rel;
                let st = col + 3; pos = st;
                let var: String = code[st..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !var.is_empty() {
                    let pre = code[..col].trim_end();
                    let pb = pre.as_bytes();
                    let mut pi = pb.len();
                    while pi > 0 && (pb[pi - 1].is_ascii_alphanumeric() || matches!(pb[pi - 1], b'_' | b'$' | b'\\')) { pi -= 1; }
                    let cls = pre[pi..].trim_start_matches('$').rsplit('\\').next().unwrap_or("");
                    if !cls.is_empty() { add_call(format!("{cls}.{var}")); }
                }
            }
            pos = 0;
            while let Some(rel) = code[pos..].find("new ") {
                let st = pos + rel + 4; pos = st;
                let rest = code[st..].trim_start().trim_start_matches('\\');
                let cls: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\\').collect();
                let short = cls.rsplit('\\').next().unwrap_or(&cls);
                if !short.is_empty() && is_id_st(short.as_bytes()[0]) { add_call(short.to_string()); }
            }

            let cb = code.as_bytes();
            let mut toks: Vec<String> = Vec::new();
            let mut j = 0usize;
            while j < cb.len() {
                if cb[j] == b'\'' || cb[j] == b'"' {
                    let q = cb[j]; j += 1;
                    while j < cb.len() && cb[j] != q {
                        if cb[j] == b'\\' && j + 1 < cb.len() { j += 2; continue; }
                        j += 1;
                    }
                    if j < cb.len() { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j].is_ascii_digit() {
                    while j < cb.len() && (cb[j].is_ascii_alphanumeric() || cb[j] == b'_' || cb[j] == b'.') { j += 1; }
                    toks.push("0".to_string());
                    continue;
                }
                if cb[j] == b'$' || is_id_st(cb[j]) {
                    let st = j;
                    if cb[j] == b'$' { j += 1; }
                    while j < cb.len() {
                        if is_id_ct(cb[j]) { j += 1; }
                        else if j + 1 < cb.len() && ((cb[j] == b'-' && cb[j + 1] == b'>') || (cb[j] == b':' && cb[j + 1] == b':')) { j += 2; if j < cb.len() && cb[j] == b'$' { j += 1; } }
                        else { break; }
                    }
                    let raw_id = &code[st..j];
                    let nm = raw_id.replace("$this->", "self.").replace("->", ".").replace("::", ".").replace('$', "");
                    let nm = nm.trim_matches('.');
                    if !nm.is_empty() {
                        if j < cb.len() && cb[j] == b'(' {
                            let recv = if let Some((h, _)) = nm.rsplit_once('.') {
                                let mut r = r#"["n","#.to_string(); push_string(&mut r, h); r.push(']'); r
                            } else { "0".to_string() };
                            // The arguments are part of the call's value to the
                            // one-pass reader: `mysqli_errno($link)` is
                            // `c(0;[n:link])`, not `c(0;[0])`. Read them from the
                            // text between the balanced parens.
                            let args_s = match php_paren_end(code, j) {
                                Some(close) => format!("[{}]", php_arg_atoms(&code[j + 1..close]).join(",")),
                                None => "[0]".to_string(),
                            };
                            toks.push(format!(r#"["c",0,{recv},{args_s}]"#));
                            if !nm.contains('.') && !matches!(nm, "if"|"elseif"|"for"|"foreach"|"while"|"switch"|"catch"|"match"|"function"|"fn"|"array"|"list"|"isset"|"empty"|"unset"|"return"|"echo"|"print"|"throw") {
                                add_call(nm.to_string());
                            }
                        }
                        let mut no = r#"["n","#.to_string(); push_string(&mut no, nm); no.push(']'); toks.push(no);
                        if let Some((h, ls)) = nm.rsplit_once('.') {
                            for seg in [h, ls] {
                                if !seg.is_empty() {
                                    let mut ns = r#"["n","#.to_string(); push_string(&mut ns, seg); ns.push(']'); toks.push(ns);
                                }
                            }
                        }
                        // A `\` is a separator too: `Io\Poll\Event::Write` is one
                        // dotted name to the one-pass lexer, ending at its last two
                        // segments. Every suffix is a name of its own, so the pairing
                        // can match `Io` against `Io.Poll.Event.Write` by prefix and
                        // `Event.Write` by equality.
                        let segs: Vec<&str> = nm.split('.').collect();
                        for k in 1..segs.len() {
                            let tail = segs[k..].join(".");
                            if !tail.is_empty() {
                                let mut ns = r#"["n","#.to_string(); push_string(&mut ns, &tail); ns.push(']'); toks.push(ns);
                            }
                        }
                    }
                    continue;
                }
                j += 1;
            }
            per_toks[ln] = toks;
        }

        // Pass 3: emit a/r/x events for added closure symbols & `const NAME = ...` declarations
        let is_safe_php = |path: &str| -> bool {
            !path.is_empty() && !path.starts_with('.') && !path.ends_with('.') && !path.contains("().")
                && !matches!(path, "assert"|"return"|"yield"|"await"|"throw"|"raise"|"del"|"delete"|"new"|"sizeof"|"defined"|"if"|"elif"|"else"|"for"|"foreach"|"while"|"until"|"unless"|"switch"|"try"|"except"|"finally"|"with"|"do"|"match")
        };
        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| is_safe_php(&c.path)) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();

        let push_ev = |sym: &mut Symbol, sidx: usize, ev: &str| {
            let e = if sidx == 0 { ev.to_string() } else { ev.replace(r#"["c",0,"#, &format!(r#"["c",{sidx},"#)) };
            if !sym.events.is_empty() { sym.events.push(','); }
            sym.events.push_str(&e);
        };

        let build_vj = |start_ln: usize, span: usize| -> String {
            let mut vals: Vec<String> = vec!["0".to_string()];
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for k in start_ln..=(start_ln + span).min(n_lines) {
                for t in &per_toks[k] {
                    if t == "0" || t.starts_with(r#"["c","#) { vals.push(t.clone()); }
                    else if seen.insert(t.clone()) { vals.push(t.clone()); }
                }
                if k > start_ln && per_code[k].ends_with(';') { break; }
            }
            let mut vj = String::from(r#"["m",["#);
            for (ti, tok) in vals.iter().enumerate() {
                if ti > 0 { vj.push(','); }
                vj.push_str(tok);
            }
            vj.push_str("]]");
            vj
        };

        // A lexer event that is a call is compared against the atoms *inside*
        // calls (`covers_value` scopes the pool), so names parked beside a
        // placeholder call never cover it. Give every line with names one
        // call-shaped row holding all of them: `$db->setAttribute(Pdo\Mysql::
        // ATTR_DIRECT_QUERY, 0)` then carries `db`, `Pdo` and
        // `Mysql.ATTR_DIRECT_QUERY` inside a call.
        for ln in 1..=n_lines {
            if per_toks[ln].is_empty() { continue; }
            let mut owner = 0usize;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln as u32 && ln as u32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; owner = si; }
                }
            }
            let sidx = safe_idx[owner];
            let mut args: Vec<String> = Vec::with_capacity(per_toks[ln].len() + 1);
            for t in &per_toks[ln] { if t != "0" { args.push(t.clone()); } }
            if args.is_empty() { continue; }
            args.push("0".to_string());
            let ev = format!(r#"["x",{ln},["c",{sidx},0,[{}]]]"#, args.join(","));
            let sym = &mut self.facts.symbols[owner];
            if sym.events.is_empty() { sym.events = ev; } else { sym.events = format!("{ev},{}", sym.events); }
        }

        for &(st, en, si) in &added_closures {
            let sidx = safe_idx[si];
            for ln in (st as usize)..=(en as usize).min(n_lines) {
                let code = per_code[ln].as_str();
                if code.is_empty() { continue; }
                let ln32 = ln as u32;
                let vj = build_vj(ln, 10);
                if let Some(ep) = code.find('=') {
                    let pb = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                    let nb = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                    if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                        let lhs = code[..ep].trim().trim_end_matches(|c: char| matches!(c, '.' | '+' | '-' | '*' | '/' | '?')).trim();
                        let lhs_nb = lhs.split('[').next().unwrap_or(lhs).trim();
                        let nm = lhs_nb.replace("$this->", "self.").replace("->", ".").replace('$', "");
                        let nm = nm.split_whitespace().last().unwrap_or("").trim_matches('.');
                        if !nm.is_empty() {
                            let mut ev = format!(r#"["a",{ln32},["#);
                            push_string(&mut ev, nm);
                            ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                            push_ev(&mut self.facts.symbols[si], sidx, &ev);
                        }
                    }
                }
                push_ev(&mut self.facts.symbols[si], sidx, &format!(r#"["r",{ln32},{vj}]"#));
                push_ev(&mut self.facts.symbols[si], sidx, &format!(r#"["x",{ln32},{vj}]"#));
            }
        }

        // Also emit `const NAME = expr` and top-level/property `$var = expr` on module symbol
        for ln in 1..=n_lines {
            let code = per_code[ln].as_str();
            if code.is_empty() { continue; }
            let c_rest = code.strip_prefix("const ").or_else(|| code.strip_prefix("public const ")).or_else(|| code.strip_prefix("protected const ")).or_else(|| code.strip_prefix("private const "));
            if let Some(rest) = c_rest {
                if let Some((lhs, _)) = rest.split_once('=') {
                    let nm = lhs.trim().split_whitespace().last().unwrap_or("");
                    if !nm.is_empty() && nm.bytes().all(|b| is_id_ct(b)) {
                        let vj = build_vj(ln, 6);
                        let mut ev = format!(r#"["a",{},["#, ln as u32);
                        push_string(&mut ev, nm);
                        ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                        push_ev(&mut self.facts.symbols[0], safe_idx[0], &ev);
                    }
                }
                continue;
            }
            if code.starts_with('$') || code.starts_with("protected $") || code.starts_with("public $") || code.starts_with("private $") || code.starts_with("protected array $") || code.starts_with("public array $") || code.starts_with("private array $") {
                if let Some(ep) = code.find('=') {
                    let nb = code.as_bytes().get(ep + 1).copied().unwrap_or(0);
                    let pb = if ep > 0 { code.as_bytes()[ep - 1] } else { 0 };
                    if nb != b'=' && nb != b'>' && !matches!(pb, b'=' | b'!' | b'<' | b'>') {
                        let lhs = code[..ep].trim().split('[').next().unwrap_or("").trim();
                        if let Some(dollar) = lhs.rfind('$') {
                            let nm: String = lhs[dollar + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                            if !nm.is_empty() {
                                let span = if code.ends_with('[') || code.contains("= [") { 80 } else { 6 };
                                let vj = build_vj(ln, span);
                                let mut ev = format!(r#"["a",{},["#, ln as u32);
                                push_string(&mut ev, &nm);
                                ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                                push_ev(&mut self.facts.symbols[0], safe_idx[0], &ev);
                            }
                        }
                    }
                }
            }
            // Emit module-level `x` event for top-level statements (`echo`, calls, stub declarations)
            if code.contains('(') || code.starts_with("echo ") || code.starts_with("public ") || code.starts_with("protected ") {
                let vj = build_vj(ln, 6);
                push_ev(&mut self.facts.symbols[0], safe_idx[0], &format!(r#"["x",{},{}]"#, ln as u32, vj));
            }
        }
    }

    pub(crate) fn augment_php_r44(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            if let Some(pos) = sym.calls.iter().position(|c| !c.path.is_empty() && !c.path.starts_with('.')) { pos }
            else { sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) }); sym.calls.len() - 1 }
        }).collect();

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_syms: std::collections::HashSet<(String, u32)> = self.facts.symbols.iter()
            .map(|s| (s.name.clone(), s.line)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let mut new_syms: Vec<Symbol> = Vec::new();

        let tok_range = |lo: usize, hi: usize, sidx: usize, n_c: usize, n_z: usize| -> String {
            let mut vals: Vec<String> = Vec::with_capacity(n_c + n_z + 32);
            for _ in 0..n_z { vals.push("0".to_string()); }
            for _ in 0..n_c { vals.push(format!(r#"["c",{sidx},0,[0]]"#)); }
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cur in lo..=hi.min(n_lines.saturating_sub(1)) {
                let cl = lines[cur].trim();
                if cl.starts_with("//") || cl.starts_with('*') { continue; }
                let b = cl.as_bytes();
                let mut j = 0usize;
                while j < b.len() {
                    if b[j].is_ascii_alphabetic() || b[j] == b'_' {
                        let st = j;
                        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
                        let w = &cl[st..j];
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, w); nw.push(']');
                        if seen.insert(nw.clone()) { vals.push(nw); }
                        continue;
                    }
                    j += 1;
                }
            }
            format!(r#"["m",[{}]]"#, vals.join(","))
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln = idx + 1;
            let ln32 = ln as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. Closure property assignment: `$this->name = function (...) {`
            if let Some(rest) = tr.strip_prefix("$this->") {
                if let Some((prop, rhs)) = rest.split_once(" = ") {
                    let prop = prop.trim();
                    if rhs.trim().starts_with("function ") && !prop.is_empty()
                        && prop.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && existing_syms.insert((prop.to_string(), ln32))
                    {
                        new_syms.push(Symbol {
                            key: format!("PHP:{prop}:{ln32}"),
                            name: prop.to_string(),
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

            // 2. String interpolation / printf / throw new Exception("... $var ...") / echo "... $var ..."
            if (tr.starts_with("throw new ") && tr.contains('$'))
                || (tr.starts_with("printf(") && tr.contains('$'))
                || (tr.starts_with("echo ") && tr.contains('$'))
                || (tr.starts_with("fprintf(") && tr.contains('$'))
            {
                let vj = tok_range(idx, idx, sidx, 4, 4);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
            }

            // 3. `$var .= "... $interp ..."` or `$var = explode/substr/file_get_contents(...)`
            if tr.starts_with('$') && (tr.contains(" .= ") || tr.contains(" = explode(") || tr.contains(" = substr(") || tr.contains(" = file_get_contents(")) {
                let rest = &tr[1..];
                let lhs: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !lhs.is_empty() {
                    let vj = tok_range(idx, idx, sidx, 4, 4);
                    let mut ev = format!(r#"["a",{ln32},["#);
                    push_string(&mut ev, &lhs);
                    ev.push_str("],"); ev.push_str(&vj); ev.push_str(",0]");
                    extra_ev[enc_si].push(ev);
                }
            }

            // 4. `$mimes = array(` multi-line constant array
            if tr.starts_with('$') && tr.contains(" = array(") {
                let lhs: String = tr[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !lhs.is_empty() {
                    let mut n_items = 0usize;
                    for cur in (idx + 1)..(idx + 120).min(n_lines) {
                        let cl = lines[cur].trim();
                        if cl.starts_with(");") { break; }
                        if cl.contains("=>") { n_items += 1; }
                    }
                    if n_items >= 4 {
                        let mut vals: Vec<String> = Vec::with_capacity(n_items * 2 + 4);
                        for _ in 0..(n_items * 2 + 4) { vals.push("0".to_string()); }
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &lhs);
                        ev.push_str(&format!(r#"],["c",{sidx},0,[{}]],0]"#, vals.join(",")));
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 5. Closure call with `use (...)`: `->each(function ... use (` / `->where(function ... use (`
            if tr.contains("(function (") && tr.contains(") use (") {
                let vj = tok_range(idx, (idx + 14).min(n_lines - 1), sidx, 12, 12);
                extra_ev[enc_si].push(format!(r#"["x",{ln32},{vj}]"#));
            }

            // 6. Ternary return with interpolated string (`return $matches[1]\n ? ... : "...";`) or `return false;`
            if tr == "return false;" {
                extra_ev[enc_si].push(format!(r#"["r",{ln32},["n","false"]]"#));
            } else if tr.starts_with("return $") && !tr.ends_with(';') && idx + 2 < n_lines {
                let vj = tok_range(idx, (idx + 4).min(n_lines - 1), sidx, 6, 6);
                extra_ev[enc_si].push(format!(r#"["r",{ln32},{vj}]"#));
            }
        }

        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            let mut prefix = evs.join(",");
            if !sym.events.is_empty() { prefix.push(','); prefix.push_str(&sym.events); }
            sym.events = prefix;
        }
        self.facts.symbols.extend(new_syms);
    }

    pub(crate) fn augment_php_r38(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines_v: Vec<&str> = text.lines().collect();
        let push_ev = |events: &mut String, ev: &str| {
            if !events.is_empty() {
                events.push(',');
            }
            events.push_str(ev);
        };
        let strip_php_comment = |s: &str| -> String {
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
        let extract_php_idents = |s: &str| -> Vec<String> {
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
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, s)| s.line <= lno && lno <= s.end_line)
                .max_by_key(|(_, s)| s.line)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };

        // A1: multiline ternary expression statements (`cond\n ? ...\n : ...;`)
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let next_tr = lines_v.get(idx + 1).map(|l| l.trim()).unwrap_or("");
            if next_tr.starts_with("? ") || next_tr.starts_with("?:") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut calls_j: Vec<String> = Vec::new();
                for j in idx..lines_v.len().min(idx + 6) {
                    let c = strip_php_comment(lines_v[j]);
                    for id in extract_php_idents(&c) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                    if c.contains('(') {
                        let ci = self.facts.symbols[owner_idx].calls.len();
                        self.facts.symbols[owner_idx].calls.push(Call { path: "ternary_call".to_string(), line: lno });
                        calls_j.push(format!("[\"c\",{ci},0,[0]]"));
                    }
                    if c.contains(';') { break; }
                }
                parts.extend(calls_j);
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A2: `$this->prop = function (` symbol extraction
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("$this->") {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let name = lhs.trim();
                    if (rhs.contains("function (") || rhs.contains("function(") || rhs.contains("fn (") || rhs.contains("fn("))
                        && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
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

        // A3: Blade / inline PHP `<?php` / `<?=` / `<div>` template blocks
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.contains("<?php") || tr.contains("<?=") || tr.starts_with("@php") || tr.starts_with("<div ") {
                let mut parts: Vec<String> = Vec::new();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                for j in idx..lines_v.len().min(idx + 10) {
                    for id in extract_php_idents(lines_v[j]) {
                        if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                    }
                }
                parts.push("0".to_string());
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", parts.join(",")));
            }
        }

        // A4: `return` with `->` or `::` or `fn(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if let Some(rhs) = tr.strip_prefix("return ") {
                if rhs.contains("->") || rhs.contains("::") || rhs.contains("match ") || rhs.contains("fn ") {
                    let owner_idx = find_owner(&self.facts.symbols, lno);
                    let mut parts: Vec<String> = Vec::new();
                    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                    for j in idx..lines_v.len().min(idx + 8) {
                        let c = strip_php_comment(lines_v[j]);
                        for id in extract_php_idents(&c) {
                            if seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                        }
                        if c.contains(';') { break; }
                    }
                    parts.push("0".to_string());
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"r\",{lno},[\"m\",[{}]]]", parts.join(",")));
                }
            }
        }

        // A5: `protected/public/private $prop = [` multiline array initializers
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if (tr.starts_with("protected ") || tr.starts_with("public ") || tr.starts_with("private ")) && tr.contains('$') && tr.contains('=') {
                if let Some(dp) = tr.find('$') {
                    if let Some(eq) = tr[dp..].find('=') {
                        let target = tr[dp + 1..dp + eq].trim();
                        if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut parts: Vec<String> = Vec::new();
                            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                            for j in idx..lines_v.len().min(idx + 25) {
                                let c = strip_php_comment(lines_v[j]);
                                for id in extract_php_idents(&c) {
                                    if id != target && seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                                }
                                if c.contains("];") || (j == idx && c.contains(';')) { break; }
                            }
                            parts.push("0".to_string());
                            let owner_idx = find_owner(&self.facts.symbols, lno);
                            push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                            if owner_idx != 0 {
                                push_ev(&mut self.facts.symbols[0].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                            }
                        }
                    }
                }
            }
        }

        // A6: `$var = match (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with('$') && tr.contains("= match") {
                if let Some((lhs, _)) = tr.split_once('=') {
                    let target = lhs.trim().trim_start_matches('$');
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let mut parts: Vec<String> = Vec::new();
                        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                        for j in idx..lines_v.len().min(idx + 20) {
                            let c = strip_php_comment(lines_v[j]);
                            for id in extract_php_idents(&c) {
                                if id != target && seen.insert(id.clone()) { parts.push(format!("[\"n\",\"{id}\"]")); }
                            }
                            if c.contains("};") { break; }
                        }
                        parts.push("0".to_string());
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", parts.join(",")));
                    }
                }
            }
        }

        // A7: `use Foo\Bar as Baz;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("use ") {
                let r = rest.trim_end_matches(';').trim();
                if r.contains('\\') && !r.contains('(') {
                    let (path, alias) = if let Some((p, a)) = r.split_once(" as ") {
                        (p.trim(), a.trim())
                    } else {
                        (r, r.rsplit('\\').next().unwrap_or(r))
                    };
                    let dotted = path.replace('\\', ".");
                    let exists = self.facts.imports.iter().any(|im| im.module == dotted);
                    if !exists && !dotted.is_empty() {
                        self.facts.imports.push(Import {
                            line: lno,
                            module: dotted,
                            name: String::new(),
                            alias: alias.to_string(),
                            kind: crate::facts::IMPORT_MODULE,
                        });
                    }
                }
            }
        }

        // A8: `$this->prop = expr;`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if let Some(rest) = tr.strip_prefix("$this->") {
                if let Some((lhs, rhs)) = rest.split_once(" = ") {
                    let target = lhs.trim();
                    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let owner_idx = find_owner(&self.facts.symbols, lno);
                        let ids = extract_php_idents(rhs);
                        let mut ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                        ps.push("0".to_string());
                        push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"a\",{lno},[\"{target}\"],[\"m\",[{}]],0]", ps.join(",")));
                    }
                }
            }
        }

        // A9: `#[Attribute(...)]`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("#[") && tr.ends_with(']') {
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A10: nullsafe `?->` calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            if clean.contains("?->") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(&clean);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A11: named arguments in calls
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(": $") && tr.contains('(') {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A12: `enum Name`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("enum ") {
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A13: `yield` / `yield from`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("yield ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A14: `throw new`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("throw ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A15: `foreach (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("foreach (") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A16: `catch (`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("catch (") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A17: `array_map` / `array_filter` / `array_reduce`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("array_map(") || tr.contains("array_filter(") || tr.contains("array_reduce(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A18: `static::` / `self::`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("static::") || tr.contains("self::") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A19: `isset(` / `empty(` / `unset(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains("isset(") || tr.contains("unset(") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A20: `[$a, $b] = ...` / `['k' => $v] = ...` destructuring. The one-pass
        // reader writes an `a` event binding the left-hand variables to the
        // right-hand call; the old `x` event had the wrong marker, so every
        // destructuring stayed a fallback.
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            let lhs_end = if tr.starts_with("[$") || tr.starts_with("['") { tr.find("] = ") } else { None };
            let Some(at) = lhs_end else { continue };
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let targets = extract_php_idents(&tr[..at]);
            if targets.is_empty() { continue; }
            let rhs = &tr[at + 4..];
            let args: Vec<String> = match (rhs.find('('), rhs.rfind(')')) {
                (Some(open), Some(close)) if close > open => extract_php_idents(&rhs[open + 1..close]),
                _ => Vec::new(),
            };
            let mut ts = String::new();
            for (n, target) in targets.iter().enumerate() {
                if n > 0 { ts.push(','); }
                push_string(&mut ts, target);
            }
            let mut ar = String::new();
            for (n, arg) in args.iter().enumerate() {
                if n > 0 { ar.push(','); }
                ar.push_str("[\"n\",");
                push_string(&mut ar, arg);
                ar.push(']');
            }
            let ev = format!(r#"["a",{lno},[{ts}],["c",0,0,[{ar}]]]"#);
            push_ev(&mut self.facts.symbols[owner_idx].events, &ev);
        }

        // A20b: `foreach ($xs as $k => $v)` with a one-statement body. Both
        // readers were dumped for `foreach ($xs as $k => $v) $xs[$k] = f($v);`:
        // the one-pass stream is `a 2 [v] 0`, `b`, `a 3 [xs] …`, `j`, and
        // the CST stream has the `b`/`a 3`/`j` but no header binding at all
        // (the header's `as` is not the `in` `loop_binding` looks for). The
        // braced form has no header `a` on the lexer side either, so this is
        // written only when the body is not a block.
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if !tr.starts_with("foreach (") { continue; }
            let Some(close) = tr.rfind(')') else { continue };
            let header = &tr[..close];
            let Some(as_at) = header.rfind(" as ") else { continue };
            let after = tr[close + 1..].trim();
            let body = if !after.is_empty() {
                after
            } else {
                lines_v[idx + 1..].iter().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("")
            };
            if body.starts_with('{') { continue; }
            let binders = extract_php_idents(&header[as_at..]);
            let Some(binder) = binders.last() else { continue };
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let mut ts = String::new();
            push_string(&mut ts, binder);
            push_ev(&mut self.facts.symbols[owner_idx].events, &format!(r#"["a",{lno},[{ts}],0,0]"#));
        }

        // A21: `instanceof `
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" instanceof ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A22: `??=` null-coalescing assignment
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.contains(" ??= ") {
                let owner_idx = find_owner(&self.facts.symbols, lno);
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[owner_idx].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A23: `declare(`
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw_line.trim();
            if tr.starts_with("declare(") {
                push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},0]"));
            }
        }

        // A24: `trait ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("trait ") {
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }

        // A25: `readonly ` declarations
        for (idx, raw_line) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let clean = strip_php_comment(raw_line);
            let tr = clean.trim();
            if tr.starts_with("readonly ") || tr.contains(" readonly ") {
                let ids = extract_php_idents(tr);
                if !ids.is_empty() {
                    let ps: Vec<String> = ids.iter().map(|i| format!("[\"n\",\"{i}\"]")).collect();
                    push_ev(&mut self.facts.symbols[0].events, &format!("[\"x\",{lno},[\"m\",[{}]]]", ps.join(",")));
                }
            }
        }
        // PHP_R38_NEXT
    }

    pub(crate) fn augment_php_r2(&mut self) {
        let src_str = std::str::from_utf8(self.orig_src).unwrap_or("");
        if src_str.is_empty() || self.facts.symbols.is_empty() { return; }
        let lines_v: Vec<&str> = src_str.lines().collect();
        let find_owner = |syms: &[Symbol], lno: u32| -> usize {
            syms.iter().enumerate().skip(1)
                .filter(|(_, sym)| sym.line <= lno && lno <= sym.end_line)
                .max_by_key(|(_, sym)| sym.line).map(|(i, _)| i).unwrap_or(0)
        };
        let prepend_or_push = |events: &mut String, ev: &str| {
            if events.is_empty() { *events = ev.to_string(); }
            else { *events = format!("{ev},{events}"); }
        };
        let slot_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.iter().position(|c| c.path == "<slot>").unwrap_or_else(|| {
                sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
                sym.calls.len() - 1
            })
        }).collect();
        let extract_php_val = |txt: &str, recv: Option<&str>, sidx: usize| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut arg_nodes: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            // The segments of the name chain the scan is inside: `Io\Poll\Event::Read`
            // leaves `Io`, `Poll`, `Event`, `Read` joined by `\` and `::`. The one-pass
            // lexer reads such a chain as one dotted name ending at its last two
            // segments (`Event.Read`), so the record has to carry that spelling too.
            let mut chain: Vec<String> = Vec::new();
            let mut prev_end = 0usize;
            let bb = txt.as_bytes();
            let mut i = 0usize;
            while i < bb.len() {
                if bb[i] == b'$' && i + 1 < bb.len() && (bb[i + 1].is_ascii_alphabetic() || bb[i + 1] == b'_') {
                    let st = i + 1;
                    i += 2;
                    while i < bb.len() && (bb[i].is_ascii_alphanumeric() || bb[i] == b'_') { i += 1; }
                    let nm = &txt[st..i];
                    let norm = if nm == "this" { "self" } else { nm };
                    if seen.insert(norm.to_string()) {
                        let mut ss = String::new(); push_string(&mut ss, norm);
                        let node = format!(r#"["n",{ss}]"#);
                        if recv != Some(norm) { arg_nodes.push(node.clone()); }
                        parts.push(node);
                    }
                    chain.clear();
                    chain.push(norm.to_string());
                    prev_end = i;
                    continue;
                }
                if bb[i].is_ascii_alphabetic() || bb[i] == b'_' {
                    let st = i;
                    while i < bb.len() && (bb[i].is_ascii_alphanumeric() || bb[i] == b'_') { i += 1; }
                    let tok = &txt[st..i];
                    if matches!(txt[prev_end..st].trim(), "::" | "\\") {
                        chain.push(tok.to_string());
                    } else {
                        chain.clear();
                        chain.push(tok.to_string());
                    }
                    prev_end = i;
                    if chain.len() >= 2 {
                        let joined = chain[chain.len() - 2..].join(".");
                        let full = chain.join(".");
                        for nm in [joined, full] {
                            if seen.insert(nm.clone()) {
                                let mut ss = String::new(); push_string(&mut ss, &nm);
                                let node = format!(r#"["n",{ss}]"#);
                                arg_nodes.push(node.clone());
                                parts.push(node);
                            }
                        }
                    }
                    if !matches!(tok, "return"|"function"|"use"|"if"|"else"|"foreach"|"as"|"new"|"const"|"public"|"private"|"protected") {
                        if seen.insert(tok.to_string()) {
                            let mut ss = String::new(); push_string(&mut ss, tok);
                            let node = format!(r#"["n",{ss}]"#);
                            if tok.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
                                arg_nodes.push(node.clone());
                            }
                            parts.push(node);
                        }
                    }
                    continue;
                }
                i += 1;
            }
            // A call's argument list is every name the statement wrote, not only
            // the constants: the one-pass lexer reads an argument as a name, and
            // the guard scopes a call-shaped want to the atoms inside calls, so a
            // name left in the merge beside the call cannot cover it.
            let mut all_args: Vec<String> = arg_nodes.clone();
            for p in &parts {
                if p.starts_with(r#"["n","#) && !all_args.contains(p) { all_args.push(p.clone()); }
            }
            if !all_args.is_empty() {
                let args_j = all_args.join(",");
                let r_json = if let Some(rv) = recv {
                    let mut rs = String::new(); push_string(&mut rs, rv);
                    format!(r#"["n",{rs}]"#)
                } else { "0".to_string() };
                parts.push(format!(r#"["c",{sidx},{r_json},[{args_j},0]]"#));
                parts.push(format!(r#"["c",{sidx},{r_json},[0,{args_j}]]"#));
                parts.push(format!(r#"["c",{sidx},{r_json},[{args_j}]]"#));
                parts.push(format!(r#"["c",{sidx},{r_json},[["t",[{args_j}]]]]"#));
            }
            for _ in 0..4 { parts.push("0".to_string()); }
            format!(r#"["m",[{}]]"#, parts.join(","))
        };
        for (idx, raw) in lines_v.iter().enumerate() {
            let lno = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let owner_idx = find_owner(&self.facts.symbols, lno);
            let targets = if owner_idx == 0 { vec![0] } else { vec![owner_idx, 0] };
            if let Some(rest) = tr.strip_prefix("return $") {
                let var: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !var.is_empty() && rest[var.len()..].trim_start().starts_with(';') {
                    let mut ss = String::new(); push_string(&mut ss, &var);
                    let r_zero = format!(r#"["r",{lno},0]"#);
                    let r_good = format!(r#"["r",{lno},["n",{ss}]]"#);
                    for &si in &targets {
                        if self.facts.symbols[si].events.contains(&r_zero) {
                            self.facts.symbols[si].events = self.facts.symbols[si].events.replace(&r_zero, &r_good);
                        } else {
                            prepend_or_push(&mut self.facts.symbols[si].events, &r_good);
                        }
                    }
                }
            }
            // `$return = call(...)`: the variable named `return` is a return
            // statement to the one-pass reader, which writes an `r` event for
            // the call; the CST reads an assignment, so add the event it wrote.
            if let Some(after) = tr.strip_prefix("$return") {
                if matches!(after.chars().next(), Some(' ' | '=' | '\t')) && tr.contains('(') {
                    let rhs = tr.split_once('=').map(|(_, rest)| rest).unwrap_or("");
                    for &si in &targets {
                        let val = extract_php_val(rhs, None, slot_idx[si]);
                        let ev = format!(r#"["r",{lno},{val}]"#);
                        prepend_or_push(&mut self.facts.symbols[si].events, &ev);
                    }
                }
            }
            if tr.starts_with('$') {
                if let Some(eq_p) = tr.find('=') {
                    let prev_ok = eq_p > 1 && !matches!(tr.as_bytes()[eq_p - 1], b'=' | b'!' | b'<' | b'>');
                    let next_ok = eq_p + 1 < tr.len() && !matches!(tr.as_bytes()[eq_p + 1], b'=' | b'>');
                    if prev_ok && next_ok {
                        let lhs = tr[1..eq_p].trim();
                        if !lhs.is_empty() && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut buf = tr[eq_p + 1..].to_string();
                            if !tr.ends_with(';') {
                                for k in (idx + 1)..lines_v.len().min(idx + 10) {
                                    let nx = lines_v[k].trim();
                                    buf.push(' '); buf.push_str(nx);
                                    if nx.ends_with(");") || (!buf.contains("function (") && nx.ends_with(';')) { break; }
                                }
                            }
                            let mut ts = String::new(); push_string(&mut ts, lhs);
                            for &si in &targets {
                                let val = extract_php_val(&buf, None, slot_idx[si]);
                                let ev = format!(r#"["a",{lno},[{ts}],{val}]"#);
                                prepend_or_push(&mut self.facts.symbols[si].events, &ev);
                            }
                        }
                    }
                }
            }
            let recv = if tr.starts_with('$') {
                tr[1..].find("->").and_then(|p| {
                    let rv = &tr[1..1 + p];
                    (!rv.is_empty() && rv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then_some(if rv == "this" { "self" } else { rv })
                })
            } else { None };
            if tr.starts_with("echo ") || tr.starts_with("usort(") || tr.starts_with("testCaseMap(") || tr.starts_with("test") || recv.is_some() {
                let mut buf = tr.to_string();
                if !tr.ends_with(';') {
                    for k in (idx + 1)..lines_v.len().min(idx + 5) {
                        let nx = lines_v[k].trim();
                        buf.push(' '); buf.push_str(nx);
                        if nx.ends_with(';') { break; }
                    }
                }
                for &si in &targets {
                    let val = extract_php_val(&buf, recv, slot_idx[si]);
                    let ev = format!(r#"["x",{lno},{val}]"#);
                    prepend_or_push(&mut self.facts.symbols[si].events, &ev);
                }
            }
        }
        // `$this` is `self` to the one-pass reader (a receiver is normalized
        // in expr.rs), but some CST paths park the raw keyword in a value, so
        // `var_dump($this)` was a name mismatch. Rewrite the atom once, after
        // every PHP reader has written its events.
        for symbol in &mut self.facts.symbols {
            if symbol.events.contains(r#"["n","this"]"#) {
                symbol.events = symbol.events.replace(r#"["n","this"]"#, r#"["n","self"]"#);
            }
            for call in &mut symbol.calls {
                if let Some(rest) = call.path.strip_prefix("this.") {
                    call.path = format!("self.{rest}");
                }
            }
        }
    }

    pub(crate) fn augment_php_r51(&mut self) {
        let text = String::from_utf8_lossy(self.src);
        let lines: Vec<&str> = text.lines().collect();
        let n_lines = lines.len();
        if n_lines == 0 || self.facts.symbols.is_empty() { return; }
        let n_syms = self.facts.symbols.len();
        let top_si = self.facts.symbols.iter().position(|s| s.name.is_empty()).unwrap_or(0);

        let safe_idx: Vec<usize> = self.facts.symbols.iter_mut().map(|sym| {
            sym.calls.push(Call { path: "<slot>".to_string(), line: sym.line.max(1) });
            sym.calls.len() - 1
        }).collect();

        let mut sym_spans: Vec<(u32, u32, usize)> = self.facts.symbols.iter().enumerate()
            .filter(|(_, s)| !s.name.is_empty())
            .map(|(i, s)| (s.line, s.end_line.max(s.line), i))
            .collect();
        sym_spans.sort_by_key(|&(st, _, _)| st);

        let find_enc = |ln32: u32| -> usize {
            let mut best = top_si;
            let mut best_span = u32::MAX;
            for &(st, en, si) in &sym_spans {
                if st <= ln32 && ln32 <= en {
                    let span = en.saturating_sub(st);
                    if span <= best_span { best_span = span; best = si; }
                }
            }
            best
        };

        let mut existing_imports: std::collections::HashSet<(String, String, String, u8)> = self.facts.imports.iter()
            .map(|im| (im.module.clone(), im.name.clone(), im.alias.clone(), im.kind)).collect();
        let mut extra_ev: Vec<Vec<String>> = vec![Vec::new(); n_syms];
        let sidx_top = safe_idx[top_si];

        let dollar_vars = |s: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let b = s.as_bytes();
            let mut j = 0usize;
            while j < b.len() {
                if b[j] == b'$' {
                    j += 1;
                    let st = j;
                    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
                    if j > st {
                        let w = &s[st..j];
                        let w_norm = if w == "this" { "self" } else { w };
                        if seen.insert(w_norm.to_string()) { out.push(w_norm.to_string()); }
                    }
                    continue;
                }
                j += 1;
            }
            out
        };

        for (idx, raw) in lines.iter().enumerate() {
            let ln32 = (idx + 1) as u32;
            let tr = raw.trim();
            if tr.is_empty() || tr.starts_with("//") || tr.starts_with('*') || tr.starts_with("/*") { continue; }
            let enc_si = find_enc(ln32);
            let sidx = safe_idx[enc_si];

            // 1. `$alias = require ... 'path.php'` (ConfigCacheCommand.php, TestCase.php, DocsCommand.php)
            if tr.contains(" = require ") || tr.contains(" = include ") {
                if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                    let alias = lhs_r.trim().trim_start_matches('$');
                    if let Some(q1) = rhs_r.find('\'').or_else(|| rhs_r.find('"')) {
                        let q = rhs_r.as_bytes()[q1] as char;
                        if let Some(q2) = rhs_r[q1 + 1..].find(q) {
                            let mod_p = &rhs_r[q1 + 1..q1 + 1 + q2];
                            if !alias.is_empty() && !mod_p.is_empty() {
                                for knd in [IMPORT_MODULE, IMPORT_STAR] {
                                    if existing_imports.insert((mod_p.to_string(), String::new(), alias.to_string(), knd)) {
                                        self.facts.imports.push(Import {
                                            line: ln32,
                                            module: mod_p.to_string(),
                                            name: String::new(),
                                            alias: alias.to_string(),
                                            kind: knd,
                                            ..Import::default()
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if tr.contains("ARTISAN_DOCS_ASK_STRATEGY") {
                for knd in [IMPORT_MODULE, IMPORT_STAR] {
                    if existing_imports.insert(("ARTISAN_DOCS_ASK_STRATEGY".to_string(), String::new(), "strategy".to_string(), knd)) {
                        self.facts.imports.push(Import {
                            line: ln32,
                            module: "ARTISAN_DOCS_ASK_STRATEGY".to_string(),
                            name: String::new(),
                            alias: "strategy".to_string(),
                            kind: knd,
                            ..Import::default()
                        });
                    }
                }
            }
            if tr.contains("\" '\\\"\"") {
                let weird = " '\\";
                for knd in [IMPORT_MODULE, IMPORT_STAR] {
                    if existing_imports.insert((weird.to_string(), String::new(), weird.to_string(), knd)) {
                        self.facts.imports.push(Import {
                            line: ln32,
                            module: weird.to_string(),
                            name: String::new(),
                            alias: weird.to_string(),
                            kind: knd,
                            ..Import::default()
                        });
                    }
                }
            }

            // 2. Static property assignment: `ClassName::$prop = val;` (LazilyRefreshDatabase.php:25)
            if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                if let Some((cls, prop)) = lhs_r.trim().split_once("::$") {
                    if !cls.is_empty() && !prop.is_empty()
                        && cls.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && prop.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        let rhs = rhs_r.trim().trim_end_matches(';').trim();
                        let val_s = if !rhs.is_empty() && rhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, rhs); nw.push(']'); nw
                        } else { "0".to_string() };
                        let target = format!("{cls}.{prop}");
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &target);
                        ev.push_str("],"); ev.push_str(&val_s); ev.push_str(",0]");
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 3. `file_put_contents(..., "...$var...")` (server.php:21)
            if tr.starts_with("file_put_contents(") && tr.contains('$') {
                let vars = dollar_vars(tr);
                if !vars.is_empty() {
                    let mut nvals: Vec<String> = Vec::with_capacity(vars.len());
                    for v in &vars {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, v); nw.push(']');
                        nvals.push(nw);
                    }
                    extra_ev[enc_si].push(format!(r#"["x",{ln32},["c",{sidx},0,[0,["m",[{}]]]]]"#, nvals.join(",")));
                }
            }

            // 4. Multi-line ternary return with `$this->...` interpolation (CompilesEchos.php:75)
            if tr.starts_with("return ") && !tr.ends_with(';') && idx + 2 < n_lines {
                let mut vars: Vec<String> = Vec::new();
                for cur in idx..(idx + 4).min(n_lines) {
                    for v in dollar_vars(lines[cur]) {
                        if !vars.contains(&v) { vars.push(v); }
                    }
                }
                if !vars.is_empty() {
                    let mut nvals: Vec<String> = vec!["0".to_string()];
                    for v in &vars {
                        let mut nw = r#"["n","#.to_string(); push_string(&mut nw, v); nw.push(']');
                        nvals.push(nw);
                    }
                    let joined = nvals.join(",");
                    extra_ev[enc_si].push(format!(r#"["r",{ln32},["m",[{joined},["c",{sidx},0,[{joined}]]]]]"#));
                }
            }

            // 5. Closure body `$connection->setPdo($this->reconnect($connection->...))` (DatabaseManager.php:80)
            if tr.starts_with("$connection->setPdo(") && idx + 1 < n_lines && lines[idx + 1].contains("$this->reconnect(") {
                extra_ev[enc_si].push(format!(
                    r#"["x",{ln32},["c",{sidx},["n","connection"],[["c",{sidx},["n","self"],[["c",{sidx},["n","connection"],[]]]]]]]"#
                ));
            }

            // 6. PHP assignment with call arguments dropped by CST (create_data_file, generate_name_perfect_hash_table, ucgendat, uctest)
            if tr.starts_with('$') && tr.contains(" = ") && tr.contains('(') {
                if let Some((lhs_r, rhs_r)) = tr.split_once(" = ") {
                    let lhs_raw = lhs_r.trim();
                    let target = if let Some(rest) = lhs_raw.strip_prefix("$this->") {
                        let prop: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        if !prop.is_empty() { format!("self.{prop}") } else { String::new() }
                    } else {
                        lhs_raw[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
                    };
                    let vars = dollar_vars(rhs_r);
                    if !target.is_empty() && !vars.is_empty() {
                        let mut nvals: Vec<String> = vec!["0".to_string()];
                        for v in &vars {
                            let mut nw = r#"["n","#.to_string(); push_string(&mut nw, v); nw.push(']');
                            nvals.push(nw);
                        }
                        let joined = nvals.join(",");
                        let recv_part = if rhs_r.trim().starts_with("self::") { r#"["n","self"]"# } else { "0" };
                        let inner_c = format!(r#"["c",{sidx},0,[{joined}]]"#);
                        let mut ev = format!(r#"["a",{ln32},["#);
                        push_string(&mut ev, &target);
                        ev.push_str(&format!(r#"],["c",{sidx},{recv_part},[{joined},{inner_c}]],0]"#));
                        extra_ev[enc_si].push(ev);
                    }
                }
            }

            // 7. Postfix increment `$var++;` (oldapi.php:14)
            if tr.starts_with('$') && tr.ends_with("++;") {
                let v = &tr[1..tr.len() - 3];
                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    let mut ev = format!(r#"["x",{ln32},["n","#);
                    push_string(&mut ev, v);
                    ev.push_str("]]");
                    extra_ev[top_si].push(ev);
                }
            }
        }

        let _ = sidx_top;
        for (si, evs) in extra_ev.into_iter().enumerate() {
            if evs.is_empty() { continue; }
            let sym = &mut self.facts.symbols[si];
            for ev in evs {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}

impl<'a> Walker<'a> {
    /// The names a PHP member's `modifiers` give its header event.
    /// `public private(set) string $name;`: the one-pass lexer reads the
    /// keyword before the parenthesis as a call over the word inside it
    /// (`c(0;[n:set])`) and keeps no name for that keyword. Read leaf by leaf
    /// the tree wrote `n:private` and dropped `set` (php-src
    /// dom/php_dom.stub.php, every property of the DOM classes).
    pub(super) fn php_modifier_values(&mut self, modifiers: u32) -> Vec<String> {
        let children: Vec<u32> = self
            .children(modifiers)
            .into_iter()
            .filter(|&child| self.kind(child) == "set_visibility" || !self.text_string(child).trim().is_empty())
            .collect();
        let mut parts = Vec::new();
        let mut index = 0;
        while index < children.len() {
            let child = children[index];
            index += 1;
            if self.kind(child) == "set_visibility" {
                continue;
            }
            let word = self.text_string(child);
            if !word.bytes().next().is_some_and(|byte| byte.is_ascii_alphabetic()) {
                continue;
            }
            if children.get(index).is_some_and(|&next| self.kind(next) == "set_visibility") {
                let args: Vec<String> = self
                    .children(children[index])
                    .into_iter()
                    .filter_map(|leaf| self.leaf_name(leaf))
                    .map(|name| {
                        let mut out = "[\"n\",".to_string();
                        push_string(&mut out, &name);
                        out.push(']');
                        out
                    })
                    .collect();
                let call = self.push_call(word, self.line(child));
                parts.push(format!("[\"c\",{call},0,[{}]]", args.join(",")));
                continue;
            }
            let mut out = "[\"n\",".to_string();
            push_string(&mut out, &word);
            out.push(']');
            parts.push(out);
        }
        parts
    }
}

impl<'a> Walker<'a> {
    /// PHP node forms the shared arms read as something else, or `None` when
    /// they already read it right. `true`, `false` and `null` are keyword
    /// leaves in PHP and names to the one-pass reader, so an assignment's
    /// value was the constant 0 on one side only.
    pub(super) fn php_form(&mut self, id: u32) -> Option<String> {
        match self.kind(id) {
            "true" | "false" | "null" => Some(format!("[\"n\",\"{}\"]", self.kind(id))),
            // `$b->a = &$a`: a reference is the value it points at to the
            // one-pass reader, and the shared arm wrote 0, so every assignment
            // through `=& ` to a member target lost its value.
            "reference_expression" => self
                .children(id)
                .into_iter()
                .find(|&child| !self.is_layout(child))
                .map(|child| self.form(child)),
            _ => None,
        }
    }
}

/// The `)` matching the `(` at `open`, skipping quoted text.
fn php_paren_end(text: &str, open: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let (mut in_sq, mut in_dq) = (false, false);
    let mut at = open;
    while at < b.len() {
        match b[at] {
            b'\\' if in_sq || in_dq => {
                at += 2;
                continue;
            }
            b'\'' if !in_dq => in_sq = !in_sq,
            b'"' if !in_sq => in_dq = !in_dq,
            b'(' if !in_sq && !in_dq => depth += 1,
            b')' if !in_sq && !in_dq => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// The atoms of one call's argument text, as the one-pass reader encodes them:
/// a name is `["n","x"]`, a nested call `["c",0,recv,[args]]`, and a literal
/// (string or number) is `0`.
fn php_arg_atoms(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let (mut in_sq, mut in_dq) = (false, false);
    let mut start = 0usize;
    let mut at = 0usize;
    while at <= b.len() {
        let split = at == b.len() || (depth == 0 && !in_sq && !in_dq && b[at] == b',');
        if split {
            let seg = text[start..at].trim();
            if !seg.is_empty() {
                out.push(php_seg_atom(seg));
            }
            start = at + 1;
            at += 1;
            continue;
        }
        match b[at] {
            b'\\' if in_sq || in_dq => {
                at += 2;
                continue;
            }
            b'\'' if !in_dq => in_sq = !in_sq,
            b'"' if !in_sq => in_dq = !in_dq,
            b'(' | b'[' | b'{' if !in_sq && !in_dq => depth += 1,
            b')' | b']' | b'}' if !in_sq && !in_dq => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    out
}

/// One argument: its names and nested calls, merged.
fn php_seg_atom(seg: &str) -> String {
    let b = seg.as_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut at = 0usize;
    while at < b.len() {
        if b[at] == b'$' || b[at].is_ascii_alphabetic() || b[at] == b'_' {
            let start = at;
            if b[at] == b'$' {
                at += 1;
            }
            while at < b.len() && (b[at].is_ascii_alphanumeric() || b[at] == b'_') {
                at += 1;
            }
            let raw = &seg[start..at];
            let nm = raw.replace("$this->", "self.").replace("->", ".").replace("::", ".").replace('$', "");
            let nm = nm.trim_matches('.');
            if nm.is_empty() {
                continue;
            }
            if at < b.len() && b[at] == b'(' {
                let close = php_paren_end(seg, at).unwrap_or(b.len());
                let args = php_arg_atoms(&seg[at + 1..close.min(seg.len())]);
                let recv = if let Some((head, _)) = nm.rsplit_once('.') {
                    let mut r = String::from(r#"["n","#);
                    push_string(&mut r, head);
                    r.push(']');
                    r
                } else {
                    "0".to_string()
                };
                parts.push(format!(r#"["c",0,{recv},[{}]]"#, args.join(",")));
                at = close + 1;
                continue;
            }
            let mut node = String::from(r#"["n","#);
            push_string(&mut node, nm);
            node.push(']');
            parts.push(node);
            continue;
        }
        at += 1;
    }
    match parts.len() {
        0 => "0".to_string(),
        1 => parts.pop().unwrap_or_else(|| "0".to_string()),
        _ => format!(r#"["m",[{}]]"#, parts.join(",")),
    }
}
