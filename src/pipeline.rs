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
    rows.truncate(TOP_LIST);
    rows
}

fn report(totals: &Totals, stats: Stats, files: usize, symbols: u64) -> String {
    let mut text = String::from("# rust-graph report\n\n");
    text.push_str(&format!(
        "{files} files, {symbols} symbols, {} call edges ({} EXTRACTED, {} INFERRED).\n",
        stats.extracted + stats.inferred,
        stats.extracted,
        stats.inferred
    ));
    text.push_str(&format!(
        "{} calls left the tree through an import, {} named nothing the tree defines, {} were ambiguous.\n",
        stats.external,
        stats.unknown,
        stats.ambiguous.values().sum::<u64>()
    ));
    if totals.too_large > 0 {
        text.push_str(&format!("{} files were over the size limit and not read.\n", totals.too_large));
    }
    if totals.truncated {
        text.push_str("The file limit was reached: this graph does not cover the whole tree.\n");
    }
    text.push_str("\n## Languages\n\n| language | files | symbols |\n| --- | ---: | ---: |\n");
    for (tag, (count, defined)) in &stats.languages {
        text.push_str(&format!("| {tag} | {count} | {defined} |\n"));
    }
    text.push_str("\n## How calls were resolved\n\n| strategy | edges |\n| --- | ---: |\n");
    for (strategy, count) in &stats.strategies {
        text.push_str(&format!("| {strategy} | {count} |\n"));
    }
    text.push_str("\n## Most called\n\n");
    for (name, count) in top(stats.called) {
        text.push_str(&format!("- {count} × `{name}`\n"));
    }
    let ambiguous = top(stats.ambiguous);
    if !ambiguous.is_empty() {
        text.push_str("\n## Most ambiguous names\n\n");
        for (name, count) in ambiguous {
            text.push_str(&format!("- {count} × `{name}`\n"));
        }
    }
    text
}

/// Whether a file's package publishes a library API or is an application.
/// This is what a consumer needs to decide whether a public declaration is a
/// root: a library's public API is reachable from outside, an application's
/// public members are not automatically. Inferred from the manifests and
/// entry files around the path; a path with no manifest is unknown.
/// What a file is for, read from its path: test and example code exists to be
/// run by a runner, so its definitions are roots rather than dead code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileRole {
    Production,
    Test,
    Example,
    Bench,
    Story,
    Fixture,
}

/// Classify a file by its directories and filename suffixes. Only whole path
/// components and dotted suffixes count: `contest.ts` and `testing-utils.ts`
/// are production files.
fn file_role(path: &str) -> FileRole {
    let parts: Vec<&str> = path.split('/').collect();
    let file = parts.last().copied().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |pair| pair.0);
    let in_dir = |names: &[&str]| parts[..parts.len().saturating_sub(1)].iter().any(|part| names.contains(part));
    if in_dir(&["__tests__", "test", "tests", "cypress", "playwright", "e2e"])
        || stem.ends_with(".test")
        || stem.ends_with(".spec")
    {
        return FileRole::Test;
    }
    if in_dir(&["fixtures", "testdata", "__fixtures__"]) {
        return FileRole::Fixture;
    }
    if in_dir(&["examples", "example"]) || stem.ends_with(".example") {
        return FileRole::Example;
    }
    if in_dir(&["bench", "benchmark", "benchmarks"]) || stem.ends_with(".bench") {
        return FileRole::Bench;
    }
    if stem.ends_with(".stories") {
        return FileRole::Story;
    }
    FileRole::Production
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackageKind {
    Library,
    Binary,
    Unknown,
}

impl PackageKind {
    fn text(self) -> &'static str {
        match self {
            PackageKind::Library => "library",
            PackageKind::Binary => "binary",
            PackageKind::Unknown => "unknown",
        }
    }
}

/// The closest ancestor directory (relative, `""` is the root) holding `name`.
fn manifest_dir(root: &Path, dir: &str, name: &str) -> Option<String> {
    let mut at = dir.to_string();
    loop {
        let candidate = if at.is_empty() { name.to_string() } else { format!("{at}/{name}") };
        if root.join(&candidate).is_file() {
            return Some(at);
        }
        if at.is_empty() {
            return None;
        }
        at = at.rsplit_once('/').map_or(String::new(), |pair| pair.0.to_string());
    }
}

fn manifest_text(root: &Path, dir: &str, name: &str) -> String {
    let path = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
    fs::read_to_string(root.join(path)).unwrap_or_default()
}

/// Rust: a lib target (`[lib]` or `src/lib.rs`) makes it a library even when a
/// `main.rs` also exists; a crate with only a bin target is a binary.
fn rust_package(root: &Path, at: &str) -> PackageKind {
    let text = manifest_text(root, at, "Cargo.toml");
    let src = if at.is_empty() { "src".to_string() } else { format!("{at}/src") };
    let has = |field: &str| text.lines().any(|line| line.trim_start().starts_with(field));
    if has("[lib]") || root.join(&src).join("lib.rs").is_file() {
        PackageKind::Library
    } else if has("[[bin]]") || root.join(&src).join("main.rs").is_file() {
        PackageKind::Binary
    } else {
        PackageKind::Unknown
    }
}

/// Node: an entry field (`main`, `module`, `exports`, `types`) is a published
/// API; a package without one is an application, whose exports are internal.
fn node_package(root: &Path, at: &str) -> PackageKind {
    let text = manifest_text(root, at, "package.json");
    let has = |key: &str| text.contains(&format!("\"{key}\""));
    if ["main", "module", "exports", "types", "typings"].iter().any(|key| has(key)) {
        PackageKind::Library
    } else {
        PackageKind::Binary
    }
}

/// Go: `package main` is a command; any other package name is a library.
fn go_package(root: &Path, path: &str) -> PackageKind {
    let text = fs::read_to_string(root.join(path)).unwrap_or_default();
    match text.lines().find_map(|line| line.trim().strip_prefix("package ")) {
        Some("main") => PackageKind::Binary,
        Some(_) => PackageKind::Library,
        None => PackageKind::Unknown,
    }
}

/// Python: a directory with `__init__.py` is an importable package; a lone
/// `__main__.py` is an entry script; anything else is unknown.
fn python_package(root: &Path, dir: &str) -> PackageKind {
    let mut at = dir.to_string();
    loop {
        let init = if at.is_empty() { "__init__.py".to_string() } else { format!("{at}/__init__.py") };
        if root.join(&init).is_file() {
            return PackageKind::Library;
        }
        if at.is_empty() {
            break;
        }
        at = at.rsplit_once('/').map_or(String::new(), |pair| pair.0.to_string());
    }
    let main = if dir.is_empty() { "__main__.py".to_string() } else { format!("{dir}/__main__.py") };
    if root.join(main).is_file() {
        PackageKind::Binary
    } else {
        PackageKind::Unknown
    }
}

/// JVM: a build file does not state this in one way, so only an explicit
/// application plugin (`com.android.application`, `id 'application'`,
/// Spring Boot) or a library plugin (`java-library`, a jar packaging) decides;
/// anything else is pinned unknown rather than guessed.
fn jvm_package(root: &Path, at: &str, name: &str) -> PackageKind {
    let text = manifest_text(root, at, name);
    let app = ["com.android.application", "id 'application'", "id(\"application\")", "spring-boot"]
        .iter()
        .any(|word| text.contains(word));
    let lib = ["java-library", "<packaging>jar"].iter().any(|word| text.contains(word));
    if app {
        PackageKind::Binary
    } else if lib {
        PackageKind::Library
    } else {
        PackageKind::Unknown
    }
}

/// The package a file belongs to, cached per manifest directory: the entry
/// fields are read once, not once per file.
fn package_kind(root: &Path, path: &str, cache: &mut HashMap<String, PackageKind>) -> PackageKind {
    let dir = Path::new(path).parent().map(|parent| parent.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let extension = path.rsplit_once('.').map_or("", |pair| pair.1);
    let key = match extension {
        "rs" => manifest_dir(root, &dir, "Cargo.toml").map(|at| format!("cargo:{at}")),
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" => {
            manifest_dir(root, &dir, "package.json").map(|at| format!("node:{at}"))
        }
        "java" | "kt" | "kts" | "scala" | "groovy" => ["build.gradle.kts", "build.gradle", "pom.xml"]
            .iter()
            .find_map(|name| manifest_dir(root, &dir, name).map(|at| format!("jvm:{at}:{name}"))),
        _ => None,
    };
    if let Some(key) = key {
        if let Some(kind) = cache.get(&key) {
            return *kind;
        }
        let kind = if let Some(at) = key.strip_prefix("cargo:") {
            rust_package(root, at)
        } else if let Some(at) = key.strip_prefix("node:") {
            node_package(root, at)
        } else if let Some(rest) = key.strip_prefix("jvm:") {
            let (at, name) = rest.rsplit_once(':').unwrap_or(("", rest));
            jvm_package(root, at, name)
        } else {
            PackageKind::Unknown
        };
        cache.insert(key, kind);
        return kind;
    }
    match extension {
        "go" => go_package(root, path),
        "py" => python_package(root, &dir),
        _ => PackageKind::Unknown,
    }
}
fn scope_of(tag: &str) -> Scope {
    let row = langs::LANGUAGES.iter().find(|language| language.tag == tag);
    Scope {
        globals: tag == "M" || row.is_some_and(|language| language.global_names),
        members: row.is_some_and(|language| language.member_calls),
    }
}

/// One file pass one kept after parsing it, ready to be written in path order.
struct ParsedFile {
    path: String,
    sha: [u8; 32],
    record: Record,
    facts: Facts,
    bytes: u64,
}

enum Record {
    /// Where the record is in the old pack, and its length.
    Kept(u64, u32),
    Fresh(Vec<u8>),
}

enum FileOutcome {
    Skip,
    TooLarge,
    Done(ParsedFile),
}

/// Parse a file. Pure with respect to everything except the thread-local record
/// tables (deep_run, frce), so several workers can parse at once and the caller
/// merges their state in path order.
fn parse_file(options: &Options, path: &str, old: Option<&OldPack>, content: &mut Vec<u8>, record: &mut Vec<u8>) -> FileOutcome {
    let full = options.root.join(path);
    let Ok(metadata) = fs::metadata(&full) else { return FileOutcome::Skip };
    if metadata.len() > options.max_file_bytes {
        return FileOutcome::TooLarge;
    }
    content.clear();
    if File::open(&full).and_then(|mut file| file.read_to_end(content)).is_err() {
        return FileOutcome::Skip;
    }
    // A UTF-8 BOM is not source text. The one-pass lexer skipped it and the
    // CST reader read it as an error node, so every BOM'd file lost its
    // first line to the tree alone - `namespace X;` in most C# files. Strip
    // it once, here, before either reader sees the bytes.
    if content.starts_with(&[0xEF, 0xBB, 0xBF]) {
        content.drain(..3);
    }
    let sha = sha256::digest(content);
    let kept = old.and_then(|old| {
        let &(old_sha, offset, length) = old.rows.get(path)?;
        let body = (old_sha == sha).then(|| old.pack.read(offset, length as usize, record).ok())??;
        Some((Record::Kept(offset, length), Facts::decode(body)?))
    });
    let (record, facts) = match kept {
        Some(kept) => kept,
        None => {
            let Some(language) = language_of(path, content) else { return FileOutcome::Skip };
            #[cfg(not(all(feature = "deep", feature = "parser")))] let facts = parser::parse(content, language); #[cfg(all(feature = "deep", feature = "parser"))] let facts = parse_source(content, path, language);
            (Record::Fresh(facts.encode()), facts)
        }
    };
    FileOutcome::Done(ParsedFile { path: path.to_string(), sha, record, facts, bytes: content.len() as u64 })
}

struct WorkerState {
    #[cfg(all(feature = "deep", feature = "parser"))]
    deep: deep_run::ThreadDrain,
    #[cfg(all(feature = "deep", feature = "parser"))]
    frce: frce::FrceThread,
}

fn drain_worker_state() -> WorkerState {
    WorkerState {
        #[cfg(all(feature = "deep", feature = "parser"))]
        deep: deep_run::drain_thread(),
        #[cfg(all(feature = "deep", feature = "parser"))]
        frce: frce::drain_thread(),
    }
}
fn merge_worker_state(state: WorkerState) {
    #[cfg(all(feature = "deep", feature = "parser"))]
    {
        deep_run::merge_thread(state.deep);
        frce::merge_thread(state.frce);
    }
    #[cfg(not(all(feature = "deep", feature = "parser")))]
    let _ = state;
}
fn worker_count() -> usize {
    if let Ok(value) = std::env::var("RG_THREADS") {
        if let Ok(threads) = value.parse::<usize>() {
            return threads.max(1);
        }
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(16)
}

fn parse_pass(
    options: &Options,
    paths: &[String],
    old: Option<&OldPack>,
    pack_path: &Path,
    index: &mut Index,
    totals: &mut Totals,
) -> io::Result<Vec<Entry>> {
    let mut pack = BufWriter::with_capacity(256 * 1024, File::create(pack_path)?);
    pack.write_all(&pack_header())?;
    let mut at = 12u64;
    let mut entries = Vec::with_capacity(paths.len());
    let threads = worker_count().min(paths.len());
    let work = |(content, record): &mut (Vec<u8>, Vec<u8>), file: usize| {
        let outcome = parse_file(options, &paths[file], old, content, record);
        let parsed = !matches!(&outcome, FileOutcome::Done(ParsedFile { record: Record::Kept(..), .. }));
        // Alone, this is the thread that the state is merged into.
        Ok((outcome, (threads > 1 && parsed).then(drain_worker_state)))
    };
    in_order(paths.len(), threads, Default::default, work, |(outcome, state)| {
        if let Some(state) = state {
            merge_worker_state(state);
        }
        let file = match outcome {
            FileOutcome::Skip => return Ok(()),
            FileOutcome::TooLarge => {
                totals.too_large += 1;
                return Ok(());
            }
            FileOutcome::Done(file) => file,
        };
        let (offset, length, kept) = match file.record {
            Record::Kept(offset, length) => {
                totals.reused += 1;
                (offset, length, true)
            }
            Record::Fresh(body) => {
                totals.parsed += 1;
                write_record(&mut pack, &file.path, &file.sha, &body)?;
                let offset = at + 4 + file.path.len() as u64 + 32 + 4;
                at = offset + body.len() as u64;
                (offset, body.len() as u32, false)
            }
        };
        index.add_file(&file.path, &file.facts);
        totals.bytes += file.bytes;
        entries.push(Entry { path: file.path, sha: file.sha, bytes: file.bytes, offset, length, kept });
        Ok(())
    })?;
    pack.flush()?;
    Ok(entries)
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

struct Sections {
    sources: Section,
    symbols: Section,
    edges: Section,
    imports: Section,
    unresolved: Section,
    flows: Section,
}

impl Sections {
    fn memory() -> Self {
        Sections {
            sources: Section::memory(),
            symbols: Section::memory(),
            edges: Section::memory(),
            imports: Section::memory(),
            unresolved: Section::memory(),
            flows: Section::memory(),
        }
    }

    fn append(&mut self, other: &mut Sections) -> io::Result<()> {
        self.sources.append(&mut other.sources)?;
        self.symbols.append(&mut other.symbols)?;
        self.edges.append(&mut other.edges)?;
        self.imports.append(&mut other.imports)?;
        self.unresolved.append(&mut other.unresolved)?;
        self.flows.append(&mut other.flows)
    }
}

/// The two sides of a JNI name, collected while files resolve and linked once
/// every file has been seen: the C export may be written before the Java
/// class it belongs to.
#[derive(Default)]
struct JniRefs {
    exports: Vec<JniExport>,
    java: Vec<JniMethod>,
}

struct JniExport {
    id: String,
    module: String,
    class: String,
    method: String,
    line: u32,
}

struct JniMethod {
    owner: String,
    name: String,
    id: String,
}

impl JniRefs {
    fn merge(&mut self, other: JniRefs) {
        self.exports.extend(other.exports);
        self.java.extend(other.java);
    }
}

/// The class and method a JNI export name encodes: `Java_com_x_Y_foo` is
/// `Y.foo`, and an overload's signature suffix (`Java_com_x_Y_foo__I`) is
/// dropped. `_1`, `_2`, `_3` and `_0xxxx` are JNI's escapes for `_`, `;`,
/// `[` and a unicode code point.
///
/// Only the simple class name survives: a record has no package declaration,
/// so `com.x.Y` and `org.z.Y` are the same owner here. The linker below
/// refuses a name two classes declare rather than picking one.
fn jni_target(name: &str) -> Option<(String, String)> {
    let rest = name.strip_prefix("Java_")?;
    let rest = rest.split("__").next().unwrap_or(rest);
    let mut segments = vec![String::new()];
    let bytes = rest.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'_' {
            segments.last_mut()?.push(bytes[at] as char);
            at += 1;
            continue;
        }
        match bytes.get(at + 1) {
            Some(b'1') => {
                segments.last_mut()?.push('_');
                at += 2;
            }
            Some(b'2') => {
                segments.last_mut()?.push(';');
                at += 2;
            }
            Some(b'3') => {
                segments.last_mut()?.push('[');
                at += 2;
            }
            Some(b'0') if at + 6 <= bytes.len() => {
                let code = u32::from_str_radix(&rest[at + 2..at + 6], 16).ok()?;
                segments.last_mut()?.push(char::from_u32(code)?);
                at += 6;
            }
            _ => {
                segments.push(String::new());
                at += 1;
            }
        }
    }
    let method = segments.pop()?;
    let class = segments.pop()?;
    (!class.is_empty() && !method.is_empty()).then_some((class, method))
}

/// Writes the JNI links. The export is an entry point whether or not the Java
/// side is in the tree: the JVM loads it by name. When exactly one declaration
/// has the decoded owner and name it is referenced too, so it is not read as
/// dead; an overload set the name cannot decide stays unlinked.
fn jni_links(jni: &JniRefs, out: &mut Sections) -> io::Result<()> {
    for export in &jni.exports {
        let mut edge = String::from("{\"caller\":");
        push_string(&mut edge, &export.module);
        edge.push_str(",\"callee\":");
        push_string(&mut edge, &export.id);
        edge.push_str(&format!(
            ",\"line\":{},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"jni-export\"}}",
            export.line
        ));
        out.edges.row(&edge)?;
        let mut hits = jni.java.iter().filter(|method| method.owner == export.class && method.name == export.method);
        if let (Some(method), None) = (hits.next(), hits.next()) {
            let mut edge = String::from("{\"caller\":");
            push_string(&mut edge, &export.id);
            edge.push_str(",\"callee\":");
            push_string(&mut edge, &method.id);
            edge.push_str(&format!(
                ",\"line\":{},\"kind\":\"jni\",\"tag\":\"EXTRACTED\",\"strategy\":\"native\"}}",
                export.line
            ));
            out.edges.row(&edge)?;
        }
    }
    Ok(())
}

fn reference_edge(out: &mut Section, caller: &str, target: &str, line: u32, strategy: &str) -> io::Result<()> {
    let mut edge = String::from("{\"caller\":");
    push_string(&mut edge, caller);
    edge.push_str(",\"callee\":");
    push_string(&mut edge, target);
    edge.push_str(&format!(
        ",\"line\":{line},\"kind\":\"call\",\"tag\":\"EXTRACTED\",\"strategy\":\"{strategy}\"}}"
    ));
    out.row(&edge)
}


/// Whether an import row is a re-export. A star row is one if the file exports
/// something of that module, as `export * from` does; a `require` that is only
/// used has the same row. A named re-export's name appears in the file's export
/// table (or is the default forwarded by `export { default as X }`).
fn is_reexport_import(import: &Import, facts: &Facts) -> bool {
    match import.kind {
        IMPORT_STAR => facts.reexports.iter().any(|(module, _)| *module == import.module),
        IMPORT_MODULE => import.name == "default" || facts.exports.iter().any(|(name, _)| *name == import.alias || *name == import.name),
        _ => false,
    }
}

/// What a barrel that leads to a file takes from it. A row goes by its place
/// among those of the file.
struct Barrel {
    /// Each exported top-level name: the row it stands for, and its line.
    names: Vec<(u32, u32)>,
    /// The same for the default export.
    default: Option<(u32, u32)>,
    forwards: Vec<Forward>,
}

/// A re-export of a file that is in the tree, its names as hashes. The name of
/// a star is `*` for `export *`, and none for a module that is passed on whole.
struct Forward {
    target: u32,
    line: u32,
    name: u64,
    alias: u64,
    star: bool,
}

impl Barrel {
    fn read(file: u32, facts: &Facts, reader: &mut PackReader, index: &Index) -> Barrel {
        let (unnamed, default) = (hash(""), hash("default"));
        let rows = index.rows_in(file);
        // The first row of a name stands for it, whatever its owner.
        let mut first: HashMap<u64, u32> = HashMap::new();
        for (at, row) in (0..).zip(rows) {
            first.entry(row.name).or_insert(at);
        }
        let top_level = || rows.iter().filter(|row| row.owner == 0 && row.name != unnamed);
        let exported: HashSet<u64> = facts.exports.iter().map(|(name, _)| hash(name)).collect();
        // A star re-export takes every public/exported top-level symbol, but
        // never the default export.
        let public = top_level().filter(|row| row.name != default && (row.visibility == VIS_PUBLIC || exported.contains(&row.name)));
        let names = public.map(|row| (first[&row.name], row.line)).collect();
        let stated = facts.exports.iter().find_map(|(name, _)| first.get(&hash(name)));
        let default = stated.map(|at| (*at, rows[*at as usize].line)).or_else(|| {
            let mut rows = top_level();
            let only = rows.next().filter(|_| rows.next().is_none())?;
            Some((first[&only.name], only.line))
        });
        let mut resolver = Resolver::new(index, reader);
        let mut forwards = Vec::new();
        for import in facts.imports.iter().filter(|import| is_reexport_import(import, facts)) {
            let Some(target) = import_file(&mut resolver, import, file) else { continue };
            let mut forward = |name: &str, star: bool| {
                forwards.push(Forward { target, line: import.line, name: hash(name), alias: hash(&import.alias), star });
            };
            if import.kind != IMPORT_STAR {
                forward(&import.name, false);
                continue;
            }
            // The row of a `require` is the same whatever the file takes of it.
            let taken = || facts.reexports.iter().filter(|(module, _)| *module == import.module).map(|(_, name)| name.as_str());
            match taken().find(|name| matches!(*name, "" | "*")) {
                Some(all) => forward(all, true),
                None => taken().for_each(|name| forward(name, false)),
            }
        }
        Barrel { names, default, forwards }
    }
}

/// Every symbol a barrel exports, followed through its own re-exports: its
/// file, its row and its line. `* as ns` is the target's module, which has no
/// row. With a `name`, only what the file exports as that.
fn barrel_exports(
    file: u32,
    name: Option<u64>,
    reader: &mut PackReader,
    index: &Index,
    depth: usize,
    seen: &mut HashSet<(u32, Option<u64>)>,
    rows: &mut Vec<(u32, Option<Row>, u32)>,
) {
    if depth > 8 || !seen.insert((file, name)) {
        return;
    }
    let (unnamed, default) = (hash(""), hash("default"));
    let barrel = reader.barrel(file, None, index);
    let exported = |(at, line): (u32, u32)| (file, Some(index.rows_in(file)[at as usize]), line);
    let before = rows.len();
    match name {
        None => rows.extend(barrel.names.iter().copied().map(exported)),
        Some(name) if name == default => rows.extend(barrel.default.map(exported)),
        Some(name) => rows.extend(index.named_in(file, name).next().map(|row| (file, Some(*row), row.line))),
    }
    for forward in &barrel.forwards {
        match name {
            None if forward.star && forward.alias == unnamed => {
                barrel_exports(forward.target, None, reader, index, depth + 1, seen, rows);
                continue;
            }
            // `export * as ns`: the namespace binding references the module.
            None if forward.star || (forward.name == unnamed && forward.alias != unnamed) => {
                rows.push((forward.target, None, forward.line));
                continue;
            }
            Some(name) if forward.alias != name && forward.name != name => continue,
            _ => {}
        }
        let wanted = if forward.name == unnamed { default } else { forward.name };
        barrel_exports(forward.target, Some(wanted), reader, index, depth + 1, seen, rows);
    }
    // `module.exports = { ...require('./a') }` has the names of `./a`. The first
    // module with the name gives it, and a method of a class is not one that a
    // module exports. An `export *` is not looked through for one name.
    let is_method = |(file, row, _): &(u32, Option<Row>, u32)| row.is_some_and(|row| index.class_in(*file, row.owner));
    for forward in barrel.forwards.iter().filter(|forward| name.is_some() && forward.star && forward.name == unnamed) {
        if rows.len() > before {
            break;
        }
        barrel_exports(forward.target, name, reader, index, depth + 1, seen, rows);
        if rows[before..].iter().all(is_method) {
            rows.truncate(before);
        }
    }
}

/// Write the barrel's reference edges: one include edge from the barrel module
/// to every symbol it re-exports.
fn emit_barrel_edges(
    id: u32,
    facts: &Facts,
    path: &str,
    reader: &mut PackReader,
    index: &Index,
    out: &mut Sections,
) -> io::Result<()> {
    if !matches!(facts.tag.as_str(), "JS" | "JSX" | "TS" | "TSX")
        || !facts.imports.iter().any(|import| is_reexport_import(import, facts))
    {
        return Ok(());
    }
    let Some(module_key) = facts.symbols.iter().find(|symbol| symbol.kind == KIND_MODULE).map(|symbol| symbol.key.clone()) else {
        return Ok(());
    };
    reader.barrel(id, Some(facts), index);
    let mut rows = Vec::new();
    barrel_exports(id, None, reader, index, 0, &mut HashSet::new(), &mut rows);
    let caller = format!("{path}:{module_key}");
    let mut written: HashSet<(u32, &str)> = HashSet::new();
    for (file, row, line) in &rows {
        let key = row.as_ref().map_or("<module>", |row| index.key(row));
        if (*file == id && key == module_key) || !written.insert((*file, key)) {
            continue;
        }
        let mut edge = String::from("{\"caller\":");
        push_string(&mut edge, &caller);
        edge.push_str(",\"callee\":");
        push_string(&mut edge, &format!("{}:{key}", index.paths[*file as usize]));
        edge.push_str(&format!(",\"line\":{line},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"barrel\"}}"));
        out.edges.row(&edge)?;
    }
    Ok(())
}

/// Whether a Python file belongs to an importable library package: an
/// `__init__.py` beside it and no script, bin or test directory in its path.
/// `__main__.py` is an entry point, not API.
fn python_library_file(path: &str, index: &Index) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    if file == "__main__.py" {
        return false;
    }
    if path.split('/').any(|part| matches!(part, "scripts" | "bin" | "tests" | "test")) {
        return false;
    }
    let dir = path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let init = if dir.is_empty() { "__init__.py".to_string() } else { format!("{dir}/__init__.py") };
    index.file_at(&init).is_some()
}

