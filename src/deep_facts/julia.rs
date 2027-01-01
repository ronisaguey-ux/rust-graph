//! Julia off the CST: the tree `src/parser/julia.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/julia_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::julia_record::Writer;
use crate::parser::julia_tree::{named, unquoted, Expr, Node, Path, Try};

impl Walker<'_> {
    pub(crate) fn run_julia(&mut self) {
        if !self.nodes.is_empty() {
            let mut child = self.node(self.stack[0].node).first_child;
            while child != NONE {
                if !self.julia_separates(child) {
                    let statement = self.julia_expression(child, 0);
                    Writer(self).statement(&statement);
                }
                child = self.node(child).next_sibling;
            }
        }
        let line = self.line_starts.len() as u32;
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn julia_separates(&self, id: u32) -> bool {
        matches!(self.kind(id), "newline" | ";" | "," | "bare_comma" | "space" | "argument_space")
    }

    #[inline]
    fn julia_is_chain(kind: &str) -> bool {
        matches!(
            kind,
            "assignment" | "tuple" | "splat_expression" | "binary" | "ternary" | "pipe_expression" | "where_expression"
                | "arrow_function" | "type_assertion" | "member" | "call" | "index" | "parameterized_type" | "do_call"
                | "transpose"
        )
    }

    /// Fast path for single-line nodes: one array check instead of a second
    /// binary search over `line_starts`.
    #[inline]
    fn julia_end_line(&self, id: u32, line: u32) -> u32 {
        let node = self.node(id);
        if node.end > node.start && self.line_starts.get(line as usize).is_none_or(|&next_start| node.end <= next_start) {
            line
        } else {
            self.end_line(id)
        }
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn julia_expression(&self, id: u32, depth: u32) -> Expr {
        if !Self::julia_is_chain(self.kind(id)) {
            return self.julia_operand(id, depth);
        }
        let mut stack = [0u32; 8];
        let mut len = 0usize;
        let mut overflow: Vec<u32> = Vec::new();
        let mut at = id;
        loop {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            if len < stack.len() {
                stack[len] = at;
                len += 1;
            } else {
                overflow.push(at);
            }
            at = first;
            if !Self::julia_is_chain(self.kind(at)) {
                break;
            }
        }
        let mut left = self.julia_operand(at, depth);
        for &at in overflow.iter().rev() {
            left = self.julia_step(left, at, depth);
        }
        for &at in stack[..len].iter().rev() {
            left = self.julia_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn julia_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let second = if first != NONE { self.node(first).next_sibling } else { NONE };
        if second == NONE {
            return left;
        }
        let mut last = second;
        while self.node(last).next_sibling != NONE {
            last = self.node(last).next_sibling;
        }
        let rest_gt_1 = last != second;
        let line = left.line;
        let end = self.julia_end_line(id, line);
        let node = match self.kind(id) {
            "assignment" | "binary" | "pipe_expression" if rest_gt_1 => {
                return Expr::infix(self.text(second), left, self.julia_nested(last, depth));
            }
            "tuple" if rest_gt_1 => return Expr::comma(left, self.julia_nested(last, depth)),
            "tuple" => Node::Tuple(vec![left]),
            "ternary" => {
                let mut sides = vec![left];
                let a0 = self.node(last).first_child;
                let a1 = if a0 != NONE { self.node(a0).next_sibling } else { NONE };
                if a1 != NONE {
                    sides.push(self.julia_nested(a1, depth));
                    let a2 = self.node(a1).next_sibling;
                    let a3 = if a2 != NONE { self.node(a2).next_sibling } else { NONE };
                    if a3 != NONE {
                        sides.push(self.julia_value_from(a3, depth));
                    }
                }
                Node::Merge(sides)
            }
            "where_expression" => Node::Where(Box::new(left)),
            "arrow_function" => {
                let body_start = self.node(second).next_sibling;
                Node::Lambda(Box::new(left), Box::new(self.julia_value_from(body_start, depth)))
            }
            "type_assertion" => Node::Typed(Some(Box::new(left)), Box::new(self.julia_nested(last, depth))),
            "member" if self.kind(last) == "call_arguments" => return Expr::call(left, self.julia_items(last, depth), end),
            "member" => return Expr::member(left, self.julia_field(last, depth)),
            "call" => return Expr::call(left, self.julia_items(last, depth), end),
            "index" => Node::Index(Box::new(left), self.julia_items(last, depth)),
            "parameterized_type" => Node::Curly(Box::new(left), self.julia_items(last, depth)),
            "do_call" => {
                let c0 = self.node(last).first_child;
                let c1 = if c0 != NONE { self.node(c0).next_sibling } else { NONE };
                // What the block is handed stands on the line of the `do`.
                let body_start = if c1 != NONE && self.julia_starts(c1) { self.node(c1).next_sibling } else { c1 };
                Node::Do(Box::new(left), Box::new(self.julia_block_until(body_start, NONE, line, depth)))
            }
            _ => return left,
        };
        Expr::new(node, line, end)
    }

    /// True for an expression that follows a header word on its own line, and
    /// not for a statement of the block under it.
    fn julia_starts(&self, id: u32) -> bool {
        !self.julia_separates(id) && !matches!(self.kind(id), "expression_statement" | "end") && !self.julia_defines(id)
    }

    fn julia_defines(&self, id: u32) -> bool {
        matches!(
            self.kind(id),
            "module_definition" | "function_definition" | "macro_definition" | "struct_definition" | "abstract_type"
                | "primitive_type" | "type_group" | "using_statement" | "import_statement" | "export_statement"
                | "const_declaration"
        )
    }

    #[inline]
    fn julia_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            let line = self.line(id);
            return Expr::new(Node::Constant, line, self.julia_end_line(id, line));
        }
        self.julia_expression(id, depth + 1)
    }

    /// `x` or `x = y`, flat among the children starting at `start`.
    fn julia_value_from(&self, start: u32, depth: u32) -> Expr {
        let left = self.julia_nested(start, depth);
        let op = self.node(start).next_sibling;
        if op != NONE && self.kind(op) == "assignment_operator" {
            let right = self.node(op).next_sibling;
            if right != NONE {
                return Expr::infix(self.text(op), left, self.julia_nested(right, depth));
            }
        }
        left
    }

    /// The statements from `start` up to (excluding) `stop`.
    fn julia_block_until(&self, mut cur: u32, stop: u32, line: u32, depth: u32) -> Expr {
        let mut items = Vec::new();
        let mut last = NONE;
        while cur != NONE && cur != stop {
            last = cur;
            if !self.julia_separates(cur) && self.kind(cur) != "end" {
                items.push(self.julia_nested(cur, depth));
            }
            cur = self.node(cur).next_sibling;
        }
        let end = if last != NONE { self.end_line(last) } else { line };
        Expr::new(Node::Block(items), line, end)
    }

    fn julia_operand(&self, id: u32, depth: u32) -> Expr {
        let kind = self.kind(id);
        let line = self.line(id);
        let end = self.julia_end_line(id, line);
        let first = self.node(id).first_child;
        let nth = |mut cur: u32, mut n: usize| -> Option<u32> {
            while cur != NONE && n > 0 {
                cur = self.node(cur).next_sibling;
                n -= 1;
            }
            (cur != NONE).then_some(cur)
        };
        // `word head body end`, where the head may take two words.
        let head = |at: usize| match nth(first, at) {
            Some(head) => Box::new(self.julia_nested(head, depth)),
            None => Box::new(Expr::new(Node::Constant, line, end)),
        };
        let body = |from: usize| {
            let start = nth(first, from).unwrap_or(NONE);
            Box::new(self.julia_block_until(start, NONE, line, depth))
        };
        let node = match kind {
            "identifier" => named(self.text(id)),
            "string" => unquoted(self.text(id)),
            "expression_statement" => return *head(0),
            "unary" | "product" => Node::Merge(vec![*head(1)]),
            "type_only" => Node::Typed(None, head(1)),
            "quoted" => return *head(1),
            "interpolation" => Node::Interpolated(head(1)),
            "group" => Node::Tuple(self.julia_items(id, depth)),
            "array" | "braces" => Node::Merge(self.julia_items(id, depth)),
            "interpolated_string" => Node::Merge(self.julia_string(first, depth)),
            "macro_call" => {
                let mut args = Vec::new();
                let mut cur = if first != NONE { self.node(first).next_sibling } else { NONE };
                while cur != NONE {
                    if !self.julia_separates(cur) {
                        args.push(self.julia_nested(cur, depth));
                    }
                    cur = self.node(cur).next_sibling;
                }
                Node::Macro(self.text_string(first), args)
            }
            "module_definition" => Node::Module(head(1), body(2)),
            "function_definition" => Node::Function(head(1), body(2)),
            "macro_definition" => Node::MacroDefinition(head(1), body(2)),
            "struct_definition" | "abstract_type" | "primitive_type" => {
                let at = 1 + usize::from(self.kind(first) != "struct");
                Node::Type(head(at), body(at + 1))
            }
            "begin_block" | "quote_block" | "type_group" => return *body(1),
            "let_expression" => {
                let mut items = Vec::new();
                let mut after_binding = if first != NONE { self.node(first).next_sibling } else { NONE };
                let mut cur = first;
                while cur != NONE {
                    let next = self.node(cur).next_sibling;
                    if self.kind(cur) == "binding" {
                        let b0 = self.node(cur).first_child;
                        if b0 != NONE {
                            items.push(self.julia_value_from(b0, depth));
                        }
                        after_binding = next;
                    }
                    cur = next;
                }
                items.push(self.julia_block_until(after_binding, NONE, line, depth));
                Node::Block(items)
            }
            "if_expression" => self.julia_branch(first, depth),
            "for_expression" => {
                let mut iters = Vec::new();
                let mut after_iter = if first != NONE { self.node(first).next_sibling } else { NONE };
                let mut cur = first;
                while cur != NONE {
                    let next = self.node(cur).next_sibling;
                    if self.kind(cur) == "iteration" {
                        if let Some(pair) = self.julia_iteration(cur, depth) {
                            iters.push(pair);
                        }
                        after_iter = next;
                    }
                    cur = next;
                }
                Node::For(iters, Box::new(self.julia_block_until(after_iter, NONE, line, depth)))
            }
            "while_expression" => Node::While(head(1), body(2)),
            "try_expression" => self.julia_attempt(first, line, depth),
            "return_expression" => {
                let has_val = first != NONE && self.node(first).next_sibling != NONE;
                Node::Return(has_val.then(|| head(1)))
            }
            "const_declaration" | "declaration" => Node::Declare(head(1)),
            "using_statement" | "import_statement" => Node::Import(self.julia_paths(first, depth)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// The items of a bracket. The clauses of a comprehension belong to the
    /// item before them.
    fn julia_items(&self, id: u32, depth: u32) -> Vec<Expr> {
        let first = self.node(id).first_child;
        let mut cur = if first != NONE { self.node(first).next_sibling } else { NONE };
        let mut items: Vec<Expr> = Vec::new();
        while cur != NONE {
            let kind = self.kind(cur);
            match kind {
                _ if self.julia_separates(cur) => {}
                ")" | "]" | "}" | "call_close" | "index_close" | "curly_close" | "field_close" => {}
                "for_clause" | "if_clause" => {
                    let mut sides: Vec<Expr> = items.pop().into_iter().collect();
                    let line = sides.first().map_or_else(|| self.line(cur), |side| side.line);
                    let c0 = self.node(cur).first_child;
                    if kind == "if_clause" {
                        let c1 = if c0 != NONE { self.node(c0).next_sibling } else { NONE };
                        if c1 != NONE {
                            sides.push(self.julia_nested(c1, depth));
                        }
                    } else {
                        let mut ic = c0;
                        while ic != NONE {
                            if self.kind(ic) == "iteration" {
                                if let Some((target, over)) = self.julia_iteration(ic, depth) {
                                    sides.push(target);
                                    sides.push(over);
                                }
                            }
                            ic = self.node(ic).next_sibling;
                        }
                    }
                    items.push(Expr::new(Node::Merge(sides), line, self.end_line(cur)));
                }
                _ => items.push(self.julia_nested(cur, depth)),
            }
            cur = self.node(cur).next_sibling;
        }
        items
    }

    fn julia_iteration(&self, id: u32, depth: u32) -> Option<(Expr, Expr)> {
        let p0 = self.node(id).first_child;
        if p0 == NONE {
            return None;
        }
        let p1 = self.node(p0).next_sibling;
        let p2 = if p1 != NONE { self.node(p1).next_sibling } else { NONE };
        let over = (p2 != NONE).then(|| self.julia_nested(p2, depth));
        Some(Expr::iteration(self.julia_nested(p0, depth), over))
    }

    fn julia_string(&self, mut cur: u32, depth: u32) -> Vec<Expr> {
        let mut found = Vec::new();
        while cur != NONE {
            match self.kind(cur) {
                "string_field" => found.append(&mut self.julia_items(cur, depth)),
                "string_name" => {
                    let line = self.line(cur);
                    found.push(Expr::new(named(&self.text(cur)[1..]), line, self.julia_end_line(cur, line)));
                }
                _ => {}
            }
            cur = self.node(cur).next_sibling;
        }
        found
    }

    fn julia_field(&self, id: u32, depth: u32) -> Expr {
        match self.kind(id) {
            "identifier" | "symbol" => {
                let line = self.line(id);
                Expr::new(named(self.text(id)), line, self.julia_end_line(id, line))
            }
            "string" => {
                let line = self.line(id);
                Expr::new(Node::Constant, line, self.julia_end_line(id, line))
            }
            _ => self.julia_nested(id, depth),
        }
    }

    fn julia_branch(&self, first: u32, depth: u32) -> Node {
        let mut first_arm = NONE;
        let mut arms: Vec<u32> = Vec::new();
        let mut cur = first;
        while cur != NONE {
            if matches!(self.kind(cur), "elseif_clause" | "else_clause") {
                if first_arm == NONE {
                    first_arm = cur;
                }
                arms.push(cur);
            }
            cur = self.node(cur).next_sibling;
        }
        let mut other = None;
        for arm in arms.into_iter().rev() {
            let line = self.line(arm);
            let inner0 = self.node(arm).first_child;
            other = Some(if self.kind(arm) == "else_clause" {
                let start = if inner0 != NONE { self.node(inner0).next_sibling } else { NONE };
                self.julia_block_until(start, NONE, line, depth)
            } else {
                Expr::new(self.julia_arm_until(inner0, NONE, line, other, depth), line, self.end_line(arm))
            });
        }
        self.julia_arm_until(first, first_arm, self.line(first), other, depth)
    }

    fn julia_arm_until(&self, first: u32, stop: u32, line: u32, other: Option<Expr>, depth: u32) -> Node {
        let test_id = if first != NONE && first != stop {
            let next = self.node(first).next_sibling;
            (next != NONE && next != stop).then_some(next)
        } else {
            None
        };
        let test = test_id.map_or_else(|| Expr::new(Node::Constant, line, line), |t| self.julia_nested(t, depth));
        let body_start = test_id.map_or(NONE, |t| self.node(t).next_sibling);
        let then = self.julia_block_until(body_start, stop, line, depth);
        Node::If(Box::new(test), Box::new(then), other.map(Box::new))
    }

    fn julia_attempt(&self, first: u32, line: u32, depth: u32) -> Node {
        let is_clause = |id: u32| matches!(self.kind(id), "catch_clause" | "else_clause" | "finally_clause");
        let mut first_clause = NONE;
        let mut cur = first;
        while cur != NONE {
            if is_clause(cur) {
                first_clause = cur;
                break;
            }
            cur = self.node(cur).next_sibling;
        }
        let body_start = if first != NONE { self.node(first).next_sibling } else { NONE };
        let mut found = Try {
            body: self.julia_block_until(body_start, first_clause, line, depth),
            catch: None,
            other: None,
            last: None,
        };
        let mut cur = first_clause;
        while cur != NONE {
            if is_clause(cur) {
                let at = self.line(cur);
                let c0 = self.node(cur).first_child;
                let c1 = if c0 != NONE { self.node(c0).next_sibling } else { NONE };
                match self.kind(cur) {
                    "catch_clause" => {
                        let name = (c1 != NONE && self.kind(c1) == "identifier").then(|| self.text_string(c1));
                        let from = if name.is_some() { self.node(c1).next_sibling } else { c1 };
                        found.catch = Some((name, self.julia_block_until(from, NONE, at, depth)));
                    }
                    "else_clause" => found.other = Some(self.julia_block_until(c1, NONE, at, depth)),
                    _ => found.last = Some(self.julia_block_until(c1, NONE, at, depth)),
                }
            }
            cur = self.node(cur).next_sibling;
        }
        Node::Try(Box::new(found))
    }

    fn julia_paths(&self, mut cur: u32, depth: u32) -> Vec<Path> {
        let mut paths = Vec::new();
        while cur != NONE {
            let next = self.node(cur).next_sibling;
            if self.kind(cur) == "import_path" {
                let mut inner = self.node(cur).first_child;
                let dots = if inner != NONE && self.kind(inner) == "import_dots" {
                    let d = self.text(inner);
                    inner = self.node(inner).next_sibling;
                    d
                } else {
                    &b""[..]
                };
                let mut names = Vec::new();
                let mut alias = None;
                while inner != NONE {
                    let kind = self.kind(inner);
                    if kind == "as" {
                        let a = self.node(inner).next_sibling;
                        if a != NONE {
                            alias = Some(self.text_string(a));
                        }
                        break;
                    }
                    if !matches!(kind, "." | "import_dots") {
                        names.push(self.julia_field(inner, depth));
                    }
                    inner = self.node(inner).next_sibling;
                }
                let mut path = Path::new(dots, &names, alias);
                path.from = next != NONE && self.kind(next) == ":";
                paths.push(path);
            }
            cur = next;
        }
        paths
    }
}
