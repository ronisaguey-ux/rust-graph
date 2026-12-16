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
