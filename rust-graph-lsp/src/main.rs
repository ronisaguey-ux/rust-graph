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

fn build_index(root: &Path, bin: &Path) -> Result<(Index, u64), String> {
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
    let duration_ms = started.elapsed().as_millis() as u64;
    log(&format!(
        "built graph for {} in {duration_ms} ms ({} symbols, {} edges, {} files)",
        root.display(),
        index.symbols_by_id.len(),
        index.edges_by_caller.values().map(|v| v.len()).sum::<usize>(),
        index.files_by_path.len()
    ));
    Ok((index, duration_ms))
}

fn status_payload(
    state: &str,
    root: &Path,
    index: &Index,
    last_build_ms: Option<u64>,
    last_error: Option<&str>,
) -> Value {
    json!({
        "state": state,
        "version": env!("CARGO_PKG_VERSION"),
        "root": root.display().to_string(),
        "files": index.files_by_path.len(),
        "symbols": index.symbols_by_id.len(),
        "edges": index.edges_by_caller.values().map(|v| v.len()).sum::<usize>(),
        "lastBuildMs": last_build_ms,
        "error": last_error,
    })
}

fn send_status(
    connection: &Connection,
    state: &str,
    root: &Path,
    index: &Index,
    last_build_ms: Option<u64>,
    last_error: Option<&str>,
) {
    let payload = status_payload(state, root, index, last_build_ms, last_error);
    let notif = Notification::new("rustGraph/status".to_string(), payload);
    send(connection, Message::Notification(notif));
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
    }
}

