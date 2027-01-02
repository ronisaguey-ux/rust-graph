//! Two streaming passes. Pass one reads each file once and appends its facts to
//! the pack, or leaves the record in the old pack when the SHA-256 matches. Pass
//! two reads the records a file at a time, resolves calls, and writes each section
//! to its own spool; the spools are then concatenated into one sorted document.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Instant;

use crate::facts::{Facts, Import, Symbol, ATTR_DELETE, ATTR_READ, ATTR_WRITE, IMPORT_HIDE, IMPORT_MODULE, IMPORT_STAR, KIND_CLASS, KIND_FUNCTION, KIND_MODULE, VIS_PRIVATE, VIS_PUBLIC};
#[cfg(feature = "coroner-facts")]
use crate::facts::{CommentMetrics, CoronerSymbol, BINDING_PARAM};
use crate::index::{hash, Index, Row};
use crate::json::{push_list, push_optional, push_string};
use crate::langs::{self, Language};
use crate::parser;
use crate::resolve::{import_file, import_target, Cached, ImportSource, Links, Outcome, Resolver, Tag, Scope};
use crate::sha256;
use turns::in_order;

#[path = "turns.rs"]
mod turns;

const SKIPPED_DIRS: [&str; 14] = [
    ".git", ".hg", ".svn", ".rust-graph", "node_modules", "target", "__pycache__", ".venv", "venv", ".tox", ".mypy_cache",
    ".pytest_cache", ".gradle", ".idea",
];
const PACK_MAGIC: &[u8; 8] = b"RGPACK01";
/// Bump when a parser change alters what a record holds: old records are void.
const FACTS_VERSION: u32 = 3;
const TOP_LIST: usize = 15;

pub struct Options {
    pub root: PathBuf,
    pub out: Option<PathBuf>,
    pub stdout: bool,
    pub cache: Option<PathBuf>,
    pub no_cache: bool,
    pub max_files: usize,
    pub max_file_bytes: u64, #[cfg(all(feature = "deep", feature = "parser"))] pub path: PathMode,
    #[cfg(all(feature = "deep", feature = "parser"))] pub frce_report: bool,
    #[cfg(all(feature = "deep", feature = "parser"))] pub frce_dump: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            root: PathBuf::new(),
            out: None,
            stdout: false,
            cache: None,
            no_cache: false,
            max_files: 200_000,
            max_file_bytes: 2 * 1024 * 1024, #[cfg(all(feature = "deep", feature = "parser"))] path: PathMode::Auto,
            #[cfg(all(feature = "deep", feature = "parser"))] frce_report: false,
            #[cfg(all(feature = "deep", feature = "parser"))] frce_dump: None,
        }
    }
}

struct Entry {
    path: String,
    sha: [u8; 32],
    bytes: u64,
    offset: u64,
    length: u32,
    /// The record is where the build before this one left it, in the old pack.
    kept: bool,
}

#[derive(Default)]
struct Totals {
    parsed: usize,
    reused: usize,
    too_large: usize,
    truncated: bool,
    bytes: u64,
}

fn suffix_of(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|pair| pair.1.to_ascii_lowercase())
}

fn known_suffix(suffix: &str) -> bool {
    matches!(suffix, "h" | "m" | "pl") || langs::LANGUAGES.iter().any(|language| language.extensions.contains(&suffix))
}

fn walk(root: &Path, relative: &str, out: &mut Vec<String>) -> io::Result<()> {
    let directory = if relative.is_empty() { root.to_path_buf() } else { root.join(relative) };
    let mut names: Vec<(String, bool)> = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        // Symlinks can leave the tree; opening a FIFO or a device can block forever.
        if !kind.is_file() && !kind.is_dir() {
            continue;
        }
        if let Ok(name) = entry.file_name().into_string() {
            names.push((name, kind.is_dir()));
        }
    }
    names.sort_unstable();
    for (name, is_dir) in names {
        let path = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
        if is_dir {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(root, &path, out)?;
            }
        } else if suffix_of(&name).is_some_and(|suffix| known_suffix(&suffix)) {
            out.push(path);
        }
    }
    Ok(())
}

fn language_of(path: &str, bytes: &[u8]) -> Option<&'static Language> {
    langs::by_content(&suffix_of(path)?, bytes)
}

/// A pack that several workers read at once, through the one handle: a build that
/// replaces the file meanwhile does not change what they see.
struct Pack {
    file: File,
    #[cfg(not(unix))]
    path: PathBuf,
}

