use std::collections::HashMap as StdHashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::{Path, PathBuf};

use lsp_types::Position;

use crate::position::LineIndex;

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

#[inline]
fn hash_str(s: &str) -> u64 {
    let mut h = FxHasher::default();
    h.write(s.as_bytes());
    let x = h.finish();
    // Mix high bits down so low-bit masking avoids linear-probing clusters.
    (x ^ (x >> 32)).wrapping_mul(0x9e3779b97f4a7c15)
}

/// Sentinel representing `None` for interned `Option<u32>` string fields.
pub const NONE_STR: u32 = u32::MAX;

/// Arena-backed string interner with an open-addressed hash table.
/// Slot 0 is always the empty string `""`.
#[derive(Debug, Clone)]
pub struct StrInterner {
    buf: String,
    /// (byte_start, byte_len) for each interned StrId.
    spans: Vec<(u32, u32)>,
    /// Open-addressed hash table storing `StrId + 1` (0 = empty).
    buckets: Vec<u32>,
}

impl Default for StrInterner {
    fn default() -> Self {
        let mut s = StrInterner {
            buf: String::new(),
            spans: vec![(0, 0)],
            buckets: vec![0; 64],
        };
        // Insert slot 0 ("") into bucket table.
        let mask = s.buckets.len() - 1;
        let idx = (hash_str("") as usize) & mask;
        s.buckets[idx] = 1;
        s
    }
}

impl StrInterner {
    pub fn with_capacity(approx_strings: usize, approx_bytes: usize) -> Self {
        let cap = (approx_strings.max(32) * 2).next_power_of_two();
        let mut s = StrInterner {
            buf: String::with_capacity(approx_bytes),
            spans: Vec::with_capacity(approx_strings + 1),
            buckets: vec![0; cap],
        };
        s.spans.push((0, 0));
        let mask = s.buckets.len() - 1;
        let idx = (hash_str("") as usize) & mask;
        s.buckets[idx] = 1;
        s
    }

    #[inline]
    fn grow(&mut self) {
        let new_cap = self.buckets.len() * 2;
        let mut new_buckets = vec![0u32; new_cap];
        let mask = new_cap - 1;
        for id in 0..self.spans.len() {
            let (start, len) = self.spans[id];
            let s = &self.buf[start as usize..(start + len) as usize];
            let mut slot = (hash_str(s) as usize) & mask;
            while new_buckets[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            new_buckets[slot] = (id as u32) + 1;
        }
        self.buckets = new_buckets;
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if (self.spans.len() + 1) * 10 >= self.buckets.len() * 7 {
            self.grow();
        }
        let mask = self.buckets.len() - 1;
        let mut slot = (hash_str(s) as usize) & mask;
        loop {
            let entry = self.buckets[slot];
            if entry == 0 {
                let id = self.spans.len() as u32;
                let start = self.buf.len() as u32;
                let len = s.len() as u32;
                self.buf.push_str(s);
                self.spans.push((start, len));
                self.buckets[slot] = id + 1;
                return id;
            }
            let existing = (entry - 1) as usize;
            let (start, len) = self.spans[existing];
            if len as usize == s.len()
                && &self.buf[start as usize..(start + len) as usize] == s
            {
                return existing as u32;
            }
            slot = (slot + 1) & mask;
        }
    }

    #[inline]
    pub fn get_id(&self, s: &str) -> Option<u32> {
        if s.is_empty() {
            return Some(0);
        }
        let mask = self.buckets.len() - 1;
        let mut slot = (hash_str(s) as usize) & mask;
        loop {
            let entry = self.buckets[slot];
            if entry == 0 {
                return None;
            }
            let existing = (entry - 1) as usize;
            let (start, len) = self.spans[existing];
            if len as usize == s.len()
                && &self.buf[start as usize..(start + len) as usize] == s
            {
                return Some(existing as u32);
            }
            slot = (slot + 1) & mask;
        }
    }

    #[inline]
    pub fn resolve(&self, id: u32) -> &str {
        if id == NONE_STR {
            return "";
        }
        let (start, len) = self.spans[id as usize];
        &self.buf[start as usize..(start + len) as usize]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.spans.len()
    }
}

/// Tiny string table for low-cardinality fields (kind, lang, tag, strategy).
#[derive(Debug, Clone)]
struct SmallTable {
    items: Vec<String>,
}

impl Default for SmallTable {
    fn default() -> Self {
        SmallTable {
            items: vec![String::new()],
        }
    }
}

impl SmallTable {
    #[inline]
    fn intern(&mut self, s: &str) -> usize {
        if s.is_empty() {
            return 0;
        }
        for (i, item) in self.items.iter().enumerate() {
            if item == s {
                return i;
            }
        }
        let idx = self.items.len();
        self.items.push(s.to_string());
        idx
    }

