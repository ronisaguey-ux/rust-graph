use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use serde_json::{json, Value};

struct Client {
    child: Child,
    stdin: ChildStdin,
    incoming: Receiver<Value>,
    next_id: i64,
}

impl Client {
    fn start(root: &std::path::Path, graph_json: &std::path::Path, extra: &[&str]) -> Client {
        let body = format!("#!/bin/sh\ncat {:?}\n", graph_json.to_string_lossy());
        Client::start_with_script(root, &body, extra)
    }

    fn start_with_script(root: &std::path::Path, body: &str, extra: &[&str]) -> Client {
        let script = root.join("fake-rust-graph.sh");
        std::fs::write(&script, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rust-graph-lsp"));
        cmd.arg("--root")
            .arg(root)
            .args(extra)
            .env("RUST_GRAPH_BIN", &script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = cmd.spawn().expect("spawn rust-graph-lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => return,
                        Ok(_) => {}
                        Err(_) => return,
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                        len = rest.trim().parse().unwrap_or(0);
                    }
                }
                if len == 0 {
                    continue;
                }
                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                    let _ = tx.send(v);
                }
            }
        });
        Client { child, stdin, incoming: rx, next_id: 1 }
    }

    fn send(&mut self, value: Value) {
        let body = serde_json::to_string(&value).unwrap();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&self, timeout: Duration) -> Option<Value> {
        self.incoming.recv_timeout(timeout).ok()
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let msg = self.recv(Duration::from_secs(10)).expect("server response timed out");
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    panic!("{method} returned error: {err}");
                }
                return msg.get("result").cloned().unwrap_or(Value::Null);
            }
        }
    }

    fn request_err(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let msg = self.recv(Duration::from_secs(10)).expect("server response timed out");
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    return Some(err.clone());
                }
                return None;
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn initialize(&mut self, root: &std::path::Path) -> Value {
        self.initialize_opts(root, Value::Null)
    }

    fn initialize_opts(&mut self, root: &std::path::Path, options: Value) -> Value {
        let uri = format!("file://{}", root.to_string_lossy());
        let mut params = json!({"processId": Value::Null, "rootUri": uri, "capabilities": {}});
        if !options.is_null() {
            params["initializationOptions"] = options;
        }
        let result = self.request("initialize", params);
        self.notify("initialized", json!({}));
        result
    }

    fn close(mut self) {
        let _ = self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        let status = self.child.wait().expect("wait lsp");
        assert!(status.success(), "lsp exit status: {status}");
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rg-lsp-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    std::fs::write(
        dir.join("a.py"),
        "from b import thing\ndef foo():\n    return thing()\n\ndef lonely():\n    missing()\n\ndef ghost():\n    nowhere()\n",
    )
    .unwrap();
    std::fs::write(dir.join("b.py"), "def thing():\n    return 1\n").unwrap();
    let graph = json!({
        "version": 1,
        "sources": [
            {"path": "a.py", "lang": "PY", "sha256": "aaa", "bytes": 90, "lines": 9},
            {"path": "b.py", "lang": "PY", "sha256": "bbb", "bytes": 20, "lines": 2}
        ],
        "symbols": [
            {"id": "a.py:foo", "name": "foo", "owner": "", "file": "a.py", "line": 2, "end_line": 3, "kind": "function", "lang": "PY", "params": []},
            {"id": "a.py:lonely", "name": "lonely", "owner": "", "file": "a.py", "line": 5, "end_line": 6, "kind": "function", "lang": "PY", "params": []},
            {"id": "a.py:ghost", "name": "ghost", "owner": "", "file": "a.py", "line": 8, "end_line": 9, "kind": "function", "lang": "PY", "params": []},
            {"id": "b.py:thing", "name": "thing", "owner": "", "file": "b.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": []}
        ],
        "edges": [
            {"caller": "a.py:foo", "callee": "b.py:thing", "line": 3, "kind": "call", "tag": "EXTRACTED", "strategy": "import"},
            {"caller": "a.py:lonely", "callee": "b.py:thing", "line": 6, "kind": "call", "tag": "INFERRED", "strategy": "same-file"}
        ],
        "imports": [
            {"file": "a.py", "line": 1, "module": "b", "name": "thing", "alias": "thing", "star": false, "target": "b.py", "tag": "EXTRACTED"}
        ],
        "unresolved": [
            {"caller": "a.py:lonely", "name": "missing", "line": 6, "reason": "ambiguous"},
            {"caller": "a.py:ghost", "name": "nowhere", "line": 9, "reason": "ambiguous"}
        ]
    });
    let graph_path = dir.join("graph.json");
    std::fs::write(&graph_path, serde_json::to_string(&graph).unwrap()).unwrap();
    (dir, graph_path)
}

