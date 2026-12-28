use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::{CallHierarchyItem, CompletionItem, Position};
use rust_graph_lsp::diagnostics;
use rust_graph_lsp::index::Index;
use rust_graph_lsp::live;
use rust_graph_lsp::queries;
use rust_graph_lsp::util;
use rust_graph_lsp::watcher::{self, WatchResult, Watcher};
use serde_json::{json, Value};

struct Options {
    root: Option<PathBuf>,
    graph: Option<PathBuf>,
    rebuild_on_save: bool,
    live: bool,
}

#[derive(Clone, Copy)]
struct Settings {
    live: bool,
    completion: bool,
    rename: bool,
}

fn usage() -> &'static str {
    "rust-graph-lsp --root <path> [--graph <path/to/graph.json>] [--rebuild-on-save] [--live] [--stdio]"
}

fn parse_args() -> Result<Options, String> {
    let mut out = Options { root: None, graph: None, rebuild_on_save: false, live: false };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => {
                let v = args.next().ok_or_else(|| "--root needs a path".to_string())?;
                out.root = Some(PathBuf::from(v));
            }
            "--graph" => {
                let v = args.next().ok_or_else(|| "--graph needs a path".to_string())?;
                out.graph = Some(PathBuf::from(v));
            }
            "--rebuild-on-save" => out.rebuild_on_save = true,
            "--live" => out.live = true,
            "--stdio" => {}
            "--help" | "-h" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            "--version" | "-V" => {
                println!("rust-graph-lsp {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}\n{}", usage())),
        }
    }
    Ok(out)
}

fn log(msg: &str) {
    eprintln!("[rust-graph-lsp] {msg}");
}

fn find_graph_bin() -> PathBuf {
    if let Ok(path) = std::env::var("RUST_GRAPH_BIN") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("rust-graph");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    PathBuf::from("rust-graph")
}

fn build_index(root: &Path, bin: &Path) -> Result<Index, String> {
    let started = Instant::now();
    let output = Command::new(bin)
        .arg("build")
        .arg(root)
        .arg("--stdout")
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.chars().rev().take(400).collect::<String>().chars().rev().collect();
        return Err(format!("rust-graph build failed ({}): {}", output.status, tail.trim()));
    }
    let stdout = String::from_utf8(output.stdout).map_err(|e| format!("graph output is not utf-8: {e}"))?;
    let index = watcher::parse_build_output(&stdout, root)?;
    log(&format!(
        "built graph for {} in {} ms ({} symbols, {} edges, {} files)",
        root.display(),
        started.elapsed().as_millis(),
        index.symbols_by_id.len(),
        index.edges_by_caller.values().map(|v| v.len()).sum::<usize>(),
        index.files_by_path.len()
    ));
    Ok(index)
}