    #[inline]
    fn resolve(&self, idx: usize) -> &str {
        self.items.get(idx).map(|s| s.as_str()).unwrap_or("")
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

/// Compact interned symbol record (48 bytes, zero per-symbol heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactSymbol {
    pub id: u32,
    pub name: u32,
    pub owner: u32,
    pub file: u32,
    pub line: u32,
    pub end_line: u32,
    pub kind: u16,
    pub lang: u16,
    pub params_start: u32,
    pub params_len: u16,
    pub signature: u32,
    pub doc: u32,
    pub return_type: u32,
}

/// Compact interned edge record (16 bytes, zero per-edge heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactEdge {
    pub caller: u32,
    pub callee: u32,
    pub line: u32,
    pub kind: u16,
    pub tag: u8,
    pub strategy: u8,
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

/// Zero-allocation iterator over edges in a CSR bucket.
pub struct EdgeIter<'a> {
    edges: &'a [CompactEdge],
    order: &'a [u32],
}

impl<'a> Iterator for EdgeIter<'a> {
    type Item = &'a CompactEdge;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let (&idx, rest) = self.order.split_first()?;
        self.order = rest;
        Some(&self.edges[idx as usize])
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.order.len(), Some(self.order.len()))
    }
}

impl<'a> ExactSizeIterator for EdgeIter<'a> {}

#[derive(Debug, Default)]
pub struct Index {
    pub root: PathBuf,
    pub raw_bytes: usize,

    pub pool: StrInterner,
    param_pool: Vec<u32>,
    sym_kinds: SmallTable,
    sym_langs: SmallTable,
    edge_kinds: SmallTable,
    edge_tags: SmallTable,
    edge_strategies: SmallTable,

    /// All symbols stored densely.
    pub symbols: Vec<CompactSymbol>,
    /// `id_str_id -> sym_idx` into `symbols`.
    sym_by_id: FastMap<u32, u32>,
    /// CSR: `file_str_id -> (start, len)` into `file_syms`.
    file_syms: Vec<u32>,
    file_ranges: FastMap<u32, (u32, u32)>,
    /// CSR: `name_str_id -> (start, len)` into `name_syms`.
    name_syms: Vec<u32>,
    name_ranges: FastMap<u32, (u32, u32)>,

    /// All edges stored densely (single copy for both directions).
    pub edges: Vec<CompactEdge>,
    /// CSR: `caller_str_id -> (start, len)` into `caller_edge_idx`.
    caller_edge_idx: Vec<u32>,
    caller_ranges: FastMap<u32, (u32, u32)>,
    /// CSR: `callee_str_id -> (start, len)` into `callee_edge_idx`.
    callee_edge_idx: Vec<u32>,
    callee_ranges: FastMap<u32, (u32, u32)>,

    pub files_by_path: FastMap<String, FileInfo>,
    pub imports_by_file: FastMap<String, Vec<Import>>,
    pub unresolved_by_name: FastMap<String, Vec<Candidate>>,
}

/// Build a CSR index `(order, ranges)` in O(N) time with zero per-bucket Vecs.
fn build_csr<F>(count: usize, cap_keys: usize, key_fn: F) -> (Vec<u32>, FastMap<u32, (u32, u32)>)
where
    F: Fn(usize) -> u32,
{
    let mut ranges: FastMap<u32, (u32, u32)> = fast_map_cap(cap_keys);
    // Pass 1: count entries per key.
    for i in 0..count {
        let k = key_fn(i);
        ranges.entry(k).or_insert((0, 0)).1 += 1;
    }
    // Prefix sum: store (start, write_cursor).
    let mut total = 0u32;
    for pair in ranges.values_mut() {
        pair.0 = total;
        let len = pair.1;
        pair.1 = total;
        total += len;
    }
    // Pass 2: scatter indices.
    let mut order = vec![0u32; total as usize];
    for i in 0..count {
        let k = key_fn(i);
        let pair = ranges.get_mut(&k).unwrap();
        order[pair.1 as usize] = i as u32;
        pair.1 += 1;
    }
    // Convert (start, end) -> (start, len).
    for pair in ranges.values_mut() {
        pair.1 -= pair.0;
    }
    (order, ranges)
}

