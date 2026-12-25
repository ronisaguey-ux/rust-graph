//! The only thing held in memory for the whole tree: paths and a compact row
//! per symbol. Everything else stays in the pack and is read a file at a time.

use std::collections::HashMap;

use crate::facts::{Facts, KIND_CLASS, KIND_MODULE};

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
    pub key_at: u32,
    pub key_len: u16,
    pub kind: u8,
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
        other => 16u8.wrapping_add(other.bytes().fold(0, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte))),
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
    /// Row numbers sorted by name, for tree-wide lookups.
    by_name: Vec<u32>,
    /// First row of each file; rows are appended file by file.
    file_start: Vec<u32>,
    /// Row numbers within each file's range, sorted by name and then row, so a
    /// lookup in one file is a binary search rather than a scan of the file.
    /// Ties keep file order, so the first match is the row a scan finds first.
    by_file_name: Vec<u32>,
}

fn stem_of(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    if matches!(stem, "__init__" | "index" | "mod" | "lib" | "main") || matches!(file, "package.d" | "init.lua") {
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
                key_at,
                key_len: symbol.key.len().min(u16::MAX as usize) as u16,
                kind: symbol.kind,
                visibility: symbol.visibility,
            });
        }
    }

    pub fn seal(&mut self) {
        self.file_start.push(self.rows.len() as u32);
        self.by_name = (0..self.rows.len() as u32).collect();
        let rows = &self.rows;
        self.by_name.sort_unstable_by_key(|row| (rows[*row as usize].name, *row));
        self.by_file_name = (0..self.rows.len() as u32).collect();
        for pair in self.file_start.windows(2) {
            let range = pair[0] as usize..pair[1] as usize;
            self.by_file_name[range].sort_unstable_by_key(|row| (rows[*row as usize].name, *row));
        }
        self.keys.shrink_to_fit();
    }

    pub fn id(&self, row: &Row) -> String {
        let start = row.key_at as usize;
        format!("{}:{}", self.paths[row.file as usize], &self.keys[start..start + row.key_len as usize])
    }

    /// Hash of the last dotted segment of a row's key, when the key has a dot:
    /// what `id(row).rsplit('.').next()` names, without allocating the id.
    pub fn key_tail_hash(&self, row: &Row) -> Option<u64> {
        let start = row.key_at as usize;
        let key = &self.keys[start..start + row.key_len as usize];
        key.rsplit_once('.').map(|(_, tail)| hash(tail))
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
            .take_while(|row| row.name == name)
            .filter(|row| row.owner == 0)
            .collect()
    }

    pub fn candidates(&self, stem: &str) -> &[u32] {
        self.stems.get(&hash(stem)).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{Symbol, KIND_FUNCTION};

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
}