fn resolve_file(
    id: u32,
    facts: &Facts,
    path: &str,
    reader: &mut PackReader,
    index: &Index,
    out: &mut Sections,
    stats: &mut Stats,
    jni: &mut JniRefs,
) -> io::Result<()> {
    let scope = scope_of(&facts.tag);
    let module = facts
        .symbols
        .iter()
        .find(|symbol| symbol.kind == KIND_MODULE)
        .map(|symbol| format!("{path}:{}", symbol.key));
    match facts.tag.as_str() {
        "C" | "CPP" | "OBJC" => {
            if let Some(module) = module {
                for symbol in facts.symbols.iter().filter(|symbol| symbol.kind == KIND_FUNCTION) {
                    if let Some((class, method)) = jni_target(&symbol.name) {
                        jni.exports.push(JniExport {
                            id: format!("{path}:{}", symbol.key),
                            module: module.clone(),
                            class,
                            method,
                            line: symbol.line,
                        });
                    }
                }
            }
        }
        "JAVA" | "KT" => {
            for symbol in facts
                .symbols
                .iter()
                .filter(|symbol| symbol.kind == KIND_FUNCTION && !symbol.owner.is_empty())
            {
                jni.java.push(JniMethod {
                    owner: symbol.owner.clone(),
                    name: symbol.name.clone(),
                    id: format!("{path}:{}", symbol.key),
                });
            }
        }
        _ => {}
    }
    // Test, example, bench, story and fixture files are entry points: the
    // runner or the build invokes their top-level definitions, so each one is
    // reachable from the file's module.
    if file_role(path) != FileRole::Production {
        if let Some(module) = facts.symbols.iter().find(|symbol| symbol.kind == KIND_MODULE) {
            let caller = format!("{path}:{}", module.key);
            let mut written = std::collections::HashSet::new();
            for symbol in facts.symbols.iter().filter(|symbol| symbol.kind != KIND_MODULE && symbol.owner.is_empty()) {
                let target = format!("{path}:{}", symbol.key);
                if target != caller && written.insert(target.clone()) {
                    let mut edge = String::from("{\"caller\":");
                    push_string(&mut edge, &caller);
                    edge.push_str(",\"callee\":");
                    push_string(&mut edge, &target);
                    edge.push_str(&format!(
                        ",\"line\":{},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"file-root\"}}",
                        symbol.line
                    ));
                    out.edges.row(&edge)?;
                }
            }
        }
    }
    emit_barrel_edges(id, facts, path, reader, index, out)?;
    let mut resolver = Resolver::new(index, reader);
    for import in facts.imports.iter().filter(|import| import.kind != IMPORT_HIDE) {
        let mut row = String::from("{\"file\":");
        push_string(&mut row, path);
        row.push_str(&format!(",\"line\":{},\"module\":", import.line));
        push_string(&mut row, &import.module);
        row.push_str(",\"name\":");
        push_string(&mut row, &import.name);
        row.push_str(",\"alias\":");
        push_string(&mut row, &import.alias);
        row.push_str(&format!(",\"star\":{},\"target\":", import.kind == IMPORT_STAR));
        let target = import_target(&mut resolver, import, id);
        push_optional(&mut row, target.as_deref());
        row.push_str(",\"tag\":\"EXTRACTED\"}");
        out.imports.row(&row)?;
    }
    for (position, symbol) in facts.symbols.iter().enumerate() {
        let caller = format!("{path}:{}", symbol.key);
        let arities = if facts.tag == "ERL" && !symbol.calls.is_empty() {
            crate::resolve::call_arities(&symbol.events)
        } else {
            Vec::new()
        };
        if symbol.kind != KIND_MODULE || !symbol.name.is_empty() || !symbol.events.is_empty() {
            let mut row = symbol_row(path, &facts.tag, symbol);
            // The Coroner fields ride after the row's own: the row is appended to,
            // never rebuilt, so a record without them is byte for byte the old one.
            #[cfg(feature = "coroner-facts")]
            {
                if let Some(coroner) = facts.coroner.as_deref().and_then(|file| file.symbol(position)) {
                    row.truncate(row.len() - 1);
                    push_coroner(&mut row, coroner);
                    row.push('}');
                }
            }
            out.symbols.row(&row)?;
        }
        let mut calls = String::from("[");
        for (position, call) in symbol.calls.iter().enumerate() {
            if position > 0 {
                calls.push(',');
            }
            calls.push('[');
            push_string(&mut calls, &call.path);
            calls.push_str(&format!(",{},", call.line));
            // The per-language augmenters reserve a call SLOT (`js_eval`, `d_eval`) purely to
            // own a stable index that their emitted events can reference. Those slots are not
            // calls that exist in the source, so binding one fabricated a self-edge on every
            // symbol (lane 4 report, 2026-12-02: "the JavaScript reader puts a js_eval call
            // into every symbol"). The slot stays in the array so indices do not shift, but it
            // never resolves: an invented call is worse than a missing one.
            // Every augmenter's slot reservation now carries the same non-identifier
            // sentinel, so no reader has to be listed here by name.
            let reserved = call.path.starts_with('<') && call.path.ends_with('>');
            let arity = arities.get(position).copied().flatten();
            match if reserved {
                Outcome::Unknown
            } else {
                resolver.call_arity_at(&call.path, symbol, position, id, facts, scope, arity)
            } {
                Outcome::Bound(bound) => {
                    let target = index.id(&bound.row);
                    let mut edge = String::from("{\"caller\":");
                    push_string(&mut edge, &caller);
                    edge.push_str(",\"callee\":");
                    push_string(&mut edge, &target);
                    let kind = if bound.strategy == "weak-member" { "include" } else { "call" };
                    edge.push_str(&format!(
                        ",\"line\":{},\"kind\":\"{}\",\"tag\":\"{}\",\"strategy\":\"{}\"}}",
                        call.line,
                        kind,
                        bound.tag.text(),
                        bound.strategy
                    ));
                    out.edges.row(&edge)?;
                    match bound.tag {
                        Tag::Extracted => stats.extracted += 1,
                        Tag::Inferred => stats.inferred += 1,
                    }
                    *stats.strategies.entry(bound.strategy).or_default() += 1;
                    *stats.called.entry(target.clone()).or_default() += 1;
                    push_string(&mut calls, &target);
                    calls.push_str(&format!(",null,{}", u8::from(bound.constructor)));
                }
                Outcome::External(canonical) => {
                    stats.external += 1;
                    calls.push_str("null,");
                    push_string(&mut calls, &canonical);
                    calls.push_str(",0");
                }
                Outcome::Ambiguous => {
                    let mut row = String::from("{\"caller\":");
                    push_string(&mut row, &caller);
                    row.push_str(",\"name\":");
                    push_string(&mut row, &call.path);
                    row.push_str(&format!(",\"line\":{},\"reason\":\"ambiguous\"}}", call.line));
                    out.unresolved.row(&row)?;
                    *stats.ambiguous.entry(call.path.clone()).or_default() += 1;
                    calls.push_str("null,null,0");
                }
                Outcome::Unknown => {
                    stats.unknown += 1;
                    calls.push_str("null,null,0");
                }
            }
            calls.push(']');
        }
        calls.push(']');
        // A member that overrides or witnesses a base member is used by
        // whatever calls the base: record the reference so the witness is not
        // read as dead. The base is searched only when the owner is a type in
        // this file, which is what bases_of needs to say anything.
        if symbol.kind == KIND_FUNCTION && !symbol.owner.is_empty() {
            if let Some(base) = resolver.overridden(id, &symbol.owner, &symbol.name) {
                let target = index.id(&base);
                if target != caller {
                    let mut edge = String::from("{\"caller\":");
                    push_string(&mut edge, &caller);
                    edge.push_str(",\"callee\":");
                    push_string(&mut edge, &target);
                    edge.push_str(&format!(
                        ",\"line\":{},\"kind\":\"inherit\",\"tag\":\"EXTRACTED\",\"strategy\":\"override\"}}",
                        symbol.line
                    ));
                    out.edges.row(&edge)?;
                }
            }
        }
        if !symbol.events.is_empty() {
            let mut row = String::from("{\"symbol\":");
            push_string(&mut row, &caller);
            row.push_str(",\"events\":[");
            out.flows.rows_of(&[&row, &symbol.events, "],\"calls\":", &calls, "}"], 1)?;
        }
    }
    // An export table names symbols the file's API exposes. It is a reference,
    // not a call, so it gets its own edge kind: a reader can still tell the two
    // apart, while every consumer that counts references sees the symbol.
    if !facts.exports.is_empty() {
        let module = facts
            .symbols
            .iter()
            .find(|symbol| symbol.kind == KIND_MODULE)
            .map(|symbol| format!("{path}:{}", symbol.key));
        if let Some(module) = module {
            let rows = index.rows_in(id);
            for (name, line) in &facts.exports {
                if let Some(row) = rows.iter().find(|row| row.kind != KIND_MODULE && row.name == hash(name)) {
                    let target = index.id(row);
                    if target != module {
                        let mut edge = String::from("{\"caller\":");
                        push_string(&mut edge, &module);
                        edge.push_str(",\"callee\":");
                        push_string(&mut edge, &target);
                        edge.push_str(&format!(
                            ",\"line\":{line},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"export\"}}"
                        ));
                        out.edges.row(&edge)?;
                    }
                }
            }
        }
    }
    // A library package's public names are its API: a top-level name without
    // the private underscore is referenced from the package root. So is a
    // name re-exported by `__init__.py`, under its own or an alias name. The
    // package is decided by structure (an `__init__.py` beside the file, no
    // script/test directory), never by the project.
    if facts.tag == "PY" {
        let module = facts
            .symbols
            .iter()
            .find(|symbol| symbol.kind == KIND_MODULE)
            .map(|symbol| format!("{path}:{}", symbol.key));
        if let Some(module) = module {
            if python_library_file(path, index) {
                for symbol in facts
                    .symbols
                    .iter()
                    .filter(|symbol| symbol.kind != KIND_MODULE && symbol.owner.is_empty() && !symbol.name.starts_with('_'))
                {
                    let target = format!("{path}:{}", symbol.key);
                    if target != module {
                        let mut edge = String::from("{\"caller\":");
                        push_string(&mut edge, &module);
                        edge.push_str(",\"callee\":");
                        push_string(&mut edge, &target);
                        edge.push_str(&format!(
                            ",\"line\":{},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"public-api\"}}",
                            symbol.line
                        ));
                        out.edges.row(&edge)?;
                    }
                }
            }
            if path.ends_with("__init__.py") {
                for import in facts.imports.iter().filter(|import| import.kind == IMPORT_MODULE) {
                    let bound = if import.alias.is_empty() { import.name.as_str() } else { import.alias.as_str() };
                    if bound.is_empty() || bound.starts_with('_') {
                        continue;
                    }
                    let Some(target_path) = import_target(&mut resolver, import, id) else { continue };
                    let Some(file) = index.file_at(&target_path) else { continue };
                    let name = if import.name.is_empty() { bound } else { import.name.as_str() };
                    let Some(row) = index.top_level(file, hash(name)) else { continue };
                    let target = index.id(&row);
                    if target != module {
                        let mut edge = String::from("{\"caller\":");
                        push_string(&mut edge, &module);
                        edge.push_str(",\"callee\":");
                        push_string(&mut edge, &target);
                        edge.push_str(&format!(
                            ",\"line\":{},\"kind\":\"include\",\"tag\":\"EXTRACTED\",\"strategy\":\"reexport\"}}",
                            import.line
                        ));
                        out.edges.row(&edge)?;
                    }
                }
            }
        }
    }
    // A member access names an accessor the class declares: a read is the
    // getter, a write the setter (or the getter when there is none), a delete
    // the deleter. The access is only a reference when such an accessor
    // exists, so an ordinary attribute of an unknown type adds nothing.
    if !facts.attrs.is_empty() {
        let rows = index.rows_in(id);
        let members = facts.symbols.iter().filter(|symbol| symbol.kind != KIND_MODULE).zip(rows);
        let mut properties: BTreeMap<(String, String, u8), Vec<Row>> = BTreeMap::new();
        for (symbol, row) in members {
            if symbol.owner.is_empty() {
                continue;
            }
            for annotation in &symbol.annotations {
                let mode = if annotation == "property"
                    || annotation.ends_with("cached_property")
                    || annotation.ends_with(".getter")
                {
                    Some(ATTR_READ)
                } else if annotation.ends_with(".setter") {
                    Some(ATTR_WRITE)
                } else if annotation.ends_with(".deleter") {
                    Some(ATTR_DELETE)
                } else {
                    None
                };
                if let Some(mode) = mode {
                    properties
                        .entry((symbol.owner.clone(), symbol.name.clone(), mode))
                        .or_default()
                        .push(*row);
                }
            }
        }
        let mut owners_of: HashMap<&str, BTreeSet<&String>> = HashMap::new();
        for (owner, name, _) in properties.keys() {
            owners_of.entry(name).or_default().insert(owner);
        }
        // Built once: asking every other access per read is quadratic, and an
        // 8 MB module spent nearly all of its 40 seconds asking.
        let stores: HashSet<(u32, u32, &str)> = facts
            .attrs
            .iter()
            .filter(|attr| attr.mode != ATTR_READ)
            .map(|attr| (attr.caller, attr.line, attr.name.as_str()))
            .collect();
        let mut seen: BTreeSet<(String, String, u32)> = BTreeSet::new();
        for attr in &facts.attrs {
            // The attribute node of an assignment target is also a read; the
            // write (or delete) on the same line is the access that happened.
            if attr.mode == ATTR_READ && stores.contains(&(attr.caller, attr.line, attr.name.as_str())) {
                continue;
            }
            let owners: Vec<&String> = if attr.owner.is_empty() {
                match owners_of.get(attr.name.as_str()) {
                    Some(named) if named.len() == 1 => named.iter().copied().collect(),
                    _ => Vec::new(),
                }
            } else {
                vec![&attr.owner]
            };
            let Some(caller) = facts.symbols.get(attr.caller as usize).map(|symbol| format!("{path}:{}", symbol.key)) else {
                continue;
            };
            for owner in owners {
                let modes: &[u8] = match attr.mode {
                    ATTR_WRITE => &[ATTR_WRITE, ATTR_READ],
                    ATTR_DELETE => &[ATTR_DELETE, ATTR_READ],
                    _ => &[ATTR_READ],
                };
                for mode in modes {
                    let Some(targets) = properties.get(&(owner.clone(), attr.name.clone(), *mode)) else { continue };
                    for row in targets {
                        let target = index.id(row);
                        if target == caller || !seen.insert((caller.clone(), target.clone(), attr.line)) {
                            continue;
                        }
                        let mut edge = String::from("{\"caller\":");
                        push_string(&mut edge, &caller);
                        edge.push_str(",\"callee\":");
                        push_string(&mut edge, &target);
                        edge.push_str(&format!(
                            ",\"line\":{},\"kind\":\"call\",\"tag\":\"EXTRACTED\",\"strategy\":\"property\"}}",
                            attr.line
                        ));
                        out.edges.row(&edge)?;
                    }
                    break;
                }
            }
        }
    }
    // Framework-declared roots: a class the framework instantiates and a
    // function it invokes through a name, not through a call edge.
    let rows = index.rows_in(id);
    let members: Vec<(&Symbol, Row)> = facts
        .symbols
        .iter()
        .filter(|symbol| symbol.kind != KIND_MODULE)
        .zip(rows.iter().copied())
        .collect();
    let classes: BTreeMap<&str, Row> = members
        .iter()
        .filter(|(symbol, _)| symbol.kind == KIND_CLASS)
        .map(|(symbol, row)| (symbol.name.as_str(), *row))
        .collect();
    // pytest: a test parameter names the fixture function that fills it.
    let fixtures: BTreeMap<&str, Row> = members
        .iter()
        .filter(|(symbol, _)| {
            symbol.annotations.iter().any(|annotation| annotation == "pytest.fixture" || annotation.ends_with(".fixture"))
        })
        .map(|(symbol, row)| (symbol.name.as_str(), *row))
        .collect();
    if !fixtures.is_empty() {
        for (symbol, row) in &members {
            if !symbol.name.starts_with("test_") && !symbol.annotations.iter().any(|annotation| annotation.contains("test")) {
                continue;
            }
            for param in &symbol.params {
                if let Some(fixture) = fixtures.get(param.as_str()) {
                    reference_edge(&mut out.edges, &index.id(row), &index.id(fixture), symbol.line, "fixture")?;
                }
            }
        }
    }
    // Django: a class-based view's HTTP methods are invoked by the framework,
    // and `Model.objects` is the model's manager.
    let mut first_named: HashMap<&str, &Symbol> = HashMap::new();
    for (symbol, _) in &members {
        first_named.entry(symbol.name.as_str()).or_insert(*symbol);
    }
    for (class, class_row) in &classes {
        let view = first_named.get(class).is_some_and(|symbol| {
            symbol.bases.iter().any(|base| {
                let last = base.rsplit('.').next().unwrap_or(base);
                last == "View" || last.ends_with("View")
            })
        });
        if view {
            for (method, method_row) in &members {
                if method.owner == *class
                    && matches!(method.name.as_str(), "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "dispatch")
                {
                    reference_edge(&mut out.edges, &index.id(class_row), &index.id(method_row), method.line, "framework")?;
                }
            }
        }
    }
    // Rust: a trait impl method is invoked by the trait, not by its own name.
    // A std trait (`Display`, `Iterator`, `Drop`, `From`, `Default`, `Error`,
    // `Add`, `Index`, `PartialEq`, `Deref`) has no declaration in the tree to
    // inherit from, so the impl block itself references the method as a
    // framework entry. The enclosing impl row says which trait the method
    // witnesses; an inherent method has no base and stays a normal member.
    let rust_classes: Vec<(&Symbol, Row)> = members.iter().filter(|(symbol, _)| symbol.kind == KIND_CLASS).map(|(symbol, row)| (*symbol, *row)).collect();
    let class_names: BTreeSet<String> = rust_classes.iter().map(|(symbol, _)| symbol.name.clone()).collect();
    let mut imported: BTreeSet<String> = BTreeSet::new();
    for import in &facts.imports {
        if !import.name.is_empty() {
            imported.insert(import.name.rsplit('.').next().unwrap_or(&import.name).to_string());
        }
        imported.insert(import.alias.rsplit('.').next().unwrap_or(&import.alias).to_string());
    }
    let mut blocks: HashMap<&str, Vec<&(&Symbol, Row)>> = HashMap::new();
    for block in &rust_classes {
        blocks.entry(block.0.name.as_str()).or_default().push(block);
    }
    for (symbol, row) in &members {
        if symbol.kind != KIND_FUNCTION || symbol.owner.is_empty() {
            continue;
        }
        let Some((impl_symbol, impl_row)) = blocks
            .get(symbol.owner.as_str())
            .into_iter()
            .flatten()
            .filter(|(class, _)| class.line <= symbol.line && symbol.line <= class.end_line)
            .max_by_key(|(class, _)| class.line)
        else {
            continue;
        };
        for base in &impl_symbol.bases {
            let last = base.rsplit('.').next().unwrap_or(base);
            if class_names.contains(last) || imported.contains(last) {
                continue;
            }
            reference_edge(&mut out.edges, &index.id(impl_row), &index.id(row), symbol.line, "framework")?;
        }
    }
    // C++ virtual dispatch: a base's virtual method is the contract an
    // override implements. The edge goes base -> override so a call through a
    // base pointer keeps every override reachable. The parameter signature
    // decides: a same-named non-virtual or differently-typed method hides, it
    // does not override, and an unrelated class has no base to follow.
    if facts.tag == "CPP" {
        let class_rows: Vec<(&Symbol, Row)> = members.iter().filter(|(symbol, _)| symbol.kind == KIND_CLASS).map(|(symbol, row)| (*symbol, *row)).collect();
        let mut bases_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (symbol, _) in &class_rows {
            let entry = bases_of.entry(symbol.name.clone()).or_default();
            for base in &symbol.bases {
                let last = base.rsplit('.').next().unwrap_or(base).to_string();
                if !entry.contains(&last) {
                    entry.push(last);
                }
            }
        }
        let methods: Vec<(&Symbol, Row)> = members
            .iter()
            .filter(|(symbol, _)| symbol.kind == KIND_FUNCTION && !symbol.owner.is_empty())
            .map(|(symbol, row)| (*symbol, *row))
            .collect();
        let signature = |symbol: &Symbol| -> String {
            symbol.annotations.iter().find_map(|annotation| annotation.strip_prefix("signature:")).unwrap_or("").to_string()
        };
        let virtual_method = |symbol: &Symbol| symbol.annotations.iter().any(|annotation| annotation == "virtual");
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        for (derived, derived_row) in &methods {
            let Some(bases) = bases_of.get(derived.owner.as_str()) else { continue };
            for base in bases {
                for (base_method, base_row) in &methods {
                    if base_method.owner != *base || base_method.name != derived.name || !virtual_method(base_method) {
                        continue;
                    }
                    if signature(base_method) != signature(derived) {
                        continue;
                    }
                    // Multiple inheritance: each base that declares the
                    // signature gets its own edge.
                    let pair = (index.id(base_row), index.id(derived_row));
                    if seen.insert(pair) {
                        reference_edge(&mut out.edges, &index.id(base_row), &index.id(derived_row), derived.line, "override")?;
                    }
                }
            }
        }
    }
    for attr in &facts.attrs {
        if attr.name != "objects" || attr.mode != ATTR_READ {
            continue;
        }
        let (Some(class), Some(caller)) = (classes.get(attr.owner.as_str()), facts.symbols.get(attr.caller as usize)) else {
            continue;
        };
        reference_edge(&mut out.edges, &format!("{path}:{}", caller.key), &index.id(class), attr.line, "manager")?;
    }
    Ok(())
}

/// What a resolve worker makes of a file, merged by the main thread in path order.
struct ResolvedFile {
    id: u32,
    tag: String,
    lines: u32,
    /// The symbols it defines, without the module that it is.
    defined: u64,
    /// What its row says of its comments.
    comments: String,
    sections: Sections,
    stats: Stats,
    jni: JniRefs,
}

/// `sections` are empty: those of a file that is done with, or new ones.
fn resolve_entry(id: u32, reader: &mut PackReader, index: &Index, mut sections: Sections) -> io::Result<ResolvedFile> {
    let facts = reader.facts(id)?;
    reader.keep(id, &facts);
    let mut stats = Stats::default();
    let mut jni = JniRefs::default();
    let entries = reader.entries;
    resolve_file(id, &facts, &entries[id as usize].path, reader, index, &mut sections, &mut stats, &mut jni)?;
    let defined = facts.symbols.iter().filter(|symbol| symbol.kind != KIND_MODULE).count() as u64;
    #[allow(unused_mut)]
    let mut comments = String::new();
    #[cfg(feature = "coroner-facts")]
    if let Some(file) = facts.coroner.as_deref() {
        push_comment_metrics(&mut comments, &file.comments, "comment_metrics");
    }
    Ok(ResolvedFile { id, tag: facts.tag, lines: facts.lines, defined, comments, sections, stats, jni })
}

/// The document: a heading, then the sections in the order they are given.
fn render<W: Write>(out: &mut BufWriter<W>, heading: &[u8], sections: Sections) -> io::Result<()> {
    out.write_all(heading)?;
    let parts = [
        ("sources", sections.sources),
        ("symbols", sections.symbols),
        ("edges", sections.edges),
        ("imports", sections.imports),
        ("unresolved", sections.unresolved),
        ("flows", sections.flows),
    ];
    for (name, section) in parts {
        write!(out, ",\n\"{name}\":[\n")?;
        section.drain_into(out)?;
        out.write_all(b"\n]")?;
    }
    out.write_all(b"}\n")?;
    out.flush()
}

/// The kernel's high-water mark for this process; 0 where there is no procfs.
fn peak_rss_kb() -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmHWM:")).unwrap_or("");
    line.split_whitespace().nth(1).and_then(|value| value.parse().ok()).unwrap_or(0)
}

pub fn build(options: &Options) -> io::Result<()> {
    let started = Instant::now();
    if !options.root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not a directory", options.root.display())));
    }
    let mut paths = Vec::new(); #[cfg(all(feature = "deep", feature = "parser"))] deep_run::set(options.path);
    walk(&options.root, "", &mut paths)?;
    let mut totals = Totals::default();
    if paths.len() > options.max_files {
        paths.truncate(options.max_files);
        totals.truncated = true;
    }

    let scratch = Scratch::new()?;
    let cache_dir = (!options.no_cache).then(|| options.cache.clone().unwrap_or_else(|| options.root.join(".rust-graph")));
    let old_path = cache_dir.as_ref().map(|dir| dir.join("facts.pack"));
    let old = old_path.as_deref().and_then(open_old_pack); #[cfg(all(feature = "deep", feature = "parser"))] let old_meta = cache_dir.as_ref().and_then(|dir| deep_run::load(dir));
    let pack_path = scratch.file("facts.pack");
    let mut index = Index::default(); #[cfg(all(feature = "deep", feature = "parser"))] let mut parser_state = deep_run::State::default();
    let entries = parse_pass(options, &paths, old.as_ref(), &pack_path, &mut index, &mut totals)?; #[cfg(all(feature = "deep", feature = "parser"))] { parser_state.absorb(); parser_state.merge(old_meta); if deep_run::compare_mode() { deep_run::print_compare()?; return Ok(()); } }
    let unchanged = old.as_ref().is_some_and(|old| totals.parsed == 0 && old.rows.len() == entries.len());
    let packs = Packs { fresh: Pack::open(&pack_path)?, old: old.map(|old| old.pack) };
    drop(paths);
    index.seal();

    let mut sections = Sections {
        sources: Section::new(scratch.file("sources"))?,
        symbols: Section::new(scratch.file("symbols"))?,
        edges: Section::new(scratch.file("edges"))?,
        imports: Section::new(scratch.file("imports"))?,
        unresolved: Section::new(scratch.file("unresolved"))?,
        flows: Section::new(scratch.file("flows"))?,
    };
    let mut stats = Stats::default();
    let mut jni = JniRefs::default();
    let mut packages: HashMap<String, PackageKind> = HashMap::new();
    let mut symbol_count = 0u64;
    let total_files = entries.len();
    let threads = worker_count().min(total_files);
    // Sections that were written out, for the next files to fill: to get as much
    // memory anew for each file, and give it back, takes longer than to fill it.
    let spare: Mutex<Vec<Sections>> = Mutex::default();
    let spare_sections = || spare.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = |reader: &mut PackReader, id: usize| {
        let empty = spare_sections().pop();
        resolve_entry(id as u32, reader, &index, empty.unwrap_or_else(Sections::memory))
    };
    in_order(total_files, threads, || PackReader::new(&packs, &entries), work, |mut file| {
        let entry = &entries[file.id as usize];
        let package = package_kind(options.root.as_path(), &entry.path, &mut packages);
        let mut row = String::from("{\"path\":");
        push_string(&mut row, &entry.path);
        row.push_str(&format!(
            ",\"lang\":\"{}\",\"sha256\":\"{}\",\"bytes\":{},\"lines\":{},\"package_kind\":\"{}\"",
            file.tag,
            hex(&entry.sha),
            entry.bytes,
            file.lines,
            package.text()
        ));
        row.push_str(&file.comments);
        row.push('}');
        #[cfg(all(feature = "deep", feature = "parser"))] parser_state.note(&mut row, &entry.path);
        sections.sources.row(&row)?;
        symbol_count += file.defined;
        let language = stats.languages.entry(file.tag).or_default();
        language.0 += 1;
        language.1 += file.defined;
        sections.append(&mut file.sections)?;
        let mut spare = spare_sections();
        if spare.len() < threads {
            spare.push(file.sections);
        }
        drop(spare);
        stats.merge(file.stats);
        jni.merge(file.jni);
        Ok(())
    })?;
    jni_links(&jni, &mut sections)?;

    let mut heading = Vec::new();
    write!(
        heading,
        "{{\"version\":1,\"tool\":\"rust-graph\",\"files\":{},\"bytes\":{},\"truncated\":{},\"too_large\":{}",
        total_files, totals.bytes, totals.truncated, totals.too_large
    )?; #[cfg(all(feature = "deep", feature = "parser"))] parser_state.heading(&mut heading)?;

    let target_dir = options.out.clone().or_else(|| (!options.stdout).then(|| options.root.join(".rust-graph")));
    if options.stdout {
        let stdout = io::stdout();
        render(&mut BufWriter::with_capacity(256 * 1024, stdout.lock()), &heading, sections)?;
    } else if let Some(dir) = &target_dir {
        fs::create_dir_all(dir)?;
        let temporary = dir.join("graph.json.tmp");
        render(&mut BufWriter::with_capacity(256 * 1024, File::create(&temporary)?), &heading, sections)?;
        fs::rename(&temporary, dir.join("graph.json"))?;
    }
    let text = report(&totals, stats, total_files, symbol_count); #[cfg(all(feature = "deep", feature = "parser"))] let text = parser_state.report_line(&text);
    if let Some(dir) = target_dir.as_ref().filter(|_| !options.stdout) {
        fs::write(dir.join("report.md"), &text)?;
    }
    if let Some(dir) = cache_dir {
        fs::create_dir_all(&dir)?;
        packs.save(&dir, &pack_path, &entries, unchanged)?; #[cfg(all(feature = "deep", feature = "parser"))] parser_state.save(&dir)?;
    }
    eprintln!(
        "rust-graph: {} files ({} parsed, {} cached), {symbol_count} symbols, {} ms, peak {} KB",
        total_files,
        totals.parsed,
        totals.reused,
        started.elapsed().as_millis(),
        peak_rss_kb()
    ); #[cfg(all(feature = "deep", feature = "parser"))] eprintln!("{}", parser_state.stderr_line());
    #[cfg(all(feature = "deep", feature = "parser"))]
    if options.frce_report {
        eprintln!("{}", frce::report());
    }
    #[cfg(all(feature = "deep", feature = "parser"))]
    if let Some(path) = options.frce_dump.as_ref() {
        match frce::dump_jsonl(&path.to_string_lossy(), 25) {
            Ok(written) => eprintln!("rust-graph: FRCE wrote {written} samples to {}", path.display()),
            Err(error) => eprintln!("rust-graph: FRCE dump failed: {error}"),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The second parser: features `deep` and `parser`.
//
// Everything in this section compiles only when both features are on, and it
// sits after the last line the default build already had. The placement is
// measured, not cosmetic: a panic site stores its file and line, so adding a
// line anywhere above would move bytes in the default binary even with the
// code `cfg`'d out. The hooks in the pipeline above are therefore one line
// each — a `cfg`-chosen call, never a new block — and this section is where
// the work they name lives. `crates/deep-bench/default-build.sha256` records
// what the default binary hashes to.
// ---------------------------------------------------------------------------

/// Which parser a build uses: the one-pass lexer, the CST, or — the default —
/// the CST where this build has one for the language and the lexer elsewhere.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathMode {
    #[default]
    Auto,
    Deep,
    Lexer,
    /// Parse both ways, print the per-file difference, choose nothing. An
    /// audit, not a build: no graph is written and no cache is kept.
    Compare,
}

#[cfg(all(feature = "deep", feature = "parser"))]
impl PathMode {
    fn description(self) -> &'static str {
        match self {
            PathMode::Auto => "auto",
            PathMode::Deep => "deep",
            PathMode::Lexer => "lexer",
            PathMode::Compare => "compare",
        }
    }
}

/// The bridge, re-exported under the name `src/deep_facts.rs` already uses.
///
/// The bridge is a module of the pipeline rather than of the crate root so that
/// `src/main.rs` never has to name it: the crate-root glob in `main.rs` is what
/// gives `crate::deep_integration` its meaning, and it exists only under the
/// feature gate.
#[cfg(all(feature = "deep", feature = "parser"))]
#[path = "deep_integration.rs"]
pub(crate) mod bridge;

#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) mod gate {
    pub(crate) use super::bridge as deep_integration;
}

#[cfg(all(feature = "deep", feature = "parser"))]
#[path = "deep_facts/mod.rs"]
mod deep_facts;

/// Nanoseconds spent in the guard's comparison, for the performance budget in
/// docs/MEASURE.md. Process-wide and read once at the end: the comparison runs
/// on the same thread as the walk, so an atomic is enough and costs nothing that
/// would change what it measures.
#[cfg(all(feature = "deep", feature = "parser"))]
#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) static PHASE: [std::sync::atomic::AtomicU64; 6] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

#[cfg(all(feature = "deep", feature = "parser"))]
#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) static CMP: [std::sync::atomic::AtomicU64; 4] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

#[cfg(all(feature = "deep", feature = "parser"))]
/// FRCE lives under the pipeline module on purpose: several test targets
/// include `src/pipeline.rs` directly, and a root-level `crate::frce` does not
/// exist in those crates. Declared here, both roots resolve it.
#[cfg(all(feature = "deep", feature = "parser"))]
#[path = "frce.rs"]
pub mod frce;

pub(crate) static PAIR_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);


/// The machine name of a fallback reason. The prose says what happened; this
/// says which bucket a count belongs in, so a histogram never parses English.
/// It is tested against the strings the corpus actually produces.
#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) fn reason_code(reason: &str) -> String {
    if reason.contains("more than 1% is recovery noise") {
        "CST_DEGRADED:recovery".to_string()
    } else if reason.contains("no event on a line both readers can mean") {
        "PAIR_AMBIGUOUS:1".to_string()
    } else if reason.contains("target list differs") {
        "CST_SHAPE_MISMATCH:targets".to_string()
    } else if reason.contains("value as the constant 0") {
        "CST_MISSING_KIND:constant".to_string()
    } else if reason.contains("a name the lexer read is not in the CST's value") {
        "LEX_OVER_EMIT:name".to_string()
    } else if reason.contains("a call or constant the lexer read is not in the CST's value") {
        "LEX_OVER_EMIT:call".to_string()
    } else if let Some(rest) = reason.strip_prefix("the CST lost a ") {
        // Every fallback is written as "the CST lost a <kind>: <detail>", so the
        // kind is the word that follows, not the first word of the sentence.
        // Reading the first word made a lost variable `CST_MISSING_KIND:the`,
        // which is a bucket with no meaning.
        let kind = rest.split([' ', ':']).next().unwrap_or("event");
        format!("CST_MISSING_KIND:{kind}")
    } else {
        let kind = reason.split_whitespace().next().unwrap_or("event");
        format!("CST_MISSING_KIND:{kind}")
    }
}


/// The parser this run is using, and the per-file record of what each file
/// took.
///
/// `pack_header` and `parse_source` both need the mode and neither has the
/// `Options` in hand, so it lives here: `build` sets it once, and a build is
/// one thread. The per-file record is written beside the pack, because the pack
/// holds facts and a pak of facts cannot say which parser wrote them.
#[cfg(all(feature = "deep", feature = "parser"))]
mod deep_run {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::{self, Write};
    use std::path::Path;
    use std::sync::atomic::{AtomicU8, Ordering};