impl Pack {
    fn open(path: &Path) -> io::Result<Self> {
        Ok(Pack {
            file: File::open(path)?,
            #[cfg(not(unix))]
            path: path.to_path_buf(),
        })
    }

    /// Read into `buffer`, which only grows, so that it serves one record after
    /// the other without being cleared for each.
    fn read<'a>(&self, offset: u64, length: usize, buffer: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
        if buffer.len() < length {
            buffer.resize(length, 0);
        }
        let body = &mut buffer[..length];
        #[cfg(unix)]
        std::os::unix::fs::FileExt::read_exact_at(&self.file, body, offset)?;
        #[cfg(not(unix))]
        {
            let mut file = File::open(&self.path)?;
            io::Seek::seek(&mut file, io::SeekFrom::Start(offset))?;
            file.read_exact(body)?;
        }
        Ok(body)
    }
}

/// Where the records are: those of this build, and the old ones it did not touch.
struct Packs {
    fresh: Pack,
    old: Option<Pack>,
}

impl Packs {
    /// The first `length` bytes of a record, or all of it if it is shorter.
    fn record<'a>(&self, entry: &Entry, length: usize, buffer: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
        let pack = if entry.kept { self.old.as_ref() } else { Some(&self.fresh) };
        let pack = pack.ok_or_else(|| io::Error::other(format!("no pack holds {}", entry.path)))?;
        pack.read(entry.offset, length.min(entry.length as usize), buffer)
    }

    /// Write the pack of the next build. One that holds the same records as the
    /// old one is there already.
    fn save(&self, dir: &Path, scratch: &Path, entries: &[Entry], unchanged: bool) -> io::Result<()> {
        if unchanged {
            return Ok(());
        }
        let temporary = dir.join("facts.pack.tmp");
        if entries.iter().any(|entry| entry.kept) {
            let mut pack = BufWriter::with_capacity(256 * 1024, File::create(&temporary)?);
            pack.write_all(&pack_header())?;
            let mut buffer = Vec::new();
            for entry in entries {
                write_record(&mut pack, &entry.path, &entry.sha, self.record(entry, usize::MAX, &mut buffer)?)?;
            }
            pack.flush()?;
        } else {
            fs::copy(scratch, &temporary)?;
        }
        fs::rename(&temporary, dir.join("facts.pack"))
    }
}

struct OldPack {
    pack: Pack,
    rows: HashMap<String, ([u8; 32], u64, u32)>,
}