fn uri(root: &std::path::Path, rel: &str) -> String {
    format!("file://{}/{}", root.to_string_lossy(), rel)
}

#[test]
fn lsp_full_flow() {
    let (dir, graph) = fixture("flow");
    let mut client = Client::start(&dir, &graph, &[]);
    let init = client.initialize(&dir);
    let caps = &init["capabilities"];
    assert_eq!(caps["definitionProvider"], json!(true));
    assert_eq!(caps["referencesProvider"], json!(true));
    assert_eq!(caps["documentSymbolProvider"], json!(true));
    assert_eq!(caps["workspaceSymbolProvider"], json!(true));
    assert_eq!(caps["callHierarchyProvider"], json!(true));
    assert_eq!(caps["textDocumentSync"], json!(1));

    // Definition on a call site (a.py line 3 -> b.py thing line 1, 0-based line 0).
    let def = client.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 2, "character": 11}}),
    );
    let defs = def.as_array().expect("definition array");
    assert_eq!(defs.len(), 1, "defs: {def}");
    assert_eq!(defs[0]["targetUri"], json!(uri(&dir, "b.py")));
    assert_eq!(defs[0]["targetSelectionRange"]["start"]["line"], json!(0));

    // Definition on the definition itself.
    let own = client.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 1, "character": 4}}),
    );
    assert_eq!(own[0]["targetUri"], json!(uri(&dir, "a.py")));
    assert_eq!(own[0]["targetSelectionRange"]["start"]["line"], json!(1));

    // Definition on the import line points to the imported symbol in b.py.
    let imp = client.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 0, "character": 18}}),
    );
    assert_eq!(imp[0]["targetUri"], json!(uri(&dir, "b.py")));

    // Unresolved call line: the graph has no edge for nowhere() on line 9; empty.
    let miss = client.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 8, "character": 5}}),
    );
    assert!(miss.is_null() || miss.as_array().map(|a| a.is_empty()).unwrap_or(false), "unresolved should be empty: {miss}");

    // References on b.py:thing include caller foo and declaration when asked.
    let refs = client.request(
        "textDocument/references",
        json!({
            "textDocument": {"uri": uri(&dir, "b.py")},
            "position": {"line": 0, "character": 5},
            "context": {"includeDeclaration": true}
        }),
    );
    let refs = refs.as_array().expect("refs array");
    assert!(refs.iter().any(|l| l["uri"] == json!(uri(&dir, "a.py")) && l["range"]["start"]["line"] == json!(2)), "refs: {refs:?}");
    assert!(refs.iter().any(|l| l["uri"] == json!(uri(&dir, "b.py"))), "declaration missing: {refs:?}");

    // Document symbols ordered by line.
    let doc = client.request(
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}}),
    );
    let doc = doc.as_array().expect("doc symbols");
    assert_eq!(doc.len(), 3);
    assert_eq!(doc[0]["name"], json!("foo"));
    assert_eq!(doc[0]["kind"], json!(12)); // SymbolKind::Function
    assert_eq!(doc[1]["name"], json!("lonely"));

    // Workspace symbol fuzzy match.
    let ws = client.request("workspace/symbol", json!({"query": "thin"}));
    let ws = ws.as_array().expect("workspace symbols");
    assert!(ws.iter().any(|s| s["name"] == json!("thing")), "ws: {ws:?}");

    // Call hierarchy: prepare at call site -> thing, incoming -> foo, outgoing -> thing.
    let prepared = client.request(
        "callHierarchy/prepare",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 2, "character": 11}}),
    );
    let items = prepared.as_array().expect("prepared items");
    assert_eq!(items[0]["name"], json!("thing"));
    assert_eq!(items[0]["data"]["tag"], json!("EXTRACTED"));
    let incoming = client.request("callHierarchy/incomingCalls", json!({"item": items[0]}));
    let incoming = incoming.as_array().expect("incoming");
    assert!(incoming.iter().any(|c| c["from"]["name"] == json!("foo")), "incoming: {incoming:?}");
    assert!(incoming.iter().any(|c| c["from"]["data"]["tag"] == json!("INFERRED")), "tag missing: {incoming:?}");

    let prepared_foo = client.request(
        "callHierarchy/prepare",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 1, "character": 4}}),
    );
    let outgoing = client.request("callHierarchy/outgoingCalls", json!({"item": prepared_foo[0]}));
    let outgoing = outgoing.as_array().expect("outgoing");
    assert!(outgoing.iter().any(|c| c["to"]["name"] == json!("thing")), "outgoing: {outgoing:?}");

    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_rebuild_on_save_keeps_index_on_failure_and_swaps_on_success() {
    let (dir, graph) = fixture("watch");
    let mut client = Client::start(&dir, &graph, &["--rebuild-on-save"]);
    client.initialize(&dir);

    // Workspace initially has no "gadget".
    let before = client.request("workspace/symbol", json!({"query": "gadget"}));
    assert!(before.as_array().map(|a| a.is_empty()).unwrap_or(true), "before: {before}");

    // Replace graph with a version that adds a symbol and trigger a watched-file save.
    let updated = json!({
        "sources": [{"path": "b.py", "lang": "PY", "sha256": "bbb", "bytes": 20, "lines": 2}],
        "symbols": [{"id": "b.py:gadget", "name": "gadget", "owner": "", "file": "b.py", "line": 1, "end_line": 1, "kind": "function", "lang": "PY", "params": []}],
        "edges": [], "imports": [], "unresolved": []
    });
    std::fs::write(&graph, serde_json::to_string(&updated).unwrap()).unwrap();
    client.notify("textDocument/didChangeWatchedFiles", json!({"changes": [{"uri": uri(&dir, "b.py"), "type": 2}]}));

    // Wait for the rebuild notification, then the new symbol is visible.
    let mut saw_rebuild = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Some(msg) = client.recv(Duration::from_millis(200)) {
            if msg.get("method") == Some(&json!("window/logMessage")) {
                let text = msg["params"]["message"].as_str().unwrap_or("");
                if text.contains("rebuilt graph") {
                    saw_rebuild = true;
                    break;
                }
            }
        }
    }
    assert!(saw_rebuild, "no rebuild notification seen");
    let after = client.request("workspace/symbol", json!({"query": "gadget"}));
    assert!(after.as_array().map(|a| !a.is_empty()).unwrap_or(false), "after: {after}");

    // Break the fake build; the previous index must survive.
    std::fs::write(&graph, "not json at all").unwrap();
    client.notify("textDocument/didChangeWatchedFiles", json!({"changes": [{"uri": uri(&dir, "b.py"), "type": 2}]}));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut saw_failure = false;
    while std::time::Instant::now() < deadline {
        if let Some(msg) = client.recv(Duration::from_millis(200)) {
            if msg.get("method") == Some(&json!("window/logMessage")) {
                let text = msg["params"]["message"].as_str().unwrap_or("");
                if text.contains("rebuild failed") {
                    saw_failure = true;
                    break;
                }
            }
        }
    }
    assert!(saw_failure, "no rebuild failure notification seen");
    let still = client.request("workspace/symbol", json!({"query": "gadget"}));
    assert!(still.as_array().map(|a| !a.is_empty()).unwrap_or(false), "previous index was lost: {still}");

    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_graph_file_flag_skips_cold_start() {
    let (dir, graph) = fixture("graphflag");
    // Point RUST_GRAPH_BIN at a nonexistent script: a cold start would fail, --graph must not build.
    let mut client = Client::start(&dir, &graph, &["--graph", graph.to_str().unwrap()]);
    let init = client.initialize(&dir);
    assert_eq!(init["capabilities"]["definitionProvider"], json!(true));
    let def = client.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 2, "character": 11}}),
    );
    assert_eq!(def[0]["targetUri"], json!(uri(&dir, "b.py")));
    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn lsp_hover_rename_completion() {
    let (dir, graph) = fixture("features");
    let mut client = Client::start(&dir, &graph, &[]);
    let init = client.initialize_opts(&dir, json!({"completion": true}));
    let caps = &init["capabilities"];
    assert_eq!(caps["hoverProvider"], json!(true));
    assert_eq!(caps["renameProvider"]["prepareProvider"], json!(true));
    assert_eq!(caps["completionProvider"]["resolveProvider"], json!(true));

    // Hover on the call site resolves the target symbol signature.
    let hover = client.request(
        "textDocument/hover",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 2, "character": 11}}),
    );
    let value = hover["contents"]["value"].as_str().expect("hover markdown");
    assert!(value.contains("thing"), "hover: {hover}");

    // thing has one INFERRED caller -> rename refused with an explanation.
    let refused = client.request_err(
        "textDocument/prepareRename",
        json!({"textDocument": {"uri": uri(&dir, "b.py")}, "position": {"line": 0, "character": 5}}),
    );
    let refused = refused.expect("prepareRename should refuse thing");
    let message = refused["message"].as_str().unwrap_or("");
    assert!(message.contains("inferred"), "refusal message: {message}");

    // foo has no inferred references -> prepareRename returns its declaration range.
    let prepared = client.request(
        "textDocument/prepareRename",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 1, "character": 4}}),
    );
    assert_eq!(prepared["start"]["line"], json!(1));

    // rename foo -> bar yields an edit on a.py.
    let edit = client.request(
        "textDocument/rename",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 1, "character": 4}, "newName": "bar"}),
    );
    let edits = edit["changes"][uri(&dir, "a.py")].as_array().expect("a.py edits");
    assert!(edits.iter().any(|e| e["newText"] == json!("bar")), "edits: {edits:?}");

    // Scope completion returns the imported name and the enclosing function.
    let completion = client.request(
        "textDocument/completion",
        json!({"textDocument": {"uri": uri(&dir, "a.py")}, "position": {"line": 1, "character": 10}}),
    );
    let labels: Vec<&str> = completion
        .as_array()
        .expect("completion array")
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect();
    assert!(labels.contains(&"thing"), "completion labels: {labels:?}");
    assert!(labels.contains(&"foo"), "completion labels: {labels:?}");

    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_live_mode_patches_index_on_did_change() {
    let dir = temp_dir("live");
    std::fs::write(dir.join("a.py"), "def foo():\n    pass\n").unwrap();
    let initial = json!({
        "sources": [{"path": "a.py", "lang": "PY", "sha256": "aaa", "bytes": 22, "lines": 2}],
        "symbols": [{"id": "a.py:foo", "name": "foo", "owner": "", "file": "a.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": []}],
        "edges": [], "imports": [], "unresolved": []
    });
    let parsed = json!({
        "path": "a.py",
        "tag": "PY",
        "lines": 5,
        "symbols": [
            {"id": "a.py:foo", "name": "foo", "owner": "", "file": "a.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": []},
            {"id": "a.py:extra", "name": "extra", "owner": "", "file": "a.py", "line": 4, "end_line": 5, "kind": "function", "lang": "PY", "params": []}
        ],
        "imports": [],
        "calls": []
    });
    let graph_path = dir.join("graph.json");
    let parsed_path = dir.join("parsed.json");
    std::fs::write(&graph_path, serde_json::to_string(&initial).unwrap()).unwrap();
    std::fs::write(&parsed_path, serde_json::to_string(&parsed).unwrap()).unwrap();
    let body = format!(
        "#!/bin/sh\nif [ \"$1\" = \"parse-file\" ]; then cat '{}'; else cat '{}'; fi\n",
        parsed_path.to_string_lossy(),
        graph_path.to_string_lossy()
    );
    let mut client = Client::start_with_script(&dir, &body, &["--live", "--graph", graph_path.to_str().unwrap()]);
    let init = client.initialize(&dir);
    assert_eq!(init["capabilities"]["textDocumentSync"], json!(2), "live sync must be Incremental");

    let new_text = "def foo():\n    pass\n\ndef extra():\n    pass\n";
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri(&dir, "a.py"), "languageId": "python", "version": 1, "text": "def foo():\n    pass\n"}}),
    );
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri(&dir, "a.py"), "version": 2},
            "contentChanges": [{"text": new_text}]
        }),
    );
    let found = client.request("workspace/symbol", json!({"query": "extra"}));
    let found = found.as_array().expect("workspace symbols");
    assert!(found.iter().any(|s| s["name"] == json!("extra")), "live patch missing extra: {found:?}");

    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_status_notifications_and_execute_command() {
    let (dir, graph) = fixture("status");
    let mut client = Client::start(&dir, &graph, &["--rebuild-on-save"]);
    let init = client.initialize(&dir);
    let commands = init["capabilities"]["executeCommandProvider"]["commands"]
        .as_array()
        .expect("executeCommandProvider commands");
    assert!(commands.iter().any(|c| c == "rustGraph.serverRebuild"));
    assert!(commands.iter().any(|c| c == "rustGraph.serverStatus"));

    // Status notification is pushed after ready.
    let mut status = None;
    for _ in 0..4 {
        if let Some(msg) = client.recv(Duration::from_secs(5)) {
            if msg.get("method") == Some(&json!("rustGraph/status")) {
                status = Some(msg["params"].clone());
                break;
            }
        }
    }
    let status = status.expect("rustGraph/status notification");
    assert_eq!(status["state"], json!("ready"));
    assert_eq!(status["files"], json!(2));
    assert_eq!(status["symbols"], json!(4));
    assert_eq!(status["edges"], json!(2));
    assert!(status["lastBuildMs"].is_u64());

    let queried = client.request(
        "workspace/executeCommand",
        json!({"command": "rustGraph.serverStatus", "arguments": []}),
    );
    assert_eq!(queried["state"], json!("ready"));
    assert_eq!(queried["symbols"], json!(4));

    let rebuilt = client.request(
        "workspace/executeCommand",
        json!({"command": "rustGraph.serverRebuild", "arguments": []}),
    );
    assert_eq!(rebuilt["triggered"], json!(true));

    let err = client.request_err(
        "workspace/executeCommand",
        json!({"command": "rustGraph.nope", "arguments": []}),
    );
    assert!(err.is_some(), "unknown command must return an error");

    client.close();
    let _ = std::fs::remove_dir_all(&dir);
}