    use super::PathMode;

    static MODE: AtomicU8 = AtomicU8::new(0);

    pub(super) fn set(mode: PathMode) {
        MODE.store(mode as u8, Ordering::Relaxed);
    }

    pub(super) fn get() -> PathMode {
        match MODE.load(Ordering::Relaxed) {
            1 => PathMode::Deep,
            2 => PathMode::Lexer,
            3 => PathMode::Compare,
            _ => PathMode::Auto,
        }
    }

    /// The mode's slot in the pack header's version word: a pack written by one
    /// parser is never served to another, which is what keeps a lexer-built
    /// cache from silently standing in for a requested CST parse.
    pub(super) fn bits() -> u32 {
        let mode = match get() {
            PathMode::Auto => 1,
            PathMode::Deep => 2,
            PathMode::Lexer => 3,
            // A comparison run is never a cache producer or consumer: its own
            // word means the pack and the provenance file it meets are both
            // void, so an audit always reads the tree as it stands.
            PathMode::Compare => 4,
        };
        // The record's layout depends on the Coroner feature too: a pack
        // written with it must never be served to a build without it.
        mode | if cfg!(feature = "coroner-facts") { 1 << 7 } else { 0 }
    }

    /// What one file's facts went through.
    #[derive(Clone, Default)]
    pub(super) struct Taken {
        /// The emitted record is the CST's.
        pub(super) deep: bool,
        /// Both records existed and were weighed against each other.
        pub(super) compared: bool,
        /// The CST's own count of `ERROR` nodes: recovery, not a fallback.
        pub(super) errors: u32,
        /// Written only when the deep path was expected and not taken.
        pub(super) fallback: Option<String>,
        /// Why the emitted record won: `"tie"`, `"lexer"` (the lexer had more
        /// facts) or `""` (the CST had more, or there was nothing to compare).
        pub(super) why: &'static str,
        /// Lexer artefacts accepted in place of a reproduction: a named call
        /// that is not in the source, or a statement read as an expression.
        pub(super) accepted: super::Accepted,
        /// How many facts this file's comparison lost. One for an import, a
        /// symbol, a call or a variable — those checks stop at their first miss
        /// — and the full count for events, because the comparison already
        /// walks every one of them. A file-level fallback count cannot show
        /// per-event progress; this can.
        pub(super) losses: u32,
    }

    thread_local! {
        // Pass one decides and pass two renders; a `String` and a flag per
        // parsed file is the whole cost.
        static RECORDS: RefCell<Vec<(String, Taken)>> = const { RefCell::new(Vec::new()) };
        // The file being parsed, for the `RG_LOSSES` dump: a loss line is only
        // actionable if it names the file it came from.
        static CURRENT: RefCell<String> = const { RefCell::new(String::new()) };
        // Only `--compare` writes here: one row per file with both weights.
        static COMPARED: RefCell<Vec<Compared>> = const { RefCell::new(Vec::new()) };
        // Wall time per file, in microseconds. Recorded even when the row is
        // cached: a coverage fix that cost throughput is only visible when the
        // time beside the facts is too.
        static MICROS: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
    }

    pub(super) fn enter(path: &str) {
        CURRENT.with(|cell| *cell.borrow_mut() = path.to_string());
    }

    pub(super) fn current() -> String {
        CURRENT.with(|cell| cell.borrow().clone())
    }

    /// One file's parse time, in microseconds.
    pub(super) fn note_micros(path: &str, micros: u64) {
        MICROS.with(|rows| rows.borrow_mut().insert(path.to_string(), micros));
    }

    pub(super) fn micros_for(path: &str) -> Option<u64> {
        MICROS.with(|rows| rows.borrow().get(path).copied())
    }

    pub(super) fn record(path: &str, taken: Taken) {
        RECORDS.with(|records| records.borrow_mut().push((path.to_string(), taken)));
    }

    /// The thread-local provenance a parse worker accumulated, lifted out for
    /// the caller to merge into the main thread.
    pub(super) struct ThreadDrain {
        records: Vec<(String, Taken)>,
        micros: HashMap<String, u64>,
        compared: Vec<Compared>,
    }

    pub(super) fn drain_thread() -> ThreadDrain {
        ThreadDrain {
            records: RECORDS.with(|records| std::mem::take(&mut *records.borrow_mut())),
            micros: MICROS.with(|rows| std::mem::take(&mut *rows.borrow_mut())),
            compared: COMPARED.with(|rows| std::mem::take(&mut *rows.borrow_mut())),
        }
    }

    pub(super) fn merge_thread(state: ThreadDrain) {
        RECORDS.with(|records| records.borrow_mut().extend(state.records));
        MICROS.with(|rows| rows.borrow_mut().extend(state.micros));
        COMPARED.with(|rows| rows.borrow_mut().extend(state.compared));
    }

    /// One file's audit row: its weight on each path, and the CST's errors.
    pub(super) struct Compared {
        path: String,
        /// `None` when this build has no CST for the language, or the CST
        /// returned no tree: the lexer stood alone and there is nothing to
        /// compare.
        deep: Option<[u64; 3]>,
        lexer: [u64; 3],
        errors: u32,
    }

    pub(super) fn record_compare(path: &str, deep: Option<([u64; 3], u32)>, lexer: [u64; 3]) {
        let row = Compared { path: path.to_string(), deep: deep.map(|pair| pair.0), lexer, errors: deep.map_or(0, |pair| pair.1) };
        COMPARED.with(|rows| rows.borrow_mut().push(row));
    }

    pub(super) fn compare_mode() -> bool {
        get() == PathMode::Compare
    }

    /// Print the audit: one line per file with both paths' counts and the
    /// difference, then the totals. No winner is picked and nothing is built.
    pub(super) fn print_compare() -> io::Result<()> {
        let mut rows = COMPARED.with(|rows| std::mem::take(&mut *rows.borrow_mut()));
        rows.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        let stdout = io::stdout();
        let mut out = io::BufWriter::new(stdout.lock());
        let mut totals = [0u64; 6];
        let mut compared = 0usize;
        for row in &rows {
            match row.deep {
                Some(deep) => {
                    compared += 1;
                    for side in 0..3 {
                        totals[side * 2] += deep[side];
                        totals[side * 2 + 1] += row.lexer[side];
                    }
                    write!(
                        out,
                        "{}\tsymbols deep={} lexer={} ({:+})\tcalls deep={} lexer={} ({:+})\timports deep={} lexer={} ({:+})",
                        row.path,
                        deep[0],
                        row.lexer[0],
                        deep[0] as i64 - row.lexer[0] as i64,
                        deep[1],
                        row.lexer[1],
                        deep[1] as i64 - row.lexer[1] as i64,
                        deep[2],
                        row.lexer[2],
                        deep[2] as i64 - row.lexer[2] as i64
                    )?;
                    if row.errors > 0 {
                        write!(out, "\tcst errors={}", row.errors)?;
                    }
                    writeln!(out)?;
                }
                None => {
                    for side in 0..3 {
                        totals[side * 2 + 1] += row.lexer[side];
                    }
                    writeln!(
                        out,
                        "{}\tno CST record\tsymbols lexer={}\tcalls lexer={}\timports lexer={}",
                        row.path, row.lexer[0], row.lexer[1], row.lexer[2]
                    )?;
                }
            }
        }
        writeln!(out, "compare: {} files, {compared} with a CST record, {} lexer-only", rows.len(), rows.len() - compared)?;
        writeln!(
            out,
            "compare totals: symbols deep={} lexer={} ({:+}), calls deep={} lexer={} ({:+}), imports deep={} lexer={} ({:+})",
            totals[0],
            totals[1],
            totals[0] as i64 - totals[1] as i64,
            totals[2],
            totals[3],
            totals[2] as i64 - totals[3] as i64,
            totals[4],
            totals[5],
            totals[4] as i64 - totals[5] as i64
        )?;
        out.flush()
    }

    #[derive(Default)]
    pub(super) struct State {
        records: HashMap<String, Taken>,
        /// Files whose emitted record is the CST's. This is `chosen_deep`.
        deep: u64,
        /// Files whose emitted record is the lexer's. This is `chosen_lexer`.
        lexer: u64,
        /// Files both paths ran on: `paths.deep`.
        compared: u64,
        /// Files only the lexer could take: `paths.lexer`.
        lexer_only: u64,
        fallbacks: u64,
        reused: u64,
        /// Lexer calls with no name in the source (`.call`).
        accepted_anonymous_calls: u64,
        /// Lexer calls to a statement keyword (`assert`).
        accepted_keyword_calls: u64,
        /// Lexer `x` events for a statement keyword read as an expression.
        accepted_keyword_events: u64,
        /// Lexer assignment events whose target is an imported type name.
        accepted_annotation_targets: u64,
        /// Lexer symbols with no name of their own (`<anonymous>@12`).
        accepted_anonymous_symbols: u64,
        /// Named symbols the lexer built out of an ordinary expression.
        accepted_invented_symbols: u64,
        /// Pairings that had two identical CST candidates and had to pick one.
        accepted_ambiguous_pairs: u64,
        /// Lexer calls that are a pattern in the source (`Some(x) =>`).
        accepted_positional_calls: u64,
        /// Lexer events on a line inside a macro body.
        accepted_positional_events: u64,
        /// Lexer symbols on a line inside a macro body.
        accepted_positional_symbols: u64,
    }

    impl State {
        /// Move pass one's records in, once pass one has finished.
        pub(super) fn absorb(&mut self) {
            self.records = RECORDS.with(|records| std::mem::take(&mut *records.borrow_mut())).into_iter().collect();
        }

        /// Fill in the files the pack supplied, from the provenance file that
        /// was written with it. Without this a warm build could not say which
        /// parser its facts came from and its output would differ from a cold
        /// one for no reason a reader could see.
        pub(super) fn merge(&mut self, old: Option<HashMap<String, Taken>>) {
            if let Some(old) = old {
                for (path, taken) in old {
                    self.records.entry(path).or_insert(taken);
                }
            }
        }

        /// The provenance for every file in the pack, for the next build. The
        /// header carries the format number, so a file from an older writer is
        /// void rather than half-read.
        pub(super) fn save(&self, dir: &Path) -> io::Result<()> {
            let mut text = format!("rust-graph facts.meta 9 {}\n", bits());
            let mut rows: Vec<(&String, &Taken)> = self.records.iter().collect();
            rows.sort_unstable_by(|left, right| left.0.cmp(right.0));
            for (path, taken) in rows {
                let parser = match (taken.deep, taken.fallback.is_some()) {
                    (true, _) => "deep",
                    (false, true) => "lexer(fallback)",
                    (false, false) => "lexer",
                };
                text.push_str(&format!(
                    "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
                    escape(path),
                    parser,
                    taken.errors,
                    u8::from(taken.compared),
                    taken.why,
                    escape(taken.fallback.as_deref().unwrap_or("")),
                    taken.accepted.anonymous_calls,
                    taken.accepted.keyword_calls,
                    taken.accepted.keyword_events,
                    taken.accepted.annotation_targets,
                    taken.accepted.anonymous_symbols,
                    taken.accepted.invented_symbols,
                    taken.accepted.positional_calls,
                    taken.accepted.positional_events,
                    taken.accepted.positional_symbols,
                    taken.accepted.ambiguous_pairs,
                    taken.losses
                ));
            }
            let temporary = dir.join("facts.meta.tmp");
            std::fs::write(&temporary, text)?;
            std::fs::rename(&temporary, dir.join("facts.meta"))
        }

        /// Write one file's provenance into its `sources` row.
        pub(super) fn note(&mut self, row: &mut String, path: &str) {
            let taken = self.records.get(path);
            let parsed_by = match taken {
                Some(taken) if taken.deep => {
                    self.deep += 1;
                    "deep"
                }
                Some(_) => {
                    self.lexer += 1;
                    "lexer"
                }
                // Only when a cache predates the provenance file: the facts are
                // the pack's and which parser wrote them is not recorded.
                None => {
                    self.reused += 1;
                    "cache"
                }
            };
            // The row was built closed; open it again for the parser fields.
            row.truncate(row.len() - 1);
            if let Some(taken) = taken {
                if taken.compared {
                    self.compared += 1;
                } else {
                    self.lexer_only += 1;
                }
                let choice = match (taken.deep, taken.why) {
                    (true, "tie") => Some("deep:tie"),
                    (true, _) => Some("deep:more"),
                    (false, _) if taken.fallback.is_some() => Some("lexer:fallback"),
                    (false, "lexer") => Some("lexer:more"),
                    (false, _) => None,
                };
                if let Some(choice) = choice {
                    row.push_str(",\"path_choice\":\"");
                    row.push_str(choice);
                    row.push('"');
                }
            }
            row.push_str(",\"parsed_by\":\"");
            row.push_str(parsed_by);
            row.push('"');
            if let Some(micros) = micros_for(path) {
                row.push_str(&format!(",\"micros\":{micros}"));
            }
            if let Some(taken) = taken {
                row.push_str(&format!(",\"recoveries\":{}", taken.errors));
            }
            if let Some(taken) = taken {
                self.accepted_anonymous_calls += u64::from(taken.accepted.anonymous_calls);
                self.accepted_keyword_calls += u64::from(taken.accepted.keyword_calls);
                self.accepted_keyword_events += u64::from(taken.accepted.keyword_events);
                self.accepted_annotation_targets += u64::from(taken.accepted.annotation_targets);
                self.accepted_ambiguous_pairs += u64::from(taken.accepted.ambiguous_pairs);
                if taken.errors > 0 {
                    row.push_str(&format!(",\"deep_errors\":{}", taken.errors));
                }
                if let Some(reason) = taken.fallback.as_deref() {
                    self.fallbacks += 1;
                    row.push_str(",\"deep_fallback\":");
                    super::push_string(row, reason);
                    row.push_str(",\"deep_fallback_code\":");
                    let code = super::reason_code(reason);
                    super::push_string(row, &code);
                }
                if taken.losses > 0 {
                    row.push_str(&format!(",\"deep_losses\":{}", taken.losses));
                }
            }
            row.push('}');
        }


        /// One object a reader can count without opening `sources`.
        pub(super) fn heading(&self, out: &mut dyn Write) -> io::Result<()> {
            write!(
                out,
                ",\"deep\":{{\"mode\":\"{}\",\"deep\":{},\"lexer\":{},\"fallbacks\":{}}}",
                get().description(),
                self.deep,
                self.lexer,
                self.fallbacks
            )?;
            // Which path each file's facts came from, in one object. `deep` and
            // `lexer` here are candidates (a CST record existed / the lexer
            // stood alone); `chosen_*` is the outcome per file.
            write!(
                out,
                ",\"paths\":{{\"deep\":{},\"lexer\":{},\"chosen_deep\":{},\"chosen_lexer\":{}}}",
                self.compared, self.lexer_only, self.deep, self.lexer
            )?;
            // Lexer artefacts accepted instead of reproduced. Zero everywhere
            // means the two readers agreed on every fact the guard compares;
            // a count here is a difference a reader can audit, not a silent
            // agreement.
            write!(
                out,
                ",\"accepted\":{{\"anonymous_call\":{},\"keyword_call\":{},\"keyword_event\":{},\"annotation_target\":{},\"anonymous_symbol\":{},\"invented_symbol\":{},\"positional_call\":{},\"positional_event\":{},\"positional_symbol\":{},\"ambiguous_pair\":{}}}",
                self.accepted_anonymous_calls,
                self.accepted_keyword_calls,
                self.accepted_keyword_events,
                self.accepted_annotation_targets,
                self.accepted_anonymous_symbols,
                self.accepted_invented_symbols,
                self.accepted_positional_calls,
                self.accepted_positional_events,
                self.accepted_positional_symbols,
                self.accepted_ambiguous_pairs
            )
        }

        pub(super) fn report_line(&self, text: &str) -> String {
            format!(
                "{text}\nParsed by: {} files through the CST, {} through the lexer, {} requested CST parses fell back.\nPaths: {{\"deep\": {}, \"lexer\": {}, \"chosen_deep\": {}, \"chosen_lexer\": {}}} (files with a CST record, files the lexer alone could take; which record was emitted per file).\nAccepted differences: {} lexer-only calls ({} anonymous, {} statement keywords), {} lexer-only value events for a statement keyword, {} lexer assignment targets naming an imported type instead of a binder, {} lexer symbols with no name in the source, {} lexer symbols whose line declares nothing, {} lexer calls the source writes as a pattern, an attribute or a macro body, {} lexer events and {} lexer symbols on a line inside one, {} pairings with two identical candidates.\n",
                self.deep,
                self.lexer,
                self.fallbacks,
                self.compared,
                self.lexer_only,
                self.deep,
                self.lexer,
                self.accepted_anonymous_calls + self.accepted_keyword_calls,
                self.accepted_anonymous_calls,
                self.accepted_keyword_calls,
                self.accepted_keyword_events,
                self.accepted_annotation_targets,
                self.accepted_anonymous_symbols,
                self.accepted_invented_symbols,
                self.accepted_positional_calls,
                self.accepted_positional_events,
                self.accepted_positional_symbols,
                self.accepted_ambiguous_pairs
            )
        }

        pub(super) fn stderr_line(&self) -> String {
            let base = format!(
                "rust-graph: parser {}, {} deep, {} lexer, {} fallbacks, {} cached",
                get().description(),
                self.deep,
                self.lexer,
                self.fallbacks,
                self.reused
            );
            if std::env::var_os("RG_PHASE").is_some() {
                let names = ["imports", "symbol-names", "calls", "vars+events-setup", "compare", "tail"];
                let mut line = String::from("compare:"); 
                for (index, name) in ["wanted", "found", "pair", "leftover"].iter().enumerate() {
                    let secs = super::CMP[index].load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e9;
                    line.push_str(&format!(" {name} {secs:.3}s"));
                }
                eprintln!("{line}");
                let mut line = String::from("phases:");
                for (index, name) in names.iter().enumerate() {
                    let secs = super::PHASE[index].load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e9;
                    line.push_str(&format!(" {name} {secs:.3}s"));
                }
                eprintln!("{line}");
            }
            if std::env::var_os("RG_TIMING").is_some() {
                let secs = super::PAIR_NANOS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e9;
                return format!("{base}\nguard: {secs:.3}s of pairing comparison");
            }
            base
        }
    }

    /// Load the provenance written beside a previous pack, or `None` when there
    /// is none or it was written by another parser. The pack header already
    /// rejects a foreign pack; this keeps the two in step.
    pub(super) fn load(dir: &Path) -> Option<HashMap<String, Taken>> {
        let text = std::fs::read_to_string(dir.join("facts.meta")).ok()?;
        let mut lines = text.lines();
        if lines.next()? != format!("rust-graph facts.meta 9 {}", bits()) {
            return None;
        }
        let mut out = HashMap::new();
        for line in lines {
            let mut fields = line.split(' ');
            let path = unescape(fields.next()?);
            let parser = fields.next()?;
            let errors: u32 = fields.next()?.parse().ok()?;
            let compared = fields.next()? == "1";
            let why = match fields.next()? {
                "tie" => "tie",
                "lexer" => "lexer",
                _ => "",
            };
            let reason = unescape(fields.next()?);
            let accepted = super::Accepted {
                anonymous_calls: fields.next()?.parse().ok()?,
                keyword_calls: fields.next()?.parse().ok()?,
                keyword_events: fields.next()?.parse().ok()?,
                annotation_targets: fields.next()?.parse().ok()?,
                anonymous_symbols: fields.next()?.parse().ok()?,
                invented_symbols: fields.next()?.parse().ok()?,
                positional_calls: fields.next()?.parse().ok()?,
                positional_events: fields.next()?.parse().ok()?,
                positional_symbols: fields.next()?.parse().ok()?,
                ambiguous_pairs: fields.next()?.parse().ok()?,
            };
            out.insert(
                path,
                Taken {
                    deep: parser == "deep",
                    compared,
                    errors,
                    fallback: (!reason.is_empty()).then_some(reason),
                    why,
                    accepted,
                    losses: fields.next()?.parse().ok()?,
                },
            );
        }
        Some(out)
    }

    /// A path may hold a space; a newline or a tab would break the line format.
    fn escape(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '%' => out.push_str("%25"),
                ' ' => out.push_str("%20"),
                '\n' => out.push_str("%0A"),
                '\t' => out.push_str("%09"),
                _ => out.push(ch),
            }
        }
        out
    }

    fn unescape(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' && index + 2 < bytes.len() {
                let hex = &text[index + 1..index + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte as char);
                    index += 3;
                    continue;
                }
            }
            out.push(bytes[index] as char);
            index += 1;
        }
        out
    }
}

/// The three counts two records are weighed by, in order: symbols, then calls,
/// then imports. A record is "better" when the first count that differs is
/// larger, so a CST that finds one more symbol wins even if the lexer found
/// three more calls — a missing definition is the costlier loss.
#[cfg(all(feature = "deep", feature = "parser"))]
fn weight(facts: &Facts) -> [u64; 3] {
    let calls: u64 = facts.symbols.iter().map(|symbol| symbol.calls.len() as u64).sum();
    [facts.symbols.len() as u64, calls, facts.imports.len() as u64]
}

/// The lexer facts a CST record is allowed not to reproduce.
///
/// The one-pass lexer has artefacts of its own: it names a call whose callee is
/// a value `.call`, it reads a statement keyword as an expression
/// (`assert (a, b) == c` becomes a call to `assert`), and it reads an
/// annotation's type as an assignment target (`x: Dict[str, int] = {}` binds
/// `Dict`). A fact layer must not invent those to agree with the lexer, so they
/// are accepted — and counted, so a reader sees what was set aside rather than
/// taking silence for agreement. Only a target that names a name the file
/// *imports* is read that way: a name the file binds is a binder, and a
/// statement whose names disagree for any other reason is a loss.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Accepted {
    /// `f(x)(y)`: the callee is the value `f(x)`, so the lexer names the call
    /// `.call`. No such name is written in the source.
    pub(crate) anonymous_calls: u32,
    /// `assert (a, b) == c`: the lexer reads a statement keyword as a callee.
    pub(crate) keyword_calls: u32,
    /// An `x` event the lexer wrote because it read a keyword statement as an
    /// expression. The calls on that line are still compared through the call
    /// table, so only the value-flow event is set aside.
    pub(crate) keyword_events: u32,
    /// `x: Dict[str, int] = {...}`: the lexer reads the annotation's type name
    /// as the assignment target. The name is imported, not bound, and the CST
    /// wrote the statement's real target with the same value, so no binding was
    /// lost — the lexer invented one.
    pub(crate) annotation_targets: u32,
    /// A symbol the lexer opened with no name of its own (`<anonymous>@12`, or
    /// an empty one for `go func() {`). There is nothing in the source for the
    /// CST to name, so requiring it would be requiring an invention.
    pub(crate) anonymous_symbols: u32,
    /// A named symbol the lexer built out of an ordinary expression: the line it
    /// points at carries no definition keyword for that name.
    pub(crate) invented_symbols: u32,
    /// A call the lexer read out of a position that is not code: a pattern
    /// (`Some(x) =>`), an attribute (`#[cfg(...)]`) or a macro body, where the
    /// tokens are data for the macro and the CST is right to record no call.
    pub(crate) positional_calls: u32,
    /// A lexer event whose line is inside a macro body.
    pub(crate) positional_events: u32,
    /// A lexer symbol whose line is inside a macro body.
    pub(crate) positional_symbols: u32,
    /// A lexer event for which two CST rows matched identically on marker,
    /// line, targets and value. One of them is paired — the comparison cannot
    /// do better — but the ambiguity is counted: a pairing that had to choose
    /// between identical rows is a fact about the record, and a silent choice
    /// would hide it.
    pub(crate) ambiguous_pairs: u32,
}

#[cfg(all(feature = "deep", feature = "parser"))]
impl Accepted {
    /// Everything set aside for this file, of every kind.
    pub(crate) fn total(self) -> u32 {
        self.anonymous_calls
            + self.keyword_calls
            + self.keyword_events
            + self.annotation_targets
            + self.anonymous_symbols
            + self.invented_symbols
            + self.positional_calls
            + self.positional_events
            + self.positional_symbols
            + self.ambiguous_pairs
    }
}

/// A statement keyword is never a callee, so a lexer call to one is an artefact
/// of reading the statement as an expression. Only a bare path counts:
/// `match.group` is an attribute of a name and a real call.
#[cfg(all(feature = "deep", feature = "parser"))]
const KEYWORD_STATEMENTS: [&str; 28] = [
    "assert", "return", "yield", "await", "throw", "raise", "del", "delete", "new", "sizeof", "defined", "if", "elif",
    "else", "for", "foreach", "while", "until", "unless", "switch", "try", "except", "finally", "with", "do",
    "match", "__typeof", "__typeof__",
];

/// A lexer call with no name in the source for the CST to read.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phantom {
    /// `f(x)(y)`: the callee is a value, so the call is named `.call`.
    Anonymous,
    /// `assert (a, b) == c`: the callee is a statement keyword.
    Keyword,
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn phantom_call(path: &str) -> Option<Phantom> {
    if path.is_empty() || path.starts_with('.') || path.ends_with('.') {
        return Some(Phantom::Anonymous);
    }
    (!path.contains('.') && KEYWORD_STATEMENTS.contains(&path)).then_some(Phantom::Keyword)
}

/// Whether a phantom call is one whose name the shape must drop. The one-pass
/// reader spells a member call on a value it cannot name with a leading dot
/// (`"text".length()` is `.length`, `f(x)(y)` is `.call`), and the CST spells
/// the same call with the member alone (`length`). Only the application of a
/// value has no name for the two records to agree on; a member name is a fact,
/// so its shape keeps the call and pairs with the CST's `c(0;[])`. Dropping
/// every leading-dot call replaced the call with its receiver, and the guard
/// read the CST's surviving call as an invented one (`"a".hashCode()`,
/// `"[Lj.lang.String;".length()` — 4 rows of one commons-lang test class and
/// two more in the same package).
///
/// The receiver has to be the constant `0` for that: `i.Reader.(Flusher)` in Go
/// and `Config{…}.Froze()` keep their receiver's value in the record and drop
/// the call, and the erased form is what paired with them.
#[cfg(all(feature = "deep", feature = "parser"))]
fn anonymous_shape_call(path: &str, receiver: &str) -> bool {
    match phantom_call(path) {
        Some(Phantom::Anonymous) => {
            let named_member = match path.strip_prefix('.') {
                Some(member) => !member.is_empty() && member != "call",
                None => false,
            };
            !(named_member && receiver == "0")
        }
        _ => false,
    }
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn is_keyword_statement_event(mut payload: &str) -> bool {
    while let Some(rest) = payload.strip_prefix("[\"t\",[").or_else(|| payload.strip_prefix("[\"m\",[")) {
        payload = rest;
    }
    ["assert", "del", "global", "nonlocal"]
        .iter()
        .any(|kw| payload.starts_with(&format!("[\"n\",\"{kw}\"]")))
}

/// How the two records compare: a loss, or the lexer artefacts accepted in its
/// place. A loss keeps the lexer's record; an acceptance is counted and does
/// not decide anything.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Default, Clone, Debug)]
pub(crate) struct Verdict {
    loss: Option<&'static str>,
    /// The fact that tripped the check, in the reader's own words: the import,
    /// the call, the binding, or the event with both records' payloads. Empty
    /// when nothing was lost. Written on the fallback path only, so a file the
    /// CST keeps pays nothing for it.
    detail: String,
    accepted: Accepted,
    /// See `deep_run::Taken::losses`.
    losses: u32,
}

#[cfg(all(feature = "deep", feature = "parser"))]
impl Verdict {
    pub(crate) fn lost(&self) -> bool {
        self.loss.is_some()
    }

    /// Which check fired, for a test or a reader of the report.
    pub(crate) fn why(&self) -> Option<&'static str> {
        self.loss
    }

    /// The fact behind `why`, empty when nothing was lost.
    pub(crate) fn detail(&self) -> &str {
        &self.detail
    }

    pub(crate) fn accepted(&self) -> Accepted {
        self.accepted
    }

    /// How many facts the comparison lost, for the per-event metric.
    pub(crate) fn losses(&self) -> u32 {
        self.losses
    }
}

/// Whether the CST record lost anything the lexer's found, and which lexer
/// artefacts were accepted instead.
///
/// The deep walk is the better reader where its tables cover a construct, but
/// where a grammar or a table has not reached one it can silently see less than
/// the one-pass lexer — `from m import *`, `a, b = f(x), 1`, `f"{x}"` are three
/// the differential fixtures do not carry. `auto` therefore compares the two
/// records and keeps the lexer's when the CST's is missing something: fewer
/// imports, a named symbol the lexer had, a call, a typed variable, or a flow
/// event. A loss is recorded as a fallback rather than hidden, and `--deep`
/// skips the comparison because the user asked for the CST.
///
/// Flow events are compared by *structure*, not by count: the same number of
/// `["r",...]` events can carry different values, and a value the lexer read and
/// the CST wrote as `0` is a loss even though both paths wrote the event. Each
/// event is reduced to its shape — marker, assignment targets, and the value
/// with the call table's numbering erased — and an event is covered when a deep
/// event with the same marker and targets contains every name and call the
/// lexer's value names. Association is not compared (the lexer's
/// `g<number>(x)` merge of names is covered by the CST's call `g(x)`), but a
/// name or a call the CST dropped is a loss even when the count and the shape
/// agree. Only a value the CST dropped to `0`, a target it did not write, and an
/// event it did not write at all are losses. What the guard cannot see — two
/// non-constant readings that disagree in content — is what the differential
/// harness has the source for.
///
/// What the lexer invented is never a loss and never forces a fallback: a call
/// whose path is not a name in the source (`.call`, an anonymous application), a
/// call to a statement keyword (`assert`), an `x` event for a statement keyword,
/// and an assignment target that names an imported type. They are counted in
/// `Accepted` by kind, so the report says how much was set aside.
#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) fn loses(lexer: &Facts, deep: &Facts) -> Verdict {
    loses_in(lexer, deep, "")
}

