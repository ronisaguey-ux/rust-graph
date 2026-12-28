use std::path::{Path, PathBuf};

use lsp_types::Position;

use crate::position::LineIndex;

use std::collections::HashMap as StdHashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub type FastMap<K, V> = StdHashMap<K, V, BuildHasherDefault<FxHasher>>;

pub fn fast_map<K, V>() -> FastMap<K, V> {
    FastMap::default()
}

pub fn fast_map_cap<K, V>(cap: usize) -> FastMap<K, V> {
    FastMap::with_capacity_and_hasher(cap, BuildHasherDefault::default())
}

#[derive(Default)]
pub struct FxHasher {
    hash: u64,
}

impl FxHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.hash = (self.hash.rotate_left(5) ^ w).wrapping_mul(0x517cc1b727220a95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]));
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut buf = [0u8; 8];
            buf[..rem.len()].copy_from_slice(rem);
            self.add(u64::from_le_bytes(buf));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

#[derive(serde::Deserialize)]
struct RawGraph<'a> {
    #[serde(default, borrow)]
    sources: Vec<RawSource<'a>>,
    #[serde(default, borrow)]
    symbols: Vec<RawSymbol<'a>>,
    #[serde(default, borrow)]
    edges: Vec<RawEdge<'a>>,
    #[serde(default, borrow)]
    imports: Vec<RawImport<'a>>,
    #[serde(default, borrow)]
    unresolved: Vec<RawUnresolved<'a>>,
}

#[derive(serde::Deserialize)]
struct RawSource<'a> {
    path: &'a str,
    #[serde(default)]
    lang: &'a str,
    #[serde(default)]
    sha256: &'a str,
    #[serde(default)]
    recoveries: Option<u32>,
    #[serde(default)]
    deep_errors: Option<u32>,
}

#[derive(serde::Deserialize)]
struct RawSymbol<'a> {
    id: &'a str,
    name: &'a str,
    #[serde(default)]
    owner: &'a str,
    file: &'a str,
    line: u32,
    end_line: u32,
    #[serde(default)]
    kind: &'a str,
    #[serde(default)]
    lang: &'a str,
    #[serde(default, borrow)]
    params: Vec<&'a str>,
    #[serde(default)]
    signature: Option<&'a str>,
    #[serde(default)]
    doc: Option<&'a str>,
    #[serde(default)]
    return_type: Option<&'a str>,
}

#[derive(serde::Deserialize)]
struct RawEdge<'a> {
    caller: &'a str,
    callee: &'a str,
    line: u32,
    #[serde(default)]
    kind: &'a str,
    #[serde(default)]
    tag: &'a str,
    #[serde(default)]
    strategy: &'a str,
}

#[derive(serde::Deserialize)]
struct RawImport<'a> {
    file: &'a str,
    line: u32,
    #[serde(default)]
    module: &'a str,
    #[serde(default)]
    name: &'a str,
    #[serde(default)]
    alias: &'a str,
    #[serde(default)]
    star: bool,
    #[serde(default)]
    target: Option<&'a str>,
    #[serde(default)]
    tag: &'a str,
}

#[derive(serde::Deserialize)]
struct RawUnresolved<'a> {
    caller: &'a str,
    name: &'a str,
    line: u32,
    #[serde(default)]
    reason: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub file: String,
    pub line: u32,
    pub end_line: u32,
    pub kind: String,
    pub lang: String,
    pub params: Vec<String>,
    pub signature: Option<String>,
    pub doc: Option<String>,
    pub return_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub caller: String,
    pub callee: String,
    pub line: u32,
    pub kind: String,
    pub tag: String,
    pub strategy: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub file: String,
    pub line: u32,
    pub module: String,
    pub name: String,
    pub alias: String,
    pub star: bool,
    pub target: Option<String>,
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub caller: String,
    pub name: String,
    pub line: u32,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub path: String,
    pub sha256: String,
    pub lang: String,
    pub lines: LineIndex,
    pub recoveries: u32,
    pub deep_errors: u32,
}

impl FileInfo {
    pub fn error_count(&self) -> u32 {
        self.recoveries.max(self.deep_errors)
    }
}

