//! P1 diagnostics: parse-level error flags from the graph's source rows.
//!
//! The graph schema carries per-file counts (`recoveries`, `deep_errors`) but
//! not positions, so diagnostics are emitted at file level as the PRD allows
//! for P1. P1.5 will add error positions to the fact records.

use std::path::Path;

use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};
use serde_json::{json, Value};

use crate::index::Index;
use crate::util;

pub fn file_diagnostics(index: &Index, rel: &str) -> Vec<Diagnostic> {
    let Some(info) = index.files_by_path.get(rel) else {
        return Vec::new();
    };
    let count = info.error_count();
    if count == 0 {
        return Vec::new();
    }
    vec![Diagnostic {
        range: Range {
            start: Position { line: 0, character: 0 },
            end: Position { line: 0, character: 0 },
        },
        severity: Some(DiagnosticSeverity::ERROR),
        code: None,
        code_description: None,
        source: Some("rust-graph".to_string()),
        message: format!("{count} parse error(s) in this file (file-level count; positions unavailable)"),
        related_information: None,
        tags: None,
        data: None,
    }]
}

/// All publishDiagnostics notifications to send for the index: one clearing
/// message for every previously flagged file, plus fresh ones for files with
/// errors. Returns (uri, diagnostics) pairs for files that need publishing.
pub fn publish_payloads(index: &Index, root: &Path, only: Option<&str>) -> Vec<(lsp_types::Uri, Vec<Diagnostic>)> {
    let mut out = Vec::new();
    let paths: Vec<&String> = match only {
        Some(rel) => index.files_by_path.keys().filter(|p| p.as_str() == rel).collect(),
        None => index.files_by_path.keys().collect(),
    };
    for rel in paths {
        let Some(uri) = util::rel_to_uri(root, rel) else {
            continue;
        };
        let diags = file_diagnostics(index, rel);
        if diags.is_empty() && only.is_none() {
            continue;
        }
        out.push((uri, diags));
    }
    out
}

pub fn publish_notification(uri: &lsp_types::Uri, diags: &[Diagnostic], version: Option<i32>) -> Value {
    json!({
        "uri": uri.as_str(),
        "version": version,
        "diagnostics": diags,
    })
}