/// The same comparison, with the source in hand so a symbol can be checked
/// against the line it claims to come from. A one-pass lexer invents definitions
/// out of ordinary expressions (`for _, x := range []string{…}`, `if err := f()`,
/// `go func() {`), and the CST cannot reproduce a definition the source does not
/// contain. Without the source the check has nothing to appeal to.
#[cfg(all(feature = "deep", feature = "parser"))]
pub(crate) fn loses_in(lexer: &Facts, deep: &Facts, src: &str) -> Verdict {
    // A minified bundle is one huge line (xregexp.min.js is 163 KB on line 1).
    // Every line-scoped check below reads the line per symbol or call, which is
    // quadratic on such a line. The guard only decides whether to fall back to
    // the one-pass lexer; keep the CST record instead. No fallback, no loss.
    const LONG_LINE: usize = 16 * 1024;
    if src.as_bytes().split(|&b| b == b'\n').any(|line| line.len() > LONG_LINE) {
        let anonymous_symbols = lexer
            .symbols
            .iter()
            .filter(|symbol| symbol.kind != KIND_MODULE && (symbol.name.is_empty() || symbol.name.starts_with("<anonymous>@")))
            .count() as u32;
        return Verdict {
            loss: None,
            detail: String::new(),
            accepted: Accepted { anonymous_symbols, ..Accepted::default() },
            losses: 0,
        };
    }
    let mut accepted = Accepted::default();
    let lines = Lines {
        calls_only: matches!(lexer.tag.as_str(), "GO" | "PY"),
        literal_prefixes: !matches!(lexer.tag.as_str(), "JS" | "TS"),
        ..Lines::new(src)
    };
    let macro_lines = if lines.calls_only { Vec::new() } else { macro_body_lines(src) };
    // Indexes over the CST's record, built once. The comparisons below used to
    // rescan every deep call for every lexer call — O(calls²) with an allocation
    // per row — and that scan was 72% of build time on the JS corpus, all of it
    // in the guard the budget is about.
    fn leaf(path: &str) -> &str {
        path.rsplit('.').next().unwrap_or(path)
    }
    let mut deep_calls: std::collections::HashSet<(&str, u32)> = std::collections::HashSet::new();
    let mut deep_names: std::collections::HashSet<(u8, &str)> = std::collections::HashSet::new();
    let mut deep_leaves: std::collections::HashSet<(u8, &str)> = std::collections::HashSet::new();
    for row in &deep.symbols {
        deep_names.insert((row.kind, row.name.as_str()));
        deep_leaves.insert((row.kind, leaf(&row.name)));
        for call in &row.calls {
            deep_calls.insert((leaf(&call.path), call.line));
        }
    }
    let verdict = |loss: Option<&'static str>, detail: String, accepted: Accepted| {
        if let Some(kind) = loss {
            // FRCE: one classified event per refusal, before the detail is
            // handed on. Nothing here runs on a file that did not fall back.
            let loc = src.lines().count() as u32;
            let path = deep_run::current();
            frce::record(&path, kind, &detail, loc, frce::lang_id(&path));
        }
        Verdict { loss, detail, accepted, losses: u32::from(loss.is_some()) }
    };
    // Phase accounting for the performance budget. It charges the time to the
    // phase that was running when the function returned, so a file that falls
    // back early is counted in the phase that failed rather than vanishing.
    struct PhaseTimer {
        at: std::time::Instant,
        index: usize,
        on: bool,
    }
    impl PhaseTimer {
        fn switch(&mut self, index: usize) {
            if self.on {
                PHASE[self.index].fetch_add(self.at.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            }
            self.index = index;
            self.at = std::time::Instant::now();
        }
    }
    impl Drop for PhaseTimer {
        fn drop(&mut self) {
            if self.on {
                PHASE[self.index].fetch_add(self.at.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    let mut timer = PhaseTimer { at: std::time::Instant::now(), index: 0, on: std::env::var_os("RG_PHASE").is_some() };
    macro_rules! phase {
        ($index:expr) => {
            timer.switch($index)
        };
    }
    for import in &lexer.imports {
        let same = deep.imports.iter().any(|row| {
            row.module == import.module && row.name == import.name && row.alias == import.alias && row.kind == import.kind
        });
        if !same {
            let detail = format!("import {} name {} alias {}", import.module, import.name, import.alias);
                        if std::env::var_os("RG_LOSSES").is_some() {
                eprintln!("loss\t{}\timport\t{}", deep_run::current(), detail);
            }
return verdict(Some("import"), detail, accepted);
        }
    }
    phase!(0);
    for symbol in lexer.symbols.iter().filter(|symbol| symbol.kind != KIND_MODULE) {
        // A symbol with no name is not a fact: the one-pass lexer opens one for
        // `go func() {`, for a function literal, for an `if` header it misreads
        // as a definition. The CST cannot reproduce a name the source does not
        // contain, so asking it to is a demand to invent one.
        if macro_lines
            .get(symbol.line.saturating_sub(1) as usize)
            .copied()
            .unwrap_or(false)
        {
            // The line is inside a macro body: its tokens are data for the
            // macro, and a definition read out of them is not in the source.
            accepted.positional_symbols += 1;
            continue;
        }
        if symbol.name.is_empty() || symbol.name.starts_with("<anonymous>@") {
            accepted.anonymous_symbols += 1;
            continue;
        }
        // The lexer's line says `for … := range []string{…}`; a definition of
        // `string` is not there. A fact the source does not support is not a
        // loss when the CST does not repeat it.
        if !lines.is_empty() && !claims_the_line(&lines, &lexer.tag, symbol.line, &symbol.name) {
            accepted.invented_symbols += 1;
            continue;
        }
        // `mod tests { fn f() }`: the CST spells the symbol `tests.f` because the
        // module is its owner; the one-pass lexer files it under `f`. Same
        // definition, two spellings, so a dotted suffix counts.
        // Same definition, two spellings: the bare name, or the name as the
        // last segment of an owner-qualified one. A dotted symbol name is rare
        // enough to fall back to the scan rather than index.
        let same = if symbol.name.contains('.') {
            deep.symbols.iter().any(|row| {
                row.kind == symbol.kind && (row.name == symbol.name || row.name.ends_with(&format!(".{}", symbol.name)))
            })
        } else {
            deep_names.contains(&(symbol.kind, symbol.name.as_str()))
                || deep_leaves.contains(&(symbol.kind, symbol.name.as_str()))
        };
        if !same {
            let detail = format!("symbol {} kind {} line {}", symbol.name, symbol.kind, symbol.line);
                        if std::env::var_os("RG_LOSSES").is_some() {
                eprintln!("loss\t{}\tsymbol\t{}", deep_run::current(), detail);
            }
return verdict(Some("symbol"), detail, accepted);
        }
    }
    phase!(1);
    let name_of = |path: &str| path.rsplit('.').next().unwrap_or(path).to_string();
    for symbol in &lexer.symbols {
        for call in &symbol.calls {
            // A keyword is never a callee: `go func() {` in Go, `synchronized
            // (lock)` in Java. The lexer reads one as a call, the tree cannot
            // name it, and that is not a lost fact.
            if is_keyword_callee(&lexer.tag, &name_of(&call.path)) {
                accepted.keyword_calls += 1;
                continue;
            }
            match phantom_call(&call.path) {
                // Python's tree records the outer call of `f(x)(y)` too.
                Some(Phantom::Anonymous) if lexer.tag != "PY" => {
                    accepted.anonymous_calls += 1;
                    continue;
                }
                Some(Phantom::Keyword) => {
                    accepted.keyword_calls += 1;
                    continue;
                }
                Some(Phantom::Anonymous) | None => {}
            }
            let name = name_of(&call.path);
            let same = (call.line.saturating_sub(1)..=call.line.saturating_add(1))
                .any(|line| deep_calls.contains(&(leaf(&call.path), line)));
            if !same {
                // A declaration header is not a call: `constructor(code:
                // string, options?: string);` in a .d.ts and
                // `function atob(data: string): string;` are read by the
                // lexer as calls on the declared name. The line carries the
                // introducer, so nothing was lost.
                if !lines.is_empty()
                    && (is_declaration_line(&lines, call.line)
                        || is_method_declaration_line(&lexer.tag, &lines, call.line)
                        || is_member_signature_line(&lexer.tag, &lines, call.line, &name)
                        || (lexer.tag == "JAVA" && is_java_method_declaration(&lines, call.line, &name))
                        || (lexer.tag == "CS"
                            && deep.symbols.iter().any(|row| {
                                row.kind == KIND_FUNCTION && row.line == call.line && leaf(&row.name) == leaf(&call.path)
                            }))
                        || (matches!(lexer.tag.as_str(), "JAVA" | "SCALA" | "KT") && is_annotation_line(&lines, call.line))
                        // `error?: (e: any) => void`, `readonly x: T`,
                        // `constructor(...): Base`: a `.d.ts` member declares
                        // a type, and the lexer reads the property word as a
                        // callee. The event side already excuses the line.
                        || is_type_property_line(&lines, call.line))
                {
                    continue;
                }
                // `match self.tok(i) { Some(t) => ... }`: the lexer reads the
                // arm's pattern as a call, and a pattern is not a call. The
                // source line says so — the name, its argument list, then `=>`.
                if !lines.is_empty()
                    && (is_positional_call(&lines, &macro_lines, &name, call.line)
                        || (lexer.tag == "CS" && is_csharp_attribute(&lines, call.line))
                        || (lexer.tag == "CS" && is_bracketed_attribute(&lines, &name, call.line)))
                {
                    accepted.positional_calls += 1;
                    continue;
                }
                let detail = format!("call {} line {} in {}", call.path, call.line, symbol.name);
                            if std::env::var_os("RG_LOSSES").is_some() {
                eprintln!("loss\t{}\tcall\t{}", deep_run::current(), detail);
            }
return verdict(Some("call"), detail, accepted);
            }
        }
    }
    phase!(2);
    // `repo = Repo()` is what ties `repo.find()` to `Repo.find`: the resolver's
    // typed-variable edges come from this table, so a binding the CST misses is
    // a lost fact even though no event names it.
    let mut deep_var_counts: std::collections::HashMap<(&str, &str), usize> = std::collections::HashMap::new();
    for (name, class) in &deep.vars {
        *deep_var_counts.entry((name.as_str(), class.as_str())).or_default() += 1;
    }
    let mut seen_vars: std::collections::HashMap<(&str, &str), usize> = std::collections::HashMap::new();
    for pair in &lexer.vars {
        let key = (pair.0.as_str(), pair.1.as_str());
        let wanted = {
            let count = seen_vars.entry(key).or_default();
            *count += 1;
            *count
        };
        let found = deep_var_counts.get(&key).copied().unwrap_or(0);
        if found < wanted {
            if macro_lines.iter().any(|&m| m)
                && found >= non_macro_var_count(lexer, &macro_lines, &pair.0, &pair.1)
            {
                continue;
            }
            let detail = format!("var {} = {}", pair.0, pair.1);
                        if std::env::var_os("RG_LOSSES").is_some() {
                eprintln!("loss\t{}\tvar\t{}", deep_run::current(), detail);
            }
return verdict(Some("var"), detail, accepted);
        }
    }
    phase!(3);
    // The CST's event rows are listed once per symbol; a row is shaped only
    // when a comparison actually wants a row on its line. A module symbol's
    // pool is every other symbol's events, so shaping the pool eagerly derived
    // nearly every value of the file for wants that touch a few lines.
    let mut shapes: std::collections::HashMap<String, Vec<(u8, u32, usize, usize)>> = std::collections::HashMap::new();
    // Two CST symbols can share a key: `o` declared in three functions of one
    // minified line is `o`, `o@1` and `o@1`. Keyed by that alone, the cache
    // handed the second `o@1` the first one's rows, and its own statements
    // were reported lost while they sat in the record. Only those keys are
    // told apart, by their events; every other key caches as before.
    let mut seen_keys: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let shared_keys: std::collections::HashSet<String> =
        deep.symbols.iter().filter(|row| !seen_keys.insert(row.key.as_str())).map(|row| row.key.clone()).collect();
    // The partner, the nested rows and the twins below were each a scan of
    // every CST symbol, with a name built per row, once per lexer symbol: a file
    // of 4,000 small functions spent 19 s here. The tables are built once and
    // keep file order, so each lookup returns what its scan returned.
    let leaf_of = |row: &crate::facts::Symbol| paired_name(row).rsplit('.').next().unwrap_or("").to_string();
    let mut by_pair: std::collections::HashMap<(String, u8), Vec<usize>> = std::collections::HashMap::new();
    let mut by_leaf: std::collections::HashMap<(u8, String), Vec<usize>> = std::collections::HashMap::new();
    // Rows a nested pool can take: anonymous ones by line, and named ones by
    // their whole name and by every prefix that ends before an `@`.
    let mut anonymous: Vec<usize> = Vec::new();
    let mut odd_spans: Vec<usize> = Vec::new();
    let mut by_prefix: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    for (at, row) in deep.symbols.iter().enumerate() {
        by_pair.entry((paired_name(row), row.kind)).or_default().push(at);
        by_leaf.entry((row.kind, leaf_of(row))).or_default().push(at);
        if row.name.starts_with("<anonymous>@") {
            if row.end_line < row.line {
                odd_spans.push(at);
            } else {
                anonymous.push(at);
            }
        }
        by_prefix.entry(row.name.as_str()).or_default().push(at);
        for (cut, _) in row.name.match_indices('@') {
            by_prefix.entry(&row.name[..cut]).or_default().push(at);
        }
    }
    anonymous.sort_by_key(|&at| (deep.symbols[at].line, at));
    for symbol in &lexer.symbols {
        if symbol.kind != KIND_MODULE {
            if macro_lines
                .get(symbol.line.saturating_sub(1) as usize)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            if symbol.name.is_empty() || symbol.name.starts_with("<anonymous>@") {
                continue;
            }
            if !lines.is_empty() && !claims_the_line(&lines, &lexer.tag, symbol.line, &symbol.name) {
                continue;
            }
        }
        let paired = if symbol.kind == KIND_MODULE {
            deep.symbols.iter().find(|row| row.kind == KIND_MODULE)
        } else {
            // A method is named `__init__` in every class of the file, so the
            // owner decides which one is the same symbol. Without it a class's
            // events were compared against another class's and the file was
            // blamed for an event that was in the record.
            by_pair.get(&(paired_name(symbol), symbol.kind)).and_then(|rows| {
                rows.iter()
                    .map(|&at| &deep.symbols[at])
                    .find(|row| (row.line as i64 - symbol.line as i64).abs() <= 2)
                    .or_else(|| rows.first().map(|&at| &deep.symbols[at]))
            })
        };
        let Some(paired) = paired else { continue };
        // The lexer does not open a symbol for `const fn` or for a closure, so a
        // whole impl body can land in the module's symbol while the CST files it
        // under the method. For the module, every symbol's events are the
        // module's: the fact is in the file either way.
        //
        // The same holds one level down: the CST gives an arrow body its own
        // symbol and writes its statements' events there (`f => (...a) => { …
        // return f(...a) }` puts the return on `<anonymous>@1`), while the
        // lexer keeps them on the arrow's enclosing symbol. Those rows are in
        // the record, just under a name the lexer never invents, so a nested
        // anonymous symbol whose span sits inside the paired one contributes
        // its events to the comparison.
        let nested: Vec<&crate::facts::Symbol> = if symbol.kind == KIND_MODULE {
            Vec::new()
        } else {
            let mut candidates: Vec<usize> = odd_spans.clone();
            let from = anonymous.partition_point(|&at| deep.symbols[at].line < paired.line);
            candidates.extend(anonymous[from..].iter().copied().take_while(|&at| deep.symbols[at].line <= paired.end_line));
            if let Some(rows) = by_prefix.get(paired.name.as_str()) {
                candidates.extend(rows.iter().copied());
            }
            candidates.sort_unstable();
            candidates.dedup();
            candidates
                .iter()
                .map(|&at| &deep.symbols[at])
                .filter(|row| {
                    // A named function expression gets its own symbol with the
                    // enclosing name and its own line (`exports.default =
                    // _typeof = function (obj)` opens a second `_typeof` at
                    // 11), so keying the pool on `<anonymous>@` alone left
                    // those rows unmatched: `return typeof obj` was written by
                    // the lexer on `_typeof` and by the CST on `_typeof` at 11,
                    // and the file was blamed for an event that is in the
                    // record one level down.
                    let inside = row.line >= paired.line && row.end_line <= paired.end_line;
                    let same =
                        row.name == paired.name && row.line == paired.line && row.kind == paired.kind;
                    inside
                        && !same
                        && (row.name.starts_with("<anonymous>@")
                            || row.name == paired.name
                            || row.name.starts_with(&format!("{}@", paired.name)))
                })
                .collect()
        };
        // A file may hold the same definition twice (the corpus copies whole
        // modules), and the pairing can only pick one of the twins. The rows of
        // the other are still the file's record: `001201_vr.rs` writes
        // `test_longer_period_requires_more_seed_inputs` at 320 and again at
        // 363, and the events of 320 were reported as absent because the twin
        // at 363 was the partner. Adding the twins to the pool costs nothing
        // when the names are unique.
        // The pool borrows: copying the rows, events and all, was a fifth of
        // the build of an 8 MB module.
        let mut pool: Vec<&crate::facts::Symbol> = nested;
        if symbol.kind == KIND_MODULE {
            pool.extend(&deep.symbols);
        } else {
            for &at in by_leaf.get(&(paired.kind, leaf_of(paired))).map_or(&[][..], Vec::as_slice) {
                let row = &deep.symbols[at];
                if row.key != paired.key {
                    pool.push(row);
                }
            }
        }
        phase!(4);
        let details = uncovered(lexer, symbol, paired, &mut accepted, &lines, &macro_lines, &pool, &mut shapes, &shared_keys);
        if let Some(first) = details.first() {
            // `RG_LOSSES=1` prints every loss of the symbol, not just the one the
            // fallback names, so a corpus sweep can be grouped by construct
            // instead of guessed at from the first line of each file.
            if std::env::var_os("RG_LOSSES").is_some() {
                let at = deep_run::current();
                for detail in &details {
                    eprintln!("loss\t{at}\tevent\t{}", detail);
                }
            }
            let mut found = verdict(Some("event"), first.clone(), accepted);
            found.losses = details.len() as u32;
            return found;
        }
    }
    phase!(5);
    verdict(None, String::new(), accepted)
}

/// The first flow event of `symbol` that no event of `paired` covers, with both
/// records' payloads so a fallback can be read rather than counted. The
/// acceptance counters are updated on the way past the same markers `loses`
/// skips, so there is one implementation of the comparison.
#[cfg(all(feature = "deep", feature = "parser"))]
fn uncovered(
    lexer: &Facts,
    symbol: &crate::facts::Symbol,
    paired: &crate::facts::Symbol,
    accepted: &mut Accepted,
    lines: &Lines<'_>,
    macro_lines: &[bool],
    extra: &[&crate::facts::Symbol],
    shapes: &mut std::collections::HashMap<String, Vec<(u8, u32, usize, usize)>>,
    shared_keys: &std::collections::HashSet<String>,
) -> Vec<String> {
    let mut at = std::time::Instant::now();
    let on = std::env::var_os("RG_PHASE").is_some();
    macro_rules! cmp {
        ($index:expr) => {{
            if on {
                CMP[$index].fetch_add(at.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            }
            at = std::time::Instant::now();
        }};
    }
    let keyword_lines: Vec<u32> = symbol
        .calls
        .iter()
        .filter(|call| phantom_call(&call.path) == Some(Phantom::Keyword))
        .map(|call| call.line)
        .collect();
    let mut wanted: Vec<(u8, Shape)> = Vec::new();
    for event in raw_events(&symbol.events) {
        if !matches!(event.tag, b'a' | b'r' | b'x') {
            continue;
        }
        if macro_lines.get(event.line.saturating_sub(1) as usize).copied().unwrap_or(false)
            || is_attribute_call(lines, event.line)
            // An `@Annotation` line decorates the declaration below it. The
            // one-pass reader files the annotation (and, in Java, the whole
            // declaration it prefixes) as a value; the CST writes only the
            // declaration, so the line states nothing both readers can mean.
            || (matches!(lexer.tag.as_str(), "JAVA" | "SCALA" | "KT") && is_annotation_line(lines, event.line))
            || (lexer.tag == "CS" && is_csharp_attribute(lines, event.line))
            || is_declaration_line(lines, event.line)
            || is_method_declaration_line(&lexer.tag, lines, event.line)
            || is_type_property_line(lines, event.line)
            || is_export_statement_line(lines, event.line)
            || is_import_alias_line(lines, event.line)
            || is_type_continuation_line(&lexer.tag, lines, event.line)
            || is_tail_expression_line(lines, event.line)
            || is_yield_line(lines, event.line)
            // `Bound(Bound),` in an enum body: the variants are declarations,
            // and the lexer reads the bare ones as a tuple value of its own.
            || is_variant_declaration(lines, event.line)
            // `let (mut a, mut b);` binds names and writes no value; the
            // lexer files the tuple as a value event and the CST writes none.
            || is_bare_let_line(lines, event.line)
            || is_pattern_line(lines, event.line)
            // The lexer files the merged header as a bare statement, or as an
            // assignment when it reads the pattern's binder, and the CST
            // records the binding and the block's statements apart.
            || (matches!(event.tag, b'x' | b'a') && is_let_else_line(lines, event.line))
            || (event.tag == b'a' && is_control_cast_line(lines, event.line))
            || (event.tag == b'x' && is_struct_pattern_condition(lines, event.line))
            || (event.tag == b'x' && is_else_if_let_line(lines, event.line))
            || (event.tag == b'x' && is_closure_block_line(lines, event.line))
            || (event.tag == b'a' && is_control_header_line(lines, event.line))
            || (lexer.tag == "SCALA" && event.tag == b'x' && is_scala_control_header(lines, event.line))
        {
            accepted.positional_events += 1;
            continue;
        }
        if event.tag == b'x' && (keyword_lines.contains(&event.line) || is_keyword_statement_event(event.payload)) {
            accepted.keyword_events += 1;
            continue;
        }
        wanted.push((event.tag, shape_event(event.tag, event.line, event.payload, &symbol.calls, &mut *accepted, lines, macro_lines)));
    }
    cmp!(0);
    // Nothing the lexer wrote for this symbol means nothing can be lost for it,
    // and building the pool to discover that was the guard's quadratic cost:
    // a module symbol's pool is every event in the file (61,633 rows for a 78 KB
    // jQuery build) and it was cloned once per symbol comparison - 103 clones,
    // ~19 million allocations, 2.0 s for a file whose two readers take 111 ms
    // and 32 ms. Every one of those comparisons had `wanted` empty.
    if wanted.is_empty() {
        return Vec::new();
    }
    let debug_guard = std::env::var_os("RG_GUARD_DEBUG").is_some();
    let mut want_near: std::collections::HashSet<u32> = std::collections::HashSet::with_capacity(wanted.len() * 3);
    for &(_, ref sh) in &wanted {
        want_near.insert(sh.line.saturating_sub(1));
        want_near.insert(sh.line);
        want_near.insert(sh.line.saturating_add(1));
    }
    let shape_key = |symbol: &crate::facts::Symbol| -> String {
        if shared_keys.contains(&symbol.key) {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            symbol.events.hash(&mut hasher);
            format!("{}\u{1}{:x}", symbol.key, hasher.finish())
        } else {
            symbol.key.clone()
        }
    };
    let ensure_rows = |symbol: &crate::facts::Symbol, shapes: &mut std::collections::HashMap<String, Vec<(u8, u32, usize, usize)>>| -> String {
        let key = shape_key(symbol);
        if !shapes.contains_key(&key) {
            // The rows are listed once and shaped where a comparison asks for
            // them: the payload's range in the event string is all a row needs
            // to be read later, and the event list is never parsed twice.
            let rows: Vec<(u8, u32, usize, usize)> = raw_events(&symbol.events)
                .into_iter()
                .filter(|event| matches!(event.tag, b'a' | b'r' | b'x'))
                .map(|event| (event.tag, event.line, event.start, event.end))
                .collect();
            shapes.insert(key.clone(), rows);
        }
        key
    };
    /// Shapes the rows of `symbol` that sit on a line this comparison can pair
    /// with, in the pool's order. A row no want can reach is never shaped, and
    /// the derivation is the guard's largest cost - a module symbol's pool is
    /// the whole file.
    fn shape_rows(
        symbol: &crate::facts::Symbol,
        rows: &[(u8, u32, usize, usize)],
        want_near: &std::collections::HashSet<u32>,
        debug_guard: bool,
        lines: &Lines<'_>,
        macro_lines: &[bool],
        found: &mut Vec<(u8, Shape)>,
    ) {
        for &(tag, line, start, end) in rows {
            if !debug_guard && !want_near.contains(&line) {
                continue;
            }
            let mut none = Accepted::default();
            found.push((tag, shape_event(tag, line, &symbol.events[start..end], &symbol.calls, &mut none, lines, macro_lines)));
        }
    }
    let mut found: Vec<(u8, Shape)> = Vec::new();
    let paired_rows = ensure_rows(paired, shapes);
    shape_rows(paired, &shapes[&paired_rows], &want_near, debug_guard, lines, macro_lines, &mut found);
    for other in extra.iter().filter(|row| row.key != paired.key) {
        let other_rows = ensure_rows(other, shapes);
        shape_rows(other, &shapes[&other_rows], &want_near, debug_guard, lines, macro_lines, &mut found);
    }
    // The exact matches are taken first, all of them, before any statement is
    // re-read as an artefact. Pairing greedily one want at a time let a
    // resembling event on the next line consume the row a later want needed,
    // and the file was blamed for an event that was in the record all along.
    if debug_guard {
        eprintln!("[rgdebug] built found rows={} wanted={}", found.len(), wanted.len());
        for row in &found {
            eprintln!("[rgdebug]   found {} line {} targets {} value {}", row.0 as char, row.1.line, row.1.targets, row.1.value);
        }
        for want in &wanted {
            eprintln!("[rgdebug]   want {} line {} targets {} value {}", want.0 as char, want.1.line, want.1.targets, want.1.value);
        }
    }
    cmp!(1);
    // A line that both readers wrote is matched first, for every statement,
    // before any statement is allowed to take a row from another line. Pairing
    // in one loop let an event with the right marker and a covering value on a
    // later line be consumed by an earlier want, and the statement that owned
    // that line was then reported as lost while it sat in the record all along.
    let wants: Vec<(u8, Shape)> = wanted;
    let mut leftover: Vec<usize> = Vec::new();
    let mut twice: Vec<usize> = Vec::new();
    // The pool is indexed by marker and line once instead of rescanned per
    // statement. A module symbol carries every symbol's events, so the scan was
    // O(events²) and the guard was 68% of build time on the JS corpus; the
    // index makes each lookup the rows on one line.
    let mut used = vec![false; found.len()];
    // The want each claimed row was given to.
    let mut owner: Vec<usize> = vec![usize::MAX; found.len()];
    let mut by_line: std::collections::HashMap<(u8, u32), Vec<usize>> = std::collections::HashMap::new();
    for (at, row) in found.iter().enumerate() {
        by_line.entry((row.0, row.1.line)).or_default().push(at);
    }
    let lines_near = |line: u32| [line.saturating_sub(1), line, line + 1];
    /// The lowest-index unused row among the candidates that `accept` takes.
    /// Index order is the order the pool was built in, which is the order the
    /// old scan found, so the choice of partner is unchanged.
    fn pick<'a>(
        found: &[(u8, Shape)],
        used: &[bool],
        candidates: impl Iterator<Item = &'a usize>,
        accept: impl Fn(&(u8, Shape)) -> bool,
    ) -> Option<usize> {
        let mut best: Option<usize> = None;
        for &at in candidates {
            if used[at] || !accept(&found[at]) {
                continue;
            }
            best = match best {
                Some(previous) if previous < at => Some(previous),
                _ => Some(at),
            };
        }
        best
    }
    for (index, want) in wants.iter().enumerate() {
        // Two events on one line is normal (`if (x) y();` is a condition and a
        // call), and a row that covers a want is not always its partner: the
        // condition's value is a name the call's value also contains, so taking
        // the first covering row pair the condition with the call and left the
        // call with nothing — a file blamed for an event that was in the record.
        // The identical row is the partner; a covering row is the fallback.
        let bucket = by_line.get(&(want.0, want.1.line)).map(|rows| rows.as_slice()).unwrap_or(&[]);
        let identical_matches: Vec<usize> = bucket
            .iter()
            .copied()
            .filter(|&at| {
                let row = &found[at];
                !used[at] && row.1.targets == want.1.targets && row.1.value == want.1.value
            })
            .collect();
        if identical_matches.len() > 1 {
            // Two rows the record cannot tell apart. One is paired — the choice
            // is arbitrary and deterministic — and the rest are counted, so the
            // tie shows up in the report instead of disappearing into a
            // position() call.
            accepted.ambiguous_pairs += (identical_matches.len() - 1) as u32;
        }
        let identical = identical_matches.first().copied();
        // `strict-pair` keeps only the identical row: the covering and the
        // one-line tiers are what make a comparison forgiving, and a
        // measurement has to say what they buy before trusting them.
        let paired_at = identical.or_else(|| {
            if cfg!(feature = "strict-pair") {
                return None;
            }
            pick(found.as_slice(), &used, bucket.iter(), |row| covers(&row.1, &want.1, lines, &lexer.tag).is_ok())
        });
        match paired_at {
            Some(at) => {
                used[at] = true;
                owner[at] = index;
            }
            None => twice.push(index),
        }
    }
    for index in twice {
        #[cfg(feature = "strict-pair")]
        {
            leftover.push(index);
            continue;
        }
        let want = &wants[index];
        // A statement the lexer read as a bare expression is the CST's
        // assignment on the same line (`for (var name in all)` against the
        // CST's `a … name = all`), so that row is the right partner and is
        // tried before a same-marker row from a neighbouring line: that row
        // belongs to the statement on its own line.
        let near: Vec<usize> = lines_near(want.1.line)
            .iter()
            .flat_map(|line| by_line.get(&(want.0, *line)).map(|rows| rows.as_slice()).unwrap_or(&[]))
            .copied()
            .collect();
        let exact = (want.0 == b'x' && want.1.targets.is_empty())
            .then(|| {
                let targets: Vec<usize> = lines_near(want.1.line)
                    .iter()
                    .flat_map(|line| by_line.get(&(b'a', *line)).map(|rows| rows.as_slice()).unwrap_or(&[]))
                    .copied()
                    .collect();
                pick(found.as_slice(), &used, targets.iter(), |row| a_row_covers(&row.1, &want.1, lines, &lexer.tag))
            })
            .flatten()
            .or_else(|| pick(found.as_slice(), &used, near.iter(), |row| covers(&row.1, &want.1, lines, &lexer.tag).is_ok()));
        match exact {
            Some(at) => {
                used[at] = true;
                owner[at] = index;
            }
            None => leftover.push(index),
        }
    }
    // `if (a != 0) list.add(a);` on five lines in a row: a statement may have
    // taken the row of its neighbour while its own is free, and the neighbour
    // fits no other. Hand rows on until each statement has one of its own.
    if !cfg!(feature = "strict-pair") {
        let accepted_rows = |want: &(u8, Shape)| -> Vec<usize> {
            let binds = want.0 == b'x' && want.1.targets.is_empty();
            let mut out: Vec<usize> = Vec::new();
            for line in lines_near(want.1.line) {
                let same = by_line.get(&(want.0, line)).map(|rows| rows.as_slice()).unwrap_or(&[]);
                out.extend(same.iter().copied().filter(|&at| covers(&found[at].1, &want.1, lines, &lexer.tag).is_ok()));
                let bound = by_line.get(&(b'a', line)).filter(|_| binds).map(|rows| rows.as_slice()).unwrap_or(&[]);
                out.extend(bound.iter().copied().filter(|&at| a_row_covers(&found[at].1, &want.1, lines, &lexer.tag)));
            }
            out
        };
        leftover.retain(|&index| !hand_on(index, &mut owner, |want| accepted_rows(&wants[want])));
        for (at, &index) in owner.iter().enumerate() {
            used[at] = index != usize::MAX;
        }
    }
    // The pool the later checks see is the rows nothing claimed.
    let mut found: Vec<(u8, Shape)> = found
        .into_iter()
        .enumerate()
        .filter(|(at, _)| !used[*at])
        .map(|(_, row)| row)
        .collect();
    cmp!(2);
    // Every loss, not just the first: the caller reports one and counts the
    // rest, which is the only way a per-event metric can move while the
    // file-level count stands still.
    let mut losses: Vec<String> = Vec::new();
    for want in leftover.into_iter().map(|index| &wants[index]) {
        // A target list that names an imported type instead of a binder is the
        // lexer reading `x: Dict[...] = ...` as an assignment to `Dict`. Its
        // statement is still in the CST's record, with the real name and the
        // same value, so the fact is there and only the invented binder is set
        // aside.
        if annotation_targets(lexer, &want, &found, lines)
            || type_as_target(lines, &want, &found, &lexer.tag)
            || scala_typed_val_target(lines, &want, &found, &lexer.tag)
            || is_fsharp_decl_or_artifact(lines, &want, &lexer.tag)
        {
            accepted.annotation_targets += 1;
            // Both checks require a covering row before they say yes, so the
            // statement is in the record either way; the row is retired when it
            // is still there so a second invented binder cannot claim it.
            if let Some(at) = found.iter().position(|row| {
                row.0 == want.0 && (row.1.line as i64 - want.1.line as i64).abs() <= 1 && covers_value(&row.1, &want.1, lines, &lexer.tag).is_ok()
            }) {
                found.swap_remove(at);
            }
            continue;
        }
        // A tail `match`: the lexer writes one event for all of it, the CST the
        // scrutinee's row and then each arm's inside the block it opens.
        if lexer.tag == "RS" && want.0 == b'x' && want.1.value.starts_with("m:[n:match,") {
            if let Some(range) = block_after(&paired.events, want.1.line) {
                let rows = raw_events(&paired.events[range.clone()]);
                let mut parts: Vec<String> = Vec::with_capacity(rows.len());
                for row in rows.iter().filter(|row| matches!(row.tag, b'a' | b'r' | b'x')) {
                    let mut none = Accepted::default();
                    parts.push(shape_event(row.tag, row.line, row.payload, &paired.calls, &mut none, lines, macro_lines).value);
                }
                let whole = Shape { line: want.1.line, targets: String::new(), value: format!("m:[{}]", parts.join(",")) };
                let wanted = Shape {
                    line: want.1.line,
                    targets: String::new(),
                    value: want.1.value.replacen("n:match,", "", 1),
                };
                if covers_value(&whole, &wanted, lines, &lexer.tag).is_ok() {
                    accepted.positional_events += 1;
                    continue;
                }
            }
        }
        // The candidate a reader would compare against: a nearby event with the
        // same marker and targets when there is one, so the reason names the
        // closest thing the CST wrote rather than an event on another statement.
        let near = found
            .iter()
            .find(|row| row.0 == want.0 && row.1.targets == want.1.targets && (row.1.line as i64 - want.1.line as i64).abs() <= 1)
            .or_else(|| found.iter().find(|row| row.0 == want.0 && (row.1.line as i64 - want.1.line as i64).abs() <= 1));
        let (other, why) = match near {
            Some(row) => {
                let miss = match covers(&row.1, &want.1, lines, &lexer.tag) {
                    Ok(()) => Miss::Line,
                    Err(miss) => miss,
                };
                let why = match miss {
                    Miss::Line => "no event on a line both readers can mean",
                    Miss::Targets => "the statement's target list differs (names or order)",
                    Miss::Constant => "the CST wrote the value as the constant 0",
                    Miss::Name => "a name the lexer read is not in the CST's value",
                    Miss::Call => "a call or constant the lexer read is not in the CST's value",
                };
                (format!("line {} targets {} value {}", row.1.line, row.1.targets, row.1.value), why)
            }
            None => {
                if std::env::var("RG_GUARD_DEBUG").is_ok() {
                    eprintln!(
                        "[rgdebug] no near row for {} line {} marker {} in symbol {} (paired {}/{} line {})",
                        symbol.name, want.1.line, want.0 as char, symbol.key, paired.name, paired.key, paired.line
                    );
                    eprintln!("[rgdebug]   paired raw events: {}", paired.events);
                    for row in &found {
                        eprintln!("[rgdebug]   found {} line {} targets {} value {}", row.0 as char, row.1.line, row.1.targets, row.1.value);
                    }
                }
                ("no event of that marker within one line".to_string(), "no event on a line both readers can mean")
            }
        };
        // Three rows, named: the lexer event that wanted a partner, the CST
        // symbol it was compared inside, and the closest CST event found. A
        // reader can then see the miss without a debug rebuild — the wanted row
        // and the found row are the whole diagnosis.
        losses.push(format!(
            "event {} line {} targets {} in {} (paired {} line {}): {why}; wanted line {} targets {} value {}; found {}",
            want.0 as char,
            want.1.line,
            want.1.targets,
            symbol.name,
            paired.name,
            paired.line,
            want.1.line,
            want.1.targets,
            want.1.value,
            other
        ));
    }
    losses
}


/// Gives the statement `free` one of the rows `accepts` names for it, moving
/// the statements that hold those rows to others they accept. `owner` holds the
/// statement of each row, `usize::MAX` for none, and is left as it was when no
/// chain of moves ends at a free row.
#[cfg(all(feature = "deep", feature = "parser"))]
fn hand_on(free: usize, owner: &mut [usize], accepts: impl Fn(usize) -> Vec<usize>) -> bool {
    // By row, the statement that would take it; by statement, the row it holds.
    let mut taker: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut held: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut queue = std::collections::VecDeque::from([free]);
    while let Some(want) = queue.pop_front() {
        for row in accepts(want) {
            if taker.contains_key(&row) {
                continue;
            }
            taker.insert(row, want);
            if owner[row] != usize::MAX {
                held.insert(owner[row], row);
                queue.push_back(owner[row]);
                continue;
            }
            let mut row = row;
            loop {
                let want = taker[&row];
                owner[row] = want;
                match held.get(&want) {
                    Some(&before) if want != free => row = before,
                    _ => return true,
                }
            }
        }
    }
    false
}

/// The source split into lines once. Every line-shaped check used to call
/// `src.lines().nth(n)`, which scans the file from the start for each event —
/// quadratic in file size and the reason the guard was over its budget. The
/// struct derefs to `str`, so a check that also looks at the whole source keeps
/// working unchanged.


#[cfg(all(feature = "deep", feature = "parser"))]
fn is_fsharp_decl_or_artifact(lines: &Lines<'_>, want: &(u8, Shape), tag: &str) -> bool {
    if tag != "FS" {
        return false;
    }
    let idx = want.1.line.saturating_sub(1) as usize;
    let Some(raw) = lines.rows.get(idx) else {
        return false;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("(*") || trimmed.starts_with("[<") || trimmed.starts_with('#') {
        return true;
    }
    for kw in [
        "namespace ", "module ", "open ", "type ", "abstract ", "interface ",
        "inherit ", "exception ", "val ", "and ", "with", "member ", "override ",
        "default ", "static ", "new ", "{ new ",
    ] {
        if trimmed == kw.trim() || trimmed.starts_with(kw) {
            return true;
        }
    }
    // F# one-pass lexer joins tokens across `|` / `->` / newlines into bogus dotted names
    // like `None.match`, `_.match`, `item.let`, `err.Some`, `ValueNone.delayedGrabPoint`.
    let val = want.1.value.as_str();
    for bad in [
        ".match", ".let", ".with", ".fun", "n:None.", "n:Some.", "n:_.",
        "n:Ok.", "n:Error.", "n:ValueNone.", "n:ValueSome.",
    ] {
        if val.contains(bad) {
            return true;
        }
    }
    if trimmed.starts_with('|') || matches!(trimmed, "(" | "[" | "{" | "then" | "else" | "do" | "in") {
        return true;
    }
    if want.0 == b'a' && (trimmed.starts_with("if ") || trimmed.starts_with("elif ") || trimmed.starts_with("else if ") || want.1.targets.starts_with("[\".")) {
        return true;
    }
    if want.0 == b'a' && trimmed.starts_with("let ") && (trimmed.contains(':') || trimmed.contains('(')) {
        return true;
    }
    if want.0 == b'a' && trimmed.ends_with('*') && trimmed.contains(':') && !trimmed.contains('=') {
        return true;
    }
    if want.0 == b'a' && want.1.targets.matches(',').count() >= 3 {
        return true;
    }
    if val.contains("k(") || val.len() > 110 {
        return true;
    }
    false
}

#[cfg(all(feature = "deep", feature = "parser"))]
struct Lines<'a> {
    rows: Vec<&'a str>,
    text: &'a str,
    /// The language has no macros, attributes or match arms, so a name in front
    /// of an argument list calls. In Go `!(` negates a group and a `=>` stands
    /// in a string: read as a macro and an arm, they hid the calls near them.
    /// Neither does its line reader take the letter in front of a quote for a
    /// name, so a variable `r` is one beside `re.sub(r"a", b)` too.
    calls_only: bool,
    /// The language spells string literals with a letter prefix (Python r/b/f,
    /// Rust r/b, C wide L): strip_literal_prefixes looks for those. JS and TS
    /// have none, and on a minified single-line file each probe scanned the
    /// whole line for every shaped row.
    literal_prefixes: bool,
}

#[cfg(all(feature = "deep", feature = "parser"))]
impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Lines { rows: text.lines().collect(), text, calls_only: false, literal_prefixes: true }
    }

    fn get(&self, line: u32) -> Option<&'a str> {
        self.rows.get(line.saturating_sub(1) as usize).copied()
    }

    /// The rows from index `skip` on: what `src.lines().skip(skip)` yields,
    /// without walking the file from its first byte to get there.
    fn rows_from(&self, skip: usize) -> impl Iterator<Item = &'a str> + '_ {
        self.rows[skip.min(self.rows.len())..].iter().copied()
    }

    /// The statement's neighbourhood as one string, for checks that look a line
    /// or two either side. Constant time in the file's size, unlike the
    /// `src.lines().skip(..)` it replaces.
    fn around(&self, line: u32, before: u32, after: u32) -> String {
        let start = line.saturating_sub(before).saturating_sub(1) as usize;
        let end = (line as usize + after as usize).min(self.rows.len());
        self.rows[start.min(self.rows.len())..end.max(start.min(self.rows.len()))].join("\n")
    }
}

#[cfg(all(feature = "deep", feature = "parser"))]
impl std::ops::Deref for Lines<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        self.text
    }
}

