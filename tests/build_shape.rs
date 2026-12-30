//! The default build stays free of third-party code, whatever the features add.

use std::fs;

/// One package from Cargo.lock: its name, whether it comes from a registry,
/// and the names it depends on.
struct LockedPackage {
    name: String,
    registry: bool,
    dependencies: Vec<String>,
}

fn locked_packages(lock: &str) -> Vec<LockedPackage> {
    let mut packages = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let mut name = String::new();
        let mut registry = false;
        let mut dependencies = Vec::new();
        let mut in_dependencies = false;
        for line in block.lines() {
            let line = line.trim();
            if in_dependencies {
                if line == "]" {
                    in_dependencies = false;
                } else if let Some(dep) = line.trim_matches(|c| c == '"' || c == ',').split_whitespace().next() {
                    dependencies.push(dep.to_string());
                }
                continue;
            }
            if let Some(value) = line.strip_prefix("name = ") {
                name = value.trim_matches('"').to_string();
            } else if line.starts_with("source = ") {
                registry = true;
            } else if line == "dependencies = [" {
                in_dependencies = true;
            }
        }
        packages.push(LockedPackage { name, registry, dependencies });
    }
    packages
}

#[test]
fn the_default_package_dependency_closure_has_no_registry_crates() {
    // The workspace also holds crates with their own third-party dependencies
    // (rust-graph-lsp), so Cargo.lock legitimately names registry crates. The
    // invariant is about this package: whatever rust-graph builds by default
    // must be path crates only, even though the lockfile lists every member.
    let lock = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
    let packages = locked_packages(&lock);
    let mut pending = vec!["rust-graph".to_string()];
    let mut seen = std::collections::BTreeSet::new();
    let mut third_party = Vec::new();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let package = packages
            .iter()
            .find(|package| package.name == name)
            .unwrap_or_else(|| panic!("{name} is missing from Cargo.lock"));
        if package.registry {
            third_party.push(name.clone());
        }
        pending.extend(package.dependencies.iter().cloned());
    }
    assert!(third_party.is_empty(), "rust-graph's dependency closure reaches registry crates: {third_party:?}\n{lock}");
}

#[test]
fn the_grammar_crate_adds_no_dependencies() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/crates/rust-graph-deep/Cargo.toml");
    let manifest = fs::read_to_string(path).unwrap();
    let (_, after_deps) = manifest.split_once("[dependencies]").unwrap();
    // Stop at the next table header: [dev-dependencies] is a different table, and
    // its comment lines are prose, not dependency declarations.
    let dependencies = after_deps.split("\n[").next().unwrap();
    // The macro compiles grammars with our own table generator, so it depends on
    // a workspace crate. What must never appear is third-party code: every
    // dependency has to be a path inside this repository.
    for line in dependencies
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        assert!(
            line.contains("path = "),
            "third-party dependency in the grammar crates: {line}\n{manifest}"
        );
    }
}