#[derive(Debug, Default)]
pub struct Index {
    pub root: PathBuf,
    pub symbols_by_id: FastMap<String, Symbol>,
    pub symbols_by_file: FastMap<String, Vec<String>>,
    pub symbols_by_name: FastMap<String, Vec<String>>,
    pub edges_by_caller: FastMap<String, Vec<Edge>>,
    pub edges_by_callee: FastMap<String, Vec<Edge>>,
    pub files_by_path: FastMap<String, FileInfo>,
    pub imports_by_file: FastMap<String, Vec<Import>>,
    pub unresolved_by_name: FastMap<String, Vec<Candidate>>,
    pub raw_bytes: usize,
}

impl Index {
    pub fn empty(root: &Path) -> Self {
        Index { root: root.to_path_buf(), ..Default::default() }
    }

    pub fn from_json_str(json: &str, root: &Path) -> Result<Index, String> {
        let raw: RawGraph<'_> = serde_json::from_str(json).map_err(|e| format!("invalid JSON: {e}"))?;
        let cap_s = raw.symbols.len();
        
        let cap_i = raw.imports.len();
        let cap_u = raw.unresolved.len();
        let cap_f = raw.sources.len();
        let mut idx = Index {
            root: root.to_path_buf(),
            raw_bytes: json.len(),
            symbols_by_id: fast_map_cap(cap_s),
            symbols_by_file: fast_map_cap(cap_f),
            symbols_by_name: fast_map_cap(cap_s),
            edges_by_caller: fast_map_cap(cap_s),
            edges_by_callee: fast_map_cap(cap_s),
            files_by_path: fast_map_cap(cap_f),
            imports_by_file: fast_map_cap(cap_i),
            unresolved_by_name: fast_map_cap(cap_u),
        };

        for src in raw.sources {
            let lines = LineIndex::new(
                &std::fs::read_to_string(root.join(src.path)).unwrap_or_default(),
            );
            let path = src.path.to_string();
            idx.files_by_path.insert(
                path.clone(),
                FileInfo {
                    path,
                    sha256: src.sha256.to_string(),
                    lang: src.lang.to_string(),
                    lines,
                    recoveries: src.recoveries.unwrap_or(0),
                    deep_errors: src.deep_errors.unwrap_or(0),
                },
            );
        }

        for s in raw.symbols {
            let owner = s.owner.to_string();
            let sym = Symbol {
                id: s.id.to_string(),
                name: s.name.to_string(),
                owner: owner.clone(),
                file: s.file.to_string(),
                line: s.line,
                end_line: s.end_line,
                kind: s.kind.to_string(),
                lang: s.lang.to_string(),
                params: s.params.iter().map(|p| p.to_string()).collect(),
                signature: s.signature.map(|x| x.to_string()),
                doc: s.doc.map(|x| x.to_string()),
                return_type: s.return_type.map(|x| x.to_string()),
            };
            idx.symbols_by_id.insert(sym.id.clone(), sym.clone());
            idx.symbols_by_file
                .entry(sym.file.clone())
                .or_insert_with(Vec::new)
                .push(sym.id.clone());
            push_name(&mut idx.symbols_by_name, sym.name.clone(), sym.id.clone());
            if !owner.is_empty() {
                push_name(&mut idx.symbols_by_name, format!("{owner}.{}", sym.name), sym.id.clone());
            }
        }

        for e in raw.edges {
            let edge = Edge {
                caller: e.caller.to_string(),
                callee: e.callee.to_string(),
                line: e.line,
                kind: e.kind.to_string(),
                tag: e.tag.to_string(),
                strategy: e.strategy.to_string(),
            };
            idx.edges_by_caller
                .entry(edge.caller.clone())
                .or_insert_with(Vec::new)
                .push(edge.clone());
            idx.edges_by_callee
                .entry(edge.callee.clone())
                .or_insert_with(Vec::new)
                .push(edge);
        }

        for i in raw.imports {
            let file = i.file.to_string();
            idx.imports_by_file
                .entry(file.clone())
                .or_insert_with(Vec::new)
                .push(Import {
                    file,
                    line: i.line,
                    module: i.module.to_string(),
                    name: i.name.to_string(),
                    alias: i.alias.to_string(),
                    star: i.star,
                    target: i.target.map(|x| x.to_string()),
                    tag: i.tag.to_string(),
                });
        }

        for c in raw.unresolved {
            let name = c.name.to_string();
            idx.unresolved_by_name
                .entry(name.clone())
                .or_insert_with(Vec::new)
                .push(Candidate {
                    caller: c.caller.to_string(),
                    name,
                    line: c.line,
                    reason: c.reason.to_string(),
                });
        }

        Ok(idx)
    }