/// Build a CSR index from an iterator of `(key, val)` pairs, deduplicating consecutive/existing values per key.
fn build_name_csr(pairs: &[(u32, u32)], cap_keys: usize) -> (Vec<u32>, FastMap<u32, (u32, u32)>) {
    let (mut order, mut ranges) = build_csr(pairs.len(), cap_keys, |i| pairs[i].0);
    // Replace pair indices with actual sym_idx values.
    for slot in &mut order {
        *slot = pairs[*slot as usize].1;
    }
    // Fast per-bucket dedup only when bucket has >1 entry.
    for &mut (start, ref mut len) in ranges.values_mut() {
        if *len > 1 {
            let s = start as usize;
            let e = s + *len as usize;
            let slice = &mut order[s..e];
            slice.sort_unstable();
            let mut w = 1usize;
            for r in 1..slice.len() {
                if slice[r] != slice[w - 1] {
                    slice[w] = slice[r];
                    w += 1;
                }
            }
            *len = w as u32;
        }
    }
    (order, ranges)
}

impl Index {
    pub fn empty(root: &Path) -> Self {
        Index {
            root: root.to_path_buf(),
            ..Default::default()
        }
    }

    pub fn from_json_str(json: &str, root: &Path) -> Result<Index, String> {
        let raw: RawGraph<'_> =
            serde_json::from_str(json).map_err(|e| format!("invalid JSON: {e}"))?;
        let cap_s = raw.symbols.len();
        let cap_e = raw.edges.len();
        let cap_f = raw.sources.len();
        let cap_i = raw.imports.len();
        let cap_u = raw.unresolved.len();

        let approx_strings = cap_s.saturating_mul(2).saturating_add(cap_f).max(64);
        let approx_bytes = approx_strings.saturating_mul(12);

        let mut idx = Index {
            root: root.to_path_buf(),
            raw_bytes: json.len(),
            pool: StrInterner::with_capacity(approx_strings, approx_bytes),
            param_pool: Vec::new(),
            sym_kinds: SmallTable::default(),
            sym_langs: SmallTable::default(),
            edge_kinds: SmallTable::default(),
            edge_tags: SmallTable::default(),
            edge_strategies: SmallTable::default(),
            symbols: Vec::with_capacity(cap_s),
            sym_by_id: fast_map_cap(cap_s),
            file_syms: Vec::new(),
            file_ranges: FastMap::default(),
            name_syms: Vec::new(),
            name_ranges: FastMap::default(),
            edges: Vec::with_capacity(cap_e),
            caller_edge_idx: Vec::new(),
            caller_ranges: FastMap::default(),
            callee_edge_idx: Vec::new(),
            callee_ranges: FastMap::default(),
            files_by_path: fast_map_cap(cap_f),
            imports_by_file: fast_map_cap(cap_i),
            unresolved_by_name: fast_map_cap(cap_u),
        };

        for src in raw.sources {
            let full = root.join(src.path);
            let lines = match std::fs::read_to_string(full) {
                Ok(text) => LineIndex::new(&text),
                Err(_) => LineIndex::default(),
            };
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

        // Track name -> sym_idx pairs temporarily for CSR build.
        let mut name_pairs: Vec<(u32, u32)> = Vec::with_capacity(cap_s);
        let mut qual_buf = String::new();

        for s in raw.symbols {
            let id_s = idx.pool.intern(s.id);
            let name_s = idx.pool.intern(s.name);
            let owner_s = idx.pool.intern(s.owner);
            let file_s = idx.pool.intern(s.file);
            let kind_s = idx.sym_kinds.intern(s.kind) as u16;
            let lang_s = idx.sym_langs.intern(s.lang) as u16;

            let params_start = idx.param_pool.len() as u32;
            let params_len = s.params.len().min(u16::MAX as usize) as u16;
            for p in s.params.iter().take(params_len as usize) {
                let ps = idx.pool.intern(p);
                idx.param_pool.push(ps);
            }

            let signature = match s.signature {
                Some(x) => idx.pool.intern(x),
                None => NONE_STR,
            };
            let doc = match s.doc {
                Some(x) => idx.pool.intern(x),
                None => NONE_STR,
            };
            let return_type = match s.return_type {
                Some(x) => idx.pool.intern(x),
                None => NONE_STR,
            };

            let sym_idx = idx.symbols.len() as u32;
            idx.symbols.push(CompactSymbol {
                id: id_s,
                name: name_s,
                owner: owner_s,
                file: file_s,
                line: s.line,
                end_line: s.end_line,
                kind: kind_s,
                lang: lang_s,
                params_start,
                params_len,
                signature,
                doc,
                return_type,
            });
            idx.sym_by_id.insert(id_s, sym_idx);
            name_pairs.push((name_s, sym_idx));
            if !s.owner.is_empty() {
                qual_buf.clear();
                qual_buf.push_str(s.owner);
                qual_buf.push('.');
                qual_buf.push_str(s.name);
                let qid = idx.pool.intern(&qual_buf);
                name_pairs.push((qid, sym_idx));
            }
        }

        // Build file and name CSR tables.
        let (file_syms, file_ranges) =
            build_csr(idx.symbols.len(), cap_f, |i| idx.symbols[i].file);
        idx.file_syms = file_syms;
        idx.file_ranges = file_ranges;

        let (name_syms, name_ranges) = build_name_csr(&name_pairs, cap_s);
        idx.name_syms = name_syms;
        idx.name_ranges = name_ranges;
        drop(name_pairs);

        for e in raw.edges {
            let caller = idx.pool.intern(e.caller);
            let callee = idx.pool.intern(e.callee);
            let kind = idx.edge_kinds.intern(e.kind) as u16;
            let tag = idx.edge_tags.intern(e.tag) as u8;
            let strategy = idx.edge_strategies.intern(e.strategy) as u8;
            idx.edges.push(CompactEdge {
                caller,
                callee,
                line: e.line,
                kind,
                tag,
                strategy,
            });
        }

        let (caller_edge_idx, caller_ranges) =
            build_csr(idx.edges.len(), cap_s, |i| idx.edges[i].caller);
        idx.caller_edge_idx = caller_edge_idx;
        idx.caller_ranges = caller_ranges;

        let (callee_edge_idx, callee_ranges) =
            build_csr(idx.edges.len(), cap_s, |i| idx.edges[i].callee);
        idx.callee_edge_idx = callee_edge_idx;
        idx.callee_ranges = callee_ranges;

        for i in raw.imports {
            let file = i.file.to_string();
            idx.imports_by_file
                .entry(file.clone())
                .or_default()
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
                .or_default()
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

    /// Rebuild secondary maps and CSR tables after mutating `symbols` or `edges` (used by `live.rs`).
    pub fn rebuild_indices(&mut self) {
        let cap_s = self.symbols.len();
        self.sym_by_id = fast_map_cap(cap_s);
        let mut name_pairs: Vec<(u32, u32)> = Vec::with_capacity(cap_s);
        let mut qual_buf = String::new();
        for i in 0..cap_s {
            let sym = self.symbols[i];
            self.sym_by_id.insert(sym.id, i as u32);
            name_pairs.push((sym.name, i as u32));
            if sym.owner != 0 {
                qual_buf.clear();
                qual_buf.push_str(self.pool.resolve(sym.owner));
                qual_buf.push('.');
                qual_buf.push_str(self.pool.resolve(sym.name));
                let qid = self.pool.intern(&qual_buf);
                name_pairs.push((qid, i as u32));
            }
        }
        let (file_syms, file_ranges) =
            build_csr(self.symbols.len(), self.files_by_path.len(), |i| self.symbols[i].file);
        self.file_syms = file_syms;
        self.file_ranges = file_ranges;

        let (name_syms, name_ranges) = build_name_csr(&name_pairs, cap_s);
        self.name_syms = name_syms;
        self.name_ranges = name_ranges;

        let (caller_edge_idx, caller_ranges) =
            build_csr(self.edges.len(), cap_s, |i| self.edges[i].caller);
        self.caller_edge_idx = caller_edge_idx;
        self.caller_ranges = caller_ranges;

        let (callee_edge_idx, callee_ranges) =
            build_csr(self.edges.len(), cap_s, |i| self.edges[i].callee);
        self.callee_edge_idx = callee_edge_idx;
        self.callee_ranges = callee_ranges;
    }

    pub fn push_params(&mut self, params: &[String]) -> (u32, u16) {
        let start = self.param_pool.len() as u32;
        let len = params.len().min(u16::MAX as usize) as u16;
        for p in params.iter().take(len as usize) {
            let ps = self.pool.intern(p);
            self.param_pool.push(ps);
        }
        (start, len)
    }

    #[inline]
    pub fn intern_sym_kind(&mut self, s: &str) -> u16 {
        self.sym_kinds.intern(s) as u16
    }

    #[inline]
    pub fn intern_sym_lang(&mut self, s: &str) -> u16 {
        self.sym_langs.intern(s) as u16
    }

    #[inline]
    pub fn intern_edge_kind(&mut self, s: &str) -> u16 {
        self.edge_kinds.intern(s) as u16
    }

    #[inline]
    pub fn intern_edge_tag(&mut self, s: &str) -> u8 {
        self.edge_tags.intern(s) as u8
    }

    #[inline]
    pub fn intern_edge_strategy(&mut self, s: &str) -> u8 {
        self.edge_strategies.intern(s) as u8
    }

    #[inline]
    pub fn s(&self, id: u32) -> &str {
        self.pool.resolve(id)
    }

    #[inline]
    pub fn opt_s(&self, id: u32) -> Option<&str> {
        if id == NONE_STR {
            None
        } else {
            Some(self.pool.resolve(id))
        }
    }

    #[inline]
    pub fn sym_kind(&self, k: u16) -> &str {
        self.sym_kinds.resolve(k as usize)
    }

    #[inline]
    pub fn sym_lang(&self, l: u16) -> &str {
        self.sym_langs.resolve(l as usize)
    }

    #[inline]
    pub fn edge_kind(&self, k: u16) -> &str {
        self.edge_kinds.resolve(k as usize)
    }

    #[inline]
    pub fn edge_tag(&self, t: u8) -> &str {
        self.edge_tags.resolve(t as usize)
    }

    #[inline]
    pub fn edge_strategy(&self, st: u8) -> &str {
        self.edge_strategies.resolve(st as usize)
    }

    #[inline]
    pub fn sym_params<'a>(&'a self, sym: &CompactSymbol) -> impl Iterator<Item = &'a str> {
        let start = sym.params_start as usize;
        let end = start + sym.params_len as usize;
        self.param_pool[start..end].iter().map(|&id| self.pool.resolve(id))
    }

    #[inline]
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    #[inline]
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    #[inline]
    pub fn file_count(&self) -> usize {
        self.files_by_path.len()
    }

    #[inline]
    pub fn symbol(&self, id: &str) -> Option<&CompactSymbol> {
        let sid = self.pool.get_id(id)?;
        let &idx = self.sym_by_id.get(&sid)?;
        self.symbols.get(idx as usize)
    }

    #[inline]
    pub fn symbol_by_str_id(&self, sid: u32) -> Option<&CompactSymbol> {
        let &idx = self.sym_by_id.get(&sid)?;
        self.symbols.get(idx as usize)
    }

    #[inline]
    pub fn has_file_symbols(&self, file: &str) -> bool {
        self.pool
            .get_id(file)
            .and_then(|fid| self.file_ranges.get(&fid))
            .map(|&(_, len)| len > 0)
            .unwrap_or(false)
    }

    #[inline]
    pub fn symbol_indices_in_file(&self, file: &str) -> &[u32] {
        let Some(fid) = self.pool.get_id(file) else {
            return &[];
        };
        let Some(&(start, len)) = self.file_ranges.get(&fid) else {
            return &[];
        };
        &self.file_syms[start as usize..(start + len) as usize]
    }

    #[inline]
    pub fn symbol_indices_by_name(&self, name: &str) -> &[u32] {
        let Some(nid) = self.pool.get_id(name) else {
            return &[];
        };
        let Some(&(start, len)) = self.name_ranges.get(&nid) else {
            return &[];
        };
        &self.name_syms[start as usize..(start + len) as usize]
    }

    #[inline]
    pub fn name_entries(&self) -> impl Iterator<Item = (&str, &[u32])> {
        self.name_ranges.iter().map(|(&nid, &(start, len))| {
            (
                self.pool.resolve(nid),
                &self.name_syms[start as usize..(start + len) as usize],
            )
        })
    }

    #[inline]
    pub fn edges_from_id(&self, caller_sid: u32) -> EdgeIter<'_> {
        let slice = match self.caller_ranges.get(&caller_sid) {
            Some(&(start, len)) => &self.caller_edge_idx[start as usize..(start + len) as usize],
            None => &[],
        };
        EdgeIter {
            edges: &self.edges,
            order: slice,
        }
    }

