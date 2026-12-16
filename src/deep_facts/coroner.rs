//! Coroner's fact extensions (Coroner PRD section 3), read off the CST.
//!
//! Gated by `coroner-facts` and additive by construction: with the feature off
//! this module is not compiled and every record is exactly the one the lexer
//! and the CST wrote before. With it on, [`annotate`] walks the same tree once
//! after the fact walk and attaches one `CoronerSymbol` to every function
//! symbol whose `(line, end_line)` span is a node's span.
//!
//! What is counted here is structural and bounded: no name resolution, no type
//! inference, no cross-file work. Every metric is defined at its struct in
//! `facts.rs`, and every heuristic is written down where it is applied.

use std::collections::{HashMap, HashSet};

use super::line_starts;
use crate::deep::syntax::Language;
use crate::langs;
use crate::deep_integration::{Cst, Lang, Node, NONE};
use crate::facts::{
    Binding, CfgFacts, CommentMetrics, CoronerFile, CoronerSymbol, Facts, NormalizedCst, ResourceEvent, ScopeRefs,
    StructureMetrics, BINDING_LOCAL, BINDING_PARAM, KIND_FUNCTION, RESOURCE_CLOSE, RESOURCE_LOCK, RESOURCE_OPEN,
    RESOURCE_UNLOCK,
};

/// The CST plus the source, with the helpers every metric reads through.
struct Tree<'a> {
    src: &'a [u8],
    nodes: &'a [Node],
    root: u32,
    language: &'static Language,
    /// The lexer's language row for the file: comment syntax and quotes, which
    /// the CST does not carry (trivia never reaches the tree).
    tag: &'a str,
    line_starts: Vec<u32>,
}

/// Attach Coroner's facts to a finished record. Additive: it only ever fills
/// `coroner` fields, never rewrites a fact the walk wrote.
pub(crate) fn annotate(facts: &mut Facts, src: &[u8], tree: &Cst, lang: Lang) {
    let tag = facts.tag.clone();
    let tree = Tree::new(src, tree, lang, &tag);
    let comments = tree.comment_intervals();
    let mut coroner = CoronerFile {
        comments: tree.comment_metrics(1, tree.last_line(), &comments),
        symbols: vec![None; facts.symbols.len()],
    };
    // One node per function symbol, matched by the exact span the walk set on
    // it. A symbol an augmenter recovered from a line has no node, so it keeps
    // `None` and the JSON row carries no Coroner fields rather than a guess.
    let mut wanted: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, symbol) in facts.symbols.iter().enumerate() {
        if symbol.kind == KIND_FUNCTION {
            wanted.entry((symbol.line, symbol.end_line)).or_default().push(index);
        }
    }
    if !wanted.is_empty() {
        let mut stack = vec![tree.root];
        while let Some(id) = stack.pop() {
            if let Some(indices) = wanted.get_mut(&(tree.line(id), tree.end_line(id))) {
                if !indices.is_empty() {
                    let index = indices.remove(0);
                    let symbol = &facts.symbols[index];
                    let (first, last, params) = (symbol.line, symbol.end_line, symbol.params.len() as u32);
                    coroner.symbols[index] = Some(CoronerSymbol {
                        structure: tree.structure_metrics(id, params),
                        comments: tree.comment_metrics(first, last, &comments),
                        resources: tree.resource_events(id, &tag),
                        scopes: tree.scope_refs(id, &symbol.params),
                        cfg: tree.cfg_facts(id),
                        cst: tree.normalized_cst(id),
                    });
                }
            }
            let mut child = tree.node(id).first_child;
            while child != NONE {
                stack.push(child);
                child = tree.node(child).next_sibling;
            }
        }
    }
    facts.coroner = Some(Box::new(coroner));
}

impl<'a> Tree<'a> {
    fn new(src: &'a [u8], tree: &'a Cst, lang: Lang, tag: &'a str) -> Self {
        Tree { src, nodes: &tree.nodes, root: tree.root, language: lang.language(), tag, line_starts: line_starts(src) }
    }

    fn node(&self, id: u32) -> Node {
        self.nodes[id as usize]
    }