    pub fn from_graph_file(path: &Path, root: &Path) -> Result<Index, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Index::from_json_str(&text, root)
    }

    pub fn symbol(&self, id: &str) -> Option<&Symbol> {
        self.symbols_by_id.get(id)
    }

    pub fn enclosing_symbol(&self, file: &str, line: u32) -> Option<&Symbol> {
        let ids = self.symbols_by_file.get(file)?;
        let mut cands: Vec<&Symbol> = ids
            .iter()
            .filter_map(|id| self.symbols_by_id.get(id))
            .filter(|s| s.line <= line && line <= s.end_line)
            .collect();
        if cands.is_empty() {
            return None;
        }
        cands.sort_by(|a, b| {
            let sa = a.end_line.saturating_sub(a.line);
            let sb = b.end_line.saturating_sub(b.line);
            sa.cmp(&sb)
                .then_with(|| b.line.cmp(&a.line))
                .then_with(|| a.id.cmp(&b.id))
        });
        Some(cands[0])
    }

    pub fn symbol_at(&self, file: &str, position: Position) -> Option<&Symbol> {
        let target = position.line + 1;
        let ids = self.symbols_by_file.get(file)?;
        let mut cands: Vec<&Symbol> = ids
            .iter()
            .filter_map(|id| self.symbols_by_id.get(id))
            .filter(|s| s.line == target)
            .collect();
        if cands.is_empty() {
            return None;
        }
        cands.sort_by(|a, b| {
            let sa = a.end_line.saturating_sub(a.line);
            let sb = b.end_line.saturating_sub(b.line);
            sa.cmp(&sb).then_with(|| a.id.cmp(&b.id))
        });
        Some(cands[0])
    }

    pub fn symbols_in_file(&self, file: &str) -> Vec<&Symbol> {
        let mut ids = self.symbols_by_file.get(file).cloned().unwrap_or_default();
        ids.sort_by(|a, b| {
            let sa = self.symbols_by_id.get(a);
            let sb = self.symbols_by_id.get(b);
            match (sa, sb) {
                (Some(x), Some(y)) => (x.line, x.end_line, &x.id).cmp(&(y.line, y.end_line, &y.id)),
                _ => a.cmp(b),
            }
        });
        ids.iter().filter_map(|id| self.symbols_by_id.get(id)).collect()
    }
}