    #[inline]
    pub fn edges_to_id(&self, callee_sid: u32) -> EdgeIter<'_> {
        let slice = match self.callee_ranges.get(&callee_sid) {
            Some(&(start, len)) => &self.callee_edge_idx[start as usize..(start + len) as usize],
            None => &[],
        };
        EdgeIter {
            edges: &self.edges,
            order: slice,
        }
    }

    #[inline]
    pub fn edges_from(&self, caller: &str) -> EdgeIter<'_> {
        match self.pool.get_id(caller) {
            Some(sid) => self.edges_from_id(sid),
            None => EdgeIter {
                edges: &self.edges,
                order: &[],
            },
        }
    }

    #[inline]
    pub fn edges_to(&self, callee: &str) -> EdgeIter<'_> {
        match self.pool.get_id(callee) {
            Some(sid) => self.edges_to_id(sid),
            None => EdgeIter {
                edges: &self.edges,
                order: &[],
            },
        }
    }

    pub fn enclosing_symbol(&self, file: &str, line: u32) -> Option<&CompactSymbol> {
        let idxs = self.symbol_indices_in_file(file);
        let mut best: Option<&CompactSymbol> = None;
        for &idx in idxs {
            let s = &self.symbols[idx as usize];
            if s.line <= line && line <= s.end_line {
                best = match best {
                    None => Some(s),
                    Some(b) => {
                        let sa = s.end_line.saturating_sub(s.line);
                        let sb = b.end_line.saturating_sub(b.line);
                        let ord = sa
                            .cmp(&sb)
                            .then_with(|| b.line.cmp(&s.line))
                            .then_with(|| self.s(s.id).cmp(self.s(b.id)));
                        if ord.is_lt() { Some(s) } else { Some(b) }
                    }
                };
            }
        }
        best
    }

    pub fn symbol_at(&self, file: &str, position: Position) -> Option<&CompactSymbol> {
        let target = position.line + 1;
        let idxs = self.symbol_indices_in_file(file);
        let mut best: Option<&CompactSymbol> = None;
        for &idx in idxs {
            let s = &self.symbols[idx as usize];
            if s.line == target {
                best = match best {
                    None => Some(s),
                    Some(b) => {
                        let sa = s.end_line.saturating_sub(s.line);
                        let sb = b.end_line.saturating_sub(b.line);
                        let ord = sa.cmp(&sb).then_with(|| self.s(s.id).cmp(self.s(b.id)));
                        if ord.is_lt() { Some(s) } else { Some(b) }
                    }
                };
            }
        }
        best
    }

    pub fn find_named_symbol(&self, file: &str, name: &str) -> Option<&CompactSymbol> {
        let idxs = self.symbol_indices_in_file(file);
        let mut best: Option<&CompactSymbol> = None;
        for &idx in idxs {
            let s = &self.symbols[idx as usize];
            if self.s(s.name) == name {
                best = match best {
                    None => Some(s),
                    Some(b) => {
                        let ao = s.owner != 0;
                        let bo = b.owner != 0;
                        let ord = ao
                            .cmp(&bo)
                            .then_with(|| s.line.cmp(&b.line))
                            .then_with(|| self.s(s.id).cmp(self.s(b.id)));
                        if ord.is_lt() { Some(s) } else { Some(b) }
                    }
                };
            }
        }
        best
    }

    pub fn symbols_in_file(&self, file: &str) -> Vec<&CompactSymbol> {
        let mut out: Vec<&CompactSymbol> = self
            .symbol_indices_in_file(file)
            .iter()
            .map(|&idx| &self.symbols[idx as usize])
            .collect();
        out.sort_by(|a, b| {
            (a.line, a.end_line, self.s(a.id)).cmp(&(b.line, b.end_line, self.s(b.id)))
        });
        out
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
        assert_eq!(idx.symbol_count(), 2);
        assert_eq!(idx.symbol_indices_in_file("a.rs").len(), 2);
        assert_eq!(idx.edges_from("s1").len(), 1);
        assert_eq!(idx.edges_to("s2").len(), 1);
        assert!(idx.imports_by_file.contains_key("a.rs"));
        assert!(idx.unresolved_by_name.contains_key("baz"));
        assert_eq!(idx.raw_bytes, json.len());
    }

    #[test]
    fn bare_and_qualified_names() {
        let json = r#"{"symbols":[{"id":"s1","name":"bar","owner":"Foo","file":"a.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]}]}"#;
        let root = tmpdir("names");
        let idx = Index::from_json_str(json, &root).unwrap();
        let bar = idx.symbol_indices_by_name("bar");
        assert!(bar.iter().any(|&i| idx.s(idx.symbols[i as usize].id) == "s1"));
        let qbar = idx.symbol_indices_by_name("Foo.bar");
        assert!(qbar.iter().any(|&i| idx.s(idx.symbols[i as usize].id) == "s1"));
    }

    #[test]
    fn edges_both_directions() {
        let json = r#"{"edges":[{"caller":"c","callee":"e","line":5,"kind":"call","tag":"INFERRED","strategy":"s"}]}"#;
        let root = tmpdir("edges");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert_eq!(idx.edges_from("c").len(), 1);
        assert_eq!(idx.edges_to("e").len(), 1);
        assert_eq!(idx.edges_from("c").next().unwrap().line, 5);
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
        assert_eq!(idx.s(s.id), "inner");
        let s2 = idx.enclosing_symbol("a.rs", 7).unwrap();
        assert_eq!(idx.s(s2.id), "outer");
        assert!(idx.enclosing_symbol("a.rs", 20).is_none());
    }

    #[test]
    fn symbol_at_test() {
        let json = r#"{"symbols":[{"id":"a","name":"a","owner":"","file":"a.rs","line":2,"end_line":5,"kind":"function","lang":"rust","params":[]},{"id":"b","name":"b","owner":"","file":"a.rs","line":2,"end_line":3,"kind":"function","lang":"rust","params":[]}]}"#;
        let root = tmpdir("sat");
        let idx = Index::from_json_str(json, &root).unwrap();
        let pos = Position { line: 1, character: 0 };
        let s = idx.symbol_at("a.rs", pos).unwrap();
        assert_eq!(idx.s(s.id), "b");
        let pos2 = Position { line: 10, character: 0 };
        assert!(idx.symbol_at("a.rs", pos2).is_none());
    }

    #[test]
    fn missing_sections() {
        let json = r#"{}"#;
        let root = tmpdir("miss");
        let idx = Index::from_json_str(json, &root).unwrap();
        assert_eq!(idx.symbol_count(), 0);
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
        fs::write(root.join("x.rs"), "line1\nline2\n").unwrap();
        let json = r#"{"sources":[{"path":"x.rs","lang":"rust","sha256":"abc"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let fi = idx.files_by_path.get("x.rs").unwrap();
        assert_eq!(fi.sha256, "abc");
        assert_eq!(fi.lang, "rust");
        assert_eq!(fi.path, "x.rs");
        assert_eq!(fi.lines.line_count(), 3);
    }

    #[test]
    fn str_interner_dedup_and_grow() {
        let mut p = StrInterner::default();
        assert_eq!(p.intern(""), 0);
        assert_eq!(p.resolve(0), "");
        assert_eq!(p.resolve(NONE_STR), "");
        let mut ids = Vec::new();
        for i in 0..200 {
            ids.push(p.intern(&format!("sym_{i}")));
        }
        assert_eq!(p.len(), 201);
        for i in 0..200 {
            let s = format!("sym_{i}");
            assert_eq!(p.intern(&s), ids[i]);
            assert_eq!(p.get_id(&s), Some(ids[i]));
            assert_eq!(p.resolve(ids[i]), s);
        }
        assert_eq!(p.get_id("missing"), None);
    }

    #[test]
    fn compact_symbol_params_and_optional_strings() {
        let json = r#"{"symbols":[{"id":"a:f","name":"f","owner":"","file":"a.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":["x","y"],"signature":"","doc":null,"return_type":"int"}]}"#;
        let root = tmpdir("optstr");
        let idx = Index::from_json_str(json, &root).unwrap();
        let sym = idx.symbol("a:f").unwrap();
        let params: Vec<&str> = idx.sym_params(sym).collect();
        assert_eq!(params, vec!["x", "y"]);
        assert_eq!(idx.opt_s(sym.signature), Some(""));
        assert_eq!(idx.opt_s(sym.doc), None);
        assert_eq!(idx.opt_s(sym.return_type), Some("int"));
    }
}
