//! Scala import and cross-file call resolution tests across both the lexer
//! and CST (`--deep`) readers.

use std::process::Command;

fn readers() -> &'static [&'static str] {
    if cfg!(all(feature = "deep", feature = "parser")) {
        &["--lexer", "--deep"]
    } else {
        &["--lexer"]
    }
}

fn build_dir(dir: &std::path::Path, reader: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("rust-graph runs");
    assert!(
        out.status.success(),
        "{reader} failed with {}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 graph output")
}

#[test]
fn scala_imports_resolve_multi_type_wildcard_nested_and_package_objects() {
    for reader in readers() {
        let dir = std::env::temp_dir().join(format!(
            "rg-scala-resolve-{}-{}",
            std::process::id(),
            reader.trim_start_matches('-')
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/main/scala/demo/core")).unwrap();
        std::fs::create_dir_all(dir.join("src/main/scala/demo/util")).unwrap();
        std::fs::create_dir_all(dir.join("src/main/scala/demo/app")).unwrap();

        // Multi-type .scala file: FiniteDuration lives inside Duration.scala
        std::fs::write(
            dir.join("src/main/scala/demo/core/Duration.scala"),
            "package demo.core\nclass Duration {\n  def millis(): Long = 1L\n}\nclass FiniteDuration extends Duration {\n  def toSeconds(): Long = 1L\n}\n",
        )
        .unwrap();

        // Nested type / member inside an object
        std::fs::write(
            dir.join("src/main/scala/demo/core/Stepper.scala"),
            "package demo.core\nobject Stepper {\n  trait EfficientSplit {\n    def split(): Int = 1\n  }\n  def make(): Int = 42\n}\n",
        )
        .unwrap();

        // Package object in package.scala
        std::fs::write(
            dir.join("src/main/scala/demo/util/package.scala"),
            "package demo\npackage object util {\n  def formatName(s: String): String = s\n}\n",
        )
        .unwrap();

        // Same-package sibling object for relative wildcard import
        std::fs::write(
            dir.join("src/main/scala/demo/app/Helpers.scala"),
            "package demo.app\nobject Helpers {\n  def assist(x: Int): Int = x + 1\n}\n",
        )
        .unwrap();

        // Consumer exercising all Scala import forms and cross-file calls
        std::fs::write(
            dir.join("src/main/scala/demo/app/Main.scala"),
            concat!(
                "package demo.app\n",
                "import demo.core.{Duration, FiniteDuration}\n",
                "import demo.core.Stepper.EfficientSplit\n",
                "import _root_.demo.core.Stepper._\n",
                "import demo.util._\n",
                "import demo.util.formatName\n",
                "import Helpers._\n",
                "object Main {\n",
                "  def run(): Long = {\n",
                "    val d: FiniteDuration = new FiniteDuration()\n",
                "    val a = formatName(\"ok\")\n",
                "    d.toSeconds()\n",
                "  }\n",
                "}\n",
            ),
        )
        .unwrap();

        let graph = build_dir(&dir, reader);
        let _ = std::fs::remove_dir_all(&dir);

        let import_lines: Vec<&str> = graph.lines().filter(|l| l.contains("\"module\":")).collect();
        let edge_lines: Vec<&str> = graph.lines().filter(|l| l.contains("\"caller\":")).collect();
        let imports_joined = import_lines.join("\n");
        let edges_joined = edge_lines.join("\n");

        // 1. Multi-type file: FiniteDuration resolves to Duration.scala
        assert!(
            import_lines.iter().any(|l| {
                l.contains("FiniteDuration")
                    && l.contains(r#""target":"src/main/scala/demo/core/Duration.scala""#)
            }),
            "{reader}: expected FiniteDuration -> Duration.scala in:\n{imports_joined}"
        );

        // 2. Nested type: demo.core.Stepper.EfficientSplit resolves to Stepper.scala
        assert!(
            import_lines.iter().any(|l| {
                l.contains("Stepper")
                    && l.contains("EfficientSplit")
                    && l.contains(r#""target":"src/main/scala/demo/core/Stepper.scala""#)
            }),
            "{reader}: expected Stepper.EfficientSplit -> Stepper.scala in:\n{imports_joined}"
        );

        // 3. _root_ + wildcard import resolves to Stepper.scala
        assert!(
            import_lines.iter().any(|l| {
                l.contains("_root_.demo.core.Stepper")
                    && l.contains(r#""target":"src/main/scala/demo/core/Stepper.scala""#)
            }),
            "{reader}: expected _root_.demo.core.Stepper._ -> Stepper.scala in:\n{imports_joined}"
        );

        // 4. Package object: demo.util._ resolves to demo/util/package.scala
        assert!(
            import_lines.iter().any(|l| {
                l.contains("demo.util")
                    && l.contains(r#""target":"src/main/scala/demo/util/package.scala""#)
            }),
            "{reader}: expected demo.util._ -> package.scala in:\n{imports_joined}"
        );

        // 5. Same-package relative wildcard import resolves to Helpers.scala
        assert!(
            import_lines.iter().any(|l| {
                l.contains("Helpers")
                    && l.contains(r#""target":"src/main/scala/demo/app/Helpers.scala""#)
            }),
            "{reader}: expected Helpers._ -> Helpers.scala in:\n{imports_joined}"
        );

        // 6. Cross-file calls resolve through the resolved Scala imports
        assert!(
            edges_joined.contains("src/main/scala/demo/core/Duration.scala:FiniteDuration.toSeconds"),
            "{reader}: expected typed-variable call to FiniteDuration.toSeconds in:\n{edges_joined}"
        );
        assert!(
            edges_joined.contains("src/main/scala/demo/util/package.scala:formatName"),
            "{reader}: expected imported call to package object formatName in:\n{edges_joined}"
        );
    }
}