fn initial_root(params: &Value, cli_root: Option<PathBuf>) -> PathBuf {
    if let Some(root) = cli_root {
        return root;
    }
    if let Some(uri) = params.get("rootUri").and_then(Value::as_str) {
        if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
            if let Some(path) = util::uri_to_path(&u) {
                return path;
            }
        }
    }
    if let Some(uri) = params
        .get("workspaceFolders")
        .and_then(Value::as_array)
        .and_then(|folders| folders.first())
        .and_then(|folder| folder.get("uri"))
        .and_then(Value::as_str)
    {
        if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
            if let Some(path) = util::uri_to_path(&u) {
                return path;
            }
        }
    }
    if let Some(path) = params.get("rootPath").and_then(Value::as_str) {
        return PathBuf::from(path);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn settings_from(init_params: &Value, cli: &Options) -> Settings {
    let opts = init_params.get("initializationOptions");
    let flag = |key: &str| opts.and_then(|o| o.get(key)).and_then(Value::as_bool);
    Settings {
        live: cli.live || flag("live").unwrap_or(false),
        completion: flag("completion").unwrap_or(false),
        rename: flag("rename").unwrap_or(true),
    }
}

fn parse_uri_position(v: &Value) -> Result<(lsp_types::Uri, Position), String> {
    let uri = v
        .get("textDocument")
        .and_then(|td| td.get("uri"))
        .ok_or_else(|| "missing textDocument.uri".to_string())?;
    let uri: lsp_types::Uri = serde_json::from_value(uri.clone()).map_err(|e| format!("bad uri: {e}"))?;
    let position: Position = serde_json::from_value(
        v.get("position").cloned().ok_or_else(|| "missing position".to_string())?,
    )
    .map_err(|e| format!("bad position: {e}"))?;
    Ok((uri, position))
}

fn parse_uri(v: &Value) -> Result<lsp_types::Uri, String> {
    let uri = v
        .get("textDocument")
        .and_then(|td| td.get("uri"))
        .ok_or_else(|| "missing textDocument.uri".to_string())?;
    serde_json::from_value(uri.clone()).map_err(|e| format!("bad uri: {e}"))
}

fn rel_from_uri(uri: &lsp_types::Uri, root: &Path) -> Result<String, String> {
    util::rel_from_uri(uri, root).ok_or_else(|| "file uri outside workspace".to_string())
}

fn send(connection: &Connection, msg: Message) {
    let _ = connection.sender.send(msg);
}

fn log_to_client(connection: &Connection, message: String) {
    let notif = Notification::new("window/logMessage".to_string(), json!({"type": 3, "message": message}));
    send(connection, Message::Notification(notif));
}

fn publish_one(connection: &Connection, index: &Index, root: &Path, rel: &str, last_errors: &mut HashSet<String>) {
    let Some(uri) = util::rel_to_uri(root, rel) else { return };
    let diags = diagnostics::file_diagnostics(index, rel);
    let params = diagnostics::publish_notification(&uri, &diags, None);
    if diags.is_empty() {
        if last_errors.remove(rel) {
            send(connection, Message::Notification(Notification::new("textDocument/publishDiagnostics".to_string(), params)));
        }
    } else {
        last_errors.insert(rel.to_string());
        send(connection, Message::Notification(Notification::new("textDocument/publishDiagnostics".to_string(), params)));
    }
}

fn publish_all(connection: &Connection, index: &Index, root: &Path, last_errors: &mut HashSet<String>) {
    let mut needing: Vec<String> = index
        .files_by_path
        .iter()
        .filter(|(_, info)| info.error_count() > 0)
        .map(|(rel, _)| rel.clone())
        .collect();
    for rel in last_errors.iter() {
        if !needing.contains(rel) {
            needing.push(rel.clone());
        }
    }
    needing.sort();
    for rel in needing {
        publish_one(connection, index, root, &rel, last_errors);
    }
}

fn handle_request(index: &Index, root: &Path, settings: &Settings, req: &Request) -> Result<Value, String> {
    match req.method.as_str() {
        "textDocument/definition" => {
            let (uri, position) = parse_uri_position(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            let links = queries::definition::definition(index, root, &file, position);
            Ok(serde_json::to_value(links).map_err(|e| e.to_string())?)
        }
        "textDocument/references" => {
            let (uri, position) = parse_uri_position(&req.params)?;
            let include = req
                .params
                .get("context")
                .and_then(|c| c.get("includeDeclaration"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let file = rel_from_uri(&uri, root)?;
            let refs = queries::references::references(index, root, &file, position, include);
            Ok(serde_json::to_value(refs).map_err(|e| e.to_string())?)
        }
        "textDocument/documentSymbol" => {
            let uri = parse_uri(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            let symbols = queries::symbols::document_symbols(index, root, &file);
            Ok(serde_json::to_value(symbols).map_err(|e| e.to_string())?)
        }
        "workspace/symbol" => {
            let query = req.params.get("query").and_then(Value::as_str).unwrap_or("");
            let symbols = queries::symbols::workspace_symbols(index, root, query, 200);
            Ok(serde_json::to_value(symbols).map_err(|e| e.to_string())?)
        }
        "callHierarchy/prepare" => {
            let (uri, position) = parse_uri_position(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            let items = queries::call_hierarchy::prepare(index, root, &file, position);
            if items.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(serde_json::to_value(items).map_err(|e| e.to_string())?)
            }
        }
        "callHierarchy/incomingCalls" => {
            let item: CallHierarchyItem = serde_json::from_value(
                req.params.get("item").cloned().ok_or_else(|| "missing item".to_string())?,
            )
            .map_err(|e| format!("bad call hierarchy item: {e}"))?;
            let calls = queries::call_hierarchy::incoming(index, root, &item);
            Ok(serde_json::to_value(calls).map_err(|e| e.to_string())?)
        }
        "callHierarchy/outgoingCalls" => {
            let item: CallHierarchyItem = serde_json::from_value(
                req.params.get("item").cloned().ok_or_else(|| "missing item".to_string())?,
            )
            .map_err(|e| format!("bad call hierarchy item: {e}"))?;
            let calls = queries::call_hierarchy::outgoing(index, root, &item);
            Ok(serde_json::to_value(calls).map_err(|e| e.to_string())?)
        }
        "textDocument/hover" => {
            let (uri, position) = parse_uri_position(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            match queries::hover::hover(index, root, &file, position) {
                Some(h) => Ok(serde_json::to_value(h).map_err(|e| e.to_string())?),
                None => Ok(Value::Null),
            }
        }
        "textDocument/prepareRename" => {
            if !settings.rename {
                return Err("Cannot rename: rename is disabled (initializationOptions.rename=false)".to_string());
            }
            let (uri, position) = parse_uri_position(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            let range = queries::rename::prepare_rename(index, root, &file, position)?;
            Ok(serde_json::to_value(range).map_err(|e| e.to_string())?)
        }
        "textDocument/rename" => {
            if !settings.rename {
                return Err("Cannot rename: rename is disabled (initializationOptions.rename=false)".to_string());
            }
            let (uri, position) = parse_uri_position(&req.params)?;
            let new_name = req
                .params
                .get("newName")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing newName".to_string())?;
            let file = rel_from_uri(&uri, root)?;
            let edit = queries::rename::rename(index, root, &file, position, new_name)?;
            Ok(serde_json::to_value(edit).map_err(|e| e.to_string())?)
        }
        "textDocument/completion" => {
            if !settings.completion {
                return Ok(Value::Null);
            }
            let (uri, position) = parse_uri_position(&req.params)?;
            let file = rel_from_uri(&uri, root)?;
            let items = queries::completion::completion(index, root, &file, position);
            Ok(serde_json::to_value(items).map_err(|e| e.to_string())?)
        }
        "completionItem/resolve" => {
            let item: CompletionItem =
                serde_json::from_value(req.params.clone()).map_err(|e| format!("bad completion item: {e}"))?;
            let resolved = queries::completion::completion_resolve(index, item);
            Ok(serde_json::to_value(resolved).map_err(|e| e.to_string())?)
        }
        other => Err(format!("method not found: {other}")),