fn read_u32(reader: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0u8; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn write_record(pack: &mut impl Write, path: &str, sha: &[u8; 32], body: &[u8]) -> io::Result<()> {
    pack.write_all(&(path.len() as u32).to_le_bytes())?;
    pack.write_all(path.as_bytes())?;
    pack.write_all(sha)?;
    pack.write_all(&(body.len() as u32).to_le_bytes())?;
    pack.write_all(body)
}

fn pack_header() -> Vec<u8> {
    let mut header = PACK_MAGIC.to_vec();
    #[cfg(not(all(feature = "deep", feature = "parser")))] header.extend_from_slice(&FACTS_VERSION.to_le_bytes()); #[cfg(all(feature = "deep", feature = "parser"))] header.extend_from_slice(&(FACTS_VERSION | (deep_run::bits() << 8)).to_le_bytes());
    header
}

/// An unreadable or older pack is an empty cache, never an error.
fn open_old_pack(path: &Path) -> Option<OldPack> {
    let pack = Pack::open(path).ok()?;
    let mut reader = BufReader::new(pack.file.try_clone().ok()?);
    let mut header = vec![0u8; 12];
    reader.read_exact(&mut header).ok()?;
    if header != pack_header() {
        return None;
    }
    let total = pack.file.metadata().ok()?.len();
    let mut rows = HashMap::new();
    let mut at = 12u64;
    while at < total {
        let path_length = read_u32(&mut reader).ok()?;
        let mut name = vec![0u8; path_length as usize];
        reader.read_exact(&mut name).ok()?;
        let mut sha = [0u8; 32];
        reader.read_exact(&mut sha).ok()?;
        let length = read_u32(&mut reader).ok()?;
        let body = at + 4 + u64::from(path_length) + 32 + 4;
        reader.seek_relative(i64::from(length)).ok()?;
        rows.insert(String::from_utf8(name).ok()?, (sha, body, length));
        at = body + u64::from(length);
    }
    Some(OldPack { pack, rows })
}

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> io::Result<Self> {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!("rust-graph-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Scratch { dir })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct PackReader<'a> {
    packs: &'a Packs,
    entries: &'a [Entry],
    imports: Cached<Vec<Import>>,
    classes: Cached<Vec<(String, Vec<String>)>>,
    vars: Cached<Vec<(String, String)>>,
    barrels: Cached<Barrel>,
    links: Rc<Links>,
    buffer: Vec<u8>,
}

/// Files whose re-exports are kept. One takes a few bytes for each name and import
/// of its file, and a tree where every module requires the next one asks all of
/// them again for each file: the limit is there for the memory, not to be reached.
const MAX_BARRELS: usize = 1 << 14;
/// What is read of a record at first for the imports at its head.
const RECORD_HEAD: usize = 4096;

impl<'a> PackReader<'a> {
    fn new(packs: &'a Packs, entries: &'a [Entry]) -> Self {
        PackReader {
            packs,
            entries,
            imports: Cached::new(256),
            classes: Cached::new(256),
            vars: Cached::new(256),
            barrels: Cached::new(MAX_BARRELS),
            links: Rc::default(),
            buffer: Vec::new(),
        }
    }

    fn facts(&mut self, id: u32) -> io::Result<Facts> {
        let entry = &self.entries[id as usize];
        let body = self.packs.record(entry, usize::MAX, &mut self.buffer)?;
        Facts::decode(body).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("bad record for {}", entry.path)))
    }

    /// Keep what a resolver asks about the file it is on: the facts are at hand.
    fn keep(&mut self, file: u32, facts: &Facts) {
        self.imports.get_or(file, || facts.imports.clone());
        self.classes.get_or(file, || classes_of(&facts.symbols));
    }

    /// What `file` hands on, read from `facts` or else from its record.
    fn barrel(&mut self, file: u32, facts: Option<&Facts>, index: &Index) -> Rc<Barrel> {
        if let Some(known) = self.barrels.entries.get(&file) {
            return known.clone();
        }
        let read = match facts {
            Some(facts) => Barrel::read(file, facts, self, index),
            None => Barrel::read(file, &self.facts(file).unwrap_or_default(), self, index),
        };
        self.barrels.get_or(file, || read)
    }
}

impl ImportSource for PackReader<'_> {
    fn imports_of(&mut self, file: u32) -> Rc<Vec<Import>> {
        if let Some(found) = self.imports.entries.get(&file) {
            return found.clone();
        }
        let head = self.packs.record(&self.entries[file as usize], RECORD_HEAD, &mut self.buffer);
        let head = head.ok().and_then(Facts::decode_imports);
        let loaded = head.or_else(|| self.facts(file).ok().map(|facts| facts.imports)).unwrap_or_default();
        self.imports.get_or(file, || loaded)
    }

    fn links(&self) -> Rc<Links> {
        self.links.clone()
    }

    fn vars_of(&mut self, file: u32) -> Rc<Vec<(String, String)>> {
        if let Some(found) = self.vars.entries.get(&file) {
            return found.clone();
        }
        let vars = self.facts(file).map(|facts| facts.vars).unwrap_or_default();
        self.vars.get_or(file, || vars)
    }

    fn bases_of(&mut self, file: u32, class: &str) -> Vec<String> {
        let rows = match self.classes.entries.get(&file) {
            Some(found) => found.clone(),
            None => {
                let symbols = self.facts(file).map(|facts| facts.symbols).unwrap_or_default();
                self.classes.get_or(file, || classes_of(&symbols))
            }
        };
        // A type and its impls are several rows of one name (`struct X;` and
        // `impl Trait for X`): every row's bases belong to the class, or the
        // impl's trait was hidden behind the struct's empty base list and the
        // witness method had no inherit edge to the trait declaration.
        let mut bases = Vec::new();
        for row in rows.iter().filter(|row| row.0 == class) {
            for base in &row.1 {
                if !bases.contains(base) {
                    bases.push(base.clone());
                }
            }
        }
        bases
    }
}

/// Each class of a file and its bases.
fn classes_of(symbols: &[Symbol]) -> Vec<(String, Vec<String>)> {
    symbols
        .iter()
        .filter(|s| s.kind == KIND_CLASS || (s.kind == KIND_MODULE && !s.bases.is_empty()))
        .map(|s| (s.name.clone(), s.bases.clone()))
        .collect()
}