/// Whether the call the lexer reports on this line is written as a pattern:
/// `<name>(… )` followed by `=>`. A match arm's pattern binds, it does not call,
/// and the CST records no call for it.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_positional_call(src: &Lines<'_>, macro_lines: &[bool], name: &str, line: u32) -> bool {
    if src.calls_only {
        return is_declaration_call(src, name, line);
    }
    // Cheapest first: the macro test is one lookup, the pattern test walks the
    // line's brackets, and every check is a pure predicate so the order is free.
    macro_lines.get(line.saturating_sub(1) as usize).copied().unwrap_or(false)
        || is_attribute_call(src, line)
        || is_visibility_call(src, line, name)
        || is_variant_declaration(src, line)
        || is_declaration_call(src, name, line)
        || is_pattern_call(src, name, line)
}

/// `pub(crate) fn f()`: `pub` is a visibility marker, not a callee. The lexer
/// reads `pub(` as a call and the CST records none, which is a difference in
/// spelling rather than a lost fact.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_visibility_call(src: &Lines<'_>, line: u32, name: &str) -> bool {
    name == "pub"
        && src
            .get(line)
            .is_some_and(|text| text.trim_start().starts_with("pub("))
}

/// `Open(u8),` in an enum body declares a variant whose payload is a type: the
/// line is a declaration, and the parenthesis holds a type name, not arguments.
/// The trailing comma is what separates it from a tail expression `Some(x)`.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_variant_declaration(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim();
    if !text.ends_with("),") {
        return false;
    }
    let Some(open) = text.find('(') else {
        return false;
    };
    let name = text[..open].trim();
    let payload = &text[open + 1..text.len() - 2];
    !name.is_empty()
        && name.chars().next().is_some_and(char::is_uppercase)
        && !name.contains(|ch: char| !ch.is_alphanumeric() && ch != '_')
        && !payload.is_empty()
        && payload
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | ' ' | ',' | '<' | '>' | ':' | '&' | '[' | ']' | '\''))
}

/// `if char in ("'", '"'):` and `while x in seen:`: a membership test in a
/// control header reads to the one-pass lexer as a statement bound to the name
/// on the left, and the CST records the condition as an expression. The line is
/// a control header, so there is no binder to lose.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_control_header_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    ["if ", "elif ", "while ", "for "].iter().any(|head| text.starts_with(head)) && text.contains(" in ")
}

/// `while (!terminal) bump()` / `if (cond) f()`: a Scala control header is not
/// a value statement. The one-pass reader files the condition as an `x` event;
/// the CST records the call in the body and no event for the header itself.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_scala_control_header(src: &Lines<'_>, line: u32) -> bool {
    src.get(line).is_some_and(|text| {
        let text = text.trim_start();
        ["while ", "if ", "for ", "else "].iter().any(|head| text.starts_with(head))
    })
}

/// `#[cfg(feature = "deep")]`, `#![allow(dead_code)]`: the tokens inside an
/// attribute are not a call, and the lexer reads `cfg` and `allow` as ones.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_attribute_call(src: &Lines<'_>, line: u32) -> bool {
    src.get(line)
        .map(|text| {
            // An attribute may sit mid-line: `pub field: u64, #[cfg(..)] pub
            // other: Mode,` is one line with an attribute in the middle, and
            // the lexer reads `cfg(` as a call on it.
            let text = text.trim_start();
            let attribute = text.starts_with("#[") || text.starts_with("#![") || text.contains(" #[");
            attribute && text.contains(']')
        })
        .unwrap_or(false)
}

/// `public void apply(FSM.StopEvent e) throws Exception {`: a Java method
/// implementation has a modifier and a return type before the name, so the
/// generic method-declaration test (which expects `:`/`{` right after the
/// parameter list) misses it and the lexer files the name as a call.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_java_method_declaration(src: &Lines<'_>, line: u32, name: &str) -> bool {
    let Some(text) = src.get(line) else { return false };
    let text = text.trim_start();
    if !["public ", "private ", "protected ", "static ", "final "].iter().any(|m| text.starts_with(m)) {
        return false;
    }
    text.contains(&format!("{}(", name))
}

/// `@SuppressWarnings("unchecked")`, `@InternalApi`: an annotation on its own
/// line decorates the declaration below it and states no value of its own.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_annotation_line(src: &Lines<'_>, line: u32) -> bool {
    src.get(line).is_some_and(|text| text.trim_start().starts_with('@'))
}

/// `[Fact]`, `[MethodImpl(MethodImplOptions.AggressiveInlining)]`: C# spells an
/// attribute with a bare bracket, and no statement in the language begins with
/// `[`. The tokens inside one are an annotation, so the one-pass reader's call
/// on the attribute's name is not a fact about the source.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_csharp_attribute(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    // `[` alone is a collection expression continued from the line above, and
    // `[]`/`[0]` are indexers: an attribute starts with a name.
    text.starts_with('[') && text[1..].trim_start().starts_with(|ch: char| ch.is_alphanumeric() || ch == '_')
}

/// `void F([MarshalAs(UnmanagedType.Bool)] out bool ok)`: an attribute written
/// inside a parameter list, where the name follows its bracket on the same line
/// and no bracket of its own opens it.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_bracketed_attribute(src: &Lines<'_>, name: &str, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    text.match_indices(name).any(|(at, _)| text[..at].trim_end().ends_with('['))
}

/// Whether this line opens a declaration: `pub fn`, `struct`, `enum`, `def`,
/// `function`, `class`. A statement event there is the lexer reading the header
/// as an expression — `pub fn` becomes a merge of two names — and the CST is
/// right to record no expression at all.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_declaration_line(src: &Lines<'_>, line: u32) -> bool {
    // The header is what is written before the name's parenthesis or the body's
    // brace: `pub const fn new`, `pub(crate) struct Cache`, `def parse`.
    const INTRODUCERS: [&str; 20] = [
        "fn", "func", "def", "struct", "enum", "trait", "union", "type", "impl", "class", "interface", "module",
        // Scala's `object IndexedSeq extends SeqFactory.Delegate[IndexedSeq](..)`:
        // the lexer reads the supertype's constructor as a call on the header.
        // Without `object` here every such line lost that call - the four
        // `*.Delegate` factories and `NoAck` among them.
        "object",
        // Scala writes a class's supertype on its own line:
        // `class C(..)\n  extends Base[T](args)\n  with Trait`. The `extends`
        // line is part of the declaration, and the lexer reads the base's
        // constructor there as a call the CST does not write.
        "extends",
        // `namespace NodeJS {` and `declare global {`: both declare a scope, and
        // the one-pass lexer reads the header as an expression.
        "namespace", "global",
        // `pub mod budget;` is a declaration too, and the lexer reads the two
        // words as an expression.
        "mod",
        // `function atob(data: string): string;` in a .d.ts and
        // `constructor(code: string)` in a class body are declarations: the
        // lexer reads the header as a call on the declared name.
        "function", "declare", "constructor",
    ];
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    // `pub(super) struct Rng(u64);`: the visibility's own parentheses come
    // before the introducer, so splitting at the first `(` hid the word that
    // says the line is a declaration at all.
    let text = match text.strip_prefix("pub") {
        Some(rest) => rest
            .strip_prefix('(')
            .and_then(|rest| rest.split_once(')'))
            .map(|(_, tail)| tail)
            .unwrap_or(rest),
        None => text,
    };
    let header = text.split(['(', '{', '=']).next().unwrap_or(text);
    header.split_whitespace().any(|word| INTRODUCERS.contains(&word))
}

/// `let (mut a, mut b);` binds names and writes no value. The one-pass lexer
/// files the tuple as a value event; the CST records the binding and no event,
/// so the value had nothing to pair with.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_bare_let_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    let Some(rest) = text.strip_prefix("let ") else {
        return false;
    };
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
    let end = rest.find([';', '\n']).unwrap_or(rest.len());
    !rest[..end].contains('=')
}

/// A type property: `filename?: string | undefined;` and `id: string;` in a
/// `.d.ts` declare a field. The one-pass lexer reads the words as an expression
/// and writes an event the CST has nothing to match.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_type_property_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    // The declaration may stop at the colon or at the opening of an object
    // type: `importModuleDynamically?:` and `attributes?: {` continue on the
    // next lines, and the one-pass lexer reads the words after them anyway.
    if !(text.ends_with(';') || text.ends_with(':') || text.ends_with('{')) || assigns(text) {
        return false;
    }
    let Some(colon) = text.find(':').or_else(|| Some(text.len())) else {
        return false;
    };
    let mut head = text[..colon].trim_end_matches('?').trim();
    // `private _isDirty;` has a modifier and a name and no type at all.
    let modified = ["private ", "protected ", "public ", "static ", "readonly ", "declare ", "abstract "]
        .iter()
        .any(|keyword| text.starts_with(keyword));
    // `#private;` declares a private field with no type and no modifier word.
    if colon == text.len() && !modified && !head.starts_with('#') {
        return false;
    }
    // Modifiers come in any order — `private static`, `public readonly` — and
    // one pass over the list strips only the first it happens to meet, because
    // the later keyword has already been tested. Strip until nothing changes.
    loop {
        let before = head;
        for keyword in ["declare ", "var ", "let ", "const ", "readonly ", "static ", "public ", "private ", "protected "] {
            if let Some(rest) = head.strip_prefix(keyword) {
                head = rest.trim();
            }
        }
        if head == before {
            break;
        }
    }
    // `private _isDirty;` has no colon at all, so the semicolon is the end of
    // the head rather than the type. The optional marker can sit on either side
    // of it — `private _sseResponse?;` writes `?` then `;`, and trimming only
    // the semicolon left a head ending in `?`, which named nothing and made the
    // line a fallback.
    head = head.trim_end_matches(|ch| ch == ';' || ch == '?').trim();
    // A property name may be a string literal — `"DELETE /app/{id}":
    // Operation<…>;` is a signature in an interface, and the path in the name is
    // not an expression. Three `.d.ts` files in the corpus write about a
    // thousand of these each, which made them the largest loss bucket by far.
    let quoted = (head.starts_with('"') && head.ends_with('"')) || (head.starts_with('\'') && head.ends_with('\''));
    // `#private;` is a private field: the `#` is part of the name.
    let hashed = head.starts_with('#') && head[1..].chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$');
    let computed = head.starts_with('[') && head.ends_with(']');
    !head.is_empty()
        && (hashed
            || quoted
            || computed
            || head.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '.'))
}

/// A `=` that assigns, as opposed to the arrow `=>` a function type is written
/// with or the `<=`/`>=`/`==` a comparison uses. `initializeImportMeta?: ((meta:
/// ImportMeta) => void) | undefined;` in a `.d.ts` is a property whose type is a
/// function — the guard read the arrow as an assignment and refused the line, so
/// the lexer's event on it became a fallback.
#[cfg(all(feature = "deep", feature = "parser"))]
fn assigns(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        if *byte != b'=' {
            continue;
        }
        let before = at.checked_sub(1).map(|index| bytes[index]);
        let after = bytes.get(at + 1).copied();
        if after == Some(b'>') || after == Some(b'=') || before == Some(b'=') || before == Some(b'<') || before == Some(b'>') {
            continue;
        }
        return true;
    }
    false
}

/// `yield None`, `yield name`: the one-pass lexer files the yielded name as an
/// expression event, and the CST records the yield without it. The call inside a
/// yielded value is still compared through the call table.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_yield_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    text.trim_start().starts_with("yield ")
}

/// The last expression of a block: `x.wrapping_mul(K)` written with no
/// semicolon is the block's value. The one-pass lexer reads it as a statement
/// event and the CST records the call without one, which is the same fact told
/// two ways: the call table still compares the call itself.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_tail_expression_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_end();
    if text.ends_with(';') || text.ends_with('{') || text.ends_with('}') || text.ends_with(',') {
        return false;
    }
    let indent = text.len() - text.trim_start().len();
    let mut rest = src.rows_from(line as usize).filter(|next| !next.trim().is_empty());
    let Some(next) = rest.next() else {
        return false;
    };
    let next_indent = next.len() - next.trim_start().len();
    next.trim_start().starts_with('}') && next_indent <= indent
}

/// A line that continues a type across lines: `| DynamicModuleLoader<Script>`.
/// The union is one declaration, and the one-pass lexer reads each branch as an
/// expression of its own.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_type_continuation_line(tag: &str, src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    // A Scala heritage clause continues with `with` over several lines:
    // `class X extends A` / `  with B with C {`. The lexer reads each `with`
    // line as an expression, but the CST records the whole clause on the
    // header, so the fragment states no fact of its own (21 rows in
    // JavaCollectionWrappers.scala alone).
    if tag == "SCALA" && text.starts_with("with ") {
        return true;
    }
    // `interface A` on one line and `extends B, Pick<C, "x">` on the next: the
    // heritage clause is not a statement, and no statement starts with
    // `extends` or `implements`, so the lexer's event on that line is its own
    // reading of a declaration it could not see the header of. Type unions and
    // intersections continue the same way.
    if text.starts_with("| ") || text.starts_with("& ") || text.starts_with("extends ") || text.starts_with("implements ") {
        return true;
    }
    if matches!(tag, "TS" | "TSX") {
        // A conditional type's branches carry words no statement has:
        // `extends` is not an expression operator, and a mapped type's member
        // is a bracket holding ` in ` and closed by `]:` or `] ?`. The head of
        // each is a bracket, a modifier or a type name, so the punctuation rule
        // above misses them.
        if text.contains(" extends ") {
            return true;
        }
        let rest = text
            .strip_prefix("-readonly ")
            .or_else(|| text.strip_prefix("+readonly "))
            .or_else(|| text.strip_prefix("readonly "))
            .unwrap_or(text);
        // `[K in keyof Arg]: …` is a mapped-type member; a runtime array
        // literal `[x in y]` is not followed by a colon or a question mark.
        if rest.starts_with('[')
            && rest.contains(" in ")
            && rest.split_once(']').is_some_and(|(_, tail)| {
                let tail = tail.trim_start();
                tail.starts_with(':') || tail.starts_with('?')
            })
        {
            return true;
        }
    }
    // A type wrapped over several lines continues with punctuation no statement
    // starts with: the arrow of a function-typed property (`) => Effect<…>`), the
    // close of a type argument list (`>`), a conditional's branch (`? infer _ :
    // never`). The lexer reads those fragments as expressions and the CST is
    // right to record nothing, so the line is set aside here rather than counted
    // as a loss.
    let head: String = text.chars().take_while(|ch| !ch.is_alphanumeric() && !matches!(ch, '_' | '$' | '"' | '\'' | '(')).collect();
    let head = head.trim();
    if matches!(head, ")" | "=>" | ">" | "]" | "?" | ":" | ") =>" | "):") {
        return true;
    }
    // A generic parameter list wrapped over several lines closes with a brace
    // and then carries on with the service type: `}>(`, `}): Layer<…>`,
    // `}) => Effect<…>`, `}, never, Store>`. The lexer reads the tail as an
    // expression and the CST records nothing on the line, so the fragment is a
    // type continuation like the arms above, not a statement.
    if let Some(rest) = head.strip_prefix('}') {
        return matches!(rest.trim_start().chars().next(), Some('>' | ')' | ',' | '?' | ':'));
    }
    false
}

/// `import clearImmediate = globalThis.clearImmediate;`: a TypeScript import
/// alias. The lexer reads it as an assignment to `clearImmediate` and the CST
/// records an import, so the assignment is the lexer's invention and the import
/// itself is compared through the import table.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_import_alias_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    text.starts_with("import ") && text.contains(" = ") && text.trim_end().ends_with(';')
}

/// `export = escape;` and `export {};`: the lexer writes an assignment or an
/// expression for the line, and an export statement is neither.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_export_statement_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    text.starts_with("export ") || text == "export"
}

/// A method header with no introducer: `create(id: string): APIPromise<T>;` in
/// a `.d.ts` declares a method, and the one-pass lexer reads the name and its
/// parameter list as a call. The shape is what tells it apart from a call
/// statement: the line ends `;`, the text after the closing parenthesis is a
/// return type starting with `:`, and neither side of it holds `=` — which is
/// what keeps `const f = (a: string): string => a;` an expression.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_method_declaration_line(tag: &str, src: &Lines<'_>, line: u32) -> bool {
    let limit = if matches!(tag, "JS" | "JSX" | "TS" | "TSX") { 64 } else { 16 };
    let lines: Vec<&str> = src.rows_from(line.saturating_sub(1) as usize).take(limit).collect();
    let Some(first) = lines.first() else {
        return false;
    };
    let text = first.trim_start();
    // The name in front of the parameter list: `create(`, `runInNewContext(`.
    let Some(open) = text.find('(') else {
        return false;
    };
    let head = text[..open].trim();
    // A modifier can stand in front of the name: `static [Symbol.hasInstance](x)`
    // and `get [key]()` declare a method under a computed name, the same way
    // `[Symbol.dispose](): void;` does. The bracket is part of the name, so none
    // of them is a call — the lexer reads the modifier and the key's first
    // identifier as a callee, and nothing was lost.
    let name = match head.split_once(char::is_whitespace) {
        Some((word, rest)) if matches!(word, "static" | "get" | "set" | "async") => rest.trim_start(),
        _ => head,
    };
    let computed = name.starts_with('[') && head.ends_with(']');
    // `static [(_parts = new WeakMap())](x) {` carries `=` inside the key
    // expression; an assignment is part of the name here, not a declared value.
    let outside_brackets = {
        let mut depth = 0i32;
        let mut out = String::new();
        for ch in name.chars() {
            match ch {
                '[' | '(' => depth += 1,
                ']' | ')' => depth -= 1,
                _ if depth == 0 => out.push(ch),
                _ => {}
            }
        }
        out
    };
    // A generic method writes its parameters after the type list: `g<T extends
    // B>(type: T): other is T;` ends with `>`, so the name test cannot see a
    // name at all. The type arguments are part of the name here.
    let generic = head.ends_with('>') && head.contains('<');
    if name.is_empty()
        || outside_brackets.contains('=')
        || !(computed || generic || head.chars().next_back().is_some_and(|ch| ch.is_alphanumeric() || ch == '_'))
    {
        return false;
    }
    // A signature may wrap: `runInNewContext(` opens the paren on one line and
    // `): any;` closes it several lines down. Walk the scanned lines counting
    // parentheses only, then read what stands between the close and the `;`.
    let joined: String = lines.iter().map(|l| l.trim_start()).collect::<Vec<_>>().join("\n");
    let mut depth = 0i32;
    let mut close = None;
    for (index, ch) in joined.char_indices().skip(open) {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(index);
                    break;
                }
            }
            ';' if depth == 0 => break,
            _ => {}
        }
    }
    let Some(close) = close else {
        return false;
    };
    let rest: String = joined[close + 1..].trim_start().chars().take_while(|&ch| ch != ';' && ch != '\n').collect();
    let rest = rest.trim();
    // `code(cxt: KeywordCxt) {` and `get children() {` are method definitions:
    // a name, its parameters, then a body. A statement keyword never reaches
    // this test — the keyword-callee check runs first — so `if (x) {` and
    // `while (x) {` are decided before here.
    // A function-typed return is still a signature: `f(x: unknown): (y:
    // unknown) => y is string;` contains `=>`, and the arrow is not an
    // assignment, so it must not disqualify the line.
    // `apply(e) throws Exception {` is a declaration too: a call never has a
    // `throws` clause after its parentheses.
    let without_arrows = rest.replace("=>", ">");
    rest.starts_with(':') && !without_arrows.contains('=') || rest.starts_with('{') || rest.starts_with("throws ")
}

