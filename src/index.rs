//! The only thing held in memory for the whole tree: paths and a compact row
//! per symbol. Everything else stays in the pack and is read a file at a time.

use std::collections::HashMap;

use crate::facts::{Facts, IMPORT_MODULE, IMPORT_STAR, KIND_CLASS, KIND_MODULE};

pub fn hash(text: &str) -> u64 {
    let mut value = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.bytes() {
        value = (value ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    value
}

#[derive(Clone, Copy)]
pub struct Row {
    pub name: u64,
    pub owner: u64,
    pub file: u32,
    pub line: u32,
    pub key_at: u32,
    pub key_len: u16,
    pub kind: u8,
    /// Number of parameters a function declares: Erlang names a function by
    /// its name and arity, so two definitions of one name are different rows.
    pub arity: u16,
    /// `VIS_PUBLIC`, `VIS_PROTECTED` or `VIS_PRIVATE`: a glob import only
    /// brings in what the importing module may see.
    pub visibility: u8,
}

/// Languages whose files can call each other.
pub fn family(tag: &str) -> u8 {
    match tag {
        "C" | "CPP" | "OBJC" => 1,
        "JS" | "TS" => 2,
        "JAVA" | "KT" | "SCALA" | "GROOVY" => 3,
        // One number per language. A hash of the tag gave Elixir the number of
        // COBOL and Swift that of Java, so a call could bind in the other one.
        other => LONERS.iter().position(|lone| *lone == other).map_or(u8::MAX, |at| 16 + at as u8),
    }
}

/// The tags of languages that call only their own files.
const LONERS: [&str; 35] = [
    "AWK", "CLJ", "COBOL", "CR", "CS", "D", "DART", "ELM", "ERL", "EX", "F90", "FS", "GO", "HS", "JL", "JSON", "LUA", "M",
    "ML", "NIM", "PAS", "PHP", "PL", "PS1", "PY", "R", "RB", "RS", "SH", "SOL", "SQL", "SWIFT", "TCL", "VB", "ZIG",
];

/// Where the tree names one thing at its top level.
#[derive(Clone, Copy, Default)]
pub struct Holders<'a> {
    /// The rows that declare it, in file order.
    rows: &'a [u32],
    /// The files that bind it by an import, each behind the name.
    bound: &'a [(u32, u32)],
}

impl Holders<'_> {
    /// Whether an import of `file` may bind the name: `false` is certain.
    pub fn may_bind(&self, file: u32) -> bool {
        self.bound.binary_search_by_key(&file, |entry| entry.1).is_ok()
    }
}

#[derive(Default)]
pub struct Index {
    pub paths: Vec<String>,
    pub families: Vec<u8>,
    /// File ids by the last component of their module path.
    stems: HashMap<u64, Vec<u32>>,
    keys: String,
    rows: Vec<Row>,
    /// Row numbers sorted by name, for tree-wide lookups: of one name the
    /// top-level rows come first, in file order.
    by_name: Vec<u32>,
    /// `(name, file)` for each name that a file binds by an import, sorted. The
    /// name is the low half of its hash: a chance match costs a look at the
    /// imports of the file and changes no answer.
    bound: Vec<(u32, u32)>,
    /// First row of each file; rows are appended file by file.
    file_start: Vec<u32>,
    /// Row numbers within each file's range, sorted by name and then row, so a
    /// lookup in one file is a binary search rather than a scan of the file.
    /// Ties keep file order, so the first match is the row a scan finds first.
    by_file_name: Vec<u32>,
    /// File ids sorted by path, so asking which file a path is costs a binary
    /// search instead of a scan of every path for every file.
    by_path: Vec<u32>,
    /// `(file, owner_hash)` for Visual Basic `Module` declarations whose public
    /// members are callable bare across VB files, sorted for binary search.
    vb_modules: Vec<(u32, u64)>,
}

