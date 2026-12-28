use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use lsp_types::{Position, Range, TextEdit, Uri, WorkspaceEdit};

use crate::index::{Index, Symbol};
use crate::position::LineIndex;
use crate::util::rel_to_uri;

/// Resolve the symbol id under the cursor: declaration, import, or unique call target.
pub fn resolve_symbol_id(index: &Index, file: &str, position: Position) -> Option<String> {
    if let Some(sym) = index.symbol_at(file, position) {
        return Some(sym.id.clone());
    }

    let line1 = position.line + 1;

    // Import line: target file + matching imported symbol name.
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != line1 {
                continue;
            }
            let Some(target) = imp.target.as_deref() else {
                continue;
            };
            let Some(ids) = index.symbols_by_file.get(target) else {
                continue;
            };
            let mut wanted = Vec::new();
            if !imp.name.is_empty() {
                wanted.push(imp.name.as_str());
            }
            if !imp.alias.is_empty() {
                wanted.push(imp.alias.as_str());
            }
            for id in ids {
                if let Some(sym) = index.symbols_by_id.get(id) {
                    if wanted.iter().any(|w| *w == sym.name) {
                        return Some(sym.id.clone());
                    }
                }
            }
        }
    }

    // Call site: enclosing symbol's call edges on this line, unique callee only.
    if let Some(enc) = index.enclosing_symbol(file, line1) {
        if let Some(edges) = index.edges_by_caller.get(&enc.id) {
            let mut callees = BTreeSet::new();
            for edge in edges {
                if edge.kind == "call" && edge.line == line1 {
                    callees.insert(edge.callee.clone());
                }
            }
            if callees.len() == 1 {
                return callees.into_iter().next();
            }
        }
    }

    None
}

pub fn prepare_rename(
    index: &Index,
    root: &Path,
    file: &str,
    position: Position,
) -> Result<Range, String> {
    let Some(symbol_id) = resolve_symbol_id(index, file, position) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };
    let Some(symbol) = index.symbols_by_id.get(&symbol_id) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };

    check_soundness(index, root, symbol)?;

    let text = fs::read_to_string(root.join(&symbol.file))
        .map_err(|_| format!("Cannot rename: cannot read {}", symbol.file))?;
    let lines = LineIndex::new(&text);
    let spans = token_offsets_on_line(&lines, &text, symbol.line, &symbol.name);
    let Some((start, end)) = spans.first().copied() else {
        return Err("Cannot rename: declaration span not found".to_string());
    };
    let range = range_from_offsets(&lines, &text, start, end)
        .ok_or_else(|| "Cannot rename: declaration span not found".to_string())?;
    Ok(range)
}

pub fn rename(
    index: &Index,
    root: &Path,
    file: &str,
    position: Position,
    new_name: &str,
) -> Result<WorkspaceEdit, String> {
    if !is_valid_identifier(new_name) {
        return Err(format!("Cannot rename: invalid identifier '{new_name}'"));
    }

    let Some(symbol_id) = resolve_symbol_id(index, file, position) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };
    let Some(symbol) = index.symbols_by_id.get(&symbol_id) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };

    check_soundness(index, root, symbol)?;

    let mut map: HashMap<Uri, Vec<TextEdit>> = HashMap::new();

    // Declaration edit.
    {
        let text = fs::read_to_string(root.join(&symbol.file))
            .map_err(|_| format!("Cannot rename: cannot read {}", symbol.file))?;
        let lines = LineIndex::new(&text);
        let spans = token_offsets_on_line(&lines, &text, symbol.line, &symbol.name);
        if spans.is_empty() {
            return Err("Cannot rename: declaration span not found".to_string());
        }
        let uri = rel_to_uri(root, &symbol.file)
            .ok_or_else(|| format!("Cannot rename: cannot build URI for {}", symbol.file))?;
        add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
    }

    // Call-site edits for extracted call edges.
    if let Some(edges) = index.edges_by_callee.get(&symbol.id) {
        for edge in edges {
            if edge.kind != "call" || edge.tag != "EXTRACTED" {
                continue;
            }
            let caller_file = index
                .symbols_by_id
                .get(&edge.caller)
                .map(|s| s.file.clone())
                .unwrap_or_else(|| caller_file_fallback(&edge.caller));

            let text = fs::read_to_string(root.join(&caller_file)).map_err(|_| {
                format!(
                    "Cannot rename: reference span not found at {}:{}",
                    caller_file, edge.line
                )
            })?;
            let lines = LineIndex::new(&text);
            let spans = token_offsets_on_line(&lines, &text, edge.line, &symbol.name);
            if spans.is_empty() {
                return Err(format!(
                    "Cannot rename: reference span not found at {}:{}",
                    caller_file, edge.line
                ));
            }
            let uri = rel_to_uri(root, &caller_file)
                .ok_or_else(|| format!("Cannot rename: cannot build URI for {caller_file}"))?;
            add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
        }
    }

    // Import edits for extracted imports of this symbol.
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(symbol.file.as_str()) {
                continue;
            }
            if imp.name != symbol.name && imp.alias != symbol.name {
                continue;
            }
            if imp.tag != "EXTRACTED" {
                continue;
            }
            if imp.file == symbol.file {
                continue;
            }
            let imported_name = if !imp.alias.is_empty() {
                imp.alias.as_str()
            } else {
                imp.name.as_str()
            };
            let text = fs::read_to_string(root.join(&imp.file)).map_err(|_| {
                format!(
                    "Cannot rename: import span not found at {}:{}",
                    imp.file, imp.line
                )
            })?;
            let lines = LineIndex::new(&text);
            let spans = token_offsets_on_line(&lines, &text, imp.line, imported_name);
            if spans.is_empty() {
                return Err(format!(
                    "Cannot rename: import span not found at {}:{}",
                    imp.file, imp.line
                ));
            }
            let uri = rel_to_uri(root, &imp.file)
                .ok_or_else(|| format!("Cannot rename: cannot build URI for {}", imp.file))?;
            add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
        }
    }

    // Sort and dedup edits per file.
    for edits in map.values_mut() {
        edits.sort_by(|a, b| {
            (
                a.range.start.line,
                a.range.start.character,
                a.range.end.line,
                a.range.end.character,
            )
                .cmp(&(
                    b.range.start.line,
                    b.range.start.character,
                    b.range.end.line,
                    b.range.end.character,
                ))
        });
        edits.dedup_by(|a, b| a.range == b.range);
    }

    Ok(WorkspaceEdit {
        changes: Some(map),
        document_changes: None,
        change_annotations: None,
    })
}

