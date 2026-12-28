use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::index::Index;

#[derive(Debug)]
pub enum WatchResult {
    Rebuilt { index: Index, duration_ms: u64 },
    Failed { error: String },
}

pub struct Watcher {
    trigger_tx: Mutex<Option<mpsc::Sender<()>>>,
    result_rx: mpsc::Receiver<WatchResult>,
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl Watcher {
    pub fn start(
        root: PathBuf,
        graph_bin: Option<PathBuf>,
        initial_index: Index,
        debounce: Duration,
    ) -> Watcher {
        let (trigger_tx, trigger_rx) = mpsc::channel::<()>();
        let (result_tx, result_rx) = mpsc::channel::<WatchResult>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();
        let handle = thread::spawn(move || {
            worker(root, graph_bin, debounce, trigger_rx, result_tx, stop_clone, initial_index);
        });
        Watcher {
            trigger_tx: Mutex::new(Some(trigger_tx)),
            result_rx,
            stop,
            handle: Mutex::new(Some(handle)),
        }
    }

    pub fn trigger(&self) {
        if let Ok(guard) = self.trigger_tx.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(());
            }
        }
    }

    pub fn poll(&self) -> Option<WatchResult> {
        self.result_rx.try_recv().ok()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.trigger_tx.lock() {
            let _ = guard.take();
        }
        let handle = self.handle.lock().ok().and_then(|mut g| g.take());
        if let Some(h) = handle {
            let (done_tx, done_rx) = mpsc::channel::<()>();
            thread::spawn(move || {
                let _ = h.join();
                let _ = done_tx.send(());
            });
            let _ = done_rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn resolve_bin(graph_bin: Option<PathBuf>) -> PathBuf {
    if let Some(p) = graph_bin {
        return p;
    }
    if let Ok(v) = std::env::var("RUST_GRAPH_BIN") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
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

fn stderr_tail(stderr: &str) -> String {
    stderr.chars().rev().take(400).collect::<String>().chars().rev().collect()
}

fn run_build(root: &Path, bin: &Path, debounce: Duration) -> WatchResult {
    let _ = debounce;
    let started = Instant::now();
    let args = build_args(root);
    let output = match Command::new(bin).args(&args).output() {
        Ok(o) => o,
        Err(e) => {
            let msg = format!("spawn {}: {e}", bin.display());
            eprintln!("{msg}");
            return WatchResult::Failed { error: msg };
        }
    };
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if !output.status.success() {
        eprintln!("{}", stderr);
        let tail = stderr_tail(&stderr);
        return WatchResult::Failed {
            error: format!("rust-graph build failed ({}): {}", output.status, tail.trim()),
        };
    }
    let stdout = match String::from_utf8(output.stdout) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", stderr);
            let tail = stderr_tail(&stderr);
            let msg = format!("graph output is not utf-8: {e}; {tail}");
            return WatchResult::Failed { error: msg.trim().to_string() };
        }
    };
    match parse_build_output(&stdout, root) {
        Ok(index) => WatchResult::Rebuilt {
            index,
            duration_ms: started.elapsed().as_millis() as u64,
        },
        Err(e) => {
            eprintln!("{}", stderr);
            let tail = stderr_tail(&stderr);
            let msg = if tail.trim().is_empty() {
                e
            } else {
                format!("{e} (stderr: {})", tail.trim())
            };
            WatchResult::Failed { error: msg }
        }
    }
}

fn worker(
    root: PathBuf,
    graph_bin: Option<PathBuf>,
    debounce: Duration,
    trigger_rx: mpsc::Receiver<()>,
    result_tx: mpsc::Sender<WatchResult>,
    stop: Arc<AtomicBool>,
    _initial_index: Index,
) {
    let bin = resolve_bin(graph_bin);
    let mut pending = false;
    let mut deadline: Option<Instant> = None;

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if !pending {
            match trigger_rx.recv() {
                Ok(()) => {
                    pending = true;
                    deadline = Some(Instant::now() + debounce);
                    while let Ok(()) = trigger_rx.try_recv() {
                        deadline = Some(Instant::now() + debounce);
                    }
                }
                Err(_) => break,
            }
        } else {
            let now = Instant::now();
            let dl = deadline.unwrap();
            if now >= dl {
                let res = run_build(&root, &bin, debounce);
                let _ = result_tx.send(res);
                pending = false;
                deadline = None;
                continue;
            }
            let remaining = dl.saturating_duration_since(now);
            match trigger_rx.recv_timeout(remaining) {
                Ok(()) => {
                    deadline = Some(Instant::now() + debounce);
                    while let Ok(()) = trigger_rx.try_recv() {
                        deadline = Some(Instant::now() + debounce);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}

pub fn build_args(root: &Path) -> Vec<String> {
    vec![
        "build".to_string(),
        root.to_string_lossy().to_string(),
        "--stdout".to_string(),
    ]
}

pub fn parse_build_output(stdout: &str, root: &Path) -> Result<Index, String> {
    Index::from_json_str(stdout, root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn build_args_shape() {
        let root = PathBuf::from("/tmp/rg-root");
        let args = build_args(&root);
        assert_eq!(args, vec!["build".to_string(), "/tmp/rg-root".to_string(), "--stdout".to_string()]);
    }

    #[test]
    fn parse_minimal_json() {
        let root = PathBuf::from("/tmp/rg-root");
        let json = r#"{"sources":[],"symbols":[],"edges":[],"imports":[],"unresolved":[]}"#;
        let idx = parse_build_output(json, &root).expect("valid");
        assert_eq!(idx.symbols_by_id.len(), 0);
        let bad = parse_build_output("not json", &root);
        assert!(bad.is_err());
    }

    #[test]
    fn debounce_coalesces() {
        let dir = std::env::temp_dir().join(format!("rg-watch-debounce-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let count = dir.join("count.txt");
        let script = dir.join("build.sh");
        let json = r#"{"sources":[],"symbols":[],"edges":[],"imports":[],"unresolved":[]}"#;
        let content = format!(
            "#!/bin/sh
echo x >> {}
sleep 0.05
cat <<'EOF'
{}
EOF
",
            count.display(),
            json
        );
        fs::write(&script, content).unwrap();
        let mut perms = fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).unwrap();

        let debounce = Duration::from_millis(100);
        let watcher = Watcher::start(dir.clone(), Some(script.clone()), Index::empty(&dir), debounce);
        for _ in 0..5 {
            watcher.trigger();
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(600));
        let c = fs::read_to_string(&count).unwrap_or_default();
        let lines: Vec<&str> = c.lines().collect();
        assert_eq!(lines.len(), 1, "expected 1 build, got {}", lines.len());

        let mut got = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(r) = watcher.poll() {
                got = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        match got {
            Some(WatchResult::Rebuilt { .. }) => {}
            other => panic!("expected Rebuilt, got present={}", other.is_some()),
        }

        let fail_script = dir.join("fail.sh");
        fs::write(&fail_script, "#!/bin/sh
echo boom >&2
exit 1
").unwrap();
        let mut perms = fs::metadata(&fail_script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fail_script, perms).unwrap();

        let w2 = Watcher::start(dir.clone(), Some(fail_script), Index::empty(&dir), Duration::from_millis(50));
        w2.trigger();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut got_fail = None;
        while Instant::now() < deadline {
            if let Some(r) = w2.poll() {
                got_fail = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        match got_fail {
            Some(WatchResult::Failed { error }) => {
                assert!(!error.is_empty());
            }
            other => panic!("expected Failed, got present={}", other.is_some()),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