fn push_name(map: &mut FastMap<String, Vec<String>>, name: String, id: String) {
    let v = map.entry(name).or_insert_with(Vec::new);
    if !v.contains(&id) {
        v.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rg-idx-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn maps_basic() {
        let json = r#"{"sources":[],"symbols":[{"id":"s1","name":"foo","owner":"","file":"a.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":["x"]},{"id":"s2","name":"bar","owner":"Foo","file":"a.rs","line":2,"end_line":2,"kind":"function","lang":"rust","params":[]}],"edges":[{"caller":"s1","callee":"s2","line":2,"kind":"call","tag":"EXTRACTED","strategy":"x"}],"imports":[{"file":"a.rs","line":1,"module":"m","name":"n","alias":"a","star":false,"target":"b.rs","tag":"EXTRACTED"}],"unresolved":[{"caller":"s1","name":"baz","line":3,"reason":"notfound"}]}"#;
        let root = tmpdir("maps");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert_eq!(idx.symbols_by_id.len(), 2);
        assert_eq!(idx.symbols_by_file.get("a.rs").unwrap().len(), 2);
        assert!(idx.edges_by_caller.contains_key("s1"));
        assert!(idx.edges_by_callee.contains_key("s2"));
        assert!(idx.imports_by_file.contains_key("a.rs"));
        assert!(idx.unresolved_by_name.contains_key("baz"));
        assert_eq!(idx.raw_bytes, json.len());
    }

    #[test]
    fn bare_and_qualified_names() {
        let json = r#"{"symbols":[{"id":"s1","name":"bar","owner":"Foo","file":"a.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]}]}"#;
        let root = tmpdir("names");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert!(idx.symbols_by_name.get("bar").unwrap().contains(&"s1".to_string()));
        assert!(idx.symbols_by_name.get("Foo.bar").unwrap().contains(&"s1".to_string()));
    }

    #[test]
    fn edges_both_directions() {
        let json = r#"{"edges":[{"caller":"c","callee":"e","line":5,"kind":"call","tag":"INFERRED","strategy":"s"}]}"#;
        let root = tmpdir("edges");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert_eq!(idx.edges_by_caller.get("c").unwrap().len(), 1);
        assert_eq!(idx.edges_by_callee.get("e").unwrap().len(), 1);
        assert_eq!(idx.edges_by_caller.get("c").unwrap()[0].line, 5);
    }

    #[test]
    fn imports_and_unresolved() {
        let json = r#"{"imports":[{"file":"f.rs","line":2,"module":"mod","name":"X","alias":"","star":true,"target":null,"tag":"EXTRACTED"}],"unresolved":[{"caller":"c","name":"y","line":4,"reason":"r"}]}"#;
        let root = tmpdir("iu");
        let idx = Index::from_json_str(json, &root).unwrap();
        let imps = idx.imports_by_file.get("f.rs").unwrap();
        assert_eq!(imps.len(), 1);
        assert!(imps[0].star);
        assert!(imps[0].target.is_none());
        let cands = idx.unresolved_by_name.get("y").unwrap();
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].caller, "c");
    }

    #[test]
    fn enclosing_nested() {
        let json = r#"{"symbols":[{"id":"outer","name":"outer","owner":"","file":"a.rs","line":1,"end_line":10,"kind":"function","lang":"rust","params":[]},{"id":"inner","name":"inner","owner":"","file":"a.rs","line":3,"end_line":5,"kind":"function","lang":"rust","params":[]}]}"#;
        let root = tmpdir("enc");
        let idx = Index::from_json_str(json, &root).unwrap();
        let s = idx.enclosing_symbol("a.rs", 4).unwrap();
        assert_eq!(s.id, "inner");
        let s2 = idx.enclosing_symbol("a.rs", 7).unwrap();
        assert_eq!(s2.id, "outer");
        assert!(idx.enclosing_symbol("a.rs", 20).is_none());
    }

    #[test]
    fn symbol_at_test() {
        let json = r#"{"symbols":[{"id":"a","name":"a","owner":"","file":"a.rs","line":2,"end_line":5,"kind":"function","lang":"rust","params":[]},{"id":"b","name":"b","owner":"","file":"a.rs","line":2,"end_line":3,"kind":"function","lang":"rust","params":[]}]}"#;
        let root = tmpdir("sat");
        let idx = Index::from_json_str(json, &root).unwrap();
        let pos = Position { line: 1, character: 0 };
        let s = idx.symbol_at("a.rs", pos).unwrap();
        assert_eq!(s.id, "b");
        let pos2 = Position { line: 10, character: 0 };
        assert!(idx.symbol_at("a.rs", pos2).is_none());
    }

    #[test]
    fn missing_sections() {
        let json = r#"{}"#;
        let root = tmpdir("miss");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert!(idx.symbols_by_id.is_empty());
        assert!(idx.files_by_path.is_empty());
        assert_eq!(idx.raw_bytes, 2);
    }

    #[test]
    fn invalid_json_err() {
        let root = tmpdir("bad");
        let r = Index::from_json_str("not json", &root);
        assert!(r.is_err());
    }

    #[test]
    fn files_by_path_test() {
        let root = tmpdir("files");
        fs::write(root.join("x.rs"), "line1
line2
").unwrap();
        let json = r#"{"sources":[{"path":"x.rs","lang":"rust","sha256":"abc"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let fi = idx.files_by_path.get("x.rs").unwrap();
        assert_eq!(fi.sha256, "abc");
        assert_eq!(fi.lang, "rust");
        assert_eq!(fi.path, "x.rs");
        assert_eq!(fi.lines.line_count(), 3);
    }
}