/// One section of the document, spooled so memory stays flat. A resolve
/// worker collects its one file's rows in memory, as the text they are in the
/// document, and the main thread appends that to the spool in file order.
enum SectionInner {
    File(BufWriter<File>),
    Rows(String),
}

struct Section {
    path: PathBuf,
    inner: SectionInner,
    rows: u64,
}

impl Section {
    fn new(path: PathBuf) -> io::Result<Self> {
        let writer = BufWriter::with_capacity(64 * 1024, File::create(&path)?);
        Ok(Section { path, inner: SectionInner::File(writer), rows: 0 })
    }

    fn memory() -> Self {
        Section { path: PathBuf::new(), inner: SectionInner::Rows(String::new()), rows: 0 }
    }
    fn row(&mut self, text: &str) -> io::Result<()> {
        self.rows_of(&[text], 1)
    }

    /// Append `count` rows, given as the parts of their text in the document.
    fn rows_of(&mut self, parts: &[&str], count: u64) -> io::Result<()> {
        if count == 0 {
            return Ok(());
        }
        let between = if self.rows > 0 { ",\n" } else { "" };
        self.rows += count;
        match &mut self.inner {
            SectionInner::File(writer) => {
                writer.write_all(between.as_bytes())?;
                parts.iter().try_for_each(|part| writer.write_all(part.as_bytes()))
            }
            SectionInner::Rows(rows) => {
                rows.push_str(between);
                rows.extend(parts.iter().copied());
                Ok(())
            }
        }
    }

    /// Take the rows of a section in memory, which is then empty.
    fn append(&mut self, other: &mut Section) -> io::Result<()> {
        if let SectionInner::Rows(text) = &mut other.inner {
            self.rows_of(&[text.as_str()], std::mem::take(&mut other.rows))?;
            text.clear();
        }
        Ok(())
    }

    /// `out` is taken as the type it is: the kernel copies one file into another
    /// where the standard library can see that both are files.
    fn drain_into<W: Write>(mut self, out: &mut W) -> io::Result<()> {
        match &mut self.inner {
            SectionInner::File(writer) => {
                writer.flush()?;
                out.flush()?;
                io::copy(&mut File::open(&self.path)?, out)?;
            }
            SectionInner::Rows(_) => {}
        }
        Ok(())
    }
}

#[derive(Default)]
struct Stats {
    languages: BTreeMap<String, (u64, u64)>,
    extracted: u64,
    inferred: u64,
    external: u64,
    unknown: u64,
    called: HashMap<String, u64>,
    ambiguous: HashMap<String, u64>,
    strategies: BTreeMap<&'static str, u64>,
}

impl Stats {
    fn merge(&mut self, other: Stats) {
        self.extracted += other.extracted;
        self.inferred += other.inferred;
        self.external += other.external;
        self.unknown += other.unknown;
        for (key, value) in other.called {
            *self.called.entry(key).or_default() += value;
        }
        for (key, value) in other.ambiguous {
            *self.ambiguous.entry(key).or_default() += value;
        }
        for (key, value) in other.strategies {
            *self.strategies.entry(key).or_default() += value;
        }
        for (key, (files, symbols)) in other.languages {
            let slot = self.languages.entry(key).or_default();
            slot.0 += files;
            slot.1 += symbols;
        }
    }
}

fn symbol_row(path: &str, tag: &str, symbol: &Symbol) -> String {
    let kind = match symbol.kind {
        KIND_MODULE => "module",
        KIND_CLASS => "class",
        _ => "function",
    };
    let mut row = String::with_capacity(160);
    row.push_str("{\"id\":");
    push_string(&mut row, &format!("{path}:{}", symbol.key));
    row.push_str(",\"name\":");
    push_string(&mut row, &symbol.name);
    row.push_str(",\"owner\":");
    push_string(&mut row, &symbol.owner);
    row.push_str(",\"file\":");
    push_string(&mut row, path);
    row.push_str(&format!(",\"line\":{},\"end_line\":{},\"kind\":\"{kind}\",\"lang\":\"{tag}\",\"params\":", symbol.line, symbol.end_line));
    push_list(&mut row, &symbol.params);
    if !symbol.bases.is_empty() {
        row.push_str(",\"bases\":");
        push_list(&mut row, &symbol.bases);
    }
    if symbol.visibility != VIS_PRIVATE {
        row.push_str(if symbol.visibility == VIS_PUBLIC { ",\"visibility\":\"public\"" } else { ",\"visibility\":\"protected\"" });
    }
    if !symbol.annotations.is_empty() {
        row.push_str(",\"annotations\":");
        push_list(&mut row, &symbol.annotations);
    }
    row.push('}');
    row
}