fn stem_of(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    if matches!(stem, "__init__" | "index" | "mod" | "lib" | "main") || matches!(file, "package.d" | "package.scala" | "init.lua") {
        let mut parts = path.rsplit('/');
        parts.next();
        return parts.next().unwrap_or(stem);
    }
    stem
}

impl Index {
    pub fn add_file(&mut self, path: &str, facts: &Facts) {
        let file = self.paths.len() as u32;
        self.paths.push(path.to_string());
        self.families.push(family(&facts.tag));
        self.stems.entry(hash(stem_of(path))).or_default().push(file);
        let plain = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or("");
        if plain != stem_of(path) {
            self.stems.entry(hash(plain)).or_default().push(file);
        }
        self.file_start.push(self.rows.len() as u32);
        let named = facts.imports.iter().filter(|import| import.kind == IMPORT_MODULE);
        self.bound.extend(named.map(|import| (hash(&import.alias) as u32, file)));
        if facts.tag == "VB" {
            for (var, _) in &facts.vars {
                if let Some(module) = var.strip_prefix("module ") {
                    self.vb_modules.push((file, hash(module)));
                }
            }
        }
        for symbol in &facts.symbols {
            if symbol.kind == KIND_MODULE {
                continue;
            }
            let key_at = self.keys.len() as u32;
            self.keys.push_str(&symbol.key);
            self.rows.push(Row {
                name: hash(&symbol.name),
                owner: if symbol.owner.is_empty() { 0 } else { hash(&symbol.owner) },
                file,
                line: symbol.line,
                key_at,
                key_len: symbol.key.len().min(u16::MAX as usize) as u16,
                kind: symbol.kind,
                arity: symbol.params.len().min(u16::MAX as usize) as u16,
                visibility: symbol.visibility,
            });
        }
    }

    pub fn seal(&mut self) {
        self.file_start.push(self.rows.len() as u32);
        self.by_name = (0..self.rows.len() as u32).collect();
        let rows = &self.rows;
        self.by_name.sort_unstable_by_key(|row| (rows[*row as usize].name, rows[*row as usize].owner != 0, *row));
        self.by_file_name = (0..self.rows.len() as u32).collect();
        for pair in self.file_start.windows(2) {
            let range = pair[0] as usize..pair[1] as usize;
            self.by_file_name[range].sort_unstable_by_key(|row| (rows[*row as usize].name, *row));
        }
        self.by_path = (0..self.paths.len() as u32).collect();
        let paths = &self.paths;
        self.by_path.sort_unstable_by_key(|file| (paths[*file as usize].as_str(), *file));
        self.keys.shrink_to_fit();
        self.bound.sort_unstable();
        self.bound.dedup();
        self.bound.shrink_to_fit();
        self.vb_modules.sort_unstable();
        self.vb_modules.dedup();
        self.vb_modules.shrink_to_fit();
    }

    /// Whether any Visual Basic `Module` was indexed in the tree.
    pub fn has_vb_modules(&self) -> bool {
        !self.vb_modules.is_empty()
    }

    /// Whether `owner` in `file` was declared as a public Visual Basic `Module`.
    pub fn is_vb_module(&self, file: u32, owner: u64) -> bool {
        self.vb_modules.binary_search(&(file, owner)).is_ok()
    }

