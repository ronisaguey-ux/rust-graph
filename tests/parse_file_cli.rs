//! `rust-graph parse-file`: single-file live parse for the LSP.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

fn temp(name: &str, body: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rust-graph-parse-file-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    path
}

#[test]
fn python_file_and_stdin_agree() {
    let body = "import os\n\nclass Greeter:\n    def greet(self, name):\n        return os.path.join(name, 'x')\n\ndef helper(a, b):\n    return a + b\n";
    let path = temp("sample.py", body);
    let out = Command::new(BIN).args(["parse-file", path.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let json = String::from_utf8(out.stdout).unwrap();
    assert!(json.contains("\"symbols\""), "{json}");
    assert!(json.contains("\"tag\":\"PY\""), "{json}");
    assert!(json.contains("\"name\":\"helper\""), "{json}");
    assert!(json.contains("\"name\":\"greet\""), "{json}");
    assert!(json.contains("\"imports\""), "{json}");
    assert!(json.contains("\"calls\""), "{json}");

    let mut child = Command::new(BIN)
        .args(["parse-file", path.to_str().unwrap(), "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(body.as_bytes()).unwrap();
    let piped = child.wait_with_output().unwrap();
    assert!(piped.status.success(), "{}", String::from_utf8_lossy(&piped.stderr));
    let stdin_json = String::from_utf8(piped.stdout).unwrap();
    assert_eq!(json, stdin_json);

    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn typescript_file_parses() {
    let body = "export function add(a: number, b: number): number {\n  return a + b;\n}\n";
    let path = temp("sample.ts", body);
    let out = Command::new(BIN).args(["parse-file", path.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let json = String::from_utf8(out.stdout).unwrap();
    assert!(json.contains("\"symbols\""), "{json}");
    assert!(json.contains("\"name\":\"add\""), "{json}");
    assert!(json.contains("\"tag\":\"TS\""), "{json}");
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn bad_input_exits_two() {
    let out = Command::new(BIN).args(["parse-file", "/no/such/file.py"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = Command::new(BIN).args(["parse-file"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