fn main_loop(connection: Connection, options: Options) -> Result<(), String> {
    let (initialize_id, init_params) = connection
        .initialize_start()
        .map_err(|e| format!("initialize: {e}"))?;

    let mut root = initial_root(&init_params, options.root.clone());
    if let Ok(canon) = std::fs::canonicalize(&root) {
        root = canon;
    }
    let settings = settings_from(&init_params, &options);

    let bin = find_graph_bin();
    let load_started = Instant::now();
    let mut last_build_ms: Option<u64> = None;
    let (mut index, mut load_error) = match &options.graph {
        Some(graph) => {
            let graph_path = if graph.is_absolute() { graph.clone() } else { root.join(graph) };
            match Index::from_graph_file(&graph_path, &root) {
                Ok(index) => {
                    last_build_ms = Some(load_started.elapsed().as_millis() as u64);
                    (index, None)
                }
                Err(err) => (Index::empty(&root), Some(format!("--graph {}: {err}", graph_path.display()))),
            }
        }
        None => match build_index(&root, &bin) {
            Ok((index, duration_ms)) => {
                last_build_ms = Some(duration_ms);
                (index, None)
            }
            Err(err) => (Index::empty(&root), Some(err)),
        },
    };
    if load_error.is_none() && options.graph.is_some() {
        log(&format!(
            "loaded {} in {} ms ({} symbols, {} edges, {} files)",
            options.graph.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            load_started.elapsed().as_millis(),
            index.symbols_by_id.len(),
            index.edges_by_caller.values().map(|v| v.len()).sum::<usize>(),
            index.files_by_path.len()
        ));
    }
    let mut last_error: Option<String> = None;
    if let Some(err) = load_error.take() {
        log(&format!("initial index load failed: {err}"));
        log_to_client(&connection, format!("rust-graph: initial index load failed: {err}"));
        last_error = Some(err);
    }

    let mut capabilities = json!({
        "textDocumentSync": if settings.live { 2 } else { 1 },
        "definitionProvider": true,
        "referencesProvider": true,
        "documentSymbolProvider": true,
        "workspaceSymbolProvider": true,
        "callHierarchyProvider": true,
        "hoverProvider": true,
        "executeCommandProvider": { "commands": ["rustGraph.serverRebuild", "rustGraph.serverStatus"] },
    });
    if settings.rename {
        capabilities["renameProvider"] = json!({ "prepareProvider": true });
    }
    if settings.completion {
        capabilities["completionProvider"] = json!({ "resolveProvider": true, "triggerCharacters": ["."] });
    }
    let init_result = json!({
        "capabilities": capabilities,
        "serverInfo": { "name": "rust-graph-lsp", "version": env!("CARGO_PKG_VERSION") }
    });
    connection
        .initialize_finish(initialize_id, init_result)
        .map_err(|e| format!("initialize finish: {e}"))?;

    let mut last_errors: HashSet<String> = HashSet::new();
    publish_all(&connection, &index, &root, &mut last_errors);

    let mut watcher: Option<Watcher> = if options.rebuild_on_save || settings.live {
        Some(Watcher::start(
            root.clone(),
            Some(bin.clone()),
            Index::empty(&root),
            Duration::from_millis(250),
        ))
    } else {
        None
    };
    let initial_state = if last_error.is_some() { "error" } else { "ready" };
    send_status(
        &connection,
        initial_state,
        &root,
        &index,
        last_build_ms,
        last_error.as_deref(),
    );

    let mut documents: HashMap<String, String> = HashMap::new();
    let mut shutdown_requested = false;
    loop {
        match connection.receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(Message::Request(req)) => {
                if connection.handle_shutdown(&req).map_err(|e| format!("shutdown: {e}"))? {
                    shutdown_requested = true;
                    continue;
                }
                if req.method == "workspace/executeCommand" {
                    let command = req
                        .params
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let outcome = match command {
                        "rustGraph.serverStatus" => Ok(status_payload(
                            if last_error.is_some() { "error" } else { "ready" },
                            &root,
                            &index,
                            last_build_ms,
                            last_error.as_deref(),
                        )),
                        "rustGraph.serverRebuild" => {
                            if watcher.is_none() {
                                watcher = Some(Watcher::start(
                                    root.clone(),
                                    Some(bin.clone()),
                                    Index::empty(&root),
                                    Duration::from_millis(250),
                                ));
                            }
                            if let Some(w) = watcher.as_ref() {
                                w.trigger();
                            }
                            Ok(json!({"triggered": true}))
                        }
                        other => Err(format!("unknown command: {other}")),
                    };
                    match outcome {
                        Ok(value) => send(&connection, Message::Response(Response::new_ok(req.id, value))),
                        Err(err) => send(
                            &connection,
                            Message::Response(Response::new_err(
                                req.id,
                                ErrorCode::InvalidParams as i32,
                                err,
                            )),
                        ),
                    }
                    continue;
                }
                let result = handle_request(&index, &root, &settings, &req);
                match result {
                    Ok(value) => send(&connection, Message::Response(Response::new_ok(req.id, value))),
                    Err(err) => send(
                        &connection,
                        Message::Response(Response::new_err(
                            req.id,
                            ErrorCode::InvalidParams as i32,
                            err,
                        )),
                    ),
                }
            }
            Ok(Message::Notification(notif)) => {
                if notif.method == "exit" {
                    break;
                }
                match notif.method.as_str() {
                    "initialized" => {
                        let state = if last_error.is_some() { "error" } else { "ready" };
                        send_status(
                            &connection,
                            state,
                            &root,
                            &index,
                            last_build_ms,
                            last_error.as_deref(),
                        );
                    }
                    "textDocument/didOpen" => {
                        if let Some(td) = notif.params.get("textDocument") {
                            let text = td.get("text").and_then(Value::as_str).unwrap_or("");
                            if let Some(uri) = td.get("uri").and_then(Value::as_str) {
                                if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
                                    if let Ok(rel) = rel_from_uri(&u, &root) {
                                        documents.insert(rel.clone(), text.to_string());
                                        publish_one(&connection, &index, &root, &rel, &mut last_errors);
                                    }
                                }
                            }
                        }
                    }
                    "textDocument/didChange" => {
                        if let Some(td) = notif.params.get("textDocument") {
                            if let Some(uri) = td.get("uri").and_then(Value::as_str) {
                                if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
                                    if let Ok(rel) = rel_from_uri(&u, &root) {
                                        let mut live_text = documents
                                            .get(&rel)
                                            .cloned()
                                            .unwrap_or_else(|| std::fs::read_to_string(root.join(&rel)).unwrap_or_default());
                                        let changes: Vec<Value> = notif
                                            .params
                                            .get("contentChanges")
                                            .and_then(Value::as_array)
                                            .cloned()
                                            .unwrap_or_default();
                                        if settings.live {
                                            match live::live_change(&mut index, &root, &bin, &rel, &mut live_text, &changes) {
                                                Ok(()) => {
                                                    documents.insert(rel.clone(), live_text);
                                                    publish_one(&connection, &index, &root, &rel, &mut last_errors);
                                                }
                                                Err(err) => {
                                                    log(&format!("live update failed for {rel}: {err}"));
                                                    log_to_client(&connection, format!("rust-graph: live update failed: {err}"));
                                                }
                                            }
                                        } else {
                                            live::apply_changes(&mut live_text, &changes);
                                            documents.insert(rel, live_text);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    "textDocument/didSave" => {
                        if let Some(uri) = notif.params.get("textDocument").and_then(|td| td.get("uri")).and_then(Value::as_str) {
                            if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
                                if let Ok(rel) = rel_from_uri(&u, &root) {
                                    publish_one(&connection, &index, &root, &rel, &mut last_errors);
                                }
                            }
                        }
                        if settings.live {
                            if let Some(td) = notif.params.get("textDocument") {
                                if let Some(uri) = td.get("uri").and_then(Value::as_str) {
                                    if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
                                        if let Ok(rel) = rel_from_uri(&u, &root) {
                                            let text = documents
                                                .get(&rel)
                                                .cloned()
                                                .unwrap_or_else(|| std::fs::read_to_string(root.join(&rel)).unwrap_or_default());
                                            documents.insert(rel, text);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(w) = watcher.as_ref() {
                            w.trigger();
                        }
                    }
                    "textDocument/didClose" => {
                        if let Some(uri) = notif.params.get("textDocument").and_then(|td| td.get("uri")).and_then(Value::as_str) {
                            if let Ok(u) = serde_json::from_value::<lsp_types::Uri>(Value::String(uri.to_string())) {
                                if let Ok(rel) = rel_from_uri(&u, &root) {
                                    documents.remove(&rel);
                                }
                            }
                        }
                    }
                    "textDocument/didChangeWatchedFiles" => {
                        if let Some(w) = watcher.as_ref() {
                            w.trigger();
                        }
                    }
                    _ => {}
                }
            }
            Ok(Message::Response(_resp)) => {}
            Err(err) => {
                if err.is_disconnected() {
                    break;
                }
            }
        }
        if let Some(w) = watcher.as_ref() {
            while let Some(event) = w.poll() {
                match event {
                    WatchResult::Rebuilt { index: fresh, duration_ms } => {
                        let symbols = fresh.symbols_by_id.len();
                        let files = fresh.files_by_path.len();
                        index = fresh;
                        last_build_ms = Some(duration_ms);
                        last_error = None;
                        log(&format!(
                            "rebuild on save: {duration_ms} ms ({} symbols, {} files)",
                            symbols, files
                        ));
                        log_to_client(&connection, format!("rust-graph: rebuilt graph in {duration_ms} ms ({symbols} symbols)"));
                        publish_all(&connection, &index, &root, &mut last_errors);
                        send_status(&connection, "ready", &root, &index, last_build_ms, None);
                    }
                    WatchResult::Failed { error } => {
                        log(&format!("rebuild failed, keeping previous index: {error}"));
                        log_to_client(&connection, format!("rust-graph: rebuild failed, keeping previous index: {error}"));
                        last_error = Some(error);
                        send_status(
                            &connection,
                            "error",
                            &root,
                            &index,
                            last_build_ms,
                            last_error.as_deref(),
                        );
                    }
                }
            }
        }
    }
    drop(watcher);
    if shutdown_requested {
        Ok(())
    } else {
        Err("exited without shutdown".to_string())
    }
}

fn main() {
    let options = match parse_args() {
        Ok(options) => options,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };
    let (connection, io_threads) = Connection::stdio();
    match main_loop(connection, options) {
        Ok(()) => {
            let _ = io_threads.join();
            std::process::exit(0);
        }
        Err(err) => {
            log(&err);
            drop(io_threads);
            std::process::exit(1);
        }
    }
}
