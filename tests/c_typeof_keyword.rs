//! GNU `__typeof` / `__typeof__` are type operators, not function calls.
//!
//! Regression test for the assembly corpus C fallback cluster (`sem.h`,
//! `msgctl.c`, `shmctl.c`, and `unwind-link.h`).

#[cfg(all(feature = "deep", feature = "parser"))]
mod tests {
    use std::fs;
    use std::process::Command;

    fn run_audit(name: &str, files: &[(&str, &str)]) -> (String, String) {
        let dir = std::env::temp_dir().join(format!(
            "rust-graph-c-typeof-{}-{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (rel, body) in files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, body).unwrap();
        }
        let bin = env!("CARGO_BIN_EXE_rust-graph");
        let output = Command::new(bin)
            .args(["build", dir.to_str().unwrap(), "--no-cache"])
            .env("RG_AUDIT", "1")
            .env("RG_LOSSES", "1")
            .output()
            .unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(
            output.status.success(),
            "exit {:?}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    #[test]
    fn gnu_typeof_forms_do_not_trigger_fallback_losses() {
        let (_, stderr) = run_audit(
            "forms",
            &[
                (
                    "decl.h",
                    "extern int op(int x);\n__typeof__ (op) my_op;\n",
                ),
                (
                    "cast.c",
                    "extern int helper(void *p);\n\
                     int wrap(void *buf) {\n\
                         void *arg = 0;\n\
                         arg = (__typeof__ (arg)) buf;\n\
                         return helper(arg);\n\
                     }\n",
                ),
                (
                    "fields.h",
                    "struct link {\n\
                         __typeof (fn_a) *ptr_fn_a;\n\
                         __typeof (fn_b) *ptr_fn_b;\n\
                         __typeof (fn_c) *ptr_fn_c;\n\
                     };\n",
                ),
            ],
        );
        let losses: Vec<&str> = stderr
            .lines()
            .filter(|l| l.starts_with("loss\t"))
            .collect();
        assert!(losses.is_empty(), "unexpected losses:\n{}", losses.join("\n"));
        assert!(
            stderr.contains("0 fallbacks"),
            "expected 0 fallbacks, got:\n{stderr}"
        );
    }

    #[test]
    fn real_call_next_to_typeof_cast_is_still_recorded() {
        let dir = std::env::temp_dir().join(format!(
            "rust-graph-c-typeof-call-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("call.c"),
            "extern int helper(void *p);\n\
             int wrap(void *buf) {\n\
                 void *arg = 0;\n\
                 arg = (__typeof__ (arg)) buf;\n\
                 return helper(arg);\n\
             }\n",
        )
        .unwrap();
        let bin = env!("CARGO_BIN_EXE_rust-graph");
        let output = Command::new(bin)
            .args(["build", dir.to_str().unwrap(), "--no-cache", "--stdout"])
            .output()
            .unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("\"helper\""), "expected call to helper in:\n{stdout}");
    }
}