    /// Owned rows (`owner != 0`) with `name`, in row order.
    pub fn members_named(&self, name: u64) -> impl Iterator<Item = Row> + '_ {
        let start = self.by_name.partition_point(|row| {
            let r = &self.rows[*row as usize];
            (r.name, r.owner != 0) < (name, true)
        });
        self.by_name[start..]
            .iter()
            .map(|row| self.rows[*row as usize])
            .take_while(move |row| row.name == name && row.owner != 0)
    }

    pub fn key(&self, row: &Row) -> &str {
        let start = row.key_at as usize;
        &self.keys[start..start + row.key_len as usize]
    }

    pub fn id(&self, row: &Row) -> String {
        format!("{}:{}", self.paths[row.file as usize], self.key(row))
    }

    /// Hash of the last dotted segment of a row's key, when the key has a dot:
    /// what `id(row).rsplit('.').next()` names, without allocating the id.
    pub fn key_tail_hash(&self, row: &Row) -> Option<u64> {
        self.key(row).rsplit_once('.').map(|(_, tail)| hash(tail))
    }

    /// The file at exactly `path`, if the tree has one.
    pub fn file_at(&self, path: &str) -> Option<u32> {
        let first = self.by_path.partition_point(|file| self.paths[*file as usize].as_str() < path);
        self.by_path.get(first).copied().filter(|file| self.paths[*file as usize] == path)
    }

    pub fn rows_in(&self, file: u32) -> &[Row] {
        let start = self.file_start[file as usize] as usize;
        let end = self.file_start[file as usize + 1] as usize;
        &self.rows[start..end]
    }

    /// The rows of a file named `name`, in file order. The resolver asks this
    /// once per call site, so a scan of the file here made a file of N
    /// functions that each call something cost N squared.
    pub fn named_in(&self, file: u32, name: u64) -> impl Iterator<Item = &Row> {
        let start = self.file_start[file as usize] as usize;
        let end = self.file_start[file as usize + 1] as usize;
        let sorted = &self.by_file_name[start..end];
        let first = sorted.partition_point(|row| self.rows[*row as usize].name < name);
        sorted[first..].iter().map(|row| &self.rows[*row as usize]).take_while(move |row| row.name == name)
    }

    /// Top-level definitions of `name` in a file, functions before classes.
    pub fn top_level(&self, file: u32, name: u64) -> Option<Row> {
        self.named_in(file, name)
            .find(|row| row.owner == 0 && row.kind != KIND_CLASS)
            .or_else(|| self.named_in(file, name).find(|row| row.owner == 0))
            .copied()
    }

    pub fn member(&self, file: u32, owner: u64, name: u64) -> Option<Row> {
        self.named_in(file, name).find(|row| row.owner == owner).copied()
    }

    pub fn class_in(&self, file: u32, name: u64) -> bool {
        self.named_in(file, name).any(|row| row.kind == KIND_CLASS)
    }

    /// Every top-level definition of `name` across the tree, in file order.
    pub fn named(&self, name: u64) -> Vec<Row> {
        let start = self.by_name.partition_point(|row| self.rows[*row as usize].name < name);
        self.by_name[start..]
            .iter()
            .map(|row| self.rows[*row as usize])
            .take_while(|row| row.name == name && row.owner == 0)
            .collect()
    }

    /// The files that declare `name` at their top level or bind it by an import.
    /// If there are none, no chain of imports leads to it.
    pub fn holders(&self, name: u64) -> Option<Holders<'_>> {
        let short = name as u32;
        let declares = |at: &u32| {
            let row = &self.rows[*at as usize];
            row.name == name && row.owner == 0
        };
        let rows = &self.by_name[self.by_name.partition_point(|at| self.rows[*at as usize].name < name)..];
        let bound = &self.bound[self.bound.partition_point(|entry| entry.0 < short)..];
        if !rows.first().is_some_and(declares) && bound.first().is_none_or(|entry| entry.0 != short) {
            return None;
        }
        let rows = &rows[..rows.partition_point(declares)];
        Some(Holders { rows, bound: &bound[..bound.partition_point(|entry| entry.0 == short)] })
    }

    /// `top_level` for the name that `holders` were asked for. A search through
    /// the imports asks it of every file it comes by, most of which have no such
    /// name: that takes a look at the few that do.
    pub fn held(&self, holders: Holders<'_>, file: u32) -> Option<Row> {
        let (start, end) = (self.file_start[file as usize], self.file_start[file as usize + 1]);
        let rows = &holders.rows[holders.rows.partition_point(|at| *at < start)..];
        let mut rows = rows.iter().take_while(|at| **at < end).map(|at| self.rows[*at as usize]);
        let first = rows.next()?;
        if first.kind != KIND_CLASS {
            return Some(first);
        }
        rows.find(|row| row.kind != KIND_CLASS).or(Some(first))
    }

    pub fn candidates(&self, stem: &str) -> &[u32] {
        self.stems.get(&hash(stem)).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{Import, Symbol, KIND_FUNCTION};

    fn file(symbols: &[(&str, &str, &str, u8)]) -> Facts {
        let mut facts = Facts::default();
        for (key, name, owner, kind) in symbols {
            facts.symbols.push(Symbol {
                key: key.to_string(),
                name: name.to_string(),
                owner: owner.to_string(),
                kind: *kind,
                ..Symbol::default()
            });
        }
        facts
    }

    #[test]
    fn a_lookup_in_a_file_finds_the_row_a_scan_finds_first() {
        let mut index = Index::default();
        index.add_file("a.py", &file(&[
            ("z", "z", "", KIND_FUNCTION),
            ("A", "A", "", KIND_CLASS),
            ("A.run", "run", "A", KIND_FUNCTION),
            ("run", "run", "", KIND_FUNCTION),
            ("A#2", "A", "", KIND_FUNCTION),
            ("run#2", "run", "", KIND_FUNCTION),
        ]));
        index.add_file("b.py", &file(&[("run", "run", "", KIND_CLASS)]));
        index.seal();
        let key = |row: Option<Row>| row.map(|row| index.id(&row));
        assert_eq!(key(index.top_level(0, hash("run"))), Some("a.py:run".into()));
        assert_eq!(key(index.top_level(0, hash("A"))), Some("a.py:A#2".into()));
        assert_eq!(key(index.top_level(1, hash("run"))), Some("b.py:run".into()));
        assert_eq!(key(index.top_level(0, hash("missing"))), None);
        assert_eq!(key(index.member(0, hash("A"), hash("run"))), Some("a.py:A.run".into()));
        assert_eq!(key(index.member(1, hash("A"), hash("run"))), None);
        assert!(index.class_in(0, hash("A")));
        assert!(!index.class_in(0, hash("run")));
        assert!(index.class_in(1, hash("run")));
    }

    #[test]
    fn the_holders_of_a_name_are_the_files_that_declare_or_bind_it() {
        let import = |alias: &str, kind: u8| Import { module: "./a".into(), alias: alias.into(), kind, ..Import::default() };
        let mut index = Index::default();
        index.add_file("a.js", &file(&[
            ("A.run", "run", "A", KIND_FUNCTION),
            ("run", "run", "", KIND_CLASS),
            ("run#2", "run", "", KIND_FUNCTION),
        ]));
        let binds = vec![import("run", 0), import("star", IMPORT_STAR)];
        index.add_file("b.js", &Facts { imports: binds, ..file(&[("other", "other", "", KIND_FUNCTION)]) });
        index.add_file("c.js", &file(&[("C.run", "run", "C", KIND_FUNCTION), ("C.only", "only", "C", KIND_FUNCTION)]));
        index.add_file("d.js", &file(&[("run", "run", "", KIND_CLASS)]));
        index.seal();
        let run = index.holders(hash("run")).unwrap();
        let id = |row: Option<Row>| row.map(|row| index.id(&row));
        assert_eq!(id(index.held(run, 0)), Some("a.js:run#2".into()));
        for file in 0..4 {
            assert_eq!(id(index.held(run, file)), id(index.top_level(file, hash("run"))), "file {file}");
            assert_eq!(run.may_bind(file), file == 1, "file {file}");
        }
        // No import leads to a member, and a star binds no name.
        for name in ["only", "star", "missing"] {
            assert!(index.holders(hash(name)).is_none(), "{name}");
        }
    }
}
