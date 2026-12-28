//! Shell references: a sourced file, a command variable, and the words that
//! name a function.
//!
//! `source ./lib.sh` and `. ./lib.sh` reference the file, and its functions
//! become importable: a call to `build` in the sourcing script resolves to
//! `lib.sh:build` through the star import the statement writes. `cmd=build;
//! $cmd` dispatches to `build`, and `"$@"` forwards arguments without naming
//! a function. `export -f f`, `declare -f f` and `trap f EXIT` reference `f`,
//! and `$(f)` is a call as it always was.
//!
//! The negatives are the boundary: a `source` written inside a string is
//! text, not a reference, and `$undefined_cmd` names nothing when no
//! assignment gives it a command.
//!
//! Run with `cargo test --features "deep parser" --test facts_shell_refs`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-shrefs-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let target = dir.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", "--deep"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A call edge from `caller` to `callee` written on `line`.
fn edge(json: &str, caller: &str, callee: &str, line: u32) -> bool {
    let needle = format!("\"caller\":\"{caller}\",\"callee\":\"{callee}\",\"line\":{line}");
    json.lines().any(|row| row.contains(&needle) && row.contains("\"kind\":\"call\""))
}

fn no_edge_to(json: &str, callee: &str) -> bool {
    let needle = format!("\"callee\":\"{callee}\"");
    !json.lines().any(|row| row.contains(&needle) && row.contains("\"kind\":\"call\""))
}

const LIB: &str = "build() { echo build; }\ndeploy() { echo deploy; }\n";

#[test]
fn a_sourced_file_makes_its_functions_importable() {
    let tree = Tree::new(
        "source",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source ./lib.sh\nbuild\ndeploy\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), "source did not reference build");
    assert!(edge(&json, "main.sh:<module>", "lib.sh:deploy", 3), "source did not reference deploy");
}

#[test]
fn a_dot_source_with_a_path_is_the_same_reference() {
    let tree = Tree::new(
        "dot",
        &[
            ("lib.sh", LIB),
            ("main.sh", ". ./lib.sh\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), ". did not reference build");
}

#[test]
fn a_command_variable_dispatches_to_the_function() {
    let tree = Tree::new(
        "dispatch",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source ./lib.sh\ncmd=build\n$cmd\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 3), "$cmd did not dispatch to build");
}

#[test]
fn argument_forwarding_names_no_function() {
    let tree = Tree::new("forward", &[("main.sh", "forward() { \"$@\"; }\n")]);
    let json = tree.json();
    assert!(no_edge_to(&json, "@"), "\"$@\" was recorded as a reference");
}

#[test]
fn export_declare_and_trap_reference_the_function() {
    let tree = Tree::new(
        "words",
        &[("main.sh", "f() { :; }\nexport -f f\ndeclare -f f\ntrap f EXIT\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 2), "export -f did not reference f");
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 3), "declare -f did not reference f");
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 4), "trap did not reference f");
}

#[test]
fn command_substitution_is_a_call() {
    let tree = Tree::new(
        "substitution",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source ./lib.sh\nx=$(build)\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), "$(build) was not a call");
}

#[test]
fn a_source_inside_a_string_is_not_a_reference() {
    let tree = Tree::new("string", &[("main.sh", "echo \"source ./lib.sh\"\n")]);
    let json = tree.json();
    assert!(!json.contains("\"module\":\"./lib.sh\""), "a string was read as a source statement");
    assert!(!json.contains("\"module\":\"lib.sh\""), "a string was read as a source statement");
}

#[test]
fn an_undefined_command_variable_names_nothing() {
    let tree = Tree::new("undefined", &[("main.sh", "$undefined_cmd\n")]);
    let json = tree.json();
    assert!(no_edge_to(&json, "undefined_cmd"), "$undefined_cmd produced an edge");
}

#[test]
fn a_wrapped_word_is_a_command() {
    // Wrappers run the word after them: find's -exec, xargs, sudo, timeout's
    // duration, env's assignments, and a quoted word in command position.
    let tree = Tree::new(
        "wrapped",
        &[(
            "main.sh",
            "helper() { :; }\nfind . -type f -exec helper {} \\;\nxargs helper\nsudo helper\ntimeout 5 helper\nenv FOO=1 helper\n\"helper\"\n",
        )],
    );
    let json = tree.json();
    for line in [2, 3, 4, 5, 6, 7] {
        assert!(edge(&json, "main.sh:<module>", "main.sh:helper", line), "line {line} did not reference helper");
    }
}