    fn kind(&self, id: u32) -> &'static str {
        self.language.name(self.node(id).kind)
    }

    fn text(&self, id: u32) -> &'a [u8] {
        let node = self.node(id);
        &self.src[node.start as usize..node.end as usize]
    }

    fn line_of(&self, offset: u32) -> u32 {
        match self.line_starts.binary_search(&offset) {
            Ok(index) => index as u32 + 1,
            Err(index) => index as u32,
        }
    }

    fn line(&self, id: u32) -> u32 {
        self.line_of(self.node(id).start)
    }

    fn end_line(&self, id: u32) -> u32 {
        self.line_of(self.node(id).end.saturating_sub(1))
    }

    fn children(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            out.push(child);
            child = self.node(child).next_sibling;
        }
        out
    }

    fn is_leaf(&self, id: u32) -> bool {
        self.node(id).first_child == NONE
    }

    /// Punctuation, whitespace, zero-width layout tokens and keywords: a leaf
    /// that says nothing about the code's shape. A keyword's kind is its own
    /// spelling (the runtime's convention), which is what tells it from a name.
    fn is_layout(&self, id: u32) -> bool {
        let node = self.node(id);
        if node.first_child != NONE {
            return false;
        }
        let text = self.text(id);
        text.iter().all(|byte| byte.is_ascii_whitespace() || byte.is_ascii_punctuation())
            || (!text.is_empty() && self.kind(id).as_bytes() == text)
    }

    fn is_comment(&self, id: u32) -> bool {
        self.kind(id).contains("comment")
    }

    /// A block whose direct content is only layout or comments: `catch {}`,
    /// `except: pass` is not empty (its statement is a node).
    fn is_empty_block(&self, id: u32) -> bool {
        self.children(id).into_iter().all(|child| {
            self.is_layout(child) || self.is_comment(child) || matches!(self.kind(child), "pass_statement" | "pass" | "empty_statement")
        })
    }

    fn last_line(&self) -> u32 {
        self.line_starts.len() as u32
    }

    fn line_range(&self, line: u32) -> (u32, u32) {
        let start = self.line_starts[(line - 1) as usize];
        let end = self.line_starts.get(line as usize).copied().unwrap_or(self.src.len() as u32);
        (start, end)
    }

    /// Byte ranges of every comment in the source, in source order. The CST
    /// carries no comments - the parser never sees trivia - so this reads the
    /// lexer's comment table over the bytes, skipping strings so a `//` inside
    /// one is not a comment.
    fn comment_intervals(&self) -> Vec<(u32, u32)> {
        let Some(language) = lexer_language(self.tag) else { return Vec::new() };
        let src = self.src;
        let mut out = Vec::new();
        let mut at = 0usize;
        while at < src.len() {
            if language.quotes.contains(&src[at]) {
                at = skip_string(src, at, language);
                continue;
            }
            if let Some((open, close)) = language.block_comments.iter().find(|(open, _)| src[at..].starts_with(open.as_bytes())) {
                let end = block_end(src, at + open.len(), open.as_bytes(), close.as_bytes(), language.nested_comments);
                out.push((at as u32, end as u32));
                at = end;
                continue;
            }
            if language.line_comments.iter().any(|open| src[at..].starts_with(open.as_bytes())) {
                let end = src[at..].iter().position(|&byte| byte == b'\n').map_or(src.len(), |distance| at + distance);
                out.push((at as u32, end as u32));
                at = end;
                continue;
            }
            at += 1;
        }
        out.sort_unstable();
        out
    }

    /// Comment lines, code lines and the identifier overlap between a range's
    /// comments and the code within three lines of them.
    fn comment_metrics(&self, first_line: u32, last_line: u32, comments: &[(u32, u32)]) -> CommentMetrics {
        let first = first_line.max(1).min(self.last_line());
        let last = last_line.min(self.last_line());
        let mut metrics = CommentMetrics::default();
        let mut comment_lines: Vec<u32> = Vec::new();
        for line in first..=last {
            let (start, end) = self.line_range(line);
            let mut has_code = false;
            let mut has_comment = false;
            for position in start..end {
                if self.src[position as usize].is_ascii_whitespace() {
                    continue;
                }
                if comment_at(comments, position).is_some() {
                    has_comment = true;
                } else {
                    has_code = true;
                }
            }
            if has_code {
                metrics.code_lines += 1;
            } else if has_comment {
                metrics.comment_lines += 1;
                comment_lines.push(line);
            }
        }
        let (range_start, range_end) = (self.line_range(first).0, self.line_range(last).1);
        let mut comment_words: HashSet<Vec<u8>> = HashSet::new();
        for &(start, end) in comments {
            if end <= range_start || start >= range_end {
                continue;
            }
            comment_words.extend(words(&self.src[start as usize..end as usize]).map(|word| word.to_vec()));
        }
        if !comment_words.is_empty() {
            let mut code_words: HashSet<Vec<u8>> = HashSet::new();
            for line in first..=last {
                if !comment_lines.iter().any(|comment| comment.abs_diff(line) <= 3) {
                    continue;
                }
                let (start, end) = self.line_range(line);
                let mut text = Vec::with_capacity((end - start) as usize);
                let mut position = start;
                while position < end {
                    match comment_at(comments, position) {
                        Some((_, comment_end)) => position = comment_end.max(position + 1),
                        None => {
                            text.push(self.src[position as usize]);
                            position += 1;
                        }
                    }
                }
                code_words.extend(words(&text).map(|word| word.to_vec()));
            }
            let shared = comment_words.iter().filter(|word| code_words.contains(*word)).count();
            metrics.identifier_overlap = shared as f32 / comment_words.len() as f32;
        }
        metrics
    }

    fn structure_metrics(&self, id: u32, param_count: u32) -> StructureMetrics {
        let loc = self.end_line(id).saturating_sub(self.line(id)) + 1;
        let mut branch_count = 0u32;
        let mut max_nesting_depth = 0u32;
        let mut empty_catch_spans = Vec::new();
        let mut stack = vec![(id, 0u32)];
        while let Some((node, depth)) = stack.pop() {
            if node != id {
                let kind = self.kind(node);
                if is_branch(kind) || self.is_branch_operator(node) {
                    branch_count += 1;
                }
                if is_block(kind) {
                    max_nesting_depth = max_nesting_depth.max(depth + 1);
                }
                if is_catch(kind) && self.is_empty_block(self.body(node).unwrap_or(node)) {
                    empty_catch_spans.push((self.line(node), self.end_line(node)));
                }
            }
            let child_depth = if node != id && is_block(self.kind(node)) { depth + 1 } else { depth };
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push((child, child_depth));
                child = self.node(child).next_sibling;
            }
        }
        // Source order, not walk order, for the spans a reader sees.
        empty_catch_spans.sort_unstable();
        StructureMetrics {
            loc,
            branch_count,
            max_nesting_depth,
            param_count,
            is_forwarding_wrapper: self.is_forwarding_wrapper(id),
            empty_catch_spans,
            mutable_default_params: self.mutable_default_params(id),
        }
    }

    /// Where names bind, how often they are read and written, which bindings
    /// shadow which, and the calls whose value is dropped. A reference is an
    /// identifier leaf that is not a field name and not a callee; a write is a
    /// binding target. Nothing here resolves a name across scopes: the counts
    /// are per spelling inside one function.
    fn scope_refs(&self, id: u32, params: &[String]) -> ScopeRefs {
        let mut refs = ScopeRefs::default();
        let def_line = self.line(id);
        for param in params {
            refs.bindings.push(Binding { name: param.clone(), kind: BINDING_PARAM, line: def_line });
        }
        let mut writes: HashSet<u32> = HashSet::new();
        let mut stack = vec![(id, NONE)];
        while let Some((node, parent)) = stack.pop() {
            let kind = self.kind(node);
            // The target is the first child of an assignment, a declarator or
            // `let`/`:=`; a declaration container's declarators are visited on
            // their own, so nothing is read twice. A member target
            // (`a.b = 1`) binds nothing, `a` is only read.
            let target = if is_assignment(kind) || kind.ends_with("declarator") || matches!(kind, "let_declaration" | "short_var_declaration") {
                self.children(node).into_iter().find(|&child| !self.is_layout(child))
            } else {
                None
            };
            if let Some(target) = target {
                if !is_member(self.kind(target)) {
                    let declares = kind.ends_with("declarator")
                        || matches!(kind, "let_declaration" | "short_var_declaration")
                        || is_pattern(self.kind(target));
                    for name in self.pattern_names(target) {
                        writes.insert(name);
                        if declares {
                            let text = String::from_utf8_lossy(self.text(name)).into_owned();
                            refs.bindings.push(Binding { name: text, kind: BINDING_LOCAL, line: self.line(name) });
                        }
                    }
                }
            }
            if is_for(kind) {
                if let Some(first) = self.children(node).into_iter().find(|&child| !self.is_layout(child)) {
                    if self.is_leaf(first) || is_pattern(self.kind(first)) {
                        for name in self.pattern_names(first) {
                            let text = String::from_utf8_lossy(self.text(name)).into_owned();
                            refs.bindings.push(Binding { name: text, kind: BINDING_LOCAL, line: self.line(name) });
                            writes.insert(name);
                        }
                    }
                }
            }
            if is_call(kind) && (is_statement_parent(self.kind(parent)) || is_block(self.kind(parent))) {
                let span = self.node(node);
                refs.discarded_calls.push((self.line(node), span.start, span.end));
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push((child, node));
                child = self.node(child).next_sibling;
            }
        }
        let mut reads: HashMap<String, u32> = HashMap::new();
        let mut writes_count: HashMap<String, u32> = HashMap::new();
        let mut stack = vec![(id, NONE)];
        while let Some((node, parent)) = stack.pop() {
            if self.is_leaf(node) && is_identifier_kind(self.kind(node)) && !self.is_layout(node) {
                let text = String::from_utf8_lossy(self.text(node)).into_owned();
                if writes.contains(&node) {
                    *writes_count.entry(text).or_default() += 1;
                } else if !self.is_field_name(node, parent) && !self.is_callee(node, parent) {
                    *reads.entry(text).or_default() += 1;
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push((child, node));
                child = self.node(child).next_sibling;
            }
        }
        refs.reads = reads.into_iter().collect();
        refs.reads.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        refs.writes = writes_count.into_iter().collect();
        refs.writes.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let bindings = refs.bindings.clone();
        self.shadowing(id, &bindings, &mut refs.shadowed);
        refs.discarded_calls.sort_unstable_by_key(|(_, start, _)| *start);
        refs
    }

    /// A binding shadows an outer one when an enclosing block already bound the
    /// same spelling. A re-binding in the same block is a redeclaration, not a
    /// shadow, so only the blocks outside the innermost one are consulted.
    fn shadowing(&self, id: u32, bindings: &[Binding], out: &mut Vec<(String, u32, u32)>) {
        let mut blocks = vec![(self.line(id), self.end_line(id))];
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            if node != id && is_block(self.kind(node)) {
                blocks.push((self.line(node), self.end_line(node)));
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        let mut scopes: HashMap<(String, (u32, u32)), u32> = HashMap::new();
        for binding in bindings {
            let mut enclosing: Vec<(u32, u32)> = blocks
                .iter()
                .filter(|(start, end)| *start <= binding.line && binding.line <= *end)
                .copied()
                .collect();
            enclosing.sort_unstable_by_key(|(start, end)| end - start);
            let Some(innermost) = enclosing.first().copied() else { continue };
            for block in enclosing.iter().skip(1) {
                if let Some(&line) = scopes.get(&(binding.name.clone(), *block)) {
                    out.push((binding.name.clone(), binding.line, line));
                    break;
                }
            }
            scopes.entry((binding.name.clone(), innermost)).or_insert(binding.line);
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Identifiers a pattern binds: leaves of a name kind, minus field names
    /// (`a.b`) and mapping keys (`{key: value}`).
    fn pattern_names(&self, pattern: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack = vec![(pattern, NONE)];
        while let Some((node, parent)) = stack.pop() {
            if self.is_leaf(node) && is_identifier_kind(self.kind(node)) {
                if !self.is_field_name(node, parent) && !self.is_key_name(node, parent) {
                    out.push(node);
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push((child, node));
                child = self.node(child).next_sibling;
            }
        }
        out
    }

    /// The identifier is a member name: the sibling before it is `.`, `->` or `::`.
    fn is_field_name(&self, node: u32, parent: u32) -> bool {
        if parent == NONE {
            return false;
        }
        matches!(self.previous_sibling(parent, node).map(|previous| self.text(previous)), Some(b"." | b"->" | b"::"))
    }

    /// The identifier is a mapping key: the sibling after it is `:`.
    fn is_key_name(&self, node: u32, parent: u32) -> bool {
        if parent == NONE {
            return false;
        }
        self.next_sibling(parent, node).map(|next| self.text(next)) == Some(b":")
    }

    /// The identifier is a call's callee: the call's first meaningful child.
    fn is_callee(&self, node: u32, parent: u32) -> bool {
        parent != NONE && is_call(self.kind(parent)) && self.children(parent).into_iter().find(|&child| !self.is_layout(child)) == Some(node)
    }

    fn previous_sibling(&self, parent: u32, node: u32) -> Option<u32> {
        let mut previous = None;
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if child == node {
                return previous;
            }
            if !self.is_layout(child) {
                previous = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    fn next_sibling(&self, parent: u32, node: u32) -> Option<u32> {
        let mut found = false;
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if found && !self.is_layout(child) {
                return Some(child);
            }
            if child == node {
                found = true;
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// Terminators in source order, statements they strand, and constant-false
    /// conditions with the body they make unreachable.
    fn cfg_facts(&self, id: u32) -> CfgFacts {
        let mut cfg = CfgFacts::default();
        let mut terminators: Vec<(u32, String)> = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let kind = self.kind(node);
            if let Some(name) = terminator_name(kind) {
                terminators.push((self.node(node).start, name.to_string()));
            }
            if is_call(kind) {
                if let Some(name) = self.callee_name(node) {
                    if is_exit_name(&name) {
                        terminators.push((self.node(node).start, "exit".to_string()));
                    }
                }
            }
            if is_condition_node(kind) {
                if let Some(condition) = self.condition(node) {
                    let text: Vec<u8> = self.text(condition).iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
                    if is_false_literal(&text) {
                        let span = self.node(condition);
                        cfg.literal_folds.push((self.line(condition), String::from_utf8_lossy(&text).into_owned(), span.start, span.end));
                        if let Some(body) = self.body(node) {
                            let body = self.node(body);
                            cfg.unreachable_spans.push((self.line_of(body.start), self.line_of(body.end.saturating_sub(1)), body.start, body.end));
                        }
                    }
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        cfg.terminators = {
            terminators.sort_by_key(|(start, _)| *start);
            terminators.into_iter().map(|(_, name)| name).collect()
        };
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            if is_block(self.kind(node)) {
                let mut terminated = false;
                for statement in self.children(node) {
                    if self.is_layout(statement) || self.is_comment(statement) {
                        continue;
                    }
                    if terminated {
                        let span = self.node(statement);
                        cfg.unreachable_spans.push((self.line(statement), self.end_line(statement), span.start, span.end));
                    } else if self.terminates(statement) {
                        terminated = true;
                    }
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        cfg.unreachable_spans.sort_unstable();
        cfg.unreachable_spans.dedup();
        cfg.literal_folds.sort_unstable();
        cfg
    }

    /// A statement ends its block: a terminator, or a call that never returns.
    fn terminates(&self, id: u32) -> bool {
        if terminator_name(self.kind(id)).is_some() {
            return true;
        }
        is_call(self.kind(id)) && self.callee_name(id).is_some_and(|name| is_exit_name(&name))
    }

    /// The condition of a branch: the named condition when the grammar has
    /// one, else the first expression before the body.
    fn condition(&self, node: u32) -> Option<u32> {
        let children: Vec<u32> = self.children(node).into_iter().filter(|&child| !self.is_layout(child)).collect();
        if let Some(condition) = children.iter().copied().find(|&child| self.kind(child).contains("condition")) {
            return Some(condition);
        }
        children.into_iter().find(|&child| !is_block(self.kind(child)) && !self.is_comment(child))
    }

    /// The canonical shape of a function: comments and layout gone, names as
    /// first-occurrence placeholders, literals by type, structure by kind.
    fn normalized_cst(&self, id: u32) -> NormalizedCst {
        let mut names: HashMap<&[u8], u32> = HashMap::new();
        let mut stream: Vec<u8> = Vec::new();
        let mut node_count = 0u32;
        let mut stack = vec![(id, false)];
        while let Some((node, leaving)) = stack.pop() {
            if leaving {
                stream.push(b')');
                continue;
            }
            if self.is_comment(node) {
                continue;
            }
            let kind = self.kind(node);
            if self.is_leaf(node) {
                let text = self.text(node);
                if text.iter().all(|byte| byte.is_ascii_whitespace()) || is_structural(text) {
                    continue;
                }
                node_count += 1;
                stream.extend_from_slice(kind.as_bytes());
                stream.push(b':');
                if is_identifier_kind(kind) {
                    let index = match names.get(text) {
                        Some(&index) => index,
                        None => {
                            let index = names.len() as u32;
                            names.insert(text, index);
                            index
                        }
                    };
                    stream.extend_from_slice(format!("$v{index}").as_bytes());
                } else {
                    stream.extend_from_slice(self.normalized_literal(node).as_bytes());
                }
                stream.push(b';');
            } else {
                node_count += 1;
                stream.extend_from_slice(kind.as_bytes());
                stream.push(b'(');
                stack.push((node, true));
                let mut children = Vec::new();
                let mut child = self.node(node).first_child;
                while child != NONE {
                    children.push(child);
                    child = self.node(child).next_sibling;
                }
                for child in children.into_iter().rev() {
                    stack.push((child, false));
                }
            }
        }
        NormalizedCst { hash: fnv1a(&stream), node_count }
    }

    /// A literal by its type, so two functions differing only in the value
    /// hash alike; anything else keeps its text.
    fn normalized_literal(&self, node: u32) -> String {
        let kind = self.kind(node);
        let text = self.text(node);
        if kind.contains("string") {
            "$STR".to_string()
        } else if kind.contains("number") || kind.contains("integer") || kind.contains("float") || kind.contains("numeric") {
            "$NUM".to_string()
        } else if matches!(text, b"true" | b"false" | b"True" | b"False" | b"TRUE" | b"FALSE") {
            "$BOOL".to_string()
        } else if matches!(text, b"null" | b"nil" | b"None" | b"NULL" | b"undefined") {
            "$NULL".to_string()
        } else if kind.contains("char") {
            "$CHAR".to_string()
        } else {
            String::from_utf8_lossy(text).into_owned()
        }
    }

    /// Ordered resource events: calls the language's table names, plus the
    /// scoped guards (`with`, `using`, `synchronized`) as an open at the
    /// guard's line and a close at its last.
    fn resource_events(&self, id: u32, tag: &str) -> Vec<ResourceEvent> {
        let mut events: Vec<(u32, ResourceEvent)> = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let kind = self.kind(node);
            let start = self.node(node).start;
            if let Some(name) = guard_name(kind) {
                let event = if kind == "lock_statement" { RESOURCE_LOCK } else { RESOURCE_OPEN };
                events.push((start, ResourceEvent { line: self.line(node), event, name: name.to_string(), scoped: true }));
                let event = if kind == "lock_statement" { RESOURCE_UNLOCK } else { RESOURCE_CLOSE };
                events.push((self.node(node).end, ResourceEvent { line: self.end_line(node), event, name: name.to_string(), scoped: true }));
            }
            if is_call(kind) {
                if let Some(name) = self.callee_name(node) {
                    if let Some(event) = resource_kind(tag, &name) {
                        events.push((start, ResourceEvent { line: self.line(node), event, name, scoped: false }));
                    }
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        events.sort_by_key(|(start, _)| *start);
        events.into_iter().map(|(_, event)| event).collect()
    }

    /// The last name in a call's callee: `a.b.close` is `close`.
    fn callee_name(&self, call: u32) -> Option<String> {
        let callee = self.children(call).into_iter().find(|&child| !self.is_layout(child))?;
        let mut best: Option<(u32, String)> = None;
        let mut stack = vec![callee];
        while let Some(node) = stack.pop() {
            if self.is_leaf(node) && is_identifier_kind(self.kind(node)) {
                let start = self.node(node).start;
                if best.as_ref().map_or(true, |(offset, _)| start > *offset) {
                    best = Some((start, String::from_utf8_lossy(self.text(node)).into_owned()));
                }
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        best.map(|(_, name)| name)
    }

    /// `&&`, `||`, `and`, `or`, `??` as leaves: each is one more path.
    fn is_branch_operator(&self, id: u32) -> bool {
        if !self.is_leaf(id) {
            return false;
        }
        let kind = self.kind(id);
        if kind.contains("string") || kind.contains("comment") {
            return false;
        }
        matches!(self.text(id), b"&&" | b"||" | b"and" | b"or" | b"??")
    }

    /// The body of a definition: the first block-ish child, or the expression
    /// body of an arrow function.
    fn body(&self, id: u32) -> Option<u32> {
        self.children(id).into_iter().find(|&child| is_block(self.kind(child)))
    }

    /// `def f(a, b): return g(a, b)`: one call in the body whose arguments are
    /// exactly the parameters, in order, each passed untouched.
    fn is_forwarding_wrapper(&self, id: u32) -> bool {
        let Some(body) = self.body(id) else { return false };
        let params: Vec<&[u8]> = self
            .children(id)
            .into_iter()
            .find(|&child| is_parameter_list(self.kind(child)))
            .map(|list| {
                self.children(list)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child))
                    .filter_map(|child| self.first_identifier(child))
                    .collect()
            })
            .unwrap_or_default();
        if params.is_empty() {
            return false;
        }
        let statements: Vec<u32> = self.children(body).into_iter().filter(|&child| !self.is_layout(child) && !self.is_comment(child)).collect();
        let [statement] = statements.as_slice() else { return false };
        let mut value = *statement;