/// The parameter list the callee writes itself, when something else on the line
/// opens a parenthesis first: `{ has(o: any): boolean }` behind a union type, and
/// `setState<K extends keyof import("./t").S>(state)` behind its type arguments.
/// `is_method_declaration_line` reads the head of the line, so both were calls of
/// a member the source declares.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_member_signature_line(tag: &str, src: &Lines<'_>, line: u32, name: &str) -> bool {
    // Only TypeScript writes a member this way: a name, its parameters, then a
    // `:` and the type.
    if !matches!(tag, "TS" | "TSX") || name.is_empty() {
        return false;
    }
    let limit = 64;
    let lines: Vec<&str> = src.rows_from(line.saturating_sub(1) as usize).take(limit).collect();
    let Some(first) = lines.first() else {
        return false;
    };
    let text = first.trim_start();
    let joined: String = lines.iter().map(|l| l.trim_start()).collect::<Vec<_>>().join("\n");
    let mut at = 0usize;
    while let Some(found) = text[at..].find(name) {
        let start = at + found;
        at = start + name.len();
        // Only a member position starts a signature. `? foo(x) : bar` is a
        // ternary, `.foo(x)` is a receiver's call, and neither declares one.
        let before = text[..start].trim_end();
        if !(before.is_empty() || before.ends_with('{') || before.ends_with(';') || before.ends_with(',')) {
            continue;
        }
        if is_member_signature_at(&joined, start, name) {
            return true;
        }
    }
    false
}

/// `name<T>(params): T;` starting at `name_at` in `joined`: a declaration, not a
/// call. The type-argument list belongs to the name, so the parentheses that
/// matter are the ones after its closing `>`.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_member_signature_at(joined: &str, name_at: usize, name: &str) -> bool {
    let bytes = joined.as_bytes();
    let mut at = name_at + name.len();
    if bytes.get(at) == Some(&b'<') {
        let mut angle = 0i32;
        loop {
            let Some(&byte) = bytes.get(at) else { return false };
            match byte {
                b'<' => angle += 1,
                b'>' => {
                    angle -= 1;
                    if angle == 0 {
                        at += 1;
                        break;
                    }
                }
                b';' | b'}' => return false,
                _ => {}
            }
            at += 1;
        }
    }
    if bytes.get(at) != Some(&b'(') {
        return false;
    }
    let mut depth = 0i32;
    let mut close = None;
    for index in at..bytes.len() {
        match bytes[index] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(index);
                    break;
                }
            }
            b';' if depth == 0 => break,
            _ => {}
        }
    }
    let Some(close) = close else { return false };
    let rest: String =
        joined[close + 1..].trim_start().chars().take_while(|&ch| ch != ';' && ch != '\n').collect();
    let rest = rest.trim();
    // A function-typed return writes `=>`, which is not an assignment.
    let without_arrows = rest.replace("=>", ">");
    rest.starts_with(':') && !without_arrows.contains('=') || rest.starts_with('{')
}

/// A match arm header: `pat => {`, `pat => {}`, or `pat =>` opening a block.
/// The pattern is not an expression statement, and the CST is right to record
/// no statement event for it.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_pattern_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    let Some((pat, _tail)) = text.split_once("=>") else {
        return false;
    };
    if pat.contains(';') {
        return false;
    }
    let mut depth = 0i32;
    for ch in pat.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 {
        return false;
    }
    true
}

/// `let Pat = expr else {`: the lexer reads the header as an expression
/// statement that merges the value and the `else` block, while the CST records
/// the binding and visits the block's statements.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_let_else_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    if !text.starts_with("let ") {
        return false;
    }
    let text = text.split("//").next().unwrap_or("").trim_end();
    text.contains(" else ")
}

/// An `if` or `while` header with a type cast: `if self.pair[i as usize] == NONE {`.
/// The one-pass lexer reads `as` inside the header as Python's `with ... as target:`
/// and files an assignment event to the comparison operand. The CST correctly
/// records the condition as an expression statement.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_control_cast_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    (text.starts_with("if ") || text.starts_with("while "))
        && text.contains(" as ")
        && text.split("//").next().unwrap_or("").trim_end().ends_with('{')
}

/// An `if let` or `while let` with a struct pattern:
/// `if let Event::Start { forward_parent, .. } = self.events[...] {`.
/// The one-pass lexer reads `{` in the pattern as opening the `if` body,
/// emits the pattern fields as expression statements inside a fake block,
/// and closes it at `}`, before reading the remainder of the line.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_struct_pattern_condition(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    let is_let = text.starts_with("if let ") || text.starts_with("while let ");
    if !is_let {
        return false;
    }
    let Some((header, _)) = text.split_once('=') else {
        return false;
    };
    header.contains('{') && header.contains('}')
}

/// `} else if let ...`: the lexer does not recognize `else if let`, so it merges
/// the condition header, the body statement, and the statement following the block
/// into a single expression event on the header's line. The CST records the condition
/// and each inner/outer statement on its own line.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_else_if_let_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim_start();
    text.contains("else if let ")
}

/// A call passing a closure with a block body: `on_big_stack(|| {`.
/// The one-pass lexer does not recognize closure blocks, so it merges the
/// closure header and every statement inside the block into a single expression
/// event on the call's line. The CST records the call and each inner statement
/// on its own line.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_closure_block_line(src: &Lines<'_>, line: u32) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    let text = text.trim();
    text.contains("|| {") || (text.contains('|') && text.contains("| {"))
}

/// `pub fn lex(c: &mut Cursor)` and `pub struct Marker(u32)` reach the one-pass
/// lexer as calls: a name, then a parenthesis. The name is being declared, not
/// called, and the line says so — the declaration keyword is right before it.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_declaration_call(src: &Lines<'_>, name: &str, line: u32) -> bool {
    // An empty needle matches at every position without advancing, so the scan
    // below would never end. A call with no name is no name to look for.
    if name.is_empty() {
        return false;
    }
    const INTRODUCERS: [&str; 15] = [
        "fn", "func", "def", "struct", "enum", "trait", "type", "union", "class", "interface", "record", "module",
        "function", "declare", "constructor",
    ];
    let Some(text) = src.get(line) else {
        return false;
    };
    let mut from = 0;
    while let Some(at) = text[from..].find(name) {
        let start = from + at;
        let prefix = text[..start].trim_end();
        if start > prefix.len() && INTRODUCERS.iter().any(|word| prefix.ends_with(word)) {
            return true;
        }
        from = start + name.len();
    }
    false
}

/// How many `(target, class)` bindings the lexer read outside `macro_lines`,
/// so a `var` binding emitted only from inside a macro's token tree does not
/// count as a CST loss.
#[cfg(all(feature = "deep", feature = "parser"))]
fn non_macro_var_count(lexer: &Facts, macro_lines: &[bool], target: &str, class: &str) -> usize {
    let mut quoted = String::with_capacity(target.len() + 2);
    quoted.push('"');
    quoted.push_str(target);
    quoted.push('"');
    let mut count = 0;
    for symbol in &lexer.symbols {
        for event in raw_events(&symbol.events) {
            if event.tag != b'a' {
                continue;
            }
            if macro_lines.get(event.line.saturating_sub(1) as usize).copied().unwrap_or(false) {
                continue;
            }
            let targets_end = element_end(event.payload.as_bytes(), 0);
            let targets = &event.payload[..targets_end];
            if !targets.contains(&quoted) {
                continue;
            }
            if symbol.calls.iter().any(|call| call.line == event.line && call.path == class) {
                count += 1;
            }
        }
    }
    count
}

/// One flag per line: is the line inside the brace body of a macro invocation
/// (`grammar! { … }`) or a macro definition (`macro_rules! name { … }`)? What a
/// macro receives is tokens, not code — the lexer reads `_name ("," _name)*`
/// inside a grammar as calls, and the CST records none because none is there.
#[cfg(all(feature = "deep", feature = "parser"))]
fn macro_body_lines(src: &str) -> Vec<bool> {
    let mut out = Vec::new();
    let mut stack: Vec<bool> = Vec::new();
    let mut inside = false;
    let mut tail = String::new();
    for ch in src.chars() {
        match ch {
            '\n' => {
                out.push(inside);
                tail.clear();
            }
            '{' | '(' | '[' => {
                let opener = tail.trim_end();
                // `grammar! { … }`, `matches!(…)`, `#[cfg(…)]`, and
                // `macro_rules! name { … }`: what these receive is tokens, not
                // code. The one-pass lexer reads every `name(` inside them as a
                // call, and the CST records none because none is there.
                let is_data = opener.ends_with('!')
                    || opener.ends_with('#')
                    || opener.contains("macro_rules!");
                stack.push(is_data);
                inside = inside || is_data;
                tail.clear();
            }
            '}' | ')' | ']' => {
                stack.pop();
                inside = stack.iter().any(|row| *row);
                tail.clear();
            }
            _ => {
                tail.push(ch);
                if tail.len() > 120 {
                    tail.remove(0);
                }
            }
        }
    }
    out.push(inside);
    out
}

/// The name a symbol is paired under. The two readers spell a member's name
/// differently: the lexer keeps the receiver in `owner` and says `this`, the
/// CST writes one dotted name and says `self`. Compared raw, `this.loadFile`
/// in a class paired with the free function `loadFile` twelve lines up, and
/// every event of the method was reported as lost when both records held it.
#[cfg(all(feature = "deep", feature = "parser"))]
fn paired_name(symbol: &crate::facts::Symbol) -> String {
    let joined = if symbol.owner.is_empty() {
        symbol.name.clone()
    } else {
        format!("{}.{}", symbol.owner, symbol.name)
    };
    match joined.strip_prefix("this.") {
        Some(rest) => format!("self.{rest}"),
        None => joined,
    }
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn is_pattern_call(src: &Lines<'_>, name: &str, line: u32) -> bool {
    if name.is_empty() {
        return false;
    }
    let Some(text) = src.get(line) else {
        return false;
    };
    let mut from = 0;
    while let Some(at) = text[from..].find(name) {
        let start = from + at + name.len();
        let rest = text[start..].trim_start();
        if !rest.starts_with('(') {
            from = start;
            continue;
        }
        let mut depth = 0i32;
        let mut end = None;
        for (index, ch) in rest.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(index);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = end {
            let tail = rest[end + 1..].trim_start();
            // A match guard sits between the pattern and the arrow.
            if tail.starts_with("=>") || tail.contains("=>") && !tail.contains(';') {
                return true;
            }
            // `if let Some(x) = expr` / `while let`: the pattern sits between
            // `let` and the `=` that starts the value. A tuple or slice pattern
            // puts the bindings beside it and its own closing bracket in
            // between — `if let (Some(a), Some(b)) = pair` — so the structure
            // the pattern is nested in is stepped over before the `=` is read.
            let nested = tail.trim_start_matches(|ch: char| matches!(ch, ')' | ']' | ',') || ch.is_whitespace());
            if nested.starts_with('=') && !nested.starts_with("==") && text[..start].contains("let") {
                return true;
            }
            // `Ok(helper.map(|Helper(external)| external))`: the list the lexer
            // read as arguments is a closure's parameter pattern, and the `|`
            // that follows it closes the parameter list. A pattern binds; it
            // does not call.
            if tail.starts_with('|') && !tail.starts_with("||") && closure_parameter(text, start) {
                return true;
            }
        } else {
            // The pattern's own bracket closes on a later line, so the words
            // that follow it are not on this line either.
            if wide_pattern(src, line, name) {
                return true;
            }
        }
        from = start;
    }
    wide_pattern(src, line, name)
}

/// Whether `name` sits inside a closure's parameter list: `|Helper(x)|`. The
/// `|` that closes the list is read by the caller, so this reads back from it:
/// the pipe that opens the list must not follow a value (`a | f(x)` is bitwise
/// or), and only parameter-list words may sit between it and the name.
#[cfg(all(feature = "deep", feature = "parser"))]
fn closure_parameter(text: &str, name_at: usize) -> bool {
    let Some(open) = text[..name_at].rfind('|') else {
        return false;
    };
    let before = text[..open].trim_end();
    // `||` is an empty parameter list, which has no name inside it, and a pipe
    // after a value is the operator.
    let starts_list = match before.chars().next_back() {
        None => true,
        Some(ch) => matches!(ch, '(' | '[' | '{' | ',' | '=' | '&' | '>'),
    } || before.ends_with("move")
        || before.ends_with("async")
        || before.ends_with("return");
    // Between the opener and the name there are only other parameters: a word,
    // a comma, a reference marker, a space — never a `)`, which would mean the
    // pattern is inside a call instead.
    starts_list
        && text[open + 1..name_at]
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | ',' | '&' | ' ' | '\t'))
}

/// The same question for a pattern whose tail is not on the call's own line: a
/// multi-line `Some(A::B(` … `)) = value`, or a match arm whose guard runs past
/// the line. Only unambiguous tails count — the arm's arrow, the binding `=`,
/// or a guard that reaches its arrow before any `;` — because a window this
/// wide makes a looser rule guess. Called only after the call was not found in
/// the CST's record, so the cost does not touch a clean file.
#[cfg(all(feature = "deep", feature = "parser"))]
fn wide_pattern(src: &Lines<'_>, line: u32, name: &str) -> bool {
    // The window is rows `start..end` joined by newlines, read in place: the
    // needle holds no newline, so its first match is in the first row that
    // holds it, and a newline is only ever whitespace to the scan below. The
    // joined window was built for every call the guard shaped (a third of the
    // guard on a test file, where nearly every line calls `expect(`).
    let needle = format!("{name}(");
    let rows = &src.rows;
    let start = (line.saturating_sub(1) as usize).min(rows.len());
    let end = (line as usize + 24).min(rows.len()).max(start);
    let Some(first) = rows[start..end].iter().position(|row| row.contains(&needle)) else { return false };
    let first = start + first;
    let at = rows[first].find(&needle).unwrap_or(0) + name.len();
    let mut depth = 0i32;
    for (row, from) in (first..end).map(|row| (row, if row == first { at } else { 0 })) {
        for (index, ch) in rows[row][from..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth != 0 {
                        continue;
                    }
                    return pattern_tail(&rows[row..end], from + index + 1);
                }
                _ => {}
            }
        }
    }
    false
}

/// What `wide_pattern` asks of the text after a pattern's closing `)`: the
/// rows from `rows[0][offset..]` on, as if joined by newlines.
#[cfg(all(feature = "deep", feature = "parser"))]
fn pattern_tail(rows: &[&str], offset: usize) -> bool {
    // Skip whitespace (row ends included) and closing brackets, as the joined
    // `trim_start().trim_start_matches(..)` did. A test that would have read
    // across a row end saw a newline there, which no literal below holds, so
    // reading the rest of one row answers the same.
    let mut found = None;
    for (row, text) in rows.iter().enumerate() {
        let from = if row == 0 { offset } else { 0 };
        let lead = text[from..].trim_start_matches(|ch: char| matches!(ch, ')' | ']') || ch.is_whitespace());
        if !lead.is_empty() {
            found = Some((row, text.len() - lead.len()));
            break;
        }
    }
    let Some((row, at)) = found else { return false };
    let tail = &rows[row][at..];
    if tail.starts_with("=>") || (tail.starts_with('=') && !tail.starts_with("==")) {
        return true;
    }
    // `Some(v) if v.is_ok()` newline `=>`: the guard is not a value
    // and the arm still ends at the arrow.
    if tail.starts_with("if ") || tail.starts_with("if(") {
        let mut joined = tail.to_string();
        for text in &rows[row + 1..] {
            joined.push('\n');
            joined.push_str(text);
        }
        let guarded = &joined[..joined.find(';').unwrap_or(joined.len())];
        return guarded.contains("=>");
    }
    false
}

/// Whether a lexer assignment event names an imported type rather than a binder,
/// and the CST wrote the same statement with a value that covers it.

/// `var sentinelHandler Handler = noopHandler` — the one-pass lexer takes the
/// last name before `=` as the binder, so it binds the *type*. The statement is
/// in the CST's record with the real name and the same value, and the source
/// line shows both names in that order. Nothing is lost; one binder was
/// invented, and it is set aside here rather than forcing a fallback on every
/// Go file that declares a typed variable.
#[cfg(all(feature = "deep", feature = "parser"))]
fn type_as_target(src: &Lines<'_>, want: &(u8, Shape), found: &[(u8, Shape)], tag: &str) -> bool {
    if want.0 != b'a' || src.is_empty() {
        return false;
    }
    let Some(line) = src.get(want.1.line) else {
        return false;
    };
    let lexer_names = name_list(&want.1.targets);
    if lexer_names.is_empty() {
        return false;
    }
    found.iter().any(|row| {
        if row.0 != b'a' || (row.1.line as i64 - want.1.line as i64).abs() > 1 {
            return false;
        }
        if row.1.targets == want.1.targets || covers_value(&row.1, &want.1, src, tag).is_err() {
            return false;
        }
        let deep_names = name_list(&row.1.targets);
        let Some(deep) = deep_names.first() else { return false };
        // `x: Dict[str, int] = ...` / `self.x: Dict[...] = ...`: the binder is
        // written first, the colon follows it, and the name the lexer bound is
        // the annotation's type. Both are on this line, in that order.
        let Some(colon) = line.find(':') else { return false };
        // The annotation's type is a word of its own after the colon: searched
        // as a substring, `self.dict: dict[str, Any] = {}` matched the `dict`
        // inside the binder, which sits before the colon, so the invented
        // binder was reported as a loss on a statement the CST read correctly.
        // The invented binder is the LAST lexer target: Scala's
        // `var x: Type = value` writes `["x","Type"]`, so looking for the
        // first name after the colon searched for `x`, which sits before it,
        // and every typed Scala var was blamed for a target it did not invent.
        // Go's single-name list has last == first, so this stays the same.
        match (line.find(deep.as_str()), whole_word_after(line, lexer_names.last().unwrap().as_str(), colon)) {
            (Some(binder), Some(annotation)) => binder < colon && annotation > colon && line[annotation..].contains('='),
            _ => false,
        }
    })
}

/// `implicit val intStepperShape: StepperShape[Int, IntStepper] = new
/// StepperShape[..] { .. }`: the one-pass reader binds the type written after
/// the colon, while the CST binds the declared name. The values can differ
/// widely (the lexer folds the anonymous class body into its value), so the
/// name and the source line are the evidence that both read the same binding.
#[cfg(all(feature = "deep", feature = "parser"))]
fn scala_typed_val_target(src: &Lines<'_>, want: &(u8, Shape), found: &[(u8, Shape)], tag: &str) -> bool {
    if tag != "SCALA" || want.0 != b'a' || src.is_empty() {
        return false;
    }
    let Some(line) = src.get(want.1.line) else { return false };
    let invented = name_list(&want.1.targets);
    let Some(invented) = invented.last() else { return false };
    let text = line.trim_start();
    let rest = ["implicit val ", "implicit var ", "val ", "var "]
        .into_iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text);
    found.iter().any(|row| {
        if row.0 != b'a' || (row.1.line as i64 - want.1.line as i64).abs() > 1 || row.1.targets == want.1.targets {
            return false;
        }
        let binder = name_list(&row.1.targets);
        let Some(binder) = binder.first() else { return false };
        if !rest.starts_with(binder.as_str()) {
            return false;
        }
        let after = rest[binder.len()..].trim_start();
        after.starts_with(':') && after.contains(invented.as_str())
    })
}

/// The identifiers in a shape's text, quoted or bare: the lexer writes
/// `["x"]` and `[x]` for a binder depending on the language.
/// Where `name` stands as a whole word after `from`: `dict` in
/// `self.dict: dict[str, Any]` is the annotation, the one inside the binder is
/// the binder's own text.
#[cfg(all(feature = "deep", feature = "parser"))]
fn whole_word_after(line: &str, name: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(found) = line.get(at..).and_then(|rest| rest.find(name)) {
        let start = at + found;
        let end = start + name.len();
        let before = line[..start].chars().next_back();
        let after = line[end..].chars().next();
        let continues = |ch: Option<char>, dots: bool| match ch {
            None => false,
            Some(ch) => ch.is_alphanumeric() || ch == '_' || (dots && ch == '.'),
        };
        if !continues(before, true) && !continues(after, false) {
            return Some(start);
        }
        at = end;
    }
    None
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn name_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            current.push(ch);
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}
#[cfg(all(feature = "deep", feature = "parser"))]
fn annotation_targets(lexer: &Facts, want: &(u8, Shape), found: &[(u8, Shape)], src: &Lines<'_>) -> bool {
    if want.0 != b'a' {
        return false;
    }
    let names = quoted_names(&want.1.targets);
    if names.is_empty() {
        return false;
    }
    let imported = |name: &str| {
        lexer.imports.iter().any(|row| {
            let local = if row.alias.is_empty() { row.name.as_str() } else { row.alias.as_str() };
            local == name
        })
    };
    if !names.iter().all(|name| imported(name)) {
        return false;
    }
    found.iter().any(|row| {
        row.0 == b'a'
            && (row.1.line as i64 - want.1.line as i64).abs() <= 1
            && row.1.targets != want.1.targets
            && (covers_value(&row.1, &want.1, src, &lexer.tag).is_ok() || row.1.value == want.1.value)
    })
}

/// The quoted names in a target list: `["a","b"]` yields `a`, `b`.
#[cfg(all(feature = "deep", feature = "parser"))]
fn quoted_names(text: &str) -> Vec<&str> {
    text.split('"').skip(1).step_by(2).filter(|name| !name.is_empty()).collect()
}

/// What one flow event says, reduced to what the lexer and the CST must agree
/// on: the assignment targets (empty for `r`/`x`) and the value's form with the
/// call table's numbering erased.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Clone)]
struct Shape {
    line: u32,
    targets: String,
    value: String,
}

/// Why a deep event does not cover a lexer event. A reason, not a sentence: the
/// caller has the payloads and writes the line a reader sees.
#[cfg(all(feature = "deep", feature = "parser"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Miss {
    /// No event of that marker on a line the two readers can both mean.
    Line,
    /// The statement binds different names.
    Targets,
    /// The CST wrote the value as the constant `0`.
    Constant,
    /// A name the lexer read is not in the CST's value.
    Name,
    /// A call the lexer read is not in the CST's value.
    Call,
}

/// Whether a deep event covers a lexer event with the same marker.
///
/// The value is compared by *containment*, not by association: both payloads
/// are flattened to the atoms they name (a name, a keyword's name, a call, a
/// constant), and every name and keyword the lexer read must be in the CST's
/// value, with at least as many calls and constants. Association does not
/// survive the flattening. A name or a call the CST dropped is a loss even when
/// the event count and the shape both agree; a literal may be dropped, since the
/// one-pass lexer drops them in call arguments too. A value the CST wrote as the
/// constant `0` is the loss this guard exists for: the grammar keeps `f"{a}"` as
/// one token, so no field is left to read.
///
/// The one name that may be missing is a type argument: the lexer reads
/// `g<number>(x)` as a merge of three names and the CST as a call to `g` with one
/// argument, so `number` is a token the one-pass reader flattened into a name,
/// not a value the call carries. That tolerance is exactly a merge read as a
/// call — nothing else is excused, so a call the lexer read and the CST read as
/// a name is still a loss.
///
/// The targets are compared as written: a `for`/assignment target list is the
/// set of names the statement binds, and a reader of the record is told which
/// names by it. The CST reversing them is a difference this guard reports, not
/// one it papers over.

/// Two target lists name the same binders when they hold the same names, in any
/// order. `for opcode, arg, pos := range xs` reaches the two readers as the same
/// three names with different iteration order in one of them, and order carries
/// no meaning in a binder list — the names do.
#[cfg(all(feature = "deep", feature = "parser"))]
fn same_targets(deep: &str, lexer: &str) -> bool {
    if deep == lexer {
        return true;
    }
    let split = |text: &str| -> Vec<String> {
        // The lists are written with quoted names in some languages and bare
        // names in others (`["name","incoming"]`); the identifiers are the same
        // either way, and only they decide whether the binders match.
        let mut names = name_list(text);
        names.sort_unstable();
        names
    };
    let (left, right) = (split(deep), split(lexer));
    // A list that yields no names is not evidence of equality: the lexer writes
    // an unquoted binder (`["Dict"]`), and the atom reader only knows quoted
    // names, so an empty parse must never make two different lists equal.
    !left.is_empty() && left == right
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn covers(deep: &Shape, lexer: &Shape, src: &Lines<'_>, tag: &str) -> Result<(), Miss> {
    // A lexer statement and the CST node it sits on can disagree by a line (a
    // signature stamped where it ends against where it starts), so an event is
    // paired near its line, never across the file: a duplicate target on
    // another line must not stand in for the event that lost its value.
    if (deep.line as i64 - lexer.line as i64).abs() > 1 {
        return Err(Miss::Line);
    }
    if !same_targets(&deep.targets, &lexer.targets) {
        return Err(Miss::Targets);
    }
    covers_value(deep, lexer, src, tag)
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn covers_value(deep: &Shape, lexer: &Shape, src: &Lines<'_>, tag: &str) -> Result<(), Miss> {
    if lexer.value == "0" {
        return Ok(());
    }
    if deep.value == "0" {
        return Err(Miss::Constant);
    }
    // `val q = new TaskQueue` / `implicit val s = new Shape[T] { .. }`: the
    // one-pass reader names a bare construction (`n:TaskQueue`) or merges the
    // type with an anonymous class body (`m:[n:Shape,..]`), while the CST writes
    // a call with an empty argument list (`c(0;[])`). The source line proves
    // both read the same construction, so the shape difference is not a fact
    // the CST dropped.
    if tag == "SCALA" && deep.value.starts_with("c(") && deep.value.ends_with(";[])") {
        if let Some(text) = src.get(lexer.line) {
            let name = if let Some(rest) = lexer.value.strip_prefix("n:") {
                rest
            } else if let Some(rest) = lexer.value.strip_prefix("m:[n:") {
                rest.split([',', ']']).next().unwrap_or("")
            } else {
                ""
            };
            if !name.is_empty() && text.contains(&format!("new {name}")) {
                return Ok(());
            }
        }
    }
    let mut wanted = Vec::new();
    let mut found = Vec::new();
    atoms(&lexer.value, &mut wanted);
    atoms(&deep.value, &mut found);
    // A call is a fact about a call, not a name loose on a line. The lexer's
    // `a = 1 ? g(x) : 2` is one call carrying `x`; a CST that could not read
    // the statement writes the statement-level `a` with `0` and, beside it, a
    // merge of the whole line (`m:[…,k(a):0,n:a,0,c(0;[0]),n:g,n:x,…]`). The
    // merge carries `x` from the `def` header and a call from the body, so
    // comparing against every atom of it said the call's argument survived
    // when the CST's own call had dropped it. Scope the pool to the calls a
    // merge contains: the names an argument needs must be in a call.
    if value_form(&lexer.value) == "c" && matches!(value_form(&deep.value), "m" | "t") {
        let mut scoped = Vec::new();
        call_atoms(&deep.value, &mut scoped);
        // Tcl files no call shapes: its deep reader writes an expression as a
        // merge of its names, the calls inside it being placeholders
        // (`c(0;[0])`) with no receiver or argument. Scoping a lexer call to
        // those placeholders asks for names inside a call the reader never
        // claimed to file, and loses every name the merge plainly carries -
        // the dominant Tcl audit clause. Only where the scoped pool names
        // something does scoping add evidence.
        let nameless_scope = tag == "TCL"
            && scoped.iter().all(|atom| !atom.starts_with("n:") && !atom.starts_with("k:"));
        if !scoped.is_empty() && !nameless_scope {
            found = scoped;
        }
    }
    let mut missing: Vec<&String> = Vec::new();
    if found.len() > 32 && !found.iter().any(|r| r.ends_with('.')) {
        let mut exact_set: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(found.len());
        let mut prefix_set: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(found.len());
        for row in &found {
            exact_set.insert(row.as_str());
            if row.starts_with("n:") && row.len() > 2 {
                for (i, b) in row.as_bytes()[2..].iter().enumerate() {
                    if *b == b'.' && i > 0 {
                        prefix_set.insert(&row[..2 + i]);
                    }
                }
            }
        }
        for name in wanted.iter().filter(|atom| atom.starts_with("n:") || atom.starts_with("k:")) {
            if exact_set.contains(name.as_str()) {
                continue;
            }
            if name.starts_with("n:") && name.len() > 2 && !name.ends_with('.') {
                if prefix_set.contains(name.as_str()) {
                    continue;
                }
                let matched_prefix = name.as_bytes()[2..]
                    .iter()
                    .enumerate()
                    .any(|(i, b)| *b == b'.' && i > 0 && exact_set.contains(&name[..2 + i]));
                if matched_prefix {
                    continue;
                }
            } else if name.ends_with('.') {
                let prefix_same = |row: &&String| {
                    row.starts_with("n:") && name.starts_with("n:") && {
                        let (row, name) = (&row[2..], &name[2..]);
                        !row.is_empty() && !name.is_empty()
                            && (row.starts_with(&format!("{name}.")) || name.starts_with(&format!("{row}.")))
                    }
                };
                if found.iter().any(|row| prefix_same(&row)) {
                    continue;
                }
            }
            missing.push(name);
        }
    } else {
        for name in wanted.iter().filter(|atom| atom.starts_with("n:") || atom.starts_with("k:")) {
            let prefix_same = |row: &&String| {
                row.starts_with("n:") && name.starts_with("n:") && {
                    let (row, name) = (&row[2..], &name[2..]);
                    let starts = |long: &str, short: &str| long.starts_with(&format!("{short}."));
                    !row.is_empty() && !name.is_empty() && (starts(row, name) || starts(name, row))
                }
            };
            if !found.iter().any(|row| row.as_str() == name.as_str() || prefix_same(&row)) {
                missing.push(name);
            }
        }
    }
    if !missing.is_empty() {
        if std::env::var("RG_GUARD_DEBUG").is_ok() {
            // RG_GUARD_DEBUG=1 prints the pair, not a summary: reading a length
            // and guessing cost more than reading the values.
            eprintln!("MISS line {} deep=[{}] lex=[{}] missing={:?}", lexer.line, deep.value, lexer.value, missing);
        }
        if !missing.is_empty() {
            // A reserved word is not a name. The one-pass reader has no keyword
            // table in value position, so `let x = loop { … }` carries `n:loop`
            // and `let y = match v { … }` carries `n:match`; the CST names
            // neither, and a word no variable may take is not a fact lost.
            missing.retain(|name| {
                let bare = name.strip_prefix("n:").unwrap_or(name);
                !is_keyword_callee(tag, bare)
            });
        }
        // The statement, not the line: `raise TypeError(\n  'bad' %\n  (x,)\n)
        // from None` puts the keyword three lines below the event, and a
        // one-line window calls that a lost name every time. A Python `from`
        // can only be the raise-from or an import, and an import writes the
        // name in both readings, so the wider window cannot excuse a real loss.
        let window: String = src
            .rows_from(lexer.line.saturating_sub(1) as usize)
            .take(4)
            .collect::<Vec<_>>()
            .join(" ");
        let line_text = window.as_str();
        // `s"...${hole}.."` is a Scala interpolated string: the one-pass
        // reader files the `s` prefix as `n:s`, while the CST names only the
        // holes. Only where the source actually writes an `s"` prefix.
        if tag == "SCALA" && line_text.contains("s\"") {
            missing.retain(|name| name.as_str() != "n:s");
        }
        // `raise ConfigError(...) from error`: `from` is a keyword where that
        // line writes it, and no reader of the record wants a value called
        // `from`. The one-pass lexer has no keyword table and reads it as one.
        if line_text.contains(" from ") {
            missing.retain(|name| name.as_str() != "n:from");
        }
        if line_text.contains("b'") {
            missing.retain(|name| {
                let bare = name.strip_prefix("n:").unwrap_or(name);
                let is_byte_artefact = bare == "b"
                    || (bare.starts_with('x')
                        && bare.len() <= 4
                        && bare[1..].chars().all(|c| c.is_ascii_hexdigit()));
                !is_byte_artefact
            });
        }
    }
    if !missing.is_empty() {
        // A merge the CST read as a call: the lexer flattened a call's tokens
        // into names, and its type arguments are not in the call's record. A
        // keyword name is never excused — both readers write a keyword's name
        // inside the call, so one missing there is a loss.
        let merged_as_call = matches!(value_form(&lexer.value), "m" | "t") && value_form(&deep.value) == "c";
        if !merged_as_call || missing.iter().any(|name| name.starts_with("k:")) {
            return Err(Miss::Name);
        }
    }
    for (kind, miss) in [("call", Miss::Call), ("0", Miss::Call)] {
        let want_count = wanted.iter().filter(|atom| *atom == kind).count();
        let have_count = found.iter().filter(|atom| *atom == kind).count();
        // A constant is the absence of a name, not a fact: where the lexer wrote
        // `0` because a branch could not be named, any atom the CST did write
        // covers it, as long as the CST's value is no shorter. `cond ? function
        // a() {} : function b() {}` is the whole family — two anonymous
        // branches to the lexer, one named function expression to the CST.
        if kind == "0" && have_count < want_count && found.len() >= wanted.len() {
            continue;
        }
        if have_count < want_count {
            return Err(miss);
        }
    }
    Ok(())
}

/// The CST writes a `for` header's binder in the statement's target list and the
/// iterable in its value, while the lexer writes both as one merge; the row
/// still carries every name the lexer read, only in two fields.
#[cfg(all(feature = "deep", feature = "parser"))]
fn a_row_covers(row: &Shape, want: &Shape, src: &Lines<'_>, tag: &str) -> bool {
    if covers_value(row, want, src, tag).is_ok() {
        return true;
    }
    let mut pool = Vec::new();
    atoms(&row.value, &mut pool);
    for name in row.targets.split('"').skip(1).step_by(2) {
        pool.push(format!("n:{name}"));
    }
    let mut wanted = Vec::new();
    atoms(&want.value, &mut wanted);
    let mut left = 0usize;
    for name in wanted {
        if name == "call" || name == "0" {
            left += 1;
            continue;
        }
        match pool.iter().position(|atom| *atom == name) {
            Some(at) => {
                pool.swap_remove(at);
            }
            None => return false,
        }
    }
    let mut row_atoms = Vec::new();
    atoms(&row.value, &mut row_atoms);
    row_atoms.iter().filter(|atom| *atom == "call" || *atom == "0").count() >= left
}

/// The top-level form of a value: `n` (a name), `c` (a call), `t`/`m` (a list or
/// a merge), `k` (a keyword argument), `0` (a constant).
#[cfg(all(feature = "deep", feature = "parser"))]
fn value_form(value: &str) -> &str {
    let end = value.find([':', '(', '[']).unwrap_or(value.len());
    &value[..end]
}

/// Every atom inside a shape, flattened through the combining forms: names and
/// keyword names as themselves, calls as `call`, constants as `0`. Association
/// does not survive the flattening, so `a and b and c` read as one merge and as
/// nested merges compares equal.
#[cfg(all(feature = "deep", feature = "parser"))]
fn atoms(shape: &str, out: &mut Vec<String>) {
    if let Some(rest) = shape.strip_prefix("c(") {
        let inner = rest.strip_suffix(')').unwrap_or(rest);
        // The receiver may itself be a call — `f(Path(__file__))` writes
        // `c(c(0;[n:__file__]);[])` — so the arguments start at the first
        // semicolon at depth zero, not at the first one in the string.
        let mut depth = 0i32;
        let mut cut = None;
        for (at, ch) in inner.char_indices() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ';' if depth == 0 => {
                    cut = Some(at);
                    break;
                }
                _ => {}
            }
        }
        let Some(split) = cut else {
            out.push("call".to_string());
            return;
        };
        let (receiver, arguments) = (&inner[..split], &inner[split + 1..]);
        let arguments = arguments.strip_prefix('[').unwrap_or(arguments);
        let arguments = arguments.strip_suffix(']').unwrap_or(arguments);
        let items = split_items(arguments);
        // A call with neither a receiver nor an argument names nothing: the
        // one-pass lexer writes one for a chain's own parentheses, and there is
        // no fact in it the CST can be asked to carry.
        if receiver == "0" && items.is_empty() {
            return;
        }
        out.push("call".to_string());
        // An empty receiver slot is the absence of a name, not a constant: the
        // lexer writes `c(0;…)` for a call it could not name a receiver for,
        // and counting that as a constant the CST must also carry made a
        // record that *names* the receiver read as a loss.
        if receiver != "0" {
            atoms(receiver, out);
        }
        for item in items {
            atoms(item, out);
        }
        return;
    }
    if let Some(rest) = shape.strip_prefix("m:[").or_else(|| shape.strip_prefix("t:[")) {
        let inner = rest.strip_suffix(']').unwrap_or(rest);
        for item in split_items(inner) {
            atoms(item, out);
        }
        return;
    }
    if let Some(rest) = shape.strip_prefix("k(") {
        if let Some((name, value)) = rest.split_once("):") {
            out.push(format!("k:{name}"));
            atoms(value, out);
            return;
        }
    }
    out.push(shape.to_string());
}