#[test]
fn a_function_defined_after_use_still_resolves() {
    // The call is written first; the declaration later in the file is what it
    // names. Resolution is over the whole file, not only what came before.
    let tree = Tree::new("later", &[("main.sh", "helper\nhelper() { :; }\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:helper", 1), "a later definition did not resolve");
}

#[test]
fn an_argument_is_not_a_command() {
    let tree = Tree::new("argument", &[("main.sh", "helper() { :; }\necho helper\n")]);
    let json = tree.json();
    assert!(!edge(&json, "main.sh:<module>", "main.sh:helper", 2), "echo helper referenced helper");
}

#[test]
fn an_unquoted_heredoc_body_is_shell() {
    let tree = Tree::new("heredoc", &[("main.sh", "cat <<EOF\nbuild\nEOF\nbuild() { :; }\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "heredoc body did not reference build");
}

#[test]
fn a_quoted_heredoc_body_is_text() {
    let tree = Tree::new("heredoc-quoted", &[("main.sh", "cat <<'EOF'\nbuild\nEOF\nbuild() { :; }\n")]);
    let json = tree.json();
    assert!(!edge(&json, "main.sh:<module>", "main.sh:build", 2), "quoted heredoc body referenced build");
}

#[test]
fn a_here_string_runs_its_substitution() {
    let tree = Tree::new("herestring", &[("main.sh", "build() { :; }\ncat <<< \"$(build)\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "here-string substitution was not a call");
}

#[test]
fn eval_of_a_literal_is_a_command_list() {
    let tree = Tree::new("eval", &[("main.sh", "build() { :; }\neval \"build --flag\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "eval literal did not reference build");
}

#[test]
fn an_interpreter_script_string_is_a_command_list() {
    let tree = Tree::new("bash-c", &[("main.sh", "build() { :; }\nbash -c \"build\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "bash -c literal did not reference build");
}

#[test]
fn eval_of_a_variable_is_not_guessed() {
    let tree = Tree::new("eval-var", &[("main.sh", "build() { :; }\neval \"$var\"\n")]);
    let json = tree.json();
    assert!(!edge(&json, "main.sh:<module>", "main.sh:build", 2), "eval of a variable guessed build");
}

#[test]
fn a_source_path_from_dirname_of_the_script_is_static() {
    let tree = Tree::new(
        "dirname",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source \"$(dirname \"$0\")/lib.sh\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), "dirname $0 target did not resolve");
}

#[test]
fn a_source_path_from_bash_source_is_static() {
    let tree = Tree::new(
        "bash-source",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source \"$(dirname \"${BASH_SOURCE[0]}\")/lib.sh\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), "BASH_SOURCE dirname target did not resolve");
}

#[test]
fn a_source_path_from_a_bash_source_suffix_strip_is_static() {
    let tree = Tree::new(
        "bash-source-strip",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source \"${BASH_SOURCE[0]%/*}/lib.sh\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:build", 2), "BASH_SOURCE strip target did not resolve");
}

#[test]
fn a_source_path_from_one_literal_variable_is_static() {
    let tree = Tree::new(
        "script-dir",
        &[
            ("scripts/lib.sh", LIB),
            ("main.sh", "SCRIPT_DIR=scripts\nsource \"$SCRIPT_DIR/lib.sh\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "scripts/lib.sh:build", 3), "SCRIPT_DIR target did not resolve");
}

#[test]
fn a_multiply_assigned_variable_is_not_guessed() {
    let tree = Tree::new(
        "multi",
        &[
            ("lib.sh", LIB),
            ("main.sh", "SCRIPT_DIR=a\nSCRIPT_DIR=b\nsource \"$SCRIPT_DIR/lib.sh\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(!json.contains("\"target\":\"lib.sh\""), "a multiply-assigned variable was guessed");
    assert!(!edge(&json, "main.sh:<module>", "lib.sh:build", 4), "a multiply-assigned variable produced an edge");
}

#[test]
fn a_positional_source_argument_is_not_a_reference() {
    let tree = Tree::new(
        "positional",
        &[
            ("lib.sh", LIB),
            ("main.sh", "source \"$1\"\nbuild\n"),
        ],
    );
    let json = tree.json();
    assert!(!json.contains("\"target\":\"lib.sh\""), "a positional argument was read as a path");
    assert!(!edge(&json, "main.sh:<module>", "lib.sh:build", 2), "a positional argument produced an edge");
}

#[test]
fn an_exported_function_of_a_sourced_file_resolves() {
    let tree = Tree::new(
        "exported",
        &[
            ("lib.sh", "helper() { :; }\nexport -f helper\n"),
            ("main.sh", "source ./lib.sh\nhelper\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:helper", 2), "export -f in the sourced file did not stay importable");
}

#[test]
fn a_plain_assignment_is_read_by_its_use() {
    let tree = Tree::new("var-read", &[("main.sh", "x=1\necho \"$x\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:x", 2), "$x did not read x");
}

#[test]
fn a_local_assignment_is_read_by_its_use() {
    let tree = Tree::new("var-local", &[("main.sh", "f() { local y=1; echo \"$y\"; }\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:f", "main.sh:f.y", 1), "$y did not read the local y");
}

#[test]
fn an_export_assignment_is_read_by_its_use() {
    let tree = Tree::new("var-export", &[("main.sh", "export z=1\necho \"$z\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:z", 2), "$z did not read the exported z");
}

#[test]
fn a_default_expansion_reads_the_variable() {
    let tree = Tree::new("var-default", &[("main.sh", "d=1\necho \"${d:-0}\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:d", 2), "default expansion did not read d");
}

#[test]
fn an_array_element_reads_the_array() {
    let tree = Tree::new("var-array", &[("main.sh", "arr=(1 2)\necho \"${arr[0]}\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:arr", 2), "array element did not read arr");
}

#[test]
fn an_unread_variable_stays_unreferenced() {
    let tree = Tree::new("var-unread", &[("main.sh", "unused=1\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:unused\""), "an unread variable was referenced");
}

#[test]
fn a_single_quoted_dollar_is_not_a_read() {
    let tree = Tree::new("var-single", &[("main.sh", "x=1\necho '$x'\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:x\""), "a single-quoted $x was read");
}

#[test]
fn a_positional_parameter_is_not_a_file_symbol() {
    let tree = Tree::new("var-positional", &[("main.sh", "f() { echo \"$1\" \"$@\" \"$?\" \"${#1}\"; }\n")]);
    let json = tree.json();
    for bad in ["main.sh:1", "main.sh:@", "main.sh:?"] {
        assert!(!json.contains(&format!("\"callee\":\"{bad}\"")), "positional {bad} was a file symbol");
    }
}

#[test]
fn a_local_variable_is_read_in_its_function() {
    let tree = Tree::new("local-read", &[("main.sh", "f() { local x=1; echo \"$x\"; }\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:f", "main.sh:f.x", 1), "$x did not read the local x of f");
}

#[test]
fn a_local_variable_does_not_link_across_functions() {
    let tree = Tree::new(
        "local-isolation",
        &[("main.sh", "f() { local x=1; :; }\ng() { echo \"$x\"; }\n")],
    );
    let json = tree.json();
    assert!(!json.contains("\"caller\":\"main.sh:g\",\"callee\":\"main.sh:f.x\""), "g read f's local x");
    assert!(!json.contains("\"callee\":\"main.sh:x\""), "a local leaked to file scope");
}

#[test]
fn a_for_loop_binds_its_variable() {
    let tree = Tree::new("for-var", &[("main.sh", "for f in a b; do echo \"${f}\"; done\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 1), "loop variable was not read");
}

#[test]
fn a_sourced_file_variable_resolves_in_the_sourcing_file() {
    let tree = Tree::new(
        "sourced-var",
        &[
            ("lib.sh", "export LIBVAR=1\n"),
            ("main.sh", "source ./lib.sh\necho \"$LIBVAR\"\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "lib.sh:LIBVAR", 2), "a sourced variable did not resolve");
}

#[test]
fn a_heredoc_string_defines_no_variable() {
    let tree = Tree::new("heredoc-var", &[("main.sh", "cat <<'EOF'\nlocal x=1\nEOF\necho \"$x\"\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:x\""), "a heredoc string defined x");
}

#[test]
fn an_undefined_variable_stays_unresolved() {
    let tree = Tree::new("undefined-var", &[("main.sh", "echo \"$undefined\"\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:undefined\""), "$undefined resolved");
}

#[test]
fn an_exported_read_of_an_unassigned_name_stays_unresolved() {
    let tree = Tree::new("export-unassigned", &[("main.sh", "declare -x CHILD_ONLY\necho \"$CHILD_ONLY\"\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:CHILD_ONLY\""), "an unassigned exported name resolved");
}

#[test]
fn a_command_substitution_runs_its_commands_without_leaking_assignments() {
    let tree = Tree::new(
        "subshell",
        &[("main.sh", "build() { :; }\nx=$(inner=1; build)\necho \"$inner\"\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "a call in $(...) did not resolve");
    assert!(!json.contains("\"callee\":\"main.sh:inner\""), "an assignment in $(...) leaked to the parent");
    assert!(!json.contains("\"name\":\"inner\""), "an assignment in $(...) defined a parent symbol");
}

#[test]
fn a_process_substitution_runs_its_command() {
    let tree = Tree::new("process-sub", &[("main.sh", "build() { :; }\ncat <(build)\ncat >(build)\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 2), "<(build) did not resolve");
    assert!(edge(&json, "main.sh:<module>", "main.sh:build", 3), ">(build) did not resolve");
}

#[test]
fn an_unquoted_heredoc_expands_and_reads_variables() {
    let tree = Tree::new("heredoc-expand", &[("main.sh", "x=1\ncat <<EOF\n$x\nEOF\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:x", 3), "$x in an unquoted heredoc did not read x");
}

#[test]
fn a_quoted_heredoc_reads_nothing() {
    let tree = Tree::new("heredoc-literal", &[("main.sh", "x=1\ncat <<'EOF'\n$x\nEOF\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:x\""), "$x in a quoted heredoc was read");
}

#[test]
fn an_undefined_substitution_invents_nothing() {
    let tree = Tree::new("sub-undefined", &[("main.sh", "x=$(undefined_cmd)\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:undefined_cmd\""), "$(undefined_cmd) resolved");
}

#[test]
fn a_comment_substitution_is_ignored() {
    let tree = Tree::new("comment-sub", &[("main.sh", "build() { :; }\n# $(build)\n")]);
    let json = tree.json();
    assert!(!edge(&json, "main.sh:<module>", "main.sh:build", 2), "a comment was read as a command");
}

#[test]
fn trap_references_the_handler_function() {
    let tree = Tree::new(
        "trap-fn",
        &[("main.sh", "cleanup() { :; }\non_sig() { :; }\ntrap cleanup EXIT\ntrap 'on_sig' INT\ntrap - HUP\ntrap '' TERM\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:cleanup", 3), "trap cleanup did not reference cleanup");
    assert!(edge(&json, "main.sh:<module>", "main.sh:on_sig", 4), "trap 'on_sig' did not reference on_sig");
    assert!(!json.contains("\"callee\":\"main.sh:HUP\""), "trap - referenced a signal");
    assert!(!json.contains("\"callee\":\"main.sh:TERM\""), "trap '' referenced a signal");
}

#[test]
fn xargs_references_the_function_it_runs() {
    let tree = Tree::new(
        "xargs-fn",
        &[("main.sh", "process() { :; }\nprintf x | xargs -n1 process\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:process", 2), "xargs did not reference process");
}

#[test]
fn an_array_is_one_symbol_read_once() {
    let tree = Tree::new(
        "array",
        &[("main.sh", "arr=(a b c)\narr+=(d)\necho \"${arr[0]}\" \"${arr[@]}\" \"${#arr[@]}\"\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:arr", 3), "an array expansion did not read arr");
    assert_eq!(json.matches("\"id\":\"main.sh:arr\"").count(), 1, "arr was declared more than once");
    assert_eq!(json.matches("\"callee\":\"main.sh:arr\"").count(), 1, "arr was read more than once on one line");
}

#[test]
fn an_associative_array_is_one_symbol() {
    let tree = Tree::new(
        "assoc",
        &[("main.sh", "declare -A m\nm[key]=v\necho \"${m[key]}\"\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:m", 3), "an associative element did not read m");
    assert_eq!(json.matches("\"id\":\"main.sh:m\"").count(), 1, "m was declared more than once");
    // The declaration alone is a symbol: a read before any element assignment
    // still names m.
    let declared = Tree::new("assoc-declare", &[("main.sh", "declare -A m\necho \"${m[key]}\"\n")]);
    assert!(edge(&declared.json(), "main.sh:<module>", "main.sh:m", 2), "declare -A did not define m");}

#[test]
fn an_unknown_trap_handler_invents_nothing() {
    let tree = Tree::new("trap-unknown", &[("main.sh", "trap 'unknown_fn' EXIT\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:unknown_fn\""), "an undeclared trap handler resolved");
}

#[test]
fn xargs_echo_invents_no_project_function() {
    let tree = Tree::new("xargs-echo", &[("main.sh", "xargs echo\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:echo\""), "xargs echo resolved to a project function");
}

#[test]
fn an_array_in_a_single_quoted_string_is_text() {
    let tree = Tree::new("array-text", &[("main.sh", "arr=(a b)\necho '$arr'\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:arr\""), "a single-quoted array name was read");
}

#[test]
fn set_a_sourcing_makes_the_env_file_variables_readable() {
    let tree = Tree::new(
        "set-a",
        &[
            ("env.sh", "KEY=value\n"),
            ("main.sh", "set -a\n. ./env.sh\nset +a\necho \"$KEY\"\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "env.sh:KEY", 4), "a sourced env variable did not resolve");
}

#[test]
fn eval_of_a_literal_command_resolves_it() {
    let tree = Tree::new("eval-literal", &[("main.sh", "run_it() { :; }\neval \"run_it\"\n")]);
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:run_it", 2), "eval of a literal did not resolve run_it");
}

#[test]
fn a_source_after_a_script_dir_cd_resolves_relative_to_it() {
    let tree = Tree::new(
        "cd-source",
        &[
            ("lib/x.sh", "xfn() { :; }\n"),
            ("proj/scripts/main.sh", "cd \"$(dirname \"$0\")/..\"\nsource ../lib/x.sh\nxfn\n"),
        ],
    );
    let json = tree.json();
    assert!(edge(&json, "proj/scripts/main.sh:<module>", "lib/x.sh:xfn", 3), "the cd-relative source did not resolve");
}

#[test]
fn declare_unset_and_readonly_name_a_function() {
    let tree = Tree::new(
        "func-words",
        &[("main.sh", "f() { :; }\ndeclare -f f\nunset -f f\nreadonly -f f\n")],
    );
    let json = tree.json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 2), "declare -f did not reference f");
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 3), "unset -f did not reference f");
    assert!(edge(&json, "main.sh:<module>", "main.sh:f", 4), "readonly -f did not reference f");
}

#[test]
fn eval_of_an_unknown_variable_invents_nothing() {
    let tree = Tree::new("eval-unknown", &[("main.sh", "eval \"$unknown\"\n")]);
    let json = tree.json();
    assert!(!json.contains("\"callee\":\"main.sh:unknown\""), "eval of an unknown variable resolved something");
}

#[test]
fn a_name_probe_is_not_a_call() {
    let tree = Tree::new(
        "probe",
        &[("main.sh", "nope() { :; }\ncommand -v nope\ntype -f nope\nhash nope\n")],
    );
    let json = tree.json();
    for line in [2, 3, 4] {
        assert!(!edge(&json, "main.sh:<module>", "main.sh:nope", line), "a probe created a call edge");
    }
}

#[test]
fn a_commented_source_is_ignored() {
    let tree = Tree::new(
        "commented-source",
        &[
            ("env.sh", "KEY=value\n"),
            ("main.sh", "# . ./env.sh\necho \"$KEY\"\n"),
        ],
    );
    let json = tree.json();
    assert!(!json.contains("\"target\":\"env.sh\""), "a commented source created an import");
    assert!(!json.contains("\"callee\":\"env.sh:KEY\""), "a commented source resolved a variable");
}

#[test]
fn a_redirect_in_backticks_hides_no_later_command() {
    let body = "first() { a=\"`run 2>/dev/null`\"; }\nb=`run | sed 's/x(y)//'`\nfirst\n";
    let json = Tree::new("backtick", &[("main.sh", body)]).json();
    assert!(edge(&json, "main.sh:<module>", "main.sh:first", 3), "the call of line 3 is lost:\n{json}");
}
