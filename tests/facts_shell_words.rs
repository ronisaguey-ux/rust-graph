//! Words of a shell command: what a here-string, an option value and a path
//! hide from, or give to, the calls around them.
//!
//! Run with `cargo test --features "deep parser" --test facts_shell_words`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

#[track_caller]
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-shwords-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.sh"), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .args(reader)
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

/// `<<<"$list"` is a word, and no body opens behind it.
#[test]
fn a_here_string_hides_no_line_that_follows() {
    let body = "#!/bin/sh\nwork() { echo work; }\nwhile read line; do\n  echo x\ndone <<<\"$OTHER\"\n\nwork a\ncat <<\"END\"\nwork b\nEND\n";
    assert!(build("here", body, None).contains(r#""fallbacks":0"#));
    for reader in ["--lexer", "--deep"] {
        let graph = build("here", body, Some(reader));
        assert!(graph.contains(r#""callee":"a.sh:work","line":7"#), "{reader} hides the call:\n{graph}");
        assert!(!graph.contains(r#""callee":"a.sh:work","line":9"#), "{reader} reads the body:\n{graph}");
    }
}

/// The word behind `--color=never` is an argument of `grep`.
#[test]
fn a_value_of_an_option_is_no_command() {
    let body = "#!/bin/sh\nnever() { echo never; }\nx=$(xcrun otool -LX \"$b\" | grep --color=never @rpath/libswift | uniq -u)\nif [[ ($MAJOR -gt 15) || ($MAJOR -eq 15 && $MINOR -ge 2) ]]; then\n  never 1\nfi\n";
    assert!(build("option", body, None).contains(r#""fallbacks":0"#));
    for reader in ["--lexer", "--deep"] {
        let graph = build("option", body, Some(reader));
        assert!(graph.contains(r#""callee":"a.sh:never","line":5"#), "{reader} writes no call:\n{graph}");
        assert!(!graph.contains(r#""callee":"a.sh:never","line":3"#), "{reader} calls the value:\n{graph}");
    }
}

/// `s/\"//g` opens no string, so the text of the next one stays text.
#[test]
fn an_escaped_quote_opens_no_string() {
    let body = "#!/bin/sh\nfinding() { echo x; }\nrelease=$(curl https://a.b/c | sed s/\\\"tag_name\\\"://g | sed s/\\\"//g)\necho \"finding the latest\"\nfinding it\n";
    assert!(build("escaped", body, None).contains(r#""fallbacks":0"#));
    for reader in ["--lexer", "--deep"] {
        let graph = build("escaped", body, Some(reader));
        assert!(graph.contains(r#""callee":"a.sh:finding","line":5"#), "{reader} hides the call:\n{graph}");
        assert!(!graph.contains(r#""callee":"a.sh:finding","line":4"#), "{reader} calls the text:\n{graph}");
    }
}

/// `$guid.icns` is a value and the text after it.
#[test]
fn a_value_with_a_suffix_is_no_command() {
    let body = "#!/bin/sh\nif ! mv $guid.icns $2 >/dev/null 2>&1; then\n  echo \"no\"\nfi\n";
    assert!(build("suffix", body, None).contains(r#""fallbacks":0"#));
    let graph = build("suffix", body, Some("--lexer"));
    assert!(!graph.contains(r#"["guid.icns""#), "a call of the value:\n{graph}");
}

/// A backslash in `'\'` is a backslash; the one in `$'it\'s'` escapes.
#[test]
fn a_backslash_does_not_keep_a_single_quote_open() {
    let body = "#!/bin/sh\nshow() { echo x; }\ntr '\\' / <in\nshow 1\necho $'it\\'s' 'a\nshow \\'\nshow 2\n";
    assert!(build("single", body, None).contains(r#""fallbacks":0"#));
    for reader in ["--lexer", "--deep"] {
        let graph = build("single", body, Some(reader));
        for line in [4, 7] {
            let call = format!(r#""callee":"a.sh:show","line":{line}"#);
            assert!(graph.contains(&call), "{reader} hides line {line}:\n{graph}");
        }
        if reader == "--lexer" {
            assert!(!graph.contains(r#""callee":"a.sh:show","line":6"#), "the text is called:\n{graph}");
        }
    }
}

/// `cat <<'EOF' |`: the pipe goes on behind the body.
#[test]
fn a_pipe_goes_on_behind_a_heredoc() {
    for (name, joint) in [("pipe", "|"), ("and", "&&")] {
        let body = format!("#!/bin/sh\nshow() {{ echo x; }}\ncat <<'EOF' {joint}\nshow text\nEOF\nshow 1\nshow 2\n");
        let audited = build(name, &body, None);
        assert!(audited.contains(r#""fallbacks":0"#), "{audited}");
        assert!(audited.contains(r#""recoveries":0"#), "{audited}");
        let graph = build(name, &body, Some("--deep"));
        for line in [6, 7] {
            let call = format!(r#""callee":"a.sh:show","line":{line}"#);
            assert!(graph.contains(&call), "line {line} is hidden:\n{graph}");
        }
        assert!(!graph.contains(r#""callee":"a.sh:show","line":4"#), "the body is called:\n{graph}");
    }
}