/// Coroner's fields on a symbol row, present only when the record carries them
/// (the `coroner-facts` build and a symbol the CST span matched).
#[cfg(feature = "coroner-facts")]
fn push_coroner(row: &mut String, coroner: &CoronerSymbol) {
    let metrics = &coroner.structure;
    row.push_str(&format!(
        ",\"structure_metrics\":{{\"loc\":{},\"branch_count\":{},\"max_nesting_depth\":{},\"param_count\":{},\"is_forwarding_wrapper\":{},\"empty_catch_spans\":[",
        metrics.loc, metrics.branch_count, metrics.max_nesting_depth, metrics.param_count, metrics.is_forwarding_wrapper
    ));
    for (position, (first, last)) in metrics.empty_catch_spans.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str(&format!("[{first},{last}]"));
    }
    row.push_str("],\"mutable_default_params\":[");
    for (position, name) in metrics.mutable_default_params.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        push_string(row, name);
    }
    row.push_str("]}");
    push_comment_metrics(row, &coroner.comments, "comment_metrics");
    row.push_str(",\"resource_events\":[");
    for (position, event) in coroner.resources.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str(&format!("{{\"line\":{},\"event\":\"{}\",\"name\":", event.line, event.kind()));
        push_string(row, &event.name);
        row.push_str(&format!(",\"scoped\":{}}}", event.scoped));
    }
    row.push(']');
    row.push_str(",\"scope_refs\":{\"bindings\":[");
    for (position, binding) in coroner.scopes.bindings.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str("{\"name\":");
        push_string(row, &binding.name);
        row.push_str(&format!(",\"kind\":\"{}\",\"line\":{}}}", if binding.kind == BINDING_PARAM { "param" } else { "local" }, binding.line));
    }
    row.push_str("],\"reads\":{");
    for (position, (name, count)) in coroner.scopes.reads.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        push_string(row, name);
        row.push_str(&format!(":{count}"));
    }
    row.push_str("},\"writes\":{");
    for (position, (name, count)) in coroner.scopes.writes.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        push_string(row, name);
        row.push_str(&format!(":{count}"));
    }
    row.push_str("},\"shadowed\":[");
    for (position, (name, line, shadows)) in coroner.scopes.shadowed.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push('[');
        push_string(row, name);
        row.push_str(&format!(",{line},{shadows}]"));
    }
    row.push_str("],\"unused_returns\":[");
    for (position, (line, start, end)) in coroner.scopes.discarded_calls.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str(&format!("[{line},{start},{end}]"));
    }
    row.push_str("]}");
    row.push_str(",\"cfg_blocks\":{\"terminators\":[");
    for (position, terminator) in coroner.cfg.terminators.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        push_string(row, terminator);
    }
    row.push_str("],\"literal_folds\":[");
    for (position, (line, text, start, end)) in coroner.cfg.literal_folds.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str(&format!("[{line},"));
        push_string(row, text);
        row.push_str(&format!(",{start},{end}]"));
    }
    row.push_str("]},\"unreachable_spans\":[");
    for (position, (first, last, start, end)) in coroner.cfg.unreachable_spans.iter().enumerate() {
        if position > 0 {
            row.push(',');
        }
        row.push_str(&format!("[{first},{last},{start},{end}]"));
    }
    row.push_str("],\"normalized_cst_hash\":");
    push_string(row, &format!("{:016x}", coroner.cst.hash));
    row.push_str(&format!(",\"node_count\":{}", coroner.cst.node_count));
}

/// A comment-metrics object, named or bare (the sources row's file metrics).
#[cfg(feature = "coroner-facts")]
fn push_comment_metrics(row: &mut String, metrics: &CommentMetrics, name: &str) {
    if !name.is_empty() {
        row.push_str(&format!(",\"{name}\":"));
    }
    row.push_str(&format!(
        "{{\"comment_lines\":{},\"code_lines\":{},\"identifier_overlap\":{:.4}}}",
        metrics.comment_lines, metrics.code_lines, metrics.identifier_overlap
    ));
}

fn top(map: HashMap<String, u64>) -> Vec<(String, u64)> {
    let mut rows: Vec<(String, u64)> = map.into_iter().collect();
    rows.sort_unstable_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