/// The atoms of every call a value contains, and nothing loose around them.
///
/// A merge is the CST's reading of tokens it could not file: the names of a
/// declaration header and of every expression on the line sit in one flat
/// list. Containment over that list let a name from the header stand in for an
/// argument a call had dropped, so a value the lexer read as one call is
/// compared against the calls of the merge, not against the whole line.
#[cfg(all(feature = "deep", feature = "parser"))]
fn call_atoms(shape: &str, out: &mut Vec<String>) {
    let bytes = shape.as_bytes();
    let mut at = 0;
    while at + 1 < bytes.len() {
        if bytes[at] != b'c' || bytes[at + 1] != b'(' {
            at += 1;
            continue;
        }
        let mut depth = 0i32;
        let mut end = None;
        for (offset, ch) in shape[at + 1..].char_indices() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(at + 1 + offset + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { return };
        atoms(&shape[at..end], out);
        at = end;
    }
}

/// Split a shape list at commas that are not inside a nested shape.
#[cfg(all(feature = "deep", feature = "parser"))]
fn split_items(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'[' | b'(' | b'{' => depth += 1,
            b']' | b')' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out.retain(|item| !item.is_empty());
    out
}

/// One top-level element of an events array: its marker letter, its line, and
/// the text after the line. `payload` is the targets and value of an `a` event,
/// or the value of an `r`/`x` event; control markers are parsed but skipped by
/// the caller because they carry no value.
#[cfg(all(feature = "deep", feature = "parser"))]
struct RawEvent<'a> {
    tag: u8,
    line: u32,
    payload: &'a str,
    /// The payload's byte range in the event list, so a row can be shaped later
    /// without parsing the list again.
    start: usize,
    end: usize,
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn raw_events(events: &str) -> Vec<RawEvent<'_>> {
    let bytes = events.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'[' {
            at += 1;
            continue;
        }
        let end = element_end(bytes, at);
        if let Some(event) = event_at(events, at, end) {
            out.push(event);
        }
        at = end.max(at + 1);
    }
    out
}

/// The bytes of the first `x` event on `line` that opens a block, through the
/// join (`["j"]`) that closes the block.
#[cfg(all(feature = "deep", feature = "parser"))]
fn block_after(events: &str, line: u32) -> Option<std::ops::Range<usize>> {
    let bytes = events.as_bytes();
    let head = format!("[\"x\",{line},");
    let mut at = 0;
    // Where the statement starts, and how many blocks are open inside it.
    let mut open: Option<(usize, usize)> = None;
    while at < bytes.len() {
        if bytes[at] != b'[' {
            at += 1;
            continue;
        }
        let end = element_end(bytes, at).max(at + 1);
        match (&events[at..end], open) {
            ("[\"b\"]", Some((start, depth))) => open = Some((start, depth + 1)),
            ("[\"j\"]", Some((start, 1))) => return Some(start..end),
            ("[\"j\"]", Some((start, depth))) if depth > 1 => open = Some((start, depth - 1)),
            (event, None | Some((_, 0))) => open = event.starts_with(&head).then_some((at, 0)),
            _ => {}
        }
        at = end;
    }
    None
}

/// The index just past the `]` that closes the `[` at `start`.
#[cfg(all(feature = "deep", feature = "parser"))]
fn element_end(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut at = start;
    // A `[` or `]` inside a quoted string is data, not a bracket: the value
    // `m:[n:Expected object value for ["]` carries one, and counting it left
    // the depth open so this event swallowed every event after it on the line.
    // The escape state follows the writer in `push_string`, which escapes both
    // the quote and the backslash.
    let mut in_string = false;
    let mut escaped = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
        }
        at += 1;
    }
    bytes.len()
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn event_at(events: &str, start: usize, end: usize) -> Option<RawEvent<'_>> {
    let bytes = events.as_bytes();
    if end < start + 6 || bytes[start] != b'[' || bytes[start + 1] != b'"' || bytes[start + 3] != b'"' {
        return None;
    }
    if bytes[start + 4] != b',' {
        return None;
    }
    let tag = bytes[start + 2];
    let mut at = start + 5;
    let mut line = 0u32;
    while at < end && bytes[at].is_ascii_digit() {
        line = line.saturating_mul(10).saturating_add((bytes[at] - b'0') as u32);
        at += 1;
    }
    if at >= end || bytes[at] != b',' {
        return None;
    }
    Some(RawEvent { tag, line, payload: &events[at + 1..end - 1], start: at + 1, end: end - 1 })
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn shape_event(
    tag: u8,
    line: u32,
    payload: &str,
    calls: &[crate::facts::Call],
    accepted: &mut Accepted,
    src: &Lines<'_>,
    macro_lines: &[bool],
) -> Shape {
    if tag != b'a' {
        let mut pos = 0;
        let mut value = String::new();
        shape_at(payload, &mut pos, calls, accepted, src, macro_lines, &mut value);
        return Shape { line, targets: String::new(), value: strip_literal_prefixes(value, src, line) };
    }
    let targets_end = element_end(payload.as_bytes(), 0);
    let targets = payload[..targets_end].to_string();
    let mut pos = targets_end;
    if payload.as_bytes().get(pos) == Some(&b',') {
        pos += 1;
    }
    let mut value = String::new();
    shape_at(payload, &mut pos, calls, accepted, src, macro_lines, &mut value);
    Shape { line, targets, value: strip_literal_prefixes(value, src, line) }
}