fn check_soundness(index: &Index, root: &Path, symbol: &Symbol) -> Result<(), String> {
    // Rule 3: no inferred call edges to this symbol.
    let mut inferred_edges = 0usize;
    if let Some(edges) = index.edges_by_callee.get(&symbol.id) {
        for edge in edges {
            if edge.kind == "call" && edge.tag != "EXTRACTED" {
                inferred_edges += 1;
            }
        }
    }
    if inferred_edges > 0 {
        return Err(format!(
            "Cannot rename: {inferred_edges} inferred references; rename refused for safety"
        ));
    }

    // Rule 4: no unresolved candidates sharing the name.
    if let Some(cands) = index.unresolved_by_name.get(&symbol.name) {
        if !cands.is_empty() {
            return Err(format!(
                "Cannot rename: {} unresolved candidates share this name; rename refused for safety",
                cands.len()
            ));
        }
    }

    // Rule 5: all relevant imports must be extracted.
    let mut inferred_imports = 0usize;
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(symbol.file.as_str()) {
                continue;
            }
            if imp.name != symbol.name && imp.alias != symbol.name {
                continue;
            }
            if imp.tag != "EXTRACTED" {
                inferred_imports += 1;
            }
        }
    }
    if inferred_imports > 0 {
        return Err(format!(
            "Cannot rename: {inferred_imports} inferred imports; rename refused for safety"
        ));
    }

    // Rule 7: refuse if a relevant source file mentions the name as a string literal.
    let mut relevant: BTreeSet<String> = BTreeSet::new();
    relevant.insert(symbol.file.clone());
    if let Some(edges) = index.edges_by_callee.get(&symbol.id) {
        for edge in edges {
            if let Some(caller_sym) = index.symbols_by_id.get(&edge.caller) {
                relevant.insert(caller_sym.file.clone());
            }
        }
    }
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(symbol.file.as_str()) {
                continue;
            }
            if imp.name != symbol.name && imp.alias != symbol.name {
                continue;
            }
            relevant.insert(imp.file.clone());
        }
    }
    let quoted = format!("\"{}\"", symbol.name);
    for path in index.files_by_path.keys() {
        if !relevant.contains(path) {
            continue;
        }
        let text = fs::read_to_string(root.join(path)).unwrap_or_default();
        if text.contains(&quoted) {
            return Err(format!(
                "Cannot rename: string literal mentions {}; rename refused for safety",
                symbol.name
            ));
        }
    }

    Ok(())
}

fn caller_file_fallback(caller: &str) -> String {
    match caller.rsplit_once(':') {
        Some((before, _)) => before.to_string(),
        None => caller.to_string(),
    }
}

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