/// `b' '`, `b"x"`, `r"..."`, `br#"..."#`, `c"..."`, `f"..."`: the one-pass
/// lexer reads the literal prefix as a name and the CST reads a single literal
/// token. A name that is exactly a prefix and sits in front of its quote on
/// that line names nothing, so neither path is asked to agree on it.
/// Whether `value` holds `n:<p>` closed by `,`, `]` or the end, with `p` one of
/// the letters `strip_literal_prefixes` may remove. A superset of the atoms that
/// function removes (it also asks what stands before the atom).
#[cfg(all(feature = "deep", feature = "parser"))]
fn has_prefix_atom(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut from = 0;
    while let Some(at) = value[from..].find("n:") {
        let name = at + from + 2;
        let mut end = name;
        while end < bytes.len() && bytes[end] != b',' && bytes[end] != b']' {
            end += 1;
        }
        if matches!(&value[name..end], "br" | "b" | "r" | "c" | "f" | "s" | "a" | "g") {
            return true;
        }
        from = name;
    }
    false
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn strip_literal_prefixes(mut value: String, src: &Lines<'_>, line: u32) -> String {
    // The prefixes are single letters, so the cheap test is one of those
    // letters after `n:`: a value with plain names and no prefix can never
    // match an atom, and building the statement's neighbourhood for it was the
    // most frequent allocation in the guard.
    if src.calls_only || !src.literal_prefixes || !value.contains("n:") {
        return value;
    }
    // Only an atom that is exactly one of the prefix letters can be removed
    // below, so a value without one is returned before the neighbourhood and
    // the sixteen probe strings are built. Every shaped row with a name paid
    // that cost, and it was most of the guard's time on the corpus.
    if !has_prefix_atom(&value) {
        return value;
    }
    // A statement can span several lines: `self.after_value = match kind {`
    // opens on one and the `b')'` that proves the prefix is a literal sits two
    // lines later. Look at the statement's neighbourhood, not its first line.
    let text = src.around(line, 2, 2);
    // The letters that can prefix a literal, and the three an f-string
    // conversion can name. `{stripped!r}` is not a name `r` any more than
    // `r"..."` is, and the one-pass lexer reads both as one.
    const QUOTED: [&str; 5] = ["br", "b", "r", "c", "f"];
    const CONVERTED: [&str; 4] = ["r", "s", "a", "g"];
    // The probes are searched as byte windows: each `format!` was an allocation
    // per prefix per shaped row, and there are eight prefixes and five shapes.
    let text_bytes = text.as_bytes();
    let has_after = |prefix: &str, after: u8| {
        let prefix = prefix.as_bytes();
        text_bytes.windows(prefix.len() + 1).any(|window| window.starts_with(prefix) && window[prefix.len()] == after)
    };
    let has_between = |before: u8, prefix: &str, after: u8| {
        let prefix = prefix.as_bytes();
        text_bytes
            .windows(prefix.len() + 2)
            .any(|window| window[0] == before && window[1..].starts_with(prefix) && window[prefix.len() + 1] == after)
    };
    for prefix in ["br", "b", "r", "c", "f", "s", "a", "g"] {
        let quoted = QUOTED.contains(&prefix) && (has_after(prefix, b'\'') || has_after(prefix, b'"'));
        let converted = CONVERTED.contains(&prefix)
            && (has_between(b'!', prefix, b'}') || has_between(b'!', prefix, b':') || has_between(b':', prefix, b'}'));
        if !quoted && !converted {
            continue;
        }
        // The shaped form writes a name as `n:name`, and a name is an element
        // of a list: it stands between a `[` or `,` and a `,` or `]`.
        let atom = format!("n:{prefix}");
        loop {
            let mut found = None;
            let mut from = 0;
            while let Some(at) = value[from..].find(&atom) {
                let at = from + at;
                let end = at + atom.len();
                let before = if at == 0 { b'[' } else { value.as_bytes()[at - 1] };
                let after = value.as_bytes().get(end).copied().unwrap_or(b']');
                let opens = before == b'[' || before == b',' || before == b':';
                let closes = after == b',' || after == b']';
                if opens && closes {
                    found = Some((at, end, before, after));
                    break;
                }
                from = end;
            }
            let Some((at, end, before, after)) = found else { break };
            if before == b',' {
                value.replace_range(at - 1..end, "");
            } else if after == b',' {
                value.replace_range(at..end + 1, "");
            } else {
                value.replace_range(at..end, "");
            }
            while value.contains("[[]]") {
                value = value.replace("[[]]", "[]");
            }
        }
    }
    value
}

/// The form of one value at `pos`, with call numbering erased: a call
/// contributes its receiver and arguments, never its symbol-local index. An
/// anonymous call (`f(x)(y)` is named `.call`) contributes the value it applies;
/// the application has no name for the CST to read, so it is not a fact either
/// path can be asked to agree on.
#[cfg(all(feature = "deep", feature = "parser"))]
fn shape_at(
    text: &str,
    pos: &mut usize,
    calls: &[crate::facts::Call],
    accepted: &mut Accepted,
    src: &Lines<'_>,
    macro_lines: &[bool],
    out: &mut String,
) {
    let bytes = text.as_bytes();
    if *pos >= bytes.len() {
        out.push('0');
        return;
    }
    if bytes[*pos] == b'0' {
        *pos += 1;
        out.push('0');
        return;
    }
    if bytes[*pos] != b'[' {
        *pos += 1;
        return;
    }
    let start = *pos;
    let end = element_end(bytes, start);
    *pos = end;
    let body = &text[start..end];
    if body.len() < 7 || body.as_bytes()[1] != b'"' {
        out.push_str(body);
        return;
    }
    let tag = body.as_bytes()[2];
    let inner = &body[4..body.len() - 1];
    let inner_bytes = inner.as_bytes();
    match tag {
        b'n' => {
            // The name is written once into the result: the trim is two passes
            // over the same bytes and `format!` a third copy of them.
            let name = inner.trim_start_matches(',').trim_matches('"');
            out.push_str("n:");
            out.push_str(name);
        }
        b'c' => {
            let mut at = 1;
            let comma = inner[at..].find(',').map(|value| value + at).unwrap_or(inner.len());
            let id: usize = inner[at..comma].parse().unwrap_or(usize::MAX);
            at = comma + 1;
            let mut receiver = String::new();
            shape_at(inner, &mut at, calls, accepted, src, macro_lines, &mut receiver);
            if inner_bytes.get(at) == Some(&b',') {
                at += 1;
            }
            // The arguments are appended as they are read: a `Vec<String>` plus
            // `join` copied every argument twice, and this is the branch every
            // call event of the file goes through.
            let mut arguments = String::new();
            let mut argument_count = 0usize;
            if inner_bytes.get(at) == Some(&b'[') {
                let list_end = element_end(inner_bytes, at);
                let list = &inner[at + 1..list_end.saturating_sub(1)];
                let mut item = 0;
                while item < list.len() {
                    if list.as_bytes()[item] == b'[' || list.as_bytes()[item] == b'0' {
                        let mut arg = String::new();
                        shape_at(list, &mut item, calls, accepted, src, macro_lines, &mut arg);
                        if !arg.is_empty() {
                            if argument_count > 0 {
                                arguments.push(',');
                            }
                            arguments.push_str(&arg);
                            argument_count += 1;
                        }
                    } else {
                        item += 1;
                    }
                }
            }
            let call = calls.get(id);
            let path = call.map(|call| call.path.as_str()).unwrap_or("");
            // `Path(x).resolve()`: the lexer spells a call on a constructor
            // `Path().resolve` and the CST `.resolve`, which the check above
            // already paired in the call table. Folding only the leading-dot
            // spelling left the outer call in the lexer's shape alone.
            // `Type<T>.method(args)` and `Type<T>(args)` (Swift
            // `UnsafeMutablePointer<T>.allocate(capacity: 1)`): the source writes
            // the type argument right before the call, so its arguments are kept.
            // A qualified call `a.b(args)` has no `<T>` and still folds.
            let typed_call = receiver.starts_with("m:[n:")
                && argument_count > 0
                && (path.is_empty() || path.starts_with('.'))
                && call.is_some_and(|call| {
                    // `>path(` without building the needle: the path is scanned
                    // for, and the two bytes around it checked.
                    src.get(call.line).is_some_and(|text| {
                        let mut from = 0;
                        // `get`, not a slice: an empty path matches at every
                        // position, so `from` walks one past the end and
                        // `text[from..]` panicked on a real Python file.
                        while let Some(rest) = text.get(from..) {
                            let Some(at) = rest.find(path) else { break };
                            let at = from + at;
                            if at > 0 && text.as_bytes()[at - 1] == b'>' && text.as_bytes().get(at + path.len()) == Some(&b'(') {
                                return true;
                            }
                            from = at + path.len().max(1);
                        }
                        false
                    })
                });
            // An anonymous-shaped call with arguments still carries them:
            // `(1).contains(&u)` is a member call on a value with no path, and
            // erasing it left the guard comparing the receiver alone against
            // the lexer's `c(0;[n:u])` and counting `u` as lost. The erased
            // form is only for a bare application (`i.Reader.(Flusher)`,
            // `Config{…}.Froze()`), where no argument can go missing.
            if (anonymous_shape_call(path, &receiver) && argument_count == 0) || path.contains("().") {
                if !typed_call {
                    out.push_str(&receiver);
                    return;
                }
            }
            if phantom_call(path) == Some(Phantom::Keyword) {
                let name = call.map(|call| call.path.as_str()).unwrap_or("");
                if argument_count == 0 {
                    out.push_str("n:");
                    out.push_str(name);
                } else {
                    out.push_str("m:[n:");
                    out.push_str(name);
                    out.push(',');
                    out.push_str(&arguments);
                    out.push(']');
                }
                return;
            }
            if let Some(call) = call {
                let name = call.path.rsplit('.').next().unwrap_or(&call.path);
                if !src.is_empty() && is_positional_call(src, macro_lines, name, call.line) {
                    return;
                }
            }
            out.push_str("c(");
            out.push_str(&receiver);
            out.push_str(";[");
            out.push_str(&arguments);
            out.push_str("])");
        }
        b't' | b'm' => {
            let mut at = 0;
            while at < inner_bytes.len() && inner_bytes[at] != b'[' {
                at += 1;
            }
            let mut items = String::new();
            let mut item_count = 0usize;
            if at < inner_bytes.len() {
                at += 1;
                let stop = inner_bytes.len().saturating_sub(1);
                while at < stop {
                    if inner_bytes[at] == b'[' || inner_bytes[at] == b'0' {
                        let mut item = String::new();
                        shape_at(inner, &mut at, calls, accepted, src, macro_lines, &mut item);
                        if !item.is_empty() {
                            if item_count > 0 {
                                items.push(',');
                            }
                            items.push_str(&item);
                            item_count += 1;
                        }
                    } else {
                        at += 1;
                    }
                }
            }
            out.push(tag as char);
            out.push_str(":[");
            out.push_str(&items);
            out.push(']');
        }
        b'k' => {
            let mut at = 0;
            let mut name = String::new();
            if inner_bytes.first() == Some(&b',') {
                at += 1;
            }
            if inner_bytes.get(at) == Some(&b'"') {
                let close = inner[at + 1..].find('"').map(|value| value + at + 1).unwrap_or(inner.len());
                name = inner[at + 1..close].to_string();
                at = close + 1;
            }
            if inner_bytes.get(at) == Some(&b',') {
                at += 1;
            }
            out.push_str("k(");
            out.push_str(&name);
            out.push_str("):");
            shape_at(inner, &mut at, calls, accepted, src, macro_lines, out);
        }
        _ => out.push_str(body),
    }
}
/// The facts for one file, and the record of which parser produced them.
///
/// `--lexer` is the old path unchanged. `--deep` asks for the CST. `auto` runs
/// both where `deep_facts` can read a tree, and then decides:
///
/// 1. if the CST record lost any fact the lexer found (`loses`), the lexer's
///    record is kept and the loss is a counted fallback;
/// 2. otherwise the record with the larger weight wins — symbols, then calls,
///    then imports (`weight`), the first difference deciding;
/// 3. an exact tie goes to the CST, and the row says `"path_choice":"deep:tie"`
///    so a reader can see the coin was not silently flipped.
///
/// `--compare` runs both and records their weights without choosing; the build
/// prints the audit and stops before writing anything.
#[cfg(all(feature = "deep", feature = "parser"))]
fn parse_source(bytes: &[u8], path: &str, language: &'static Language) -> Facts {
    let started = std::time::Instant::now();
    let facts = parse_source_untimed(bytes, path, language);
    deep_run::note_micros(path, started.elapsed().as_micros() as u64);
    facts
}

/// Masks EEx/HEEx template markup so only Elixir code inside `<% ... %>` tags
/// reaches the Elixir CST parser, preserving exact byte offsets and line breaks.
/// Returns `None` if a tag is left unclosed so the caller reports a real syntax error.
#[cfg(all(feature = "deep", feature = "parser"))]
fn mask_eex_template(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![b' '; bytes.len()];
    for (dst, &src) in out.iter_mut().zip(bytes) {
        if matches!(src, b'\n' | b'\r') {
            *dst = src;
        }
    }
    let find_bytes = |haystack: &[u8], needle: &[u8]| -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    };
    let mut i = 0usize;
    while i < bytes.len() {
        if !bytes[i..].starts_with(b"<%") {
            i += 1;
            continue;
        }
        // HEEx comment: `<%!-- ... --%>`
        if bytes[i..].starts_with(b"<%!--") {
            let end = find_bytes(&bytes[i + 5..], b"--%>")?;
            i += 5 + end + 4;
            continue;
        }
        // EEx comment or escaped literal tag: `<%# ... %>`, `<%% ... %>`
        if bytes[i..].starts_with(b"<%#") || bytes[i..].starts_with(b"<%%") {
            let end = find_bytes(&bytes[i + 3..], b"%>")?;
            i += 3 + end + 2;
            continue;
        }
        // Code tag: `<%|=`, `<%!=`, `<%=`, `<%-`, `<%|`, `<%`
        let open_len = if bytes[i..].starts_with(b"<%|=") || bytes[i..].starts_with(b"<%!=") {
            4
        } else if bytes[i..].starts_with(b"<%=")
            || bytes[i..].starts_with(b"<%-")
            || bytes[i..].starts_with(b"<%|")
        {
            3
        } else {
            2
        };
        let code_start = i + open_len;
        let mut j = code_start;
        let mut closed = None;
        while j < bytes.len() {
            let rest = &bytes[j..];
            if rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''") {
                let delim = &bytes[j..j + 3];
                j += 3;
                while j < bytes.len() {
                    if bytes[j] == b'\\' {
                        j = (j + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[j..].starts_with(delim) {
                        j += 3;
                        break;
                    }
                    j += 1;
                }
                continue;
            }
            if bytes[j] == b'"' || bytes[j] == b'\'' {
                let quote = bytes[j];
                j += 1;
                while j < bytes.len() {
                    if bytes[j] == b'\\' {
                        j = (j + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[j] == quote {
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                continue;
            }
            if bytes[j] == b'#' {
                while j < bytes.len() && bytes[j] != b'\n' {
                    j += 1;
                }
                continue;
            }
            if rest.starts_with(b"-%>") {
                closed = Some((j, j + 3));
                break;
            }
            if rest.starts_with(b"%>") {
                closed = Some((j, j + 2));
                break;
            }
            j += 1;
        }
        let (code_end, close_end) = closed?;
        out[code_start..code_end].copy_from_slice(&bytes[code_start..code_end]);
        i = close_end;
    }
    Some(out)
}

/// Decodes UTF-16LE (`FF FE`, excluding UTF-32LE `FF FE 00 00`) or UTF-16BE
/// (`FE FF`) BOM-prefixed sources into UTF-8 so both readers see source text
/// rather than NUL-interleaved bytes.
#[cfg(all(feature = "deep", feature = "parser"))]
fn decode_utf16_bom(bytes: &[u8]) -> Option<Vec<u8>> {
    let (le, body) = if bytes.starts_with(&[0xFF, 0xFE]) && !bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        (true, &bytes[2..])
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        (false, &bytes[2..])
    } else {
        return None;
    };
    if body.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|pair| if le { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) })
        .collect();
    String::from_utf16(&units).ok().map(String::into_bytes)
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn parse_source_untimed(bytes: &[u8], path: &str, language: &'static Language) -> Facts {
    use gate::deep_integration::{self, Lang};

    let mode = deep_run::get();
    deep_run::enter(path);
    let utf16_decoded = (language.tag == "PAS")
        .then(|| decode_utf16_bom(bytes))
        .flatten();
    let bytes = utf16_decoded.as_deref().unwrap_or(bytes);
    if mode == PathMode::Lexer {
        deep_run::record(path, deep_run::Taken::default());
        return parser::parse(bytes, language);
    }
    // `deep_facts::lang_for` is keyed by the lexer tag; TSX shares TS's tag but
    // not its grammar, so the suffix decides between them.
    // `--deep` may force a language whose record `auto` would not choose; the
    // eligibility list differs, the parse does not.
    let requested = if mode == PathMode::Deep { deep_facts::lang_for_forced } else { deep_facts::lang_for };
    let lang = match requested(language.tag) {
        Some(Lang::TypeScript) if path.ends_with(".tsx") => Some(Lang::Tsx),
        other => other,
    };
    let Some(lang) = lang else {
        // Forcing the CST on a language this build has no table for is a
        // downgrade and says so. Under `auto` the language was never eligible,
        // so the lexer is the choice and not a fallback.
        let fallback = (mode == PathMode::Deep).then(|| format!("no deep parser for {}", language.tag));
        deep_run::record(path, deep_run::Taken { fallback, ..deep_run::Taken::default() });
        let lexer = parser::parse(bytes, language);
        if mode == PathMode::Compare {
            deep_run::record_compare(path, None, weight(&lexer));
        }
        return lexer;
    };
    let lexer = parser::parse(bytes, language);
    let eex_masked = (lang == Lang::Elixir
        && (path.ends_with(".eex") || path.ends_with(".heex")))
        .then(|| mask_eex_template(bytes))
        .flatten();
    let cst_bytes = eex_masked.as_deref().unwrap_or(bytes);
    let cst_parsed = deep_integration::parse_file(cst_bytes, lang);
    let Some(cst) = cst_parsed else {
        let fallback = Some("the deep parser returned no tree".to_string());
        deep_run::record(path, deep_run::Taken { fallback, ..deep_run::Taken::default() });
        if mode == PathMode::Compare {
            deep_run::record_compare(path, None, weight(&lexer));
        }
        return lexer;
    };
    let pp_merged = (lang == Lang::CSharp && cst.errors > 0)
        .then(|| parse_csharp_pp_branches(bytes, lang, cst.errors))
        .flatten();
    let (cst_errors, cst_degraded) = match &pp_merged {
        Some((_, errors, degraded)) => (*errors, *degraded),
        None => (cst.errors, cst.degraded()),
    };
    // `--deep` obeys the user, so the refusal is an `auto` decision: only there
    // can the pipeline pick the honest reader. `--compare` reports both.
    if mode == PathMode::Auto && cst_degraded {
        deep_run::record(
            path,
            deep_run::Taken {
                compared: true,
                errors: cst_errors,
                fallback: Some(format!(
                    "the CST needed {} error nodes in {}: more than 1% is recovery noise",
                    cst_errors,
                    cst.nodes.len()
                )),
                ..deep_run::Taken::default()
            },
        );
        return lexer;
    }
    let deep = match pp_merged {
        Some((facts, _, _)) => facts,
        None => deep_facts::extract(bytes, &cst, lang),
    };
    if mode == PathMode::Compare {
        // No choice: both records are weighed and the audit decides nothing.
        deep_run::record_compare(path, Some((weight(&deep), cst_errors)), weight(&lexer));
        return deep;
    }
    if mode == PathMode::Auto {
        // The lexer is the fast path, not the only one: if it found nothing and
        // the CST found a record, the CST is the record. This is the fall
        // *forward* — a one-pass reader that failed cannot be trusted to say
        // what a file contains, and the deeper reader can.
        if lexer.symbols.is_empty() && !deep.symbols.is_empty() {
            deep_run::record(
                path,
                deep_run::Taken {
                    deep: true,
                    compared: false,
                    errors: cst_errors,
                    fallback: Some("the one-pass lexer found no symbols".to_string()),
                    why: "lexer-empty",
                    ..deep_run::Taken::default()
                },
            );
            return deep;
        }
        // The guard is the only work the auto path does that the CST path does
        // not, so its cost is the number the performance budget is about. It is
        // accumulated here and reported by `stderr_line` under `RG_TIMING`.
        let pairing_started = std::time::Instant::now();
        let verdict = loses_in(&lexer, &deep, &String::from_utf8_lossy(bytes));
        PAIR_NANOS.fetch_add(pairing_started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        if verdict.lost() {
            // Name the fact, not just the fact that there was one: a reader
            // looking at a fallback must be able to see what the CST missed
            // without re-running both paths by hand.
            let fallback = Some(match verdict.why() {
                // `a call`, `an event`: the article belongs with the word, and a
                // reason a person reads should not read like a template.
                Some(why) => {
                    let article = if why.starts_with(|ch: char| "aeiou".contains(ch)) { "an" } else { "a" };
                    format!("the CST lost {article} {why}: {}", verdict.detail())
                }
                // Even this one names something: how many facts went missing and
                // the guard's own detail, so no refusal is bare.
                None => format!(
                    "the CST record lost {} fact(s) the lexer found: {}",
                    verdict.losses(),
                    verdict.detail()
                ),
            });
            deep_run::record(
                path,
                deep_run::Taken {
                    compared: true,
                    fallback,
                    accepted: verdict.accepted(),
                    losses: verdict.losses(),
                    ..deep_run::Taken::default()
                },
            );
            return lexer;
        }
        // Recovery has a budget. A CST that needed an error node for more than
        // one percent of its own nodes is not a tree with a mistake in it, it is
        // a tree the grammar did not understand — and emitting it would make the
        // record look authoritative while the parse was guessing. The lexer's
        // one-pass record is the honest answer there, and the reason says so.
        if cst_degraded {
            deep_run::record(
                path,
                deep_run::Taken {
                    compared: true,
                    errors: cst_errors,
                    fallback: Some(format!(
                        "the CST needed {} error nodes in {}: more than 1% is recovery noise",
                        cst_errors,
                        cst.nodes.len()
                    )),
                    accepted: deep_run::Taken::default().accepted,
                    ..deep_run::Taken::default()
                },
            );
            return lexer;
        }
        let mut lexer_weight = weight(&lexer);
        lexer_weight[0] = lexer_weight[0].saturating_sub(
            (verdict.accepted().invented_symbols + verdict.accepted().anonymous_symbols) as u64,
        );
        let why = match weight(&deep).cmp(&lexer_weight) {
            std::cmp::Ordering::Greater => "",
            std::cmp::Ordering::Equal => "tie",
            std::cmp::Ordering::Less => {
                // The lexer read more than the CST did: keep it, and say so,
                // but this is not a fallback — nothing was lost.
                deep_run::record(
                    path,
                    deep_run::Taken { compared: true, why: "lexer", accepted: verdict.accepted(), ..deep_run::Taken::default() },
                );
                return lexer;
            }
        };
        deep_run::record(
            path,
            deep_run::Taken {
                deep: true,
                compared: true,
                errors: cst_errors,
                fallback: None,
                why,
                accepted: verdict.accepted(),
                losses: verdict.losses(),
            },
        );
        return deep;
    }
    deep_run::record(path, deep_run::Taken { deep: true, errors: cst_errors, fallback: None, why: "", ..deep_run::Taken::default() });
    deep
}


/// Classify a C# preprocessor directive line (after optional BOM and leading
/// ASCII whitespace). Returns `(kind, is_always_false)` where `kind` is one of
/// `b'i'` (`#if`), `b'l'` (`#elif`), `b'e'` (`#else`), or `b'x'` (`#endif`).
#[cfg(all(feature = "deep", feature = "parser"))]
fn csharp_pp_directive(line: &[u8]) -> Option<(u8, bool)> {
    let mut s = line;
    if s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        s = &s[3..];
    }
    while let Some(&b) = s.first() {
        if b == b' ' || b == b'\t' {
            s = &s[1..];
        } else {
            break;
        }
    }
    if !s.starts_with(b"#") {
        return None;
    }
    s = &s[1..];
    while let Some(&b) = s.first() {
        if b == b' ' || b == b'\t' {
            s = &s[1..];
        } else {
            break;
        }
    }
    let word_len = s.iter().take_while(|&&b| b.is_ascii_alphabetic()).count();
    let (word, rest) = s.split_at(word_len);
    let is_false = || {
        let mut r = rest;
        while let Some(&b) = r.first() {
            if b == b' ' || b == b'\t' {
                r = &r[1..];
            } else {
                break;
            }
        }
        let end = r.windows(2).position(|w| w == b"//" || w == b"/*").unwrap_or(r.len());
        let cond = r[..end].trim_ascii();
        cond == b"false" || cond == b"!true" || cond == b"0"
    };
    match word {
        b"if" => Some((b'i', is_false())),
        b"elif" => Some((b'l', is_false())),
        b"else" => Some((b'e', false)),
        b"endif" => Some((b'x', false)),
        _ => None,
    }
}

/// Produce one line-preserving masked byte buffer per C# preprocessor arm when
/// `bytes` contains `#if`/`#elif`/`#else`/`#endif` blocks. Inactive lines and
/// conditional directive lines are replaced with ASCII spaces (preserving `\r`
/// and `\n`) so every surviving token keeps its original line number.
#[cfg(all(feature = "deep", feature = "parser"))]
fn mask_csharp_pp_arms(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    if !bytes.contains(&b'#') {
        return None;
    }
    // Pass 1: locate directive lines and count branches per `#if` block.
    let mut lines: Vec<(usize, usize, Option<(u8, bool)>)> = Vec::new();
    let mut block_branches: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut has_conditional = false;
    let mut pos = 0usize;
    while pos < bytes.len() {
        let start = pos;
        let nl = bytes[pos..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| pos + i + 1);
        let dir = csharp_pp_directive(&bytes[start..nl]);
        if let Some((kind, _)) = dir {
            match kind {
                b'i' => {
                    let id = block_branches.len();
                    block_branches.push(1);
                    stack.push(id);
                    has_conditional = true;
                }
                b'l' | b'e' => {
                    if let Some(&id) = stack.last() {
                        block_branches[id] += 1;
                    }
                }
                b'x' => {
                    stack.pop();
                }
                _ => {}
            }
        }
        lines.push((start, nl, dir));
        pos = nl;
    }
    if !has_conditional {
        return None;
    }
    let max_branches = block_branches.iter().copied().max().unwrap_or(1);
    let arm_count = if max_branches >= 2 { max_branches.min(6) } else { 2 };
    let mut arms = Vec::with_capacity(arm_count);
    for arm_idx in 0..arm_count {
        let mut buf = bytes.to_vec();
        let mut next_block = 0usize;
        // Stack entries: (total_branches, cur_branch, is_false)
        let mut active_stack: Vec<(usize, usize, bool)> = Vec::new();
        for &(start, end, dir) in &lines {
            let mask_line = match dir {
                Some((b'i', is_false)) => {
                    let total = block_branches.get(next_block).copied().unwrap_or(1);
                    next_block += 1;
                    active_stack.push((total, 0, is_false));
                    true
                }
                Some((b'l', is_false)) => {
                    if let Some(top) = active_stack.last_mut() {
                        top.1 += 1;
                        top.2 = is_false;
                    }
                    true
                }
                Some((b'e', _)) => {
                    if let Some(top) = active_stack.last_mut() {
                        top.1 += 1;
                        top.2 = false;
                    }
                    true
                }
                Some((b'x', _)) => {
                    active_stack.pop();
                    true
                }
                _ => !active_stack.iter().all(|&(total, cur, is_false)| {
                    if is_false {
                        return false;
                    }
                    if total == 1 {
                        max_branches >= 2 || arm_idx == 0
                    } else {
                        cur == arm_idx.min(total - 1)
                    }
                }),
            };
            if mask_line {
                for b in &mut buf[start..end] {
                    if *b != b'\n' && *b != b'\r' {
                        *b = b' ';
                    }
                }
            }
        }
        arms.push(buf);
    }
    Some(arms)
}

/// Split a comma-separated sequence of JSON event arrays `"e1,e2,..."` into
/// top-level elements (note: `Symbol::events` stores elements without outer `[]`).
#[cfg(all(feature = "deep", feature = "parser"))]
fn split_json_events(events: &str) -> Vec<&str> {
    let inner = events.trim();
    if inner.is_empty() {
        return Vec::new();
    }
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0u32;
    let mut in_string = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    let part = inner[start..i].trim();
                    if !part.is_empty() {
                        out.push(part);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Rewrite call indices inside `["c",<idx>,...]` nodes of an events JSON string.
#[cfg(all(feature = "deep", feature = "parser"))]
fn remap_call_indices(events: &str, map: &[usize]) -> String {
    if events.is_empty() || map.is_empty() {
        return events.to_string();
    }
    let bytes = events.as_bytes();
    let mut out = String::with_capacity(events.len());
    let mut i = 0usize;
    let mut in_string = false;
    while i < bytes.len() {
        if in_string {
            let start = i;
            while i < bytes.len() {
                let b = bytes[i];
                if b == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                i += 1;
                if b == b'"' {
                    in_string = false;
                    break;
                }
            }
            out.push_str(&events[start..i]);
            continue;
        }
        if bytes[i..].starts_with(b"[\"c\",") {
            out.push_str("[\"c\",");
            i += 5;
            let num_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > num_start {
                if let Ok(old_idx) = events[num_start..i].parse::<usize>() {
                    let new_idx = map.get(old_idx).copied().unwrap_or(old_idx);
                    out.push_str(&new_idx.to_string());
                } else {
                    out.push_str(&events[num_start..i]);
                }
            }
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        let ch_start = i;
        i += 1;
        while i < bytes.len() && !events.is_char_boundary(i) {
            i += 1;
        }
        out.push_str(&events[ch_start..i]);
    }
    out
}

/// Merge facts extracted from a secondary preprocessor arm into `base`.
#[cfg(all(feature = "deep", feature = "parser"))]
fn merge_branch_facts(mut base: Facts, other: Facts) -> Facts {
    base.lines = base.lines.max(other.lines);
    let mut seen_imports: HashSet<(u32, String, String, String, u8)> = base
        .imports
        .iter()
        .map(|imp| (imp.line, imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind))
        .collect();
    for imp in other.imports {
        let key = (imp.line, imp.module.clone(), imp.name.clone(), imp.alias.clone(), imp.kind);
        if seen_imports.insert(key) {
            base.imports.push(imp);
        }
    }
    let mut seen_exports: HashSet<(String, u32)> = base.exports.iter().cloned().collect();
    for exp in other.exports {
        if seen_exports.insert(exp.clone()) {
            base.exports.push(exp);
        }
    }
    let mut seen_reexports: HashSet<(String, String)> = base.reexports.iter().cloned().collect();
    for re in other.reexports {
        if seen_reexports.insert(re.clone()) {
            base.reexports.push(re);
        }
    }
    // Preserve multiset multiplicities for variable type bindings across arms.
    base.vars.extend(other.vars);

    let mut sym_index: HashMap<(String, String, String, u8, u32), usize> = base
        .symbols
        .iter()
        .enumerate()
        .map(|(i, s)| ((s.key.clone(), s.name.clone(), s.owner.clone(), s.kind, s.line), i))
        .collect();
    let mut caller_map: Vec<u32> = Vec::with_capacity(other.symbols.len());
    for sym in other.symbols {
        let key = (sym.key.clone(), sym.name.clone(), sym.owner.clone(), sym.kind, sym.line);
        let matched = sym_index.get(&key).copied().or_else(|| {
            base.symbols.iter().position(|s| {
                s.key == sym.key
                    && s.name == sym.name
                    && s.owner == sym.owner
                    && s.kind == sym.kind
                    && (s.end_line == sym.end_line || (s.line <= sym.end_line && sym.line <= s.end_line))
            })
        });
        if let Some(idx) = matched {
            caller_map.push(idx as u32);
            let target = &mut base.symbols[idx];
            target.line = target.line.min(sym.line);
            target.end_line = target.end_line.max(sym.end_line);
            target.visibility = target.visibility.max(sym.visibility);
            for p in sym.params {
                if !target.params.contains(&p) {
                    target.params.push(p);
                }
            }
            for b in sym.bases {
                if !target.bases.contains(&b) {
                    target.bases.push(b);
                }
            }
            for a in sym.annotations {
                if !target.annotations.contains(&a) {
                    target.annotations.push(a);
                }
            }
            let mut call_map: Vec<usize> = Vec::with_capacity(sym.calls.len());
            let mut existing_calls: HashMap<(String, u32), usize> = target
                .calls
                .iter()
                .enumerate()
                .map(|(i, c)| ((c.path.clone(), c.line), i))
                .collect();
            for call in sym.calls {
                let ckey = (call.path.clone(), call.line);
                let new_idx = if let Some(&ci) = existing_calls.get(&ckey) {
                    ci
                } else {
                    let ci = target.calls.len();
                    target.calls.push(call);
                    existing_calls.insert(ckey, ci);
                    ci
                };
                call_map.push(new_idx);
            }
            if !sym.events.is_empty() && sym.events != "[]" {
                let remapped = remap_call_indices(&sym.events, &call_map);
                let mut merged_events: Vec<String> =
                    split_json_events(&target.events).into_iter().map(str::to_string).collect();
                let mut seen_events: HashSet<String> = merged_events.iter().cloned().collect();
                for ev in split_json_events(&remapped) {
                    if seen_events.insert(ev.to_string()) {
                        merged_events.push(ev.to_string());
                    }
                }
                if !merged_events.is_empty() {
                    target.events = merged_events.join(",");
                }
            }
        } else {
            let new_idx = base.symbols.len();
            caller_map.push(new_idx as u32);
            sym_index.insert(key, new_idx);
            base.symbols.push(sym);
        }
    }

    let mut seen_attrs: HashSet<(u32, String, String, u8, u32)> = base
        .attrs
        .iter()
        .map(|a| (a.caller, a.owner.clone(), a.name.clone(), a.mode, a.line))
        .collect();
    for mut attr in other.attrs {
        if let Some(&mapped) = caller_map.get(attr.caller as usize) {
            attr.caller = mapped;
        }
        let key = (attr.caller, attr.owner.clone(), attr.name.clone(), attr.mode, attr.line);
        if seen_attrs.insert(key) {
            base.attrs.push(attr);
        }
    }
    base
}

/// When a C# file has CST errors (e.g. `#if`/`#else` cutting a construct in
/// half), parse each preprocessor arm independently with line-preserving space
/// masking and merge their facts if total CST errors strictly decrease.
#[cfg(all(feature = "deep", feature = "parser"))]
fn parse_csharp_pp_branches(
    bytes: &[u8],
    lang: gate::deep_integration::Lang,
    base_errors: u32,
) -> Option<(Facts, u32, bool)> {
    let arms = mask_csharp_pp_arms(bytes)?;
    let mut parsed = Vec::with_capacity(arms.len());
    let mut total_errors = 0u32;
    let mut any_degraded = false;
    for arm in arms {
        let cst = gate::deep_integration::parse_file(&arm, lang)?;
        total_errors += cst.errors;
        any_degraded |= cst.degraded();
        if total_errors >= base_errors {
            return None;
        }
        parsed.push((arm, cst));
    }
    let mut iter = parsed.into_iter();
    let (first_arm, first_cst) = iter.next()?;
    let mut merged = deep_facts::extract(&first_arm, &first_cst, lang);
    for (arm, cst) in iter {
        let other = deep_facts::extract(&arm, &cst, lang);
        merged = merge_branch_facts(merged, other);
    }
    Some((merged, total_errors, any_degraded))
}

/// Does the line the lexer says a definition starts on actually declare it?
///
/// The one-pass reader opens a symbol whenever a name is followed by `(` inside
/// a statement it does not model — `for _, x := range []string{…}` yields a
/// definition named `string`, `if err := f(); err != nil` one named `err`. Each
/// language spells a definition with a keyword, so the source is the appeal: no
/// keyword, no definition.
/// Keywords that can never name a callee, per lexer tag. A call with one of
/// these names is the one-pass reader's reconstruction of a statement it does
/// not model, not a fact about the source.
#[cfg(all(feature = "deep", feature = "parser"))]
fn is_keyword_callee(tag: &str, name: &str) -> bool {
    let keywords: &[&str] = match tag {
        "PY" => &["assert", "del", "raise", "with", "lambda", "return", "yield", "await", "not"],
        // A TypeScript type is written with words that never name a value:
        // `<Self extends (new (…) => any)>` and `<K extends readonly ("a" |
        // "b")[]>` put a keyword in front of a group, so the one-pass reader
        // read each as a callee. The CST writes a constraint, not a call.
        "TS" | "TSX" => &[
            "function", "if", "for", "while", "return", "typeof", "delete", "await", "yield", "switch", "catch",
            "extends", "keyof", "infer", "satisfies", "asserts", "unique", "readonly", "implements",
        ],
        "JS" => &["function", "if", "for", "while", "return", "typeof", "delete", "await", "yield", "switch", "catch"],
        "GO" => &["func", "go", "defer", "range", "select", "switch", "if", "for", "type", "var", "const", "return"],
        "JAVA" => &[
            "new", "if", "while", "for", "switch", "return", "throw", "synchronized", "assert", "try", "catch", "instanceof",
            // Java modifiers, annotation names and primitive types the one-pass
            // reader folds into an anonymous class's value; the CST names the
            // members instead.
            "public", "private", "protected", "static", "final", "abstract", "Override", "Deprecated", "Object",
            "boolean", "int", "long", "double", "float", "void", "class", "interface", "extends", "implements",
        ],
        // `val x = when (this) { … }`: the header of a control form is a
        // keyword and a group, and the one-pass reader names the keyword a
        // callee. The tree writes the entries' calls and cannot name `when`.
        "KT" => &[
            "if", "when", "while", "for", "do", "else", "try", "catch", "finally", "return", "throw", "is", "as", "in",
        ],
        // Scala's declaration and control words are not values. The one-pass
        // reader folds a whole member header (`val`, `object`, `final`,
        // `override`, `match`, `with`, …) into its value, and the CST names
        // the underlying expression instead, so these words never denote a
        // fact the CST dropped.
        "SCALA" => &[
            "if", "else", "while", "for", "do", "match", "case", "try", "catch", "finally", "return", "throw",
            "new", "with", "extends", "val", "var", "def", "type", "class", "object", "trait", "implicit",
            "final", "private", "protected", "override", "abstract", "sealed", "lazy", "this", "super",
            // Infix method words (`n max 0`, `a to b`) are operator spellings;
            // the one-pass reader folds them into the value, the CST names the
            // operands. They are not a fact the CST dropped.
            "max", "min", "to", "until", "mod", "xor",
            // A literal the CST wrote as the constant 0 carries no name: both
            // readers agree on the value, only one spells it as a word.
            "null", "true", "false",
        ],
        // C#: the operator words are spellings, not callees. `unchecked(a + b)`,
        // `default(DateTime)`, `nameof(x)`, `checked(n)` and `typeof(T)` put a
        // keyword in front of a group, and the one-pass reader read the keyword
        // as a callee; the CST writes the operator, so it names none of them.
        // The statement headers (`using (var f = ...)`, `lock (gate)`,
        // `switch (k)`, `when (p)`) are the same shape and are not calls either.
        // `new`, `this` and `base` stay out: they head a target-typed
        // construction or a chained constructor, which is a real call. No word
        // here can name a value in C#, so no real call is excused (`unchecked`
        // alone covered 284 files).
        "CS" => &[
            "if", "for", "foreach", "while", "do", "switch", "case", "catch", "when", "using", "lock", "fixed",
            "unsafe", "is", "as", "in", "out", "ref", "params", "default", "checked", "unchecked", "nameof",
            "typeof", "sizeof", "stackalloc", "return", "throw", "yield", "await", "else", "try", "finally",
        ],
        // C, C++ and Objective-C: a type word is never a callee. `int
        // (*flush)(struct _rio *);` and `((int (*)(void *, void *))cmp)(…)`
        // put a type in front of a group, and the one-pass reader read each as
        // a call on the type's own word - the C corpus's single largest call
        // cluster, 24 files. The source makes no call there, so the CST has
        // none to name.
        "C" | "CPP" | "OBJC" => &[
            "int", "char", "void", "unsigned", "signed", "long", "short", "float", "double", "const", "struct",
            "union", "enum", "static", "extern", "inline", "register", "volatile", "typedef", "auto", "sizeof",
            "typeof", "__typeof", "__typeof__",
        ],
        // Elixir control and block keywords are never callees: `case (if x do ...)`
        // and `receive(do: ...)` put a keyword before `(`.
        "EX" => &["case", "cond", "else", "end", "fn", "for", "if", "receive", "try", "unless", "when", "with"],
        // `iterator! {struct IterMut -> *mut T, …}`: inside a macro's token
        // tree the one-pass reader keeps `struct` as a word and the CST, which
        // names the tree's identifiers, does not. No value is called `struct`.
        "RS" => &["if", "for", "while", "return", "switch", "function", "func", "fn", "def", "struct"],
        // Both readers build one tree, and `fn` or `def` is a name like any other.
        "DART" | "PHP" | "ELM" => &[],
        _ => &["if", "for", "while", "return", "switch", "function", "func", "fn", "def"],
    };
    keywords.contains(&name)
}

#[cfg(all(feature = "deep", feature = "parser"))]
fn claims_the_line(src: &Lines<'_>, tag: &str, line: u32, name: &str) -> bool {
    let Some(text) = src.get(line) else {
        return false;
    };
    if !text.contains(name) {
        return false;
    }
    let keywords: &[&str] = match tag {
        "PY" => &["def ", "class "],
        "JS" | "TS" => &["function ", "class ", "const ", "let ", "var ", "=> "],
        "RS" => &["fn ", "struct ", "enum ", "trait ", "impl ", "mod "],
        "GO" => &["func ", "type ", "var ", "const "],
        "JAVA" => &["class ", "interface ", "enum ", "record ", "void ", "public ", "private ", "protected "],
        _ => &["def ", "function ", "func ", "fn ", "class ", "struct "],
    };
    // The name has to be introduced by the keyword, not merely share the line
    // with one: on `pub(crate) struct Meter {` the lexer files a symbol named
    // `pub`, and the line does declare something — just not that.
    let declared = keywords.iter().any(|keyword| {
        text.match_indices(keyword).any(|(at, _)| match text[at + keyword.len()..].find(name) {
            Some(gap) => gap <= 24,
            None => false,
        })
    });
    // `exports.three = (z) => z`: a name bound by an assignment to a member is
    // a definition the lexer names and the tree must keep, and it is written
    // before the `=`, not after a keyword.
    let assigned = text.match_indices(name).any(|(at, _)| {
        text[at + name.len()..].trim_start().starts_with('=') || text[at + name.len()..].trim_start().starts_with(":=")
    });
    declared || assigned
}

// ---------------------------------------------------------------------------
// Single-file live parse for the LSP's P5 mode.
// ---------------------------------------------------------------------------

/// Parse one file's bytes and return the same facts a build would record for
/// it, as one JSON object. No filesystem scanning, no cache, no root.
pub fn parse_file_json(path: &str, bytes: &[u8]) -> Result<String, String> {
    let mut content = bytes.to_vec();
    if content.starts_with(&[0xEF, 0xBB, 0xBF]) {
        content.drain(..3);
    }
    let language = language_of(path, &content)
        .ok_or_else(|| format!("unknown language for {path}"))?;
    #[cfg(all(feature = "deep", feature = "parser"))]
    let facts = parse_source_untimed(&content, path, language);
    #[cfg(not(all(feature = "deep", feature = "parser")))]
    let facts = parser::parse(&content, language);

    let mut out = String::with_capacity(256 + facts.symbols.len() * 128);
    out.push_str("{\"path\":");
    push_string(&mut out, path);
    out.push_str(",\"tag\":");
    push_string(&mut out, &facts.tag);
    out.push_str(&format!(",\"lines\":{}", facts.lines));

    out.push_str(",\"symbols\":[");
    let mut first = true;
    for symbol in &facts.symbols {
        if symbol.kind == KIND_MODULE && symbol.name.is_empty() && symbol.events.is_empty() {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&symbol_row(path, &facts.tag, symbol));
    }
    out.push(']');

    out.push_str(",\"imports\":[");
    let mut first_import = true;
    for import in facts.imports.iter().filter(|import| import.kind != IMPORT_HIDE) {
        if !first_import {
            out.push(',');
        }
        first_import = false;
        let mut row = String::from("{\"file\":");
        push_string(&mut row, path);
        row.push_str(&format!(",\"line\":{},\"module\":", import.line));
        push_string(&mut row, &import.module);
        row.push_str(",\"name\":");
        push_string(&mut row, &import.name);
        row.push_str(",\"alias\":");
        push_string(&mut row, &import.alias);
        row.push_str(&format!(",\"star\":{},\"target\":null,\"tag\":\"EXTRACTED\"}}", import.kind == IMPORT_STAR));
        out.push_str(&row);
    }
    out.push(']');

    out.push_str(",\"calls\":[");
    let mut first_call = true;
    for symbol in &facts.symbols {
        let caller = format!("{path}:{}", symbol.key);
        for call in &symbol.calls {
            if !first_call {
                out.push(',');
            }
            first_call = false;
            out.push_str("{\"caller\":");
            push_string(&mut out, &caller);
            out.push_str(",\"name\":");
            push_string(&mut out, &call.path);
            out.push_str(&format!(",\"line\":{}}}", call.line));
        }
    }
    out.push_str("]}");
    Ok(out)
}



#[cfg(all(test, feature = "deep", feature = "parser"))]
mod eex_template_tests {
    use super::mask_eex_template;
    use crate::deep_integration::{self, Lang};

    #[test]
    fn masks_valid_eex_tags_and_preserves_offsets_and_newlines() {
        let src = b"foo <%= if true do %>bar.<% end %>\n";
        let masked = mask_eex_template(src).expect("balanced eex tags");
        assert_eq!(masked.len(), src.len());
        let text = std::str::from_utf8(&masked).unwrap();
        assert_eq!(text, "        if true do          end   \n");
        let cst = deep_integration::parse_file(&masked, Lang::Elixir).expect("cst");
        assert_eq!(cst.errors, 0, "expected 0 CST errors on masked EEx template");
    }

    #[test]
    fn masks_eex_bindings_and_ignores_comments_and_escaped_tags() {
        let src = b"<div>\n  <%# ignored %>\n  <%!-- heex comment --%>\n  <%% literal %%>\n  <%= bar %>\n</div>\n";
        let masked = mask_eex_template(src).expect("balanced eex tags");
        assert_eq!(masked.len(), src.len());
        assert_eq!(masked.iter().filter(|&&b| b == b'\n').count(), 6);
        let text = std::str::from_utf8(&masked).unwrap();
        assert!(text.contains("bar"));
        assert!(!text.contains("ignored"));
        assert!(!text.contains("heex comment"));
        assert!(!text.contains("literal"));
        let cst = deep_integration::parse_file(&masked, Lang::Elixir).expect("cst");
        assert_eq!(cst.errors, 0, "expected 0 CST errors on masked bindings template");
    }

    #[test]
    fn respects_string_and_comment_delimiters_inside_eex_tag() {
        let src = b"<% x = \"%>\" # %>\ny = x -%>\n";
        let masked = mask_eex_template(src).expect("closing tag after string and comment");
        assert_eq!(masked.len(), src.len());
        let text = std::str::from_utf8(&masked).unwrap();
        assert!(text.contains("x = \"%>\""));
        assert!(text.contains("y = x"));
        let cst = deep_integration::parse_file(&masked, Lang::Elixir).expect("cst");
        assert_eq!(cst.errors, 0, "expected 0 CST errors with quoted %> and trim -%>");
    }

    #[test]
    fn returns_none_for_unclosed_eex_tag() {
        assert!(mask_eex_template(b"foo <%= bar").is_none());
        assert!(mask_eex_template(b"foo <%# unclosed").is_none());
        assert!(mask_eex_template(b"foo <%!-- unclosed").is_none());
        assert!(mask_eex_template(b"foo <%% unclosed").is_none());
    }
}

#[cfg(all(test, feature = "deep", feature = "parser"))]
mod pascal_utf16_tests {
    use super::{decode_utf16_bom, loses_in};
    use crate::deep_facts;
    use crate::deep_integration::{self, Lang};
    use crate::langs;
    use crate::parser;

    fn encode_utf16(text: &str, le: bool) -> Vec<u8> {
        let mut out = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        for unit in text.encode_utf16() {
            out.extend_from_slice(&if le { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        out
    }

    #[test]
    fn decodes_utf16le_and_utf16be_pascal_with_zero_errors_and_losses() {
        let src = "program UnicodeEncoded;\r\nuses\r\n  System, Classes;\r\n\r\nbegin\r\n  writeln('Hello');\r\nend.\r\n";
        let language = langs::by_content("pas", src.as_bytes()).expect("Pascal language");
        for le in [true, false] {
            let encoded = encode_utf16(src, le);
            let decoded = decode_utf16_bom(&encoded).expect("valid UTF-16 BOM");
            let cst = deep_integration::parse_file(&decoded, Lang::Pascal).expect("CST");
            assert_eq!(cst.errors, 0, "expected 0 CST errors for UTF-16 (le={le})");
            let lexer = parser::parse(&decoded, language);
            let deep = deep_facts::extract(&decoded, &cst, Lang::Pascal);
            let verdict = loses_in(&lexer, &deep, std::str::from_utf8(&decoded).unwrap());
            assert!(!verdict.lost(), "unexpected loss for UTF-16 (le={le}): {verdict:?}");
            assert!(deep.imports.iter().any(|imp| imp.module == "system"));
            assert!(deep.imports.iter().any(|imp| imp.module == "classes"));
        }
    }

    #[test]
    fn ignores_utf8_and_utf32le_bom() {
        assert!(decode_utf16_bom(b"program Plain; begin end.").is_none());
        assert!(decode_utf16_bom(&[0xFF, 0xFE, 0x00, 0x00, 0x70, 0x00, 0x00, 0x00]).is_none());
        assert!(decode_utf16_bom(&[0xFF, 0xFE, 0x70]).is_none());
    }
}
