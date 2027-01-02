//! Binding a call to a definition. The cascade goes from what the source states
//! to what the tree implies, and stops at a tie: an ambiguous name is reported
//! as unresolved rather than guessed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use crate::facts::{Facts, Import, Symbol, IMPORT_HIDE, IMPORT_MODULE, IMPORT_STAR, KIND_CLASS, KIND_FUNCTION, KIND_MODULE, VIS_PUBLIC};
use crate::index::{family, hash, Holders, Index, Row};
use crate::lexer::perl_scan;
use crate::parser::zig_record::THIS_FILE;

#[path = "resolve/php.rs"]
mod php;

const MAX_FOLLOW: usize = 8;
const MAX_RECEIVERS: usize = 4;
/// The modules of Lua that one name can stand for in a file.
const MAX_SHARED: usize = 8;
/// The contracts that one contract of Solidity may inherit from.
const MAX_LINEAGE: usize = 128;
/// Names of one type that stand for each other.
const MAX_ALIASES: usize = 8;
const MAX_DEAD_ENDS: usize = 1 << 16;
/// The files whose module lookups are kept at a time.
const MAX_LOOKUPS: usize = 1 << 10;
/// Searches through the imports whose end is kept.
const MAX_SEARCHES: usize = 1 << 14;
const CONSTRUCTORS: [&str; 7] = ["__init__", "__construct", "constructor", "initialize", "init", "new", "this"];
const EXTENSIONS: [&str; 25] = ["", ".py", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".rb", ".cr", ".lua", ".php", ".pm", ".go", ".rs", ".ex", ".exs", ".nim", ".erl", ".d", ".psm1", ".ps1", ".awk"];

/// Hidden names of Haskell imports: line -> module -> alias -> names.
type HiddenImports = HashMap<u32, HashMap<String, HashMap<String, HashSet<String>>>>;

/// The flow encoding, read back. A symbol's `events` is a comma-separated list
/// of forms (`["c",index,receiver,args]`, `["r",line,value]`, `["n","a.b"]`,
/// ...) without its outer brackets; the resolver needs exactly one field of it
/// — which call produced a call's receiver — so a strict reader of the shape is
/// enough and no dependency is pulled in for the rest.
mod form {
    #[derive(Debug)]
    pub enum Value {
        Null,
        Bool,
        Num(u32),
        /// The tags are one character, so of a string only that is kept: `None`
        /// is any other one.
        Str(Option<char>),
        List(Vec<Value>),
    }

    /// The values of a list, given as the text between its brackets.
    pub fn parse(text: &str) -> Option<Value> {
        let mut reader = Reader { bytes: text.as_bytes(), pos: 0 };
        let mut items = Vec::new();
        reader.space();
        while reader.pos < reader.bytes.len() || !items.is_empty() {
            items.push(reader.value()?);
            reader.space();
            match reader.bytes.get(reader.pos) {
                None => break,
                Some(b',') => reader.pos += 1,
                Some(_) => return None,
            }
        }
        Some(Value::List(items))
    }

    struct Reader<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl Reader<'_> {
        fn space(&mut self) {
            while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.pos += 1;
            }
        }

        fn value(&mut self) -> Option<Value> {
            self.space();
            match *self.bytes.get(self.pos)? {
                b'[' => self.list(),
                b'"' => self.string().map(Value::Str),
                b't' => self.word("true", Value::Bool),
                b'f' => self.word("false", Value::Bool),
                b'n' => self.word("null", Value::Null),
                b'-' | b'0'..=b'9' => self.number(),
                _ => None,
            }
        }

        fn word(&mut self, text: &str, value: Value) -> Option<Value> {
            self.bytes.get(self.pos..self.pos + text.len())?.eq(text.as_bytes()).then(|| {
                self.pos += text.len();
                value
            })
        }

        fn number(&mut self) -> Option<Value> {
            let start = self.pos;
            if self.bytes.get(self.pos) == Some(&b'-') {
                // No form the resolver reads is negative; a line or an index is
                // never one, so a negative number is not the shape to read.
                return None;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            let text = std::str::from_utf8(self.bytes.get(start..self.pos)?).ok()?;
            let value = text.parse::<u32>().ok()?;
            // A fractional or exponent part is not a form this reader claims.
            matches!(self.bytes.get(self.pos), None | Some(b',' | b']' | b' ' | b'\t' | b'\n' | b'\r')).then_some(Value::Num(value))
        }

        fn list(&mut self) -> Option<Value> {
            self.pos += 1;
            let mut items = Vec::new();
            self.space();
            if self.bytes.get(self.pos) == Some(&b']') {
                self.pos += 1;
                return Some(Value::List(items));
            }
            loop {
                items.push(self.value()?);
                self.space();
                match *self.bytes.get(self.pos)? {
                    b',' => self.pos += 1,
                    b']' => {
                        self.pos += 1;
                        return Some(Value::List(items));
                    }
                    _ => return None,
                }
            }
        }

        fn string(&mut self) -> Option<Option<char>> {
            self.pos += 1;
            let (mut only, mut length) = (None, 0usize);
            loop {
                let byte = *self.bytes.get(self.pos)?;
                self.pos += 1;
                let read = match byte {
                    b'"' => return Some(only.filter(|_| length == 1)),
                    b'\\' => {
                        let escape = *self.bytes.get(self.pos)?;
                        self.pos += 1;
                        match escape {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let hex = self.bytes.get(self.pos..self.pos + 4)?;
                                self.pos += 4;
                                let code = u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                                char::from_u32(code)?
                            }
                            _ => return None,
                        }
                    }
                    byte if byte < 0x20 => return None,
                    // Only the ASCII forms are read (a tag, a call index); a
                    // multi-byte name is taken byte by byte and never compared.
                    byte => char::from(byte),
                };
                only = Some(read);
                length += 1;
            }
        }
    }
}

/// For each call a symbol records, the call whose result it is a method call
/// on, when the walk recorded one: `A().run` holds `0` at the index of `.run`,
/// and `None` everywhere the receiver is not a call.
///
/// The stored field is the inside of the array: the pipeline writes the
/// brackets around it.
pub fn receiver_calls(events: &str) -> Vec<Option<u32>> {
    let mut out: Vec<Option<u32>> = Vec::new();
    if events.is_empty() {
        return out;
    }
    if let Some(value) = form::parse(events) {
        collect_receivers(&value, &mut out);
    }
    out
}

fn collect_receivers(value: &form::Value, out: &mut Vec<Option<u32>>) {
    let form::Value::List(items) = value else { return };
    if matches!(items.first(), Some(form::Value::Str(Some('c')))) {
        if let Some(form::Value::Num(index)) = items.get(1) {
            let receiver = match items.get(2) {
                Some(form::Value::List(inner)) => match (inner.first(), inner.get(1)) {
                    (Some(form::Value::Str(Some('c'))), Some(form::Value::Num(call))) => Some(*call),
                    _ => None,
                },
                _ => None,
            };
            let index = *index as usize;
            if out.len() <= index {
                out.resize(index + 1, None);
            }
            out[index] = receiver;
        }
    }
    // A call form appears where it is used: at a statement, in an argument, or
    // as another call's receiver, which carries that receiver's own receiver.
    for item in items {
        collect_receivers(item, out);
    }
}

/// For each call a symbol records, how many arguments the call hands over.
/// Erlang names a function by name and arity, so a bare `f` may be `f/0` or
/// `f/1`, and the call site says which one.
pub fn call_arities(events: &str) -> Vec<Option<u16>> {
    let mut out: Vec<Option<u16>> = Vec::new();
    if events.is_empty() {
        return out;
    }
    if let Some(value) = form::parse(events) {
        collect_arities(&value, &mut out);
    }
    out
}

fn collect_arities(value: &form::Value, out: &mut Vec<Option<u16>>) {
    let form::Value::List(items) = value else { return };
    if matches!(items.first(), Some(form::Value::Str(Some('c')))) {
        if let (Some(form::Value::Num(index)), Some(form::Value::List(args))) = (items.get(1), items.get(3)) {
            let index = *index as usize;
            if out.len() <= index {
                out.resize(index + 1, None);
            }
            let arity = args.len().min(u16::MAX as usize) as u16;
            if out[index].is_none() {
                out[index] = Some(arity);
            }
        }
    }
    for item in items {
        collect_arities(item, out);
    }
}

/// The value of each `return`, as the call index it is, or `None` when the
/// return is not a call at all (a bare `return`, a name, a literal).
///
/// A return can be recorded twice on one line: the walk writes the call it
/// sees, and the line scan writes the combined value `["m",...]` of the same
/// statement. The two are one return, so they are kept per line: a direct call
/// wins over the combined form, and two different calls on one line leave it
/// undecided.
fn returns_of(events: &str) -> Vec<Option<u32>> {
    let mut out: Vec<Option<u32>> = Vec::new();
    let mut at: HashMap<u32, usize> = HashMap::new();
    if events.is_empty() {
        return out;
    }
    let Some(form::Value::List(items)) = form::parse(events) else {
        return out;
    };
    for item in &items {
        let form::Value::List(parts) = item else { continue };
        if !matches!(parts.first(), Some(form::Value::Str(Some('r')))) {
            continue;
        }
        let Some(form::Value::Num(line)) = parts.get(1) else { continue };
        // A macro event re-emits the tokens it expands (`["m", ...]`); it is
        // not a `return` of its own.
        if matches!(parts.get(2), Some(form::Value::List(inner)) if matches!(inner.first(), Some(form::Value::Str(Some('m'))))) {
            continue;
        }
        let value = match parts.get(2) {
            Some(form::Value::List(inner)) => match (inner.first(), inner.get(1)) {
                // A mirror of the line's tokens repeats the same return; it is
                // not a second value that leaves the class open.
                (Some(form::Value::Str(Some('m'))), _) => continue,
                (Some(form::Value::Str(Some('c'))), Some(form::Value::Num(call))) => Some(*call),
                _ => None,
            },
            _ => None,
        };
        match at.get(&(*line as u32)).copied() {
            None => {
                at.insert(*line as u32, out.len());
                out.push(value);
            }
            Some(index) => match (out[index], value) {
                (Some(left), Some(right)) if left != right => out[index] = None,
                (None, Some(right)) => out[index] = Some(right),
                _ => {}
            },
        }
    }
    out
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Tag {
    Extracted,
    Inferred,
}

impl Tag {
    pub fn text(self) -> &'static str {
        match self {
            Tag::Extracted => "EXTRACTED",
            Tag::Inferred => "INFERRED",
        }
    }
}

pub struct Bound {
    pub row: Row,
    pub tag: Tag,
    pub strategy: &'static str,
    pub constructor: bool,
}

pub enum Outcome {
    Bound(Bound),
    /// Bound by an import to something outside the tree: its canonical path.
    External(String),
    Ambiguous,
    Unknown,
}

/// Imports of other files, read from the pack when a chain leads through them.
/// What a bare name can reach in this language.
#[derive(Clone, Copy, Default)]
pub struct Scope {
    pub globals: bool,
    pub members: bool,
}

pub trait ImportSource {
    fn imports_of(&mut self, file: u32) -> Rc<Vec<Import>>;
    fn bases_of(&mut self, file: u32, class: &str) -> Vec<String>;
    /// The typed variables and fields a file declares: `(name, class)`.
    fn vars_of(&mut self, file: u32) -> Rc<Vec<(String, String)>>;
    /// What the resolvers of this source have found out about the tree. One that
    /// serves a resolver after another hands each what the ones before it know.
    fn links(&self) -> Rc<Links> {
        Rc::default()
    }
}

/// Where the imports of each file lead. That depends on the tree alone and not
/// on who asks: where every module requires the next one, the resolver of each
/// file asks it of all the others.
#[derive(Default)]
pub struct Links {
    /// Per importing file, module text -> resolved file.
    modules: RefCell<HashMap<u32, HashMap<String, Option<u32>>>>,
    /// Per file, the files whose names its globs hand on.
    globs: RefCell<Vec<Option<Rc<[u32]>>>>,
    /// Per search through the imports, where it ends. A hundred files that take
    /// a name from one barrel search all that it hands on for the same thing.
    searches: RefCell<HashMap<Vec<Start>, Search, BuildHasherDefault<Mixer>>>,
    /// Per name with its namespace, what a tree of PHP declares as that.
    php: RefCell<HashMap<String, Rc<[Row]>>>,
    /// Per PHP file, compact sorted `(hash(key), type)` table for cross-file returns/field lookup.
    php_vars: RefCell<HashMap<u32, Rc<[(u64, Box<str>)]>, BuildHasherDefault<Mixer>>>,
    /// Per class-name hash, the sorted deduplicated Swift files declaring that type or extension.
    swift_types: RefCell<HashMap<u64, Rc<[u32]>>>,
    /// Per Swift file, `(vars, hash -> index)` for O(1) zero-clone cross-file field/return lookup.
    swift_vars: RefCell<HashMap<u32, Rc<[(u64, Box<str>)]>>>,
    /// Per Dart file, compact sorted `(hash(key), type)` table for cross-file returns/field lookup.
    dart_vars: RefCell<HashMap<u32, Rc<[(u64, Box<str>)]>, BuildHasherDefault<Mixer>>>,
    /// Per Dart file, compact sorted `(hash(bare_name), type)` table of public top-level vars/getters.
    dart_top_vars: RefCell<HashMap<u32, Rc<[(u64, Box<str>)]>, BuildHasherDefault<Mixer>>>,
    /// Per Dart barrel/module file, merged sorted `(hash(bare_name), declaring_file, type)` across its export/part graph.
    dart_barrel_vars: RefCell<HashMap<u32, Rc<[(u64, u32, Box<str>)]>, BuildHasherDefault<Mixer>>>,
    /// Per class-name hash, the sorted deduplicated Visual Basic files declaring that type or partial part.
    vb_types: RefCell<HashMap<u64, Rc<[u32]>>>,
}

/// One of the steps a search starts with: the file, the names it looks for as
/// their hash and number, the depth, and the file whose glob led there.
type Start = (u32, u64, u64, usize, Option<u32>);

/// What a search found, or else the dead ends that it leaves behind.
type Search = (Option<(Row, bool)>, Rc<[((u32, u64, u64), usize)]>);

/// Searches that found nothing, each with the shallowest depth it failed from.
///
/// Cyclic bases and re-exports make the walk branch at every step up to
/// `MAX_FOLLOW`, which is `branches^8` lookups without this. A plain visited set
/// would stop that but change answers: a class first met at the depth cap can
/// still succeed from a shorter path. A failure does transfer the other way,
/// since a deeper start only has less of the same walk left, so skipping those
/// leaves every result as it was. Forgetting an entry costs time, never accuracy.
#[derive(Default)]
struct DeadEnds(HashMap<(u32, u64, u64), usize, BuildHasherDefault<Mixer>>);

/// Hashes a key of file ids and hashes. A search asks for one at every step, and
/// to hash the hashes again with care would cost more than the lookup.
#[derive(Default)]
struct Mixer(u64);

impl Hasher for Mixer {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl DeadEnds {
    fn covers(&self, key: (u32, u64, u64), depth: usize) -> bool {
        self.0.get(&key).is_some_and(|seen| *seen <= depth)
    }

    fn record(&mut self, key: (u32, u64, u64), depth: usize) {
        if self.0.len() >= MAX_DEAD_ENDS {
            self.0.clear();
        }
        let seen = self.0.entry(key).or_insert(depth);
        *seen = depth.min(*seen);
    }
}

/// A dotted name that a search looks for. A glob hands it on as it is, so all
/// the steps that look for one name share it, and with it where they have been.
struct Wanted<'a> {
    names: Vec<String>,
    path: u64,
    /// Where the tree has the first of the names.
    holders: Holders<'a>,
    /// One bit for each file of the tree.
    seen: RefCell<Vec<u64>>,
}

/// The steps that a breadth-first search has yet to take: look for a name in a
/// file, at a depth, on behalf of the file whose glob led there.
#[derive(Default)]
struct Walk<'a> {
    steps: VecDeque<(u32, Rc<Wanted<'a>>, usize, Option<u32>)>,
    wanted: Vec<Rc<Wanted<'a>>>,
}

impl<'a> Walk<'a> {
    /// Steps are taken in the order they are added, so of two that look for one
    /// name in one file the second has nothing left to find.
    fn add(&mut self, file: u32, wanted: &Rc<Wanted<'a>>, depth: usize, glob: Option<u32>) {
        let (word, bit) = (file as usize / 64, 1 << (file % 64));
        let mut seen = wanted.seen.borrow_mut();
        if seen[word] & bit == 0 {
            seen[word] |= bit;
            self.steps.push_back((file, wanted.clone(), depth, glob));
        }
    }
}

pub struct Resolver<'a, S: ImportSource> {
    index: &'a Index,
    source: &'a mut S,
    dead_methods: DeadEnds,
    dead_paths: DeadEnds,
    /// Some of `dead_paths` failed only because a name was private to a glob.
    /// They end other searches too, so those are this file's own.
    saw_private: bool,
    /// Per contract of Solidity, its direct bases and all it inherits from.
    bases: HashMap<(u32, u64), Rc<Vec<(u32, String)>>>,
    lineages: HashMap<(u32, u64), Rc<Vec<(u32, u64)>>>,
    /// Per symbol, the call each method call's receiver is: read from the
    /// symbol's flow events once, keyed by the symbol's key.
    receivers: HashMap<(u32, u64), Rc<Vec<Option<u32>>>>,
    /// Per symbol, `(line, hash(target))` pairs written by single-target
    /// `["a",line,["target"]...]` events: indexed once per symbol instead of
    /// scanning the full `symbol.events` string on every call.
    assigned_targets: HashMap<(u32, u64, u32, usize), HashSet<(u32, u64)>>,
    /// Per file, `Child.prototype = ... Parent.prototype` bases indexed once
    /// instead of scanning every call in the file on each typed lookup.
    proto_bases: Option<(u32, HashMap<String, Vec<String>>)>,
    /// Per file, last-written `(var -> class)` map from `facts.vars`.
    var_types: Option<(u32, usize, HashMap<String, String>)>,
    /// Per Solidity file, cached `(library_or_fn, target_type)` pairs from `using ... for ...`.
    sol_usings: Option<(u32, usize, Rc<Vec<(String, String)>>)>,
    /// Per file, named/module import indices keyed by first alias segment, plus star import indices.
    import_index: Option<(u32, usize, HashMap<String, Vec<usize>>, Vec<usize>)>,
    /// Per file, names that its Haskell imports leave out, by import line, module and alias.
    hidden_imports: Option<(u32, usize, HiddenImports)>,
    /// Per file, leaf type names from VB `Imports Ns.Type` that exist in the tree.
    vb_import_types: Option<(u32, usize, Vec<String>)>,
    /// The call being resolved writes its target: prefer the setter of an
    /// accessor pair over the getter.
    prefer_setter: bool,
    /// Whether the call being resolved stands in the body of a function.
    in_function: bool,
    /// The table that each Lua file returns.
    tables: HashMap<u32, Rc<str>>,
    links: Rc<Links>,
    /// Per file, every member name -> its single row (None when two rows share
    /// the name). unique_member is asked once per call site, and on a minified
    /// file a scan of the file for each call is quadratic.
    unique_members: Option<(u32, HashMap<u64, Option<Row>>)>,
    /// Per (importing file, name, depth, glob) lookup inside a file's import graph.
    in_file_cache: HashMap<(u32, String, usize, Option<u32>), Option<(Row, bool)>>,
    /// Per (importing file, import, rest path, depth) follow through an import.
    through_cache: HashMap<(u32, u8, String, String, String, String, usize), Option<(Row, bool)>>,
    /// Per (importing file, MATLAB package path) the file that the package
    /// folder names, or `None` when no unique file matches.
    matlab_packages: HashMap<(u32, String), Option<u32>>,
    /// Per (importing Dart file, hash(class_ref)) the file that declares that
    /// class/typedef via open or prefixed imports, avoiding repeated barrel walks.
    dart_type_owners: HashMap<(u32, u64), Option<u32>, BuildHasherDefault<Mixer>>,
    /// Per (importing Dart file, hash(var_name)) the `(declaring_file, type_name)`
    /// of an imported/re-exported top-level Dart variable or getter.
    dart_imported_vars: HashMap<(u32, u64), Option<(u32, Box<str>)>, BuildHasherDefault<Mixer>>,
    /// Per (owner_file, hash(class), hash(field)) the resolved `(type_file, type_leaf)`
    /// of a Dart field or getter (including inherited bases), avoiding repeated base walks.
    dart_member_types: HashMap<(u32, u64, u64), Option<(u32, Box<str>)>, BuildHasherDefault<Mixer>>,
    /// Per (owner_file, hash(class), hash(prop)) the resolved `(type_file, type_class)`
    /// of a PHP property (including inherited bases/traits), avoiding repeated base walks.
    php_member_types: HashMap<(u32, u64, u64), Option<(u32, Box<str>)>, BuildHasherDefault<Mixer>>,
    /// Per (importing D file, hash(class_ref)) the file that declares that
    /// class/struct/interface via open or qualified imports.
    d_type_owners: HashMap<(u32, u64), Option<u32>, BuildHasherDefault<Mixer>>,
    /// Per (importing Ruby file, hash(class_leaf)) the file that declares that
    /// class or module via `require`, `require_relative`, `load`, or `autoload`.
    ruby_type_owners: HashMap<(u32, u64), Option<u32>, BuildHasherDefault<Mixer>>,
}

/// The bases a JavaScript prototype assignment states:
/// `Child.prototype = Object.create(Parent.prototype)` makes `Parent` a
/// base of `Child`. A line that assigns one prototype from another names
/// both, so the first prototype on the line is the child and the rest are its
/// bases. `class` heritage is already in `bases_of`.
fn build_prototype_bases(facts: &Facts) -> HashMap<String, Vec<String>> {
    let mut lines: Vec<(u32, Vec<&str>)> = Vec::new();
    for symbol in &facts.symbols {
        for call in &symbol.calls {
            let Some(prefix) = call.path.strip_suffix(".prototype") else { continue };
            if prefix.is_empty() {
                continue;
            }
            match lines.last_mut() {
                Some((line, names)) if *line == call.line => names.push(prefix),
                _ => lines.push((call.line, vec![prefix])),
            }
        }
    }
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for (_, names) in lines {
        if let Some(&class) = names.first() {
            if names.len() > 1 {
                let bases = out.entry(class.to_string()).or_default();
                for base in &names[1..] {
                    if *base != class && !bases.iter().any(|seen| seen == base) {
                        bases.push((*base).to_string());
                    }
                }
            }
        }
    }
    out
}

/// The C3 order of class `index`, whose direct bases are `bases[index]`: each
/// class before its bases, and the bases of one class in the order they have
/// there. Where no such order exists the first that is left comes next.
fn linear(index: usize, bases: &[Vec<usize>], orders: &mut Vec<Option<Vec<usize>>>) -> Vec<usize> {
    if let Some(order) = &orders[index] {
        return order.clone();
    }
    // A class among its own bases adds nothing.
    orders[index] = Some(Vec::new());
    let mut lists: Vec<VecDeque<usize>> = bases[index].iter().map(|base| linear(*base, bases, orders).into()).collect();
    lists.push(bases[index].iter().copied().collect());
    // In how many lists a class still stands behind another one.
    let mut behind = vec![0usize; bases.len()];
    for class in lists.iter().flat_map(|list| list.iter().skip(1)) {
        behind[*class] += 1;
    }
    let (mut order, mut placed) = (vec![index], vec![false; bases.len()]);
    placed[index] = true;
    while let Some(first) = lists.iter().find_map(|list| list.front().copied()) {
        let next = lists.iter().filter_map(|list| list.front().copied()).find(|class| behind[*class] == 0).unwrap_or(first);
        for list in lists.iter_mut().filter(|list| list.front() == Some(&next)) {
            list.pop_front();
            if let Some(class) = list.front() {
                behind[*class] -= 1;
            }
        }
        if !std::mem::replace(&mut placed[next], true) {
            order.push(next);
        }
    }
    orders[index] = Some(order.clone());
    order
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |pair| pair.0)
}

fn join(dir: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// The functions of every Awk. A program that defines one of them does not run,
/// so a call always means the function of the language.
fn is_awk_function(name: &str) -> bool {
    is_awk_posix_function(name) || is_awk_gawk_function(name)
}

/// The built-in functions of POSIX Awk.
fn is_awk_posix_function(name: &str) -> bool {
    matches!(
        name,
        "atan2" | "close" | "cos" | "exp" | "gsub" | "index" | "int" | "length" | "log" | "match" | "rand" | "sin" | "split"
            | "sprintf" | "sqrt" | "srand" | "sub" | "substr" | "system" | "tolower" | "toupper"
    )
}

/// The built-in functions gawk adds. In a namespace other than `awk` an
/// unqualified name does not reach them: gawk qualifies it to that namespace,
/// where a function of the same name may stand.
fn is_awk_gawk_function(name: &str) -> bool {
    matches!(
        name,
        "and" | "asort" | "asorti" | "bindtextdomain" | "compl" | "dcgettext" | "dcngettext" | "fflush" | "gensub" | "isarray"
            | "lshift" | "mkbool" | "mktime" | "or" | "patsplit" | "rshift" | "strftime" | "strtonum" | "systime" | "typeof" | "xor"
    )
}

/// The namespace that a line of an Awk source is in, from the `@namespace`
/// class the extractor records around it. `None` is the `awk` namespace.
fn awk_namespace(facts: &Facts, line: u32) -> Option<&str> {
    facts
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == KIND_CLASS && symbol.owner.is_empty() && symbol.line <= line && line <= symbol.end_line)
        .max_by_key(|symbol| symbol.line)
        .map(|symbol| symbol.name.as_str())
}

impl<'a, S: ImportSource> Resolver<'a, S> {
    pub fn new(index: &'a Index, source: &'a mut S) -> Self {
        Resolver {
            index,
            links: source.links(),
            source,
            dead_methods: DeadEnds::default(),
            dead_paths: DeadEnds::default(),
            saw_private: false,
            bases: HashMap::new(),
            lineages: HashMap::new(),
            receivers: HashMap::new(),
            assigned_targets: HashMap::new(),
            proto_bases: None,
            var_types: None,
            sol_usings: None,
            import_index: None,
            hidden_imports: None,
            vb_import_types: None,
            prefer_setter: false,
            in_function: false,
            tables: HashMap::new(),
            unique_members: None,
            in_file_cache: HashMap::new(),
            through_cache: HashMap::new(),
            matlab_packages: HashMap::new(),
            dart_type_owners: HashMap::default(),
            dart_imported_vars: HashMap::default(),
            dart_member_types: HashMap::default(),
            php_member_types: HashMap::default(),
            d_type_owners: HashMap::default(),
            ruby_type_owners: HashMap::default(),
        }
    }

    fn prototype_bases_of(&mut self, file: u32, facts: &Facts, class: &str) -> Vec<String> {
        if !self.proto_bases.as_ref().is_some_and(|(f, _)| *f == file) {
            self.proto_bases = Some((file, build_prototype_bases(facts)));
        }
        self.proto_bases
            .as_ref()
            .and_then(|(_, map)| map.get(class))
            .cloned()
            .unwrap_or_default()
    }

    fn ensure_imports(&mut self, file: u32, facts: &Facts) {
        if self
            .import_index
            .as_ref()
            .is_some_and(|(f, len, _, _)| *f == file && *len == facts.imports.len())
        {
            return;
        }
        let mut by_head: HashMap<String, Vec<usize>> = HashMap::new();
        let mut stars: Vec<usize> = Vec::new();
        let mut hidden: HiddenImports = HiddenImports::new();
        for (idx, import) in facts.imports.iter().enumerate() {
            match import.kind {
                IMPORT_STAR => stars.push(idx),
                IMPORT_MODULE => {
                    let head = if facts.tag == "ELM" && is_elm_operator(&import.alias) {
                        import.alias.as_str()
                    } else {
                        import.alias.split('.').next().unwrap_or("")
                    };
                    by_head.entry(head.to_string()).or_default().push(idx);
                }
                IMPORT_HIDE => {
                    hidden
                        .entry(import.line)
                        .or_default()
                        .entry(import.module.clone())
                        .or_default()
                        .entry(import.alias.clone())
                        .or_default()
                        .insert(import.name.clone());
                }
                _ => {}
            }
        }
        self.import_index = Some((file, facts.imports.len(), by_head, stars));
        self.hidden_imports = Some((file, facts.imports.len(), hidden));
    }

    /// Whether the import on this line leaves `name` out.
    fn import_hides(&self, import: &Import, name: &str) -> bool {
        self.hidden_imports
            .as_ref()
            .and_then(|(_, _, hidden)| hidden.get(&import.line))
            .and_then(|by_module| by_module.get(&import.module))
            .and_then(|by_alias| by_alias.get(&import.alias))
            .is_some_and(|names| names.contains(name))
    }

    fn exact(&self, stem_path: &str, file: u32) -> Option<u32> {
        let family = self.index.families[file as usize];
        let last = stem_path.rsplit('/').next()?;
        let last = last.split('.').next().unwrap_or(last);
        let mut hits = self.index.candidates(last).iter().copied().filter(|candidate| {
            if self.index.families[*candidate as usize] != family {
                return false;
            }
            let path = self.index.paths[*candidate as usize].as_str();
            let Some(rest) = path.strip_prefix(stem_path) else {
                return false;
            };
            EXTENSIONS.iter().any(|ext| {
                rest == *ext
                    || (!ext.is_empty()
                        && rest.strip_prefix('/').is_some_and(|name| {
                            name == "init.lua"
                                || name.strip_suffix(ext).is_some_and(|stem| matches!(stem, "__init__" | "index" | "mod" | "package"))
                        }))
            })
        });
        hits.next()
    }

    /// A path written from the tree root or any prefix of it (`src/` layouts).
    fn by_suffix(&self, module_path: &str, file: u32) -> Option<u32> {
        let family = self.index.families[file as usize];
        let last = module_path.rsplit('/').next()?;
        let wanted = format!("/{module_path}");
        let mut found = None;
        for candidate in self.index.candidates(last.split('.').next().unwrap_or(last)) {
            if self.index.families[*candidate as usize] != family {
                continue;
            }
            let path = self.index.paths[*candidate as usize].as_str();
            // A header of Erlang is no module: only its whole name finds it.
            let stem = path.rsplit_once('.').filter(|pair| pair.1 != "hrl").map_or(path, |pair| pair.0);
            let package = stem
                .rsplit_once('/')
                .filter(|pair| matches!(pair.1, "__init__" | "index" | "mod" | "package") || path.ends_with("/init.lua"))
                .map_or(stem, |pair| pair.0);
            if stem.ends_with(&wanted) || package.ends_with(&wanted) || path.ends_with(&wanted) {
                if found.is_some() {
                    return None;
                }
                found = Some(*candidate);
            }
        }
        found
    }

    /// Elm's implicit default imports (`Basics`, `List`, `Maybe`, `Result`,
    /// `String`, `Char`, `Tuple`, `Debug`, `Platform`, `Platform.Cmd as Cmd`,
    /// `Platform.Sub as Sub`), tried only after local bindings and explicit
    /// imports.
    fn elm_default_import(&mut self, file: u32, parts: &[&str]) -> Option<(Row, bool, &'static str)> {
        let (module, rest, strategy): (&str, &[&str], &'static str) = match parts {
            ["Platform", "Cmd", rest @ ..] if !rest.is_empty() => ("Platform.Cmd", rest, "import"),
            ["Platform", "Sub", rest @ ..] if !rest.is_empty() => ("Platform.Sub", rest, "import"),
            ["Cmd", rest @ ..] if !rest.is_empty() => ("Platform.Cmd", rest, "import"),
            ["Sub", rest @ ..] if !rest.is_empty() => ("Platform.Sub", rest, "import"),
            [
                head @ ("Basics" | "List" | "Maybe" | "Result" | "String" | "Char" | "Tuple" | "Debug" | "Platform"),
                rest @ ..,
            ] if !rest.is_empty() => (*head, rest, "import"),
            ["List" | "::"] => ("List", parts, "import"),
            ["Maybe" | "Just" | "Nothing"] => ("Maybe", parts, "import"),
            ["Result" | "Ok" | "Err"] => ("Result", parts, "import"),
            ["String"] => ("String", parts, "import"),
            ["Char"] => ("Char", parts, "import"),
            ["Program"] => ("Platform", parts, "import"),
            ["Cmd"] => ("Platform.Cmd", parts, "import"),
            ["Sub"] => ("Platform.Sub", parts, "import"),
            [_] => ("Basics", parts, "star-import"),
            _ => return None,
        };
        if self.holders(rest[0]).is_none() {
            return None;
        }
        let target = self.module_file(module, file).filter(|target| *target != file)?;
        let (row, constructor) = self.in_file(target, rest, 0, Some(file))?;
        Some((row, constructor, strategy))
    }

    /// The file of the Haskell or Elm module `path`. The directories of its name start
    /// with a capital and those they stand in do not, so `Foreign` is no other
    /// name of `GHC/Foreign.hs`. Of several, the one next to `from` is meant.
    fn haskell_module(&self, path: &str, from: u32) -> Option<u32> {
        let importer = self.index.paths[from as usize].as_str();
        let found = |candidate: &u32| {
            let stem = self.index.paths[*candidate as usize].rsplit_once('.')?.0;
            let root = stem.strip_suffix(path).filter(|root| root.is_empty() || root.ends_with('/'))?;
            let named = root.trim_end_matches('/').rsplit('/').next().is_some_and(|last| last.starts_with(char::is_uppercase));
            let near = importer.starts_with(root);
            (near || !named).then_some(((!named, near, if near { root.len() } else { 0 }), *candidate))
        };
        let files = self.index.candidates(path.rsplit('/').next()?).iter();
        let files = files.filter(|file| self.index.families[**file as usize] == self.index.families[from as usize]);
        let mut files: Vec<_> = files.filter_map(found).collect();
        files.sort_unstable();
        match files.as_slice() {
            [.., before, last] if before.0 == last.0 => None,
            [.., last] => Some(last.1),
            [] => None,
        }
    }

    /// The file `COPY name` brings in: its name may be in other capitals and
    /// without its extension. Of several, a copybook is meant before a program
    /// and the one next to `from` before others.
    fn copybook(&self, name: &str, from: u32) -> Option<u32> {
        let dir = parent(&self.index.paths[from as usize]);
        let file = name.rsplit(['/', '\\']).next()?;
        let stem = file.split('.').next()?;
        let found = |candidate: &u32| {
            let path = self.index.paths[*candidate as usize].as_str();
            let (_, extension) = path.rsplit_once('.')?;
            let whole = path.rsplit('/').next()?.eq_ignore_ascii_case(file);
            let is_named = whole || (stem == file && self.index.families[*candidate as usize] == family("COBOL"));
            is_named.then_some((extension.eq_ignore_ascii_case("cpy") || whole, parent(path) == dir, *candidate))
        };
        let spellings = std::collections::BTreeSet::from([stem.to_string(), stem.to_uppercase(), stem.to_lowercase()]);
        let files = spellings.iter().flat_map(|stem| self.index.candidates(stem));
        let mut files: Vec<_> = files.filter(|file| **file != from).filter_map(found).collect();
        files.sort_unstable();
        match files.as_slice() {
            [.., before, last] if (before.0, before.1) == (last.0, last.1) => None,
            [.., last] => Some(last.2),
            [] => None,
        }
    }

    /// The crate root directory and module path of a Rust file, read off its
    /// path: `crates/x/src/a/b.rs` is module `a::b` under `crates/x/src`.
    fn rust_module(&self, file: u32) -> Option<(String, String)> {
        if self.index.families[file as usize] != family("RS") {
            return None;
        }
        let path = self.index.paths[file as usize].as_str();
        let (root, rest) = match path.rsplit_once("/src/") {
            Some((head, tail)) => (format!("{head}/src"), tail),
            None => match path.strip_prefix("src/") {
                Some(tail) => ("src".to_string(), tail),
                None => ("".to_string(), path),
            },
        };
        let stem = rest.rsplit_once('.').map_or(rest, |pair| pair.0);
        let mut parts: Vec<&str> = stem.split('/').filter(|part| !part.is_empty()).collect();
        if matches!(parts.last(), Some(&"mod" | &"lib" | &"main")) {
            parts.pop();
        }
        Some((root, parts.join("::")))
    }

    /// `use super::*` and friends: the path is relative to the file's own
    /// module, not a file named `super`.
    fn rust_module_file(&self, module: &str, from: u32) -> Option<u32> {
        let (root, here) = self.rust_module(from)?;
        let written = module.replace('.', "::");
        let mut rest: Vec<&str> = written.split("::").filter(|part| !part.is_empty()).collect();
        let mut base: Vec<&str> = here.split("::").filter(|part| !part.is_empty()).collect();
        while let Some(head) = rest.first().copied() {
            match head {
                "crate" => base.clear(),
                "self" => {}
                "super" => {
                    base.pop();
                }
                _ => break,
            }
            rest.remove(0);
        }
        let mut path = root;
        for part in base.iter().chain(rest.iter()) {
            // A flat layout (`main.rs` beside `a.rs`) has no root directory:
            // a leading slash would ask for `/a.rs` and the module never bind.
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
        }
        self.exact(&path, from).or_else(|| self.exact(&format!("{path}/lib"), from))
    }

    /// Whether a glob import from the module that owns `row` may see it from
    /// `from`: public items always, the rest only inside that module's own
    /// subtree (Rust privacy gives a module and its descendants the private
    /// names of the module).
    fn glob_visible(&self, row: &Row, from: u32) -> bool {
        if row.visibility == VIS_PUBLIC {
            return true;
        }
        // Python states no visibility: `import *` leaves out what starts with
        // an underscore and hands on the rest.
        if self.index.families[row.file as usize] == family("PY") {
            return self.row_parts(row).is_some_and(|(_, name)| !name.starts_with('_'));
        }
        // Ruby and Crystal classes, modules, and top-level definitions are
        // visible across `require` / `require_relative` / `load`.
        if matches!(self.index.families[row.file as usize], f if f == family("RB") || f == family("CR") || f == family("CLJ")) {
            return true;
        }
        let Some((_, here)) = self.rust_module(from) else { return false };
        let Some((_, there)) = self.rust_module(row.file) else { return false };
        there.is_empty() || here == there || here.starts_with(&format!("{there}::"))
    }

    /// The file that `module` names in `from`. A JS file of 50 imports asks the
    /// same module path from every call site, so each is looked up once.
    fn module_file(&self, module: &str, from: u32) -> Option<u32> {
        if let Some(found) = self.links.modules.borrow().get(&from).and_then(|by_module| by_module.get(module)) {
            return *found;
        }
        let found = self.module_file_uncached(module, from);
        let mut modules = self.links.modules.borrow_mut();
        if modules.len() >= MAX_LOOKUPS && !modules.contains_key(&from) {
            modules.clear();
        }
        modules.entry(from).or_default().insert(module.to_string(), found);
        found
    }

    fn module_file_uncached(&self, module: &str, from: u32) -> Option<u32> {
        let importer = self.index.paths[from as usize].as_str();
        let dir = parent(importer);
        if !module.starts_with('.') {
            if let Some(hit) = self.rust_module_file(module, from) {
                return Some(hit);
            }
        }
        if self.index.families[from as usize] == family("PS1") {
            return self.powershell_file(module, from);
        }
        if self.index.families[from as usize] == family("CR") {
            return self.crystal_file(module, from);
        }
        if self.index.families[from as usize] == family("JS") {
            return self.js_file(module, from);
        }
        if module.starts_with("./") || module.starts_with("../") {
            return self.exact(&join(dir, module)?, from);
        }
        if module.starts_with('.') {
            let level = module.bytes().take_while(|byte| *byte == b'.').count();
            let mut base = dir.to_string();
            for _ in 1..level {
                base = parent(&base).to_string();
            }
            let tail = module[level..].replace('.', "/");
            let target = match (base.is_empty(), tail.is_empty()) {
                (_, true) => base,
                (true, false) => tail,
                (false, false) => format!("{base}/{tail}"),
            };
            return if target.is_empty() { None } else { self.exact(&target, from) };
        }
        if [family("HS"), family("ELM")].contains(&self.index.families[from as usize]) {
            return self.haskell_module(&module.replace('.', "/"), from);
        }
        if self.index.families[from as usize] == family("COBOL") {
            return self.copybook(module, from);
        }
        if self.index.families[from as usize] == family("DART") {
            return self.dart_file(module, from);
        }
        if self.index.families[from as usize] == family("AWK") {
            return self.awk_file(module, from);
        }
        if self.index.families[from as usize] == family("NIM") {
            return self.nim_file(module, from);
        }
        if self.is_scala_file(from) {
            return self.scala_module_file(module, from);
        }
        if self.index.families[from as usize] == family("ML") {
            return self.ocaml_module_file(module, from);
        }
        if self.index.families[from as usize] == family("CLJ") {
            return self.clojure_module_file(module, from);
        }
        if self.index.families[from as usize] == family("PHP") && !module.contains('/') && !module.ends_with(".php") {
            return None;
        }
        let is_c_family = self.index.families[from as usize] == family("C");
        // A header is included as `"a.hrl"`, a module is called as `a`.
        let is_header = module.ends_with(".hrl");
        // `require "lib.pl"` names a file, `use A::B` a package.
        let is_script = self.index.families[from as usize] == family("PL") && (module.ends_with(".pl") || module.ends_with(".pm"));
        if module.contains('/') || is_c_family || is_header || is_script || module.ends_with(".rb") || module.ends_with(".php") {
            if let Some(hit) = join(dir, module).and_then(|path| self.exact(&path, from)) {
                return Some(hit);
            }
            return self.exact(module, from).or_else(|| self.by_suffix(module, from));
        }
        let path = module.replace("::", "/").replace('.', "/");
        let sibling = join(dir, &path).and_then(|target| self.exact(&target, from));
        let far = || self.by_suffix(&path, from).filter(|found| module.contains('.') || self.can_require(*found, from));
        self.exact(&path, from).or(sibling).or_else(far)
    }

    /// TypeScript ESM (`Node16`/`NodeNext`/`Bundler`) maps JS output
    /// extensions in import specifiers to their corresponding TS source
    /// extensions when no literal JS file exists at that path.
    fn ts_source_exts(path: &str) -> Option<(&str, &'static [&'static str])> {
        if let Some(stem) = path.strip_suffix(".js") {
            Some((stem, &[".ts", ".tsx", ".d.ts"]))
        } else if let Some(stem) = path.strip_suffix(".jsx") {
            Some((stem, &[".tsx", ".ts", ".d.ts"]))
        } else if let Some(stem) = path.strip_suffix(".mjs") {
            Some((stem, &[".mts", ".d.mts"]))
        } else if let Some(stem) = path.strip_suffix(".cjs") {
            Some((stem, &[".cts", ".d.cts"]))
        } else {
            None
        }
    }

    /// Exact JS/TS module lookup: prefers an exact match (preserving literal
    /// `.js`/`.jsx`/`.mjs`/`.cjs` files), then falls back to TypeScript source
    /// extension remapping (`.js` -> `.ts`/`.tsx`/`.d.ts`, etc.).
    fn js_exact(&self, path: &str, from: u32) -> Option<u32> {
        if let Some(hit) = self.exact(path, from) {
            return Some(hit);
        }
        let (stem, exts) = Self::ts_source_exts(path)?;
        let last = stem.rsplit('/').next()?;
        let key = last.split('.').next().unwrap_or(last);
        let family = self.index.families[from as usize];
        let mut best: Option<(usize, u32)> = None;
        for &candidate in self.index.candidates(key) {
            if self.index.families[candidate as usize] != family {
                continue;
            }
            let cpath = self.index.paths[candidate as usize].as_str();
            let Some(rest) = cpath.strip_prefix(stem) else {
                continue;
            };
            let Some(rank) = exts.iter().position(|&ext| rest == ext) else {
                continue;
            };
            if rank == 0 {
                return Some(candidate);
            }
            if best.is_none_or(|(best_rank, _)| rank < best_rank) {
                best = Some((rank, candidate));
            }
        }
        best.map(|(_, candidate)| candidate)
    }

    /// The JS/TS file that `import` or `require` names in `from`: relative
    /// paths resolve from `from`'s directory (including TypeScript ESM
    /// `.js`/`.jsx`/`.mjs`/`.cjs` -> `.ts`/`.tsx`/`.mts`/`.cts` remapping);
    /// bare, scoped monorepo (`@scope/pkg` -> ancestor `packages/<pkg>[/src]`),
    /// and `node:`-prefixed specifiers check ancestor `node_modules/`, `lib/`,
    /// `src/`, and `packages/` roots before falling back to sibling,
    /// root-exact, and unique suffix matches.
    fn js_file(&self, module: &str, from: u32) -> Option<u32> {
        let importer = self.index.paths[from as usize].as_str();
        let dir = parent(importer);
        if module.starts_with("./") || module.starts_with("../") {
            return self.js_exact(&join(dir, module)?, from);
        }
        let spec = module.strip_prefix("node:").unwrap_or(module);
        if spec.is_empty() || spec.starts_with('.') {
            return None;
        }
        let scoped_pkg = spec
            .starts_with('@')
            .then(|| spec.split_once('/').map(|(_, rest)| rest))
            .flatten()
            .filter(|rest| !rest.is_empty());

        let mut buf = String::with_capacity(dir.len() + spec.len() + 24);
        let try_pkg = |buf: &mut String, base: &str, with_packages: bool, pkg_rest: &str| -> Option<u32> {
            let push_prefix = |buf: &mut String| {
                buf.clear();
                if !base.is_empty() {
                    buf.push_str(base);
                    buf.push('/');
                }
                if with_packages {
                    buf.push_str("packages/");
                }
            };
            push_prefix(buf);
            buf.push_str(pkg_rest);
            if let Some(hit) = self.js_exact(buf, from) {
                return Some(hit);
            }
            push_prefix(buf);
            if let Some((pkg, sub)) = pkg_rest.split_once('/') {
                buf.push_str(pkg);
                buf.push_str("/src/");
                buf.push_str(sub);
            } else {
                buf.push_str(pkg_rest);
                buf.push_str("/src");
            }
            self.js_exact(buf, from)
        };

        let mut cursor = dir;
        loop {
            let is_root = matches!(cursor, "lib" | "src")
                || cursor.ends_with("/lib")
                || cursor.ends_with("/src");
            if is_root {
                buf.clear();
                buf.push_str(cursor);
                buf.push('/');
                buf.push_str(spec);
                if let Some(hit) = self.js_exact(&buf, from) {
                    return Some(hit);
                }
            }
            if let Some(pkg_rest) = scoped_pkg {
                let is_packages = cursor == "packages" || cursor.ends_with("/packages");
                if is_packages {
                    if let Some(hit) = try_pkg(&mut buf, cursor, false, pkg_rest) {
                        return Some(hit);
                    }
                }
                if let Some(hit) = try_pkg(&mut buf, cursor, true, pkg_rest) {
                    return Some(hit);
                }
            }
            for sub in ["node_modules", "lib", "src"] {
                buf.clear();
                if !cursor.is_empty() {
                    buf.push_str(cursor);
                    buf.push('/');
                }
                buf.push_str(sub);
                buf.push('/');
                buf.push_str(spec);
                if let Some(hit) = self.js_exact(&buf, from) {
                    return Some(hit);
                }
            }
            if cursor.is_empty() {
                break;
            }
            cursor = parent(cursor);
        }
        if let Some(hit) = join(dir, spec).and_then(|path| self.js_exact(&path, from)) {
            return Some(hit);
        }
        self.js_exact(spec, from).or_else(|| self.by_suffix(spec, from))
    }

    /// The Crystal file that `require` names in `from`: relative paths check
    /// `<path>.cr` then `<path>/<basename>.cr`; library paths check ancestor
    /// `src/` and `lib/<shard>/src/` roots before falling back to suffix match.
    fn crystal_file(&self, module: &str, from: u32) -> Option<u32> {
        if module.contains('*') {
            return None;
        }
        let importer = self.index.paths[from as usize].as_str();
        let dir = parent(importer);
        let exact_or_dir = |stem: &str| {
            self.exact(stem, from).or_else(|| {
                let last = stem.rsplit('/').next()?;
                self.exact(&format!("{stem}/{last}"), from)
            })
        };
        if module.starts_with("./") || module.starts_with("../") {
            return join(dir, module).and_then(|path| exact_or_dir(&path));
        }
        let mut cursor = dir;
        loop {
            let is_src = cursor == "src" || cursor.ends_with("/src");
            if is_src {
                if let Some(hit) = exact_or_dir(&format!("{cursor}/{module}")) {
                    return Some(hit);
                }
                let root = parent(cursor);
                let shard = module.split('/').next().unwrap_or(module);
                let lib_path = if root.is_empty() {
                    format!("lib/{shard}/src/{module}")
                } else {
                    format!("{root}/lib/{shard}/src/{module}")
                };
                if let Some(hit) = exact_or_dir(&lib_path) {
                    return Some(hit);
                }
            }
            if cursor.is_empty() {
                break;
            }
            cursor = parent(cursor);
        }
        if let Some(hit) = join(dir, module).and_then(|path| exact_or_dir(&path)) {
            return Some(hit);
        }
        exact_or_dir(module).or_else(|| self.by_suffix(module, from))
    }

    /// The script or module that `path` names in `from`: next to it if the path
    /// says so, or else anywhere if there is one. A manifest stands for the
    /// module with its name, and so does a directory.
    fn powershell_file(&self, path: &str, from: u32) -> Option<u32> {
        let path = path.strip_suffix(".psd1").unwrap_or(path);
        let nested = format!("{path}/{}", path.rsplit('/').next().unwrap_or(path));
        let found = [path, nested.as_str()].into_iter().find_map(|path| {
            let near = join(parent(self.index.paths[from as usize].as_str()), path).and_then(|path| self.exact(&path, from));
            let is_near = path.starts_with("./") || path.starts_with("../");
            near.or_else(|| if is_near { None } else { self.exact(path, from).or_else(|| self.by_suffix(path, from)) })
        });
        found
    }

    /// The file that `path` names in `from`: next to it, or else in one of the
    /// directories that are searched. It may leave the `.awk` out.
    fn awk_file(&self, path: &str, from: u32) -> Option<u32> {
        let near = join(parent(self.index.paths[from as usize].as_str()), path).and_then(|path| self.exact(&path, from));
        near.or_else(|| self.exact(path, from)).or_else(|| self.by_suffix(path, from))
    }

    /// Nim module resolution: relative (`./`, `../`), sibling/exact/unique-suffix,
    /// then the `std/` virtual namespace across Nim's standard library directories
    /// (and bare stdlib module names when an unscoped suffix lookup is ambiguous).
    fn nim_file(&self, module: &str, from: u32) -> Option<u32> {
        const STD_DIRS: &[&str] = &[
            "std",
            "pure",
            "pure/collections",
            "pure/concurrency",
            "pure/unidecode",
            "core",
            "posix",
            "windows",
            "js",
            "impure",
            "wrappers",
            "wrappers/linenoise",
            "deprecated/pure",
            "packages/docutils",
        ];
        let dir = parent(self.index.paths[from as usize].as_str());
        if module.starts_with("./") || module.starts_with("../") {
            return join(dir, module).and_then(|path| self.exact(&path, from));
        }
        if let Some(hit) = join(dir, module).and_then(|path| self.exact(&path, from)) {
            return Some(hit);
        }
        if let Some(hit) = self.exact(module, from).or_else(|| self.by_suffix(module, from)) {
            return Some(hit);
        }
        let is_std = module.starts_with("std/");
        let rest = module.strip_prefix("std/").unwrap_or(module);
        if !is_std && module.contains('/') {
            return None;
        }
        let mut buf = String::with_capacity(24 + rest.len());
        let mut try_std = |tail: &str, skip_std_dir: bool| -> Option<u32> {
            for &sub in STD_DIRS {
                if skip_std_dir && sub == "std" {
                    continue;
                }
                buf.clear();
                buf.push_str(sub);
                buf.push('/');
                buf.push_str(tail);
                if let Some(hit) = self.exact(&buf, from).or_else(|| self.by_suffix(&buf, from)) {
                    return Some(hit);
                }
            }
            None
        };
        if let Some(hit) = try_std(rest, is_std) {
            return Some(hit);
        }
        if rest.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = rest.to_ascii_lowercase();
            return try_std(&lower, false);
        }
        None
    }

    /// Look up an OCaml compilation unit by its exact stem (`fooBar`, `foobar`,
    /// or `FooBar`). Within `family("ML")`, prefers `.ml` over `.mli` (an
    /// interface paired with an implementation is one module, not an ambiguity),
    /// and prefers the importer's directory before a unique match in the tree.
    fn ocaml_stem_file(&self, stem: &str, from: u32) -> Option<u32> {
        let fam = family("ML");
        let dir = parent(self.index.paths[from as usize].as_str());
        let mut near_ml: Option<u32> = None;
        let mut near_ml_n = 0u32;
        let mut near_mli: Option<u32> = None;
        let mut near_mli_n = 0u32;
        let mut any_ml: Option<u32> = None;
        let mut any_ml_n = 0u32;
        let mut any_mli: Option<u32> = None;
        let mut any_mli_n = 0u32;
        for &candidate in self.index.candidates(stem) {
            if candidate == from || self.index.families[candidate as usize] != fam {
                continue;
            }
            let path = self.index.paths[candidate as usize].as_str();
            let is_ml = path.ends_with(".ml");
            let is_mli = !is_ml && path.ends_with(".mli");
            if !is_ml && !is_mli {
                continue;
            }
            let same_dir = parent(path) == dir;
            if is_ml {
                any_ml_n += 1;
                if any_ml_n == 1 {
                    any_ml = Some(candidate);
                }
                if same_dir {
                    near_ml_n += 1;
                    if near_ml_n == 1 {
                        near_ml = Some(candidate);
                    }
                }
            } else {
                any_mli_n += 1;
                if any_mli_n == 1 {
                    any_mli = Some(candidate);
                }
                if same_dir {
                    near_mli_n += 1;
                    if near_mli_n == 1 {
                        near_mli = Some(candidate);
                    }
                }
            }
        }
        if near_ml_n == 1 {
            return near_ml;
        }
        if near_ml_n == 0 && near_mli_n == 1 {
            return near_mli;
        }
        if any_ml_n == 1 {
            return any_ml;
        }
        if any_ml_n == 0 && any_mli_n == 1 {
            return any_mli;
        }
        None
    }

    /// Resolve a single OCaml compilation unit name (e.g. `Lwt_sequence`,
    /// `CamlinternalFormatBasics`, `Stdlib__Bytes`) to its `.ml`/`.mli` file.
    /// Uses a stack buffer to uncapitalize/lowercase without heap allocation.
    fn ocaml_unit_file(&self, unit: &str, from: u32) -> Option<u32> {
        let bytes = unit.as_bytes();
        if bytes.is_empty() || unit.contains('/') {
            return None;
        }
        let lookup = |name: &str| -> Option<u32> {
            let b = name.as_bytes();
            if b.is_empty() {
                return None;
            }
            let first_upper = b[0].is_ascii_uppercase();
            let rest_upper = b[1..].iter().any(u8::is_ascii_uppercase);
            if b.len() <= 128 {
                let mut buf = [0u8; 128];
                if first_upper {
                    buf[..b.len()].copy_from_slice(b);
                    buf[0] = b[0].to_ascii_lowercase();
                    if let Ok(uncap) = std::str::from_utf8(&buf[..b.len()]) {
                        if let Some(hit) = self.ocaml_stem_file(uncap, from) {
                            return Some(hit);
                        }
                    }
                }
                if rest_upper {
                    for (dst, &src) in buf[..b.len()].iter_mut().zip(b) {
                        *dst = src.to_ascii_lowercase();
                    }
                    if let Ok(lower) = std::str::from_utf8(&buf[..b.len()]) {
                        if let Some(hit) = self.ocaml_stem_file(lower, from) {
                            return Some(hit);
                        }
                    }
                }
            } else {
                if first_upper {
                    let mut uncap = name.to_string();
                    unsafe { uncap.as_bytes_mut()[0] = b[0].to_ascii_lowercase() };
                    if let Some(hit) = self.ocaml_stem_file(&uncap, from) {
                        return Some(hit);
                    }
                }
                if rest_upper {
                    let lower = name.to_ascii_lowercase();
                    if let Some(hit) = self.ocaml_stem_file(&lower, from) {
                        return Some(hit);
                    }
                }
            }
            self.ocaml_stem_file(name, from)
        };
        if let Some(hit) = lookup(unit) {
            return Some(hit);
        }
        // Dune / OCaml stdlib wrapped unit convention: `Stdlib__Bytes` -> `bytes.ml`.
        if let Some((_, tail)) = unit.split_once("__") {
            if !tail.is_empty() {
                return lookup(tail);
            }
        }
        None
    }

    /// Split an OCaml module path (`Lwt.Infix`, `Stdlib.Bytes`, `Bigarray.Array1`)
    /// into its target compilation unit file and any remaining submodule path.
    fn ocaml_module_target<'b>(&self, module: &'b str, from: u32) -> Option<(u32, &'b str)> {
        let clean = module.trim().trim_matches('.');
        if clean.is_empty() {
            return None;
        }
        match clean.split_once('.') {
            None => self.ocaml_unit_file(clean, from).map(|file| (file, "")),
            Some((head, rest)) => {
                if head == "Stdlib" {
                    let (sub, tail) = rest.split_once('.').unwrap_or((rest, ""));
                    if let Some(file) = self.ocaml_unit_file(sub, from) {
                        return Some((file, tail));
                    }
                }
                self.ocaml_unit_file(head, from).map(|file| (file, rest))
            }
        }
    }

    /// OCaml module file resolution: maps capitalized compilation unit names
    /// (and dotted submodule paths like `Lwt.Infix` or `Stdlib.Bytes`) to their
    /// `.ml`/`.mli` files.
    fn ocaml_module_file(&self, module: &str, from: u32) -> Option<u32> {
        self.ocaml_module_target(module, from).map(|(file, _)| file)
    }

    /// Clojure/ClojureScript module file resolution: maps dotted namespaces
    /// with `-` -> `_` (e.g. `cljs.source-map` -> `cljs/source_map`), preferring
    /// compatible extensions (`.clj` -> `.clj`/`.cljc`/`.cljs`; `.cljs` ->
    /// `.cljs`/`.cljc`/`.clj`; `.cljc` -> `.cljc`/`.clj`/`.cljs`) and deeper
    /// shared directory prefix with `from` so paired `.clj`/`.cljs` namespaces
    /// resolve cleanly instead of colliding as ambiguous.
    fn clojure_module_file_excluding(&self, module: &str, from: u32, exclude: Option<u32>) -> Option<u32> {
        let clean = module.trim().trim_matches('.');
        if clean.is_empty() || clean.contains('/') {
            return None;
        }
        let fam = family("CLJ");
        let from_path = self.index.paths[from as usize].as_str();
        let from_ext = if from_path.ends_with(".cljs") {
            1u8
        } else if from_path.ends_with(".cljc") {
            2u8
        } else {
            0u8
        };
        let ext_rank = |path: &str| -> Option<u8> {
            let cand_ext = if path.ends_with(".cljs") {
                1u8
            } else if path.ends_with(".cljc") {
                2u8
            } else if path.ends_with(".clj") {
                0u8
            } else {
                return None;
            };
            Some(match (from_ext, cand_ext) {
                (0, 0) | (1, 1) | (2, 2) => 0,
                (0, 2) | (1, 2) | (2, 0) => 1,
                _ => 2,
            })
        };
        let shared_prefix = |a: &str, b: &str| -> usize {
            a.split('/').zip(b.split('/')).take_while(|(x, y)| x == y).count()
        };
        // Convert `.` -> `/` and `-` -> `_` on the stack when short.
        let mut stack_buf = [0u8; 256];
        let mut heap_buf = String::new();
        let rel_path: &str = if clean.len() <= stack_buf.len() {
            for (dst, &b) in stack_buf[..clean.len()].iter_mut().zip(clean.as_bytes()) {
                *dst = match b {
                    b'.' => b'/',
                    b'-' => b'_',
                    _ => b,
                };
            }
            std::str::from_utf8(&stack_buf[..clean.len()]).ok()?
        } else {
            heap_buf.reserve(clean.len());
            for ch in clean.chars() {
                heap_buf.push(match ch {
                    '.' => '/',
                    '-' => '_',
                    _ => ch,
                });
            }
            heap_buf.as_str()
        };
        let last = rel_path.rsplit('/').next()?;
        let mut best_rank: Option<(u8, usize)> = None; // (ext_rank, shared_prefix); lower ext_rank, higher shared_prefix wins
        let mut best_file: Option<u32> = None;
        let mut best_count = 0u32;
        for &candidate in self.index.candidates(last) {
            if candidate == from || exclude == Some(candidate) || self.index.families[candidate as usize] != fam {
                continue;
            }
            let path = self.index.paths[candidate as usize].as_str();
            let Some(er) = ext_rank(path) else {
                continue;
            };
            let stem = path.rsplit_once('.').map_or(path, |(s, _)| s);
            let matches = stem == rel_path
                || (stem.len() > rel_path.len()
                    && stem.ends_with(rel_path)
                    && stem.as_bytes()[stem.len() - rel_path.len() - 1] == b'/');
            if !matches {
                continue;
            }
            let sp = shared_prefix(from_path, path);
            match best_rank {
                None => {
                    best_rank = Some((er, sp));
                    best_file = Some(candidate);
                    best_count = 1;
                }
                Some((cur_er, cur_sp)) => {
                    if er < cur_er || (er == cur_er && sp > cur_sp) {
                        best_rank = Some((er, sp));
                        best_file = Some(candidate);
                        best_count = 1;
                    } else if er == cur_er && sp == cur_sp {
                        best_count += 1;
                    }
                }
            }
        }
        if best_count == 1 { best_file } else { None }
    }

    fn clojure_module_file(&self, module: &str, from: u32) -> Option<u32> {
        self.clojure_module_file_excluding(module, from, None)
    }

    fn clojure_slash_call(&mut self, path: &str, file: u32, facts: &Facts) -> Outcome {
        let Some((ns_part, sym_part)) = path.rsplit_once('/') else {
            return Outcome::Unknown;
        };
        if ns_part.is_empty() || sym_part.is_empty() {
            return Outcome::Unknown;
        }
        let bound = |row: Row, constructor: bool| {
            Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "import", constructor })
        };
        self.ensure_imports(file, facts);
        let mut matched_module: Option<&str> = None;
        let mut matched_idxs = [0usize; 8];
        let mut n_matched = 0usize;
        let head = ns_part.split('.').next().unwrap_or(ns_part);
        if let Some(indices) = self.import_index.as_ref().and_then(|(_, _, by_head, _)| by_head.get(head)) {
            for &idx in indices {
                let import = &facts.imports[idx];
                if import.name.is_empty() && import.alias == ns_part {
                    matched_module = Some(import.module.as_str());
                    if n_matched < matched_idxs.len() {
                        matched_idxs[n_matched] = idx;
                        n_matched += 1;
                    }
                }
            }
        }
        for &idx in &matched_idxs[..n_matched] {
            let module = facts.imports[idx].module.as_str();
            if let Some(target) = self.clojure_module_file(module, file) {
                if let Some((row, constructor)) = self.in_file(target, &[sym_part], 0, None) {
                    return bound(row, constructor);
                }
                if let Some(companion) = self.clojure_module_file_excluding(module, file, Some(target)) {
                    if let Some((row, constructor)) = self.in_file(companion, &[sym_part], 0, None) {
                        return bound(row, constructor);
                    }
                }
            }
        }
        if let Some(target) = self.clojure_module_file(ns_part, file) {
            if let Some((row, constructor)) = self.in_file(target, &[sym_part], 0, None) {
                return bound(row, constructor);
            }
            if let Some(companion) = self.clojure_module_file_excluding(ns_part, file, Some(target)) {
                if let Some((row, constructor)) = self.in_file(companion, &[sym_part], 0, None) {
                    return bound(row, constructor);
                }
            }
        }
        if let Some(module) = matched_module {
            return Outcome::External(format!("{module}.{sym_part}"));
        }
        Outcome::Unknown
    }

    #[inline]
    fn is_scala_file(&self, file: u32) -> bool {
        let path = self.index.paths[file as usize].as_str();
        path.ends_with(".scala") || path.ends_with(".sc")
    }

    #[inline]
    fn clean_scala_module(module: &str) -> &str {
        let mut clean = module.trim();
        if let Some(rest) = clean.strip_prefix("_root_.") {
            clean = rest;
        }
        if let Some(rest) = clean.strip_suffix("._").or_else(|| clean.strip_suffix(".*")) {
            clean = rest;
        }
        clean.trim_matches('.')
    }

    /// Direct file match for a cleaned Scala dotted path: exact, sibling in
    /// the importer's package directory, or unique suffix (including `package.scala`).
    fn scala_direct(&self, clean: &str, from: u32) -> Option<u32> {
        let dir = parent(self.index.paths[from as usize].as_str());
        let path: std::borrow::Cow<'_, str> = if clean.contains('.') {
            std::borrow::Cow::Owned(clean.replace('.', "/"))
        } else {
            std::borrow::Cow::Borrowed(clean)
        };
        if let Some(hit) = self.exact(&path, from) {
            return Some(hit);
        }
        if let Some(hit) = join(dir, &path).and_then(|target| self.exact(&target, from)) {
            return Some(hit);
        }
        self.by_suffix(&path, from).filter(|found| clean.contains('.') || self.can_require(*found, from))
    }

    /// Scala allows multiple top-level classes, traits, objects, and defs in
    /// one `.scala` file whose filename does not match the symbol name (e.g.
    /// `scala.concurrent.duration.FiniteDuration` in `Duration.scala`). Resolve
    /// `pkg.sym` to the unique JVM-family file inside package directory `pkg`
    /// that declares `sym`.
    fn scala_symbol_in_pkg(&self, pkg: &str, sym: &str, from: u32) -> Option<u32> {
        if sym.is_empty() || sym == "_" || sym == "*" {
            return None;
        }
        let fam = self.index.families[from as usize];
        let pkg_slash: std::borrow::Cow<'_, str> = if pkg.contains('.') {
            std::borrow::Cow::Owned(pkg.replace('.', "/"))
        } else {
            std::borrow::Cow::Borrowed(pkg)
        };
        let pkg_str = pkg_slash.as_ref();
        let mut found: Option<u32> = None;
        for row in self.index.named(hash(sym)) {
            if self.index.families[row.file as usize] != fam {
                continue;
            }
            let file_dir = parent(self.index.paths[row.file as usize].as_str());
            let dir_matches = if pkg_str.is_empty() {
                file_dir.is_empty()
            } else {
                file_dir == pkg_str
                    || (file_dir.len() > pkg_str.len()
                        && file_dir.ends_with(pkg_str)
                        && file_dir.as_bytes()[file_dir.len() - pkg_str.len() - 1] == b'/')
            };
            if dir_matches {
                if found.is_some_and(|seen| seen != row.file) {
                    return None;
                }
                found = Some(row.file);
            }
        }
        found
    }

    /// Resolve a Scala module/type/member path: strips `_root_.` and trailing
    /// wildcard (`._` / `.*`), tries direct file or `package.scala` lookup,
    /// then symbol-in-package lookup for multi-type `.scala` files, then peels
    /// one nested member/type segment (e.g. `Stepper.EfficientSplit`,
    /// `scala.language.implicitConversions`).
    fn scala_module_file(&self, module: &str, from: u32) -> Option<u32> {
        let clean = Self::clean_scala_module(module);
        if clean.is_empty() {
            return None;
        }
        if let Some(hit) = self.scala_direct(clean, from) {
            return Some(hit);
        }
        if let Some((pkg, last)) = clean.rsplit_once('.') {
            if let Some(hit) = self.scala_symbol_in_pkg(pkg, last, from) {
                return Some(hit);
            }
            // Nested type or object member: `import a.b.Outer.Inner` or `import Outer.member`.
            let owner_hit = self.scala_direct(pkg, from).or_else(|| {
                pkg.rsplit_once('.').and_then(|(ppkg, ptype)| self.scala_symbol_in_pkg(ppkg, ptype, from))
            });
            if let Some(target) = owner_hit {
                let target_path = self.index.paths[target as usize].as_str();
                if !target_path.ends_with("/package.scala")
                    || self.index.rows_in(target).iter().any(|r| r.name == hash(last))
                {
                    return Some(target);
                }
            }
            return None;
        }
        // Unqualified name in the importer's own package directory.
        let dir = parent(self.index.paths[from as usize].as_str());
        if !dir.is_empty() {
            return self.scala_symbol_in_pkg(dir, clean, from);
        }
        None
    }

    /// Resolve a Scala `Import` record (combining `module` + `name` for
    /// `import pkg.{A, B}` and `import pkg.A` records before falling back to `module`).
    fn scala_import_file(&self, import: &Import, file: u32) -> Option<u32> {
        let clean_mod = Self::clean_scala_module(&import.module);
        if !import.name.is_empty() && import.name != "_" && import.name != "*" {
            if !clean_mod.is_empty() {
                let mut combined = String::with_capacity(clean_mod.len() + 1 + import.name.len());
                combined.push_str(clean_mod);
                combined.push('.');
                combined.push_str(&import.name);
                if let Some(hit) = self.module_file(&combined, file) {
                    return Some(hit);
                }
            } else if let Some(hit) = self.module_file(&import.name, file) {
                return Some(hit);
            }
        }
        self.module_file(&import.module, file)
    }

    /// The Dart file that `uri` names in `from`: next to it, or in the `lib` of
    /// a package. That stands in a directory with the name of the package, or it
    /// is around `from` and has a library with that name.
    fn dart_file(&self, uri: &str, from: u32) -> Option<u32> {
        let importer = self.index.paths[from as usize].as_str();
        let Some((package, path)) = uri.strip_prefix("package:").and_then(|uri| uri.split_once('/')) else {
            return self.exact(&join(parent(importer), uri)?, from);
        };
        let named = format!("{package}/lib/{path}");
        let own = || {
            let around = |root: &&str| self.exact(&join(root, &format!("lib/{package}.dart")).unwrap_or_default(), from).is_some();
            let root = std::iter::successors(Some(parent(importer)), |dir| (!dir.is_empty()).then(|| parent(dir))).find(around)?;
            self.exact(&join(root, &format!("lib/{path}"))?, from)
        };
        self.exact(&named, from).or_else(|| self.by_suffix(&named, from)).or_else(own)
    }

    fn dart_hides(imports: &[Import], import: &Import, name: &str) -> bool {
        imports.iter().any(|hide| {
            hide.kind == IMPORT_HIDE
                && hide.line == import.line
                && hide.module == import.module
                && hide.alias == import.alias
                && hide.name == name
        })
    }

    /// Resolve a Dart class/typedef reference `class` (either `prefix.Type` via
    /// an `as` import or bare `Type` via an open/star import) to the file that
    /// declares it, caching per `(file, hash(class))`.
    fn dart_type_owner(&mut self, file: u32, class: &str) -> Option<u32> {
        let leaf = class.split_once('.').map_or(class, |(_, l)| l);
        self.index.holders(hash(leaf))?;
        let key = (file, hash(class));
        if let Some(&cached) = self.dart_type_owners.get(&key) {
            return cached;
        }
        let imports = self.source.imports_of(file);
        let has_hides = imports.iter().any(|imp| imp.kind == IMPORT_HIDE);
        let found = if let Some((prefix, leaf)) = class.split_once('.') {
            let mut hit = None;
            for import in imports.iter().filter(|import| import.kind == IMPORT_MODULE && import.alias == prefix) {
                if has_hides && Self::dart_hides(&imports, import, leaf) {
                    continue;
                }
                if let Some(target) = self.module_file(&import.module, file) {
                    if let Some((row, _)) = self.in_file(target, &[leaf], 0, Some(file)) {
                        if row.kind == KIND_CLASS {
                            hit = Some(row.file);
                            break;
                        }
                    }
                }
            }
            hit
        } else {
            let mut hit = None;
            for import in imports.iter().filter(|import| import.kind == IMPORT_STAR) {
                if has_hides && Self::dart_hides(&imports, import, class) {
                    continue;
                }
                if let Some(target) = self.module_file(&import.module, file) {
                    if let Some((row, _)) = self.in_file(target, &[class], 0, Some(file)) {
                        if row.kind == KIND_CLASS {
                            hit = Some(row.file);
                            break;
                        }
                    }
                }
            }
            hit
        };
        if self.dart_type_owners.len() >= 16_384 {
            self.dart_type_owners.clear();
        }
        self.dart_type_owners.insert(key, found);
        found
    }

    /// Resolve a method `name` on an imported Dart base/mixin/typedef target `base`
    /// (either `prefix.Type` via an `as` import or bare `Type` via an open import).
    fn dart_base_method(&mut self, file: u32, base: &str, name: &str, depth: usize) -> Option<Row> {
        let owner = self.dart_type_owner(file, base)?;
        let leaf = base.split_once('.').map_or(base, |(_, l)| l);
        self.method(owner, leaf, name, depth + 1)
    }

    /// FNV-1a hash of concatenated string slices (matches `hash(&format!(...))` with zero heap allocation).
    fn hash_parts(parts: &[&str]) -> u64 {
        let mut value = 0xcbf2_9ce4_8422_2325u64;
        for part in parts {
            for byte in part.bytes() {
                value = (value ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        value
    }

    /// Loads and caches both cross-file member/return vars (`dart_vars`) and public
    /// top-level var/getter types (`dart_top_vars`) for a Dart file in a single pass.
    fn ensure_dart_vars(&mut self, file: u32) {
        if self.links.dart_vars.borrow().contains_key(&file) {
            return;
        }
        let vars = self.source.vars_of(file);
        let mut member_pairs: Vec<(u64, Box<str>)> = Vec::new();
        let mut top_pairs: Vec<(u64, Box<str>)> = Vec::new();
        for (k, v) in vars.iter() {
            if let Some(name) = k.strip_prefix("top ") {
                if !name.starts_with('_') {
                    top_pairs.push((hash(name), v.as_str().into()));
                }
            } else if let Some(rest) = k.strip_prefix("returns ") {
                member_pairs.push((hash(k), v.as_str().into()));
                if !rest.contains('.') && !rest.starts_with('_') {
                    top_pairs.push((hash(rest), v.as_str().into()));
                }
            } else if k.contains('.') && !k.starts_with("self.") {
                member_pairs.push((hash(k), v.as_str().into()));
            }
        }
        member_pairs.sort_unstable_by_key(|&(h, _)| h);
        top_pairs.sort_unstable_by_key(|&(h, _)| h);
        top_pairs.dedup_by_key(|(h, _)| *h);
        self.links.dart_vars.borrow_mut().insert(file, Rc::from(member_pairs));
        self.links.dart_top_vars.borrow_mut().insert(file, Rc::from(top_pairs));
    }

    /// Looks up a cross-file Dart `returns ...` or `Owner.field` type by precomputed key hash.
    fn dart_var_hash(&mut self, file: u32, key_hash: u64) -> Option<String> {
        self.ensure_dart_vars(file);
        let map = self.links.dart_vars.borrow();
        let entry = map.get(&file)?;
        let pos = entry.binary_search_by_key(&key_hash, |&(h, _)| h).ok()?;
        Some(entry[pos].1.to_string())
    }

    /// Returns the merged sorted `(hash(var_name), declaring_file, type)` table of all
    /// public top-level vars and getters exported by `root` (transitively via `export`/`part`),
    /// computed once per barrel file and cached in `Links`.
    fn dart_barrel_vars(&mut self, root: u32) -> Rc<[(u64, u32, Box<str>)]> {
        if let Some(hit) = self.links.dart_barrel_vars.borrow().get(&root) {
            return hit.clone();
        }
        let mut queue: VecDeque<(u32, usize, Option<Vec<u64>>, Option<Vec<u64>>)> = VecDeque::new();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut merged: Vec<(u64, u32, Box<str>)> = Vec::new();
        let mut merged_keys: HashSet<u64> = HashSet::new();
        queue.push_back((root, 0, None, None));
        seen.insert(root);
        while let Some((cur, depth, only, hidden)) = queue.pop_front() {
            self.ensure_dart_vars(cur);
            let tops = self.links.dart_top_vars.borrow().get(&cur).cloned();
            if let Some(tops) = tops {
                for (h, ty) in tops.iter() {
                    if let Some(ref only_set) = only {
                        if !only_set.contains(h) {
                            continue;
                        }
                    }
                    if let Some(ref hide_set) = hidden {
                        if hide_set.contains(h) {
                            continue;
                        }
                    }
                    if merged_keys.insert(*h) {
                        merged.push((*h, cur, ty.clone()));
                    }
                }
            }
            if depth >= MAX_FOLLOW {
                continue;
            }
            let imports = self.source.imports_of(cur);
            let has_hides = imports.iter().any(|imp| imp.kind == IMPORT_HIDE);
            if !has_hides && only.is_none() && hidden.is_none() {
                let globs = self.globs_of(cur);
                for &next in globs.iter() {
                    if seen.insert(next) {
                        queue.push_back((next, depth + 1, None, None));
                    }
                }
            } else {
                for import in imports.iter().filter(|imp| imp.kind == IMPORT_STAR && imp.alias.is_empty()) {
                    let Some(next) = self.module_file(&import.module, cur) else { continue };
                    if !seen.insert(next) {
                        continue;
                    }
                    let mut next_hidden = hidden.clone();
                    if has_hides {
                        let extra: Vec<u64> = imports
                            .iter()
                            .filter(|h| {
                                h.kind == IMPORT_HIDE
                                    && h.line == import.line
                                    && h.module == import.module
                                    && h.alias == import.alias
                            })
                            .map(|h| hash(&h.name))
                            .collect();
                        if !extra.is_empty() {
                            next_hidden.get_or_insert_with(Vec::new).extend(extra);
                        }
                    }
                    queue.push_back((next, depth + 1, only.clone(), next_hidden));
                }
            }
            // Also follow `export 'x.dart' show a, b;` (IMPORT_MODULE where alias == name && !name.is_empty())
            let mut shown_by_target: Vec<(u32, Vec<u64>)> = Vec::new();
            for import in imports.iter().filter(|imp| imp.kind == IMPORT_MODULE && !imp.name.is_empty() && imp.alias == imp.name) {
                let Some(next) = self.module_file(&import.module, cur) else { continue };
                let h = hash(&import.name);
                if let Some(ref only_set) = only {
                    if !only_set.contains(&h) {
                        continue;
                    }
                }
                if let Some(ref hide_set) = hidden {
                    if hide_set.contains(&h) {
                        continue;
                    }
                }
                if let Some((_, list)) = shown_by_target.iter_mut().find(|(t, _)| *t == next) {
                    list.push(h);
                } else {
                    shown_by_target.push((next, vec![h]));
                }
            }
            for (next, list) in shown_by_target {
                if seen.insert(next) {
                    queue.push_back((next, depth + 1, Some(list), hidden.clone()));
                }
            }
        }
        merged.sort_unstable_by_key(|&(h, _, _)| h);
        let rc: Rc<[(u64, u32, Box<str>)]> = Rc::from(merged);
        self.links.dart_barrel_vars.borrow_mut().insert(root, rc.clone());
        rc
    }

    /// Resolve a Dart class/typedef reference `class` written in `from_file`
    /// (either bare `Type` or `prefix.Type`) to `(declaring_file, leaf_name)`.
    fn dart_type_in(&mut self, from_file: u32, class: &str) -> Option<(u32, String)> {
        let leaf = class.split_once('.').map_or(class, |(_, l)| l);
        if !class.contains('.') && self.index.class_in(from_file, hash(leaf)) {
            return Some((from_file, leaf.to_string()));
        }
        let owner = self.dart_type_owner(from_file, class)?;
        Some((owner, leaf.to_string()))
    }

    /// Resolve a Dart top-level variable or getter `var` imported into `file`
    /// via `show` or open (`import`/`export`/`part`) imports, respecting `hide`.
    fn dart_imported_var(&mut self, file: u32, var: &str) -> Option<(u32, String)> {
        if var.starts_with('_') {
            return None;
        }
        let var_hash = hash(var);
        let key = (file, var_hash);
        if let Some(cached) = self.dart_imported_vars.get(&key) {
            return cached.as_ref().map(|(f, ty)| (*f, ty.to_string()));
        }
        let imports = self.source.imports_of(file);
        let has_hides = imports.iter().any(|imp| imp.kind == IMPORT_HIDE);
        let mut found: Option<(u32, String)> = None;
        for import in imports.iter().filter(|imp| imp.kind == IMPORT_MODULE && imp.alias == var && imp.name == var) {
            if let Some(target) = self.module_file(&import.module, file) {
                let barrel = self.dart_barrel_vars(target);
                if let Ok(pos) = barrel.binary_search_by_key(&var_hash, |&(h, _, _)| h) {
                    found = Some((barrel[pos].1, barrel[pos].2.to_string()));
                    break;
                }
            }
        }
        if found.is_none() {
            for import in imports.iter().filter(|imp| imp.kind == IMPORT_STAR) {
                if has_hides && Self::dart_hides(&imports, import, var) {
                    continue;
                }
                if let Some(target) = self.module_file(&import.module, file) {
                    let barrel = self.dart_barrel_vars(target);
                    if let Ok(pos) = barrel.binary_search_by_key(&var_hash, |&(h, _, _)| h) {
                        found = Some((barrel[pos].1, barrel[pos].2.to_string()));
                        break;
                    }
                }
            }
        }
        if self.dart_imported_vars.len() >= 16_384 {
            self.dart_imported_vars.clear();
        }
        self.dart_imported_vars.insert(key, found.as_ref().map(|(f, ty)| (*f, ty.as_str().into())));
        found
    }

    /// Declared type of a Dart field (`Class.field`) or getter/method (`returns Class.field`)
    /// on `class` declared in `owner_file`, walking base classes up to depth 4.
    fn dart_member_type(
        &mut self,
        file: u32,
        facts: &Facts,
        owner_file: u32,
        class: &str,
        field: &str,
        depth: usize,
    ) -> Option<(u32, String)> {
        if class.is_empty() || field.is_empty() || depth > 4 {
            return None;
        }
        let cache_key = (owner_file, hash(class), hash(field));
        if let Some(cached) = self.dart_member_types.get(&cache_key) {
            return cached.as_ref().map(|(f, c)| (*f, c.to_string()));
        }
        let ty = if owner_file == file {
            let field_key = format!("{class}.{field}");
            self.type_of(file, facts, &field_key).or_else(|| {
                let ret_key = format!("returns {class}.{field}");
                self.type_of(file, facts, &ret_key)
            })
        } else {
            let fh = Self::hash_parts(&[class, ".", field]);
            self.dart_var_hash(owner_file, fh).or_else(|| {
                let rh = Self::hash_parts(&["returns ", class, ".", field]);
                self.dart_var_hash(owner_file, rh)
            })
        };
        let found = if let Some(ty) = ty {
            self.dart_type_in(owner_file, &ty)
        } else {
            let mut hit = None;
            let bases = self.source.bases_of(owner_file, class);
            for base in bases {
                if let Some((base_file, base_leaf)) = self.dart_type_in(owner_file, &base) {
                    if let Some(res) = self.dart_member_type(file, facts, base_file, &base_leaf, field, depth + 1) {
                        hit = Some(res);
                        break;
                    }
                }
            }
            hit
        };
        if self.dart_member_types.len() >= 16_384 {
            self.dart_member_types.clear();
        }
        self.dart_member_types.insert(cache_key, found.as_ref().map(|(f, c)| (*f, c.as_str().into())));
        found
    }

    /// Walks Dart property/getter segments `rest[..rest.len()-1]` starting from
    /// `(start_file, start_class)` and resolves the final member `rest[rest.len()-1]`.
    fn dart_chain_from(&mut self, file: u32, facts: &Facts, start_file: u32, start_class: &str, rest: &[&str]) -> Option<Row> {
        let (&tail, middle) = rest.split_last()?;
        let (mut cur_file, mut cur_class) = (start_file, start_class.to_string());
        for &seg in middle {
            let next = self.dart_member_type(file, facts, cur_file, &cur_class, seg, 0)?;
            cur_file = next.0;
            cur_class = next.1;
        }
        self.method(cur_file, &cur_class, tail, 0)
    }

    /// Resolves a Dart dotted call `parts[0].parts[1]...parts[n-1]` (`n >= 2`) by
    /// resolving the head through locals, getters, fields, imported top-level
    /// vars/getters (`find.byType`, `paints.rrect`), `as` prefixes, or class names,
    /// then walking intermediate fields/getters (`tester.testTextInput.receiveAction`).
    fn dart_chain(&mut self, file: u32, facts: &Facts, class: &str, parts: &[&str]) -> Option<Row> {
        let (&head, rest) = parts.split_first()?;
        if rest.is_empty() {
            return None;
        }
        let resolved: Option<(u32, String, &[&str])> = if head == "self" {
            (!class.is_empty()).then(|| (file, class.to_string(), rest))
        } else if let Some(ty) = self.type_of(file, facts, head) {
            if rest.len() == 1 {
                // `typed_method` already tried `head.tail` with this local type.
                return None;
            }
            self.dart_type_in(file, &ty).map(|(f, c)| (f, c, rest))
        } else if let Some(ty) = self
            .index
            .top_level(file, hash(head))
            .and_then(|_| self.type_of(file, facts, &format!("returns {head}")))
        {
            self.dart_type_in(file, &ty).map(|(f, c)| (f, c, rest))
        } else if let Some((f, c)) = (!class.is_empty())
            .then(|| self.dart_member_type(file, facts, file, class, head, 0))
            .flatten()
        {
            Some((f, c, rest))
        } else if let Some((decl_file, ty)) = self.dart_imported_var(file, head) {
            self.dart_type_in(decl_file, &ty)
                .or_else(|| self.dart_type_in(file, &ty))
                .map(|(f, c)| (f, c, rest))
        } else if rest.len() >= 2 {
            let mut hit = None;
            let imports = self.source.imports_of(file);
            let has_hides = imports.iter().any(|imp| imp.kind == IMPORT_HIDE);
            let target_hash = hash(rest[0]);
            for import in imports.iter().filter(|imp| imp.kind == IMPORT_MODULE && imp.alias == head && imp.name.is_empty()) {
                if has_hides && Self::dart_hides(&imports, import, rest[0]) {
                    continue;
                }
                if let Some(target) = self.module_file(&import.module, file) {
                    let barrel = self.dart_barrel_vars(target);
                    if let Ok(pos) = barrel.binary_search_by_key(&target_hash, |&(h, _, _)| h) {
                        let (decl_file, ty) = (barrel[pos].1, barrel[pos].2.as_ref());
                        if let Some((f, c)) = self.dart_type_in(decl_file, ty).or_else(|| self.dart_type_in(file, ty)) {
                            hit = Some((f, c, &rest[1..]));
                            break;
                        }
                    }
                }
            }
            hit.or_else(|| self.dart_type_in(file, head).map(|(f, c)| (f, c, rest)))
        } else {
            None
        };
        let (start_file, start_class, remaining) = resolved?;
        self.dart_chain_from(file, facts, start_file, &start_class, remaining)
    }

    /// Resolve a D class/struct/interface reference `class` (bare `Type` via an
    /// open `import mod;` / `public import` chain or selective import, or
    /// `mod.Type` via a module import) to the file that declares it, caching
    /// per `(file, hash(class))`.
    fn d_type_owner(&mut self, file: u32, class: &str) -> Option<u32> {
        let leaf = class.rsplit_once('.').map_or(class, |(_, l)| l);
        let leaf_hash = hash(leaf);
        self.index.holders(leaf_hash)?;
        let key = (file, hash(class));
        if let Some(&cached) = self.d_type_owners.get(&key) {
            return cached;
        }
        let imports = self.source.imports_of(file);
        let mut found = None;
        if let Some((prefix, leaf)) = class.rsplit_once('.') {
            // Fast path: direct declaration in the imported module.
            for import in imports.iter().filter(|import| import.kind == IMPORT_MODULE && import.alias == prefix) {
                if let Some(target) = self.module_file(&import.module, file) {
                    if self
                        .index
                        .top_level(target, leaf_hash)
                        .is_some_and(|r| r.kind == KIND_CLASS && self.glob_visible(&r, file))
                    {
                        found = Some(target);
                        break;
                    }
                }
            }
            if found.is_none() {
                for import in imports.iter().filter(|import| import.kind == IMPORT_MODULE && import.alias == prefix) {
                    if let Some(target) = self.module_file(&import.module, file) {
                        if let Some((row, _)) = self.in_file(target, &[leaf], 0, Some(file)) {
                            if self.index.top_level(row.file, leaf_hash).is_some_and(|r| r.kind == KIND_CLASS) {
                                found = Some(row.file);
                                break;
                            }
                        }
                    }
                }
            }
        } else {
            // Fast path: direct declaration in a selective or open-imported module.
            for import in imports.iter().filter(|import| {
                import.kind == IMPORT_STAR
                    || (import.kind == IMPORT_MODULE && import.alias == class && import.name == class)
            }) {
                if let Some(target) = self.module_file(&import.module, file) {
                    if self
                        .index
                        .top_level(target, leaf_hash)
                        .is_some_and(|r| r.kind == KIND_CLASS && self.glob_visible(&r, file))
                    {
                        found = Some(target);
                        break;
                    }
                }
            }
            if found.is_none() {
                for import in imports.iter().filter(|import| {
                    import.kind == IMPORT_STAR
                        || (import.kind == IMPORT_MODULE && import.alias == class && import.name == class)
                }) {
                    if let Some(target) = self.module_file(&import.module, file) {
                        if let Some((row, _)) = self.in_file(target, &[class], 0, Some(file)) {
                            if self.index.top_level(row.file, leaf_hash).is_some_and(|r| r.kind == KIND_CLASS) {
                                found = Some(row.file);
                                break;
                            }
                        }
                    }
                }
            }
        }
        if self.d_type_owners.len() >= 16_384 {
            self.d_type_owners.clear();
        }
        self.d_type_owners.insert(key, found);
        found
    }

    /// Resolve a method `name` on an imported D base class or interface `base`.
    fn d_base_method(&mut self, file: u32, base: &str, name: &str, depth: usize) -> Option<Row> {
        let owner = self.d_type_owner(file, base)?;
        let leaf = base.rsplit_once('.').map_or(base, |(_, l)| l);
        self.method(owner, leaf, name, depth + 1)
    }

    /// Resolve a Ruby class or module `class` brought into scope by `require`,
    /// `require_relative`, `load`, or `autoload` (directly or transitively) to
    /// the file that declares it, caching per `(file, hash(leaf))`.
    fn ruby_type_owner(&mut self, file: u32, class: &str) -> Option<u32> {
        let leaf = class.rsplit_once('.').map_or(class, |(_, l)| l);
        let leaf_hash = hash(leaf);
        self.index.holders(leaf_hash)?;
        let key = (file, leaf_hash);
        if let Some(&cached) = self.ruby_type_owners.get(&key) {
            return cached;
        }
        let imports = self.source.imports_of(file);
        let mut found = None;
        for import in imports.iter().filter(|import| {
            import.kind == IMPORT_STAR || (import.kind == IMPORT_MODULE && import.alias == leaf)
        }) {
            if let Some(target) = self.module_file(&import.module, file) {
                if self
                    .index
                    .top_level(target, leaf_hash)
                    .is_some_and(|r| r.kind == KIND_CLASS && self.glob_visible(&r, file))
                {
                    found = Some(target);
                    break;
                }
            }
        }
        if found.is_none() {
            for import in imports.iter().filter(|import| {
                import.kind == IMPORT_STAR || (import.kind == IMPORT_MODULE && import.alias == leaf)
            }) {
                if let Some(target) = self.module_file(&import.module, file) {
                    if let Some((row, _)) = self.in_file(target, &[leaf], 0, Some(file)) {
                        if self.index.top_level(row.file, leaf_hash).is_some_and(|r| r.kind == KIND_CLASS) {
                            found = Some(row.file);
                            break;
                        }
                    }
                }
            }
        }
        if self.ruby_type_owners.len() >= 16_384 {
            self.ruby_type_owners.clear();
        }
        self.ruby_type_owners.insert(key, found);
        found
    }

    /// Resolve a method `name` on an imported Ruby superclass or mixin `base`.
    fn ruby_base_method(&mut self, file: u32, base: &str, name: &str, depth: usize) -> Option<Row> {
        let owner = self.ruby_type_owner(file, base)?;
        let leaf = base.rsplit_once('.').map_or(base, |(_, l)| l);
        self.method(owner, leaf, name, depth + 1)
    }

    /// Resolve `super(...)` in a Dart constructor to the default constructor of
    /// the class's first base.
    fn dart_super_ctor(&mut self, file: u32, class: &str) -> Option<Row> {
        let base = self.source.bases_of(file, class).into_iter().next()?;
        if self.index.class_in(file, hash(&base)) {
            if let Some(row) = self.index.top_level(file, hash(&base)) {
                return Some(self.construct(row, file, &base).0);
            }
        }
        let leaf = base.split_once('.').map_or(base.as_str(), |(_, l)| l);
        if let Some(owner) = self.dart_type_owner(file, &base) {
            if let Some(row) = self.index.top_level(owner, hash(leaf)) {
                return Some(self.construct(row, owner, leaf).0);
            }
        }
        if !base.contains('.') {
            let imports = self.source.imports_of(file);
            for import in imports.iter().filter(|import| import.alias == base) {
                if let Some((owner_file, class_name)) = self.class_through(import, file) {
                    if let Some(row) = self.index.top_level(owner_file, hash(&class_name)) {
                        return Some(self.construct(row, owner_file, &class_name).0);
                    }
                }
            }
        }
        None
    }

    /// Whether the Lua file `found` is what one word names in `from`. The word
    /// is looked up where the packages start: above `from`, or in a directory
    /// that is there for them. `cjson` is not the `cjson` of `app.tools`.
    fn can_require(&self, found: u32, from: u32) -> bool {
        let path = |file: u32| self.index.paths[file as usize].as_str();
        let found = path(found);
        let root = parent(if found.ends_with("/init.lua") { parent(found) } else { found });
        self.index.families[from as usize] != family("LUA")
            || path(from).strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
            || matches!(root.rsplit('/').next(), Some("src" | "lib" | "lua"))
    }

    /// `names` looked up in a file, following what that file re-exports.
    fn in_file(&mut self, file: u32, names: &[&str], depth: usize, glob_from: Option<u32>) -> Option<(Row, bool)> {
        let key = (file, names.join("\0"), depth, glob_from);
        if let Some(hit) = self.in_file_cache.get(&key) {
            return *hit;
        }
        let found = self.in_file_uncached(file, names, depth, glob_from);
        self.in_file_cache.insert(key, found);
        found
    }

    fn in_file_uncached(&mut self, file: u32, names: &[&str], depth: usize, glob_from: Option<u32>) -> Option<(Row, bool)> {
        // `import def from './x'` and `export { default as Bar } from './b'`
        // name the module's default export, which has no name of its own in the
        // import table. The file's one top-level declaration is it; a file
        // that only re-exports the default follows its own import.
        if names.is_empty() || names[0] == "default" {
            if self.has_default_export(file) {
                if let Some(row) = self.unique_top_level(file) {
                    return Some((row, false));
                }
            }
            if depth < MAX_FOLLOW {
                let imports = self.source.imports_of(file);
                for import in imports.iter().filter(|import| import.name == "default" || import.alias == "default") {
                    if let Some(target) = self.module_file(&import.module, file) {
                        if let Some(hit) = self.in_file(target, &["default"], depth + 1, glob_from) {
                            return Some(hit);
                        }
                    }
                }
            }
            return None;
        }
        let (&first, rest) = names.split_first()?;
        if let Some(row) = self.index.top_level(file, hash(first)) {
            if glob_from.is_none_or(|from| self.glob_visible(&row, from)) {
                if row.kind == KIND_CLASS {
                    if let Some(&method) = rest.first() {
                        if let Some(found) = self.method(file, first, method, depth) {
                            return Some((found, false));
                        }
                        if method == "new"
                            && rest.len() == 1
                            && matches!(self.index.families[file as usize], f if f == family("RB") || f == family("CR"))
                        {
                            return Some(self.construct(row, file, first));
                        }
                        return None;
                    }
                    return Some(self.construct(row, file, first));
                }
                return rest.is_empty().then_some((row, false));
            }
        }
        if rest.is_empty() && self.index.families[file as usize] == family("ML") {
            for base in self.source.bases_of(file, "") {
                if let Some(found) = self.method(file, &base, first, depth) {
                    if glob_from.is_none_or(|from| self.glob_visible(&found, from)) {
                        return Some((found, false));
                    }
                }
            }
        }
        if depth >= MAX_FOLLOW {
            return None;
        }
        let mut walk = Walk::default();
        self.enter(file, names.iter().map(|s| (*s).to_string()).collect(), depth, glob_from, &mut walk);
        self.search_imports(walk)
    }

    /// Where a search for `first` can end: `None` if nowhere at all. A default
    /// export goes by the name of what it exports.
    fn holders(&self, first: &str) -> Option<Holders<'a>> {
        self.index.holders(hash(first)).or_else(|| (first == "default").then(Holders::default))
    }

    /// Have `walk` look for `names` in `file`, unless there is no file where a
    /// search for them can end.
    fn enter(&self, file: u32, names: Vec<String>, depth: usize, glob: Option<u32>, walk: &mut Walk<'a>) {
        let path = names.iter().fold(0, |acc: u64, name| acc.rotate_left(7) ^ hash(name));
        let known = walk.wanted.iter().find(|wanted| wanted.path == path && wanted.names.len() == names.len());
        if let Some(wanted) = known.cloned() {
            return walk.add(file, &wanted, depth, glob);
        }
        let Some(holders) = names.first().and_then(|first| self.holders(first)) else { return };
        let seen = RefCell::new(vec![0; self.index.paths.len().div_ceil(64)]);
        let wanted = Rc::new(Wanted { names, path, holders, seen });
        walk.wanted.push(wanted.clone());
        walk.add(file, &wanted, depth, glob);
    }

    /// The files whose names the globs of `file` hand on, each once and in the
    /// order they are written.
    fn globs_of(&mut self, file: u32) -> Rc<[u32]> {
        if let Some(Some(known)) = self.links.globs.borrow().get(file as usize) {
            return known.clone();
        }
        let own = self.index.families[file as usize];
        let mut targets: Vec<u32> = Vec::new();
        // A module of Elm hands on nothing that it imports.
        if own != family("ELM") {
            // One of Nim, D, Haskell or Dart hands on what it says it does, not
            // what it imports for itself.
            let kept = [family("NIM"), family("D"), family("HS"), family("DART"), family("ML")].contains(&own);
            let imports = self.source.imports_of(file);
            let globs = imports.iter().filter(|import| import.kind == IMPORT_STAR && (!kept || import.alias.is_empty()));
            let mut seen = HashSet::new();
            targets.extend(globs.filter_map(|import| self.module_file(&import.module, file)).filter(|target| seen.insert(*target)));
        }
        let targets: Rc<[u32]> = targets.into();
        let mut globs = self.links.globs.borrow_mut();
        globs.resize(self.index.paths.len(), None);
        globs[file as usize] = Some(targets.clone());
        targets
    }

    /// Where `walk` ends. That depends on its first steps and the tree alone, so
    /// what one file learned holds for the next.
    fn search_imports(&mut self, walk: Walk<'a>) -> Option<(Row, bool)> {
        if walk.steps.is_empty() {
            return None;
        }
        if self.saw_private {
            return self.search(walk).0;
        }
        let steps = walk.steps.iter();
        let start: Vec<Start> = steps.map(|(file, wanted, depth, glob)| (*file, wanted.path, wanted.names.len() as u64, *depth, *glob)).collect();
        let known = self.links.searches.borrow().get(&start).cloned();
        if let Some((found, dead)) = known {
            for (key, depth) in dead.iter() {
                self.dead_paths.record(*key, *depth);
            }
            return found;
        }
        let (found, dead) = self.search(walk);
        if !self.saw_private {
            let mut searches = self.links.searches.borrow_mut();
            if searches.len() >= MAX_SEARCHES {
                searches.clear();
            }
            searches.insert(start, (found, dead.into()));
        }
        found
    }

    /// Breadth-first search across import and star-reexport edges up to `MAX_FOLLOW`.
    /// Because steps are taken in non-decreasing depth order, the first visit to
    /// any `(file, path)` is guaranteed to be at its shortest depth, breaking dense
    /// `IMPORT_STAR` cycles in O(V + E) instead of `branches^MAX_FOLLOW`.
    fn search(&mut self, mut walk: Walk<'a>) -> (Option<(Row, bool)>, Vec<((u32, u64, u64), usize)>) {
        let mut dead: Vec<((u32, u64, u64), usize)> = Vec::new();
        let mut hidden = false;
        let elm = family("ELM");
        while let Some((file, wanted, depth, glob)) = walk.steps.pop_front() {
            let Some((first, rest)) = wanted.names.split_first() else { continue };
            // A default import names no row of its own: the file's one
            // top-level declaration is the default export.
            let default_first = first == "default";
            if default_first && self.has_default_export(file) {
                if let Some(row) = self.unique_top_level(file) {
                    return (Some((row, false)), Vec::new());
                }
            }
            // A module of Elm hands on nothing that it imports.
            let closed = self.index.families[file as usize] == elm;
            // A name this file imports is that binding, not a same-named local:
            // `export { missing } from './a'` beside a local `missing` still
            // re-exports the other module's name.
            let mut reexported: Vec<Import> = Vec::new();
            if !closed && (default_first || wanted.holders.may_bind(file)) {
                let imports = self.source.imports_of(file);
                let binds = |import: &&Import| {
                    import.kind == IMPORT_MODULE
                        && (import.alias == *first || (default_first && import.name == "default"))
                };
                reexported.extend(imports.iter().filter(binds).cloned());
            }
            if reexported.is_empty() {
                if let Some(row) = self.index.held(wanted.holders, file) {
                    let visible = glob.is_none_or(|from| self.glob_visible(&row, from));
                    hidden |= !visible;
                    if visible {
                        if row.kind == KIND_CLASS {
                            if let Some(method) = rest.first() {
                                if let Some(found) = self.method(file, first, method, depth) {
                                    return (Some((found, false)), Vec::new());
                                }
                                continue;
                            }
                            return (Some(self.construct(row, file, first)), Vec::new());
                        }
                        if rest.is_empty() {
                            return (Some((row, false)), Vec::new());
                        }
                        continue;
                    }
                }
            }
            let key = (file, wanted.path, wanted.names.len() as u64);
            if depth >= MAX_FOLLOW || self.dead_paths.covers(key, depth) {
                continue;
            }
            dead.push((key, depth));
            for import in &reexported {
                self.enqueue_through(import, rest, file, depth + 1, &mut walk);
            }
            let globs = self.globs_of(file);
            // A bare name reached through globs: one candidate binds, two
            // different ones stay unresolved rather than taking the first.
            // The explicit import above already won when it resolved.
            if reexported.is_empty() && rest.is_empty() {
                let origin = glob.unwrap_or(file);
                let rows = globs.iter().filter_map(|target| self.index.held(wanted.holders, *target));
                let mut hits = rows.filter(|row| {
                    let visible = self.glob_visible(row, origin);
                    hidden |= !visible;
                    visible
                });
                if let Some(row) = hits.next() {
                    return (hits.next().is_none().then_some((row, false)), Vec::new());
                }
            }
            for target in globs.iter() {
                walk.add(*target, &wanted, depth + 1, glob.or(Some(file)));
            }
        }
        for (key, depth) in &dead {
            self.dead_paths.record(*key, *depth);
        }
        self.saw_private |= hidden;
        (None, dead)
    }

    fn enqueue_through(
        &self,
        import: &Import,
        rest: &[String],
        from: u32,
        depth: usize,
        walk: &mut Walk<'a>,
    ) {
        let mut names: Vec<String> = Vec::with_capacity(rest.len() + 1);
        if !import.name.is_empty() {
            names.push(import.name.clone());
        } else if rest.is_empty() {
            // `import def from './x'`: a default import has no name in the
            // table, and the target's default export is what it binds.
            names.push("default".to_string());
        }
        names.extend(rest.iter().cloned());
        if self.index.families[from as usize] == family("ML") {
            if let Some((target, sub)) = self.ocaml_module_target(&import.module, from) {
                if sub.is_empty() {
                    self.enter(target, names.clone(), depth, None, walk);
                } else {
                    let mut path: Vec<String> = sub.split('.').map(str::to_string).collect();
                    path.extend(names.iter().cloned());
                    self.enter(target, path, depth, None, walk);
                }
            }
        } else if let Some(target) = self.module_file(&import.module, from) {
            self.enter(target, names.clone(), depth, None, walk);
        }
        // `from app import dangerous` and `use a::b::helper` may name a module.
        let joiner = if import.module.contains('/') { "/" } else { "." };
        let mut module = import.module.clone();
        let mut at = 0;
        while at < names.len() {
            if !module.is_empty() && !module.ends_with('.') {
                module.push_str(joiner);
            }
            module.push_str(&names[at]);
            at += 1;
            if let Some(target) = self.module_file(&module, from) {
                self.enter(target, names[at..].to_vec(), depth, None, walk);
            }
        }
        // `use a::b::helper`: the last part of the path is the member.
        if import.name.is_empty() {
            if let Some((prefix, last)) = import.module.rsplit_once(['.', ':']) {
                let prefix = prefix.trim_end_matches(':');
                if !prefix.is_empty() {
                    if let Some(target) = self.module_file(prefix, from) {
                        let mut path = Vec::with_capacity(rest.len() + 1);
                        path.push(last.to_string());
                        path.extend(rest.iter().cloned());
                        self.enter(target, path, depth, None, walk);
                    }
                }
            }
        }
    }

    fn construct(&self, class: Row, file: u32, name: &str) -> (Row, bool) {
        // `init` is a method like any other in Dart and PowerShell: a
        // constructor has the name of its class.
        if [family("DART"), family("PS1")].contains(&self.index.families[file as usize]) {
            return (class, true);
        }
        let owner = hash(name);
        for word in CONSTRUCTORS {
            if let Some(row) = self.index.member(file, owner, hash(word)) {
                return (row, true);
            }
        }
        if self.index.families[file as usize] == family("SWIFT") {
            if let Some(row) = self.swift_member(file, owner, hash("init")) {
                return (row, true);
            }
        }
        if self.index.families[file as usize] == family("VB") {
            if let Some(row) = self.vb_member(file, owner, hash("new")) {
                return (row, true);
            }
        }
        (class, true)
    }

    /// The sorted deduplicated Swift files that declare or extend `class_hash`.
    fn swift_type_files(&self, class_hash: u64) -> Rc<[u32]> {
        let mut cache = self.links.swift_types.borrow_mut();
        if let Some(files) = cache.get(&class_hash) {
            return files.clone();
        }
        let swift = family("SWIFT");
        let mut files: Vec<u32> = self
            .index
            .named(class_hash)
            .into_iter()
            .filter(|row| row.kind == KIND_CLASS && self.index.families[row.file as usize] == swift)
            .map(|row| row.file)
            .collect();
        files.sort_unstable();
        files.dedup();
        let files: Rc<[u32]> = files.into();
        cache.insert(class_hash, files.clone());
        files
    }

    /// A member `name_hash` of Swift type `class_hash` declared in another Swift
    /// file (primary declaration or `extension` in the same module). Prefers a
    /// unique match in the same directory, then a unique match across Swift
    /// files; returns `None` when ambiguous.
    fn swift_member(&self, file: u32, class_hash: u64, name_hash: u64) -> Option<Row> {
        let files = self.swift_type_files(class_hash);
        if files.is_empty() {
            return None;
        }
        let dir = parent(&self.index.paths[file as usize]);
        let mut near_hit: Option<Row> = None;
        let mut near_count = 0u32;
        let mut any_hit: Option<Row> = None;
        let mut any_count = 0u32;
        for &owner_file in files.iter() {
            if owner_file == file {
                continue;
            }
            let Some(row) = self.index.member(owner_file, class_hash, name_hash) else {
                continue;
            };
            any_count += 1;
            if any_count == 1 {
                any_hit = Some(row);
            }
            if parent(&self.index.paths[owner_file as usize]) == dir {
                near_count += 1;
                if near_count == 1 {
                    near_hit = Some(row);
                }
            }
        }
        if near_count == 1 {
            return near_hit;
        }
        if near_count == 0 && any_count == 1 {
            return any_hit;
        }
        None
    }

    /// Cross-file bare name lookup for Swift: includes types (binding `init` via
    /// `construct` when present) and resolves a unique `init` when a type is
    /// split across a primary declaration and extensions in sibling files.
    fn swift_global(&self, file: u32, name: &str) -> Outcome {
        match self.global(file, name, true) {
            Outcome::Bound(mut bound) => {
                if bound.row.kind == KIND_CLASS {
                    let (row, constructor) = self.construct(bound.row, bound.row.file, name);
                    bound.row = row;
                    bound.constructor = constructor;
                }
                Outcome::Bound(bound)
            }
            Outcome::Ambiguous => {
                if let Some(row) = self.swift_member(file, hash(name), hash("init")) {
                    return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy: "swift-type", constructor: true });
                }
                Outcome::Ambiguous
            }
            other => other,
        }
    }

    /// Looks up a cross-file Swift `Owner.field` or `returns ...` type in `file`
    /// via a compact sorted slice (drops local vars immediately to keep RSS low).
    fn swift_var_in(&mut self, file: u32, key: &str) -> Option<String> {
        let cached = self.links.swift_vars.borrow().get(&file).cloned();
        let entry = if let Some(hit) = cached {
            hit
        } else {
            let vars = self.source.vars_of(file);
            let mut pairs: Vec<(u64, Box<str>)> = Vec::new();
            for (k, v) in vars.iter() {
                if k.starts_with("returns ") || (k.contains('.') && !k.starts_with("self.")) {
                    pairs.push((hash(k), v.as_str().into()));
                }
            }
            pairs.sort_unstable_by_key(|&(h, _)| h);
            let rc: Rc<[(u64, Box<str>)]> = Rc::from(pairs);
            self.links.swift_vars.borrow_mut().insert(file, rc.clone());
            rc
        };
        let pos = entry.binary_search_by_key(&hash(key), |&(h, _)| h).ok()?;
        Some(entry[pos].1.to_string())
    }

    /// The declared or inferred type of property/member `field` on Swift type `class`,
    /// searching the current file, cross-file declarations/extensions of `class`,
    /// and its base types up to depth 4.
    fn swift_member_type(&mut self, file: u32, facts: &Facts, class: &str, field: &str, depth: usize) -> Option<String> {
        if class.is_empty() || field.is_empty() || depth > 4 {
            return None;
        }
        let qualified = format!("{class}.{field}");
        if let Some(found) = self.type_of(file, facts, &qualified) {
            return Some(found);
        }
        let files = self.swift_type_files(hash(class));
        if !files.is_empty() {
            let dir = parent(&self.index.paths[file as usize]);
            let mut near: Option<String> = None;
            let mut near_count = 0u32;
            let mut any: Option<String> = None;
            let mut any_count = 0u32;
            for &owner_file in files.iter() {
                if owner_file == file {
                    continue;
                }
                let Some(found) = self.swift_var_in(owner_file, &qualified) else { continue };
                any_count += 1;
                if any_count == 1 {
                    any = Some(found.clone());
                } else if any.as_deref() == Some(found.as_str()) {
                    any_count -= 1;
                }
                if parent(&self.index.paths[owner_file as usize]) == dir {
                    near_count += 1;
                    if near_count == 1 {
                        near = Some(found.clone());
                    } else if near.as_deref() == Some(found.as_str()) {
                        near_count -= 1;
                    }
                }
            }
            if near_count == 1 {
                return near;
            }
            if near_count == 0 && any_count == 1 {
                return any;
            }
        }
        let mut bases = self.source.bases_of(file, class);
        if files.len() <= 16 {
            for &owner_file in files.iter() {
                if owner_file == file {
                    continue;
                }
                for base in self.source.bases_of(owner_file, class) {
                    if !bases.contains(&base) {
                        bases.push(base);
                    }
                }
            }
        }
        for base in bases {
            if let Some(found) = self.swift_member_type(file, facts, &base, field, depth + 1) {
                return Some(found);
            }
        }
        None
    }

    /// Walks Swift property segments `rest[..rest.len()-1]` starting from `start_class`
    /// and resolves the final member `rest[rest.len()-1]` on the resulting type.
    fn swift_chain_from(&mut self, file: u32, facts: &Facts, start_class: &str, rest: &[&str]) -> Option<Row> {
        let (&tail, middle) = rest.split_last()?;
        let mut current = start_class.to_string();
        for &seg in middle {
            current = self.swift_member_type(file, facts, &current, seg, 0)?;
        }
        self.method(file, &current, tail, 0)
    }

    /// Resolves a Swift dotted call `parts[0].parts[1]...parts[n-1]` (`n >= 2`) by
    /// resolving the head to a type (variable, inherited property, or type name)
    /// and walking intermediate property types across files and base classes.
    fn swift_chain(&mut self, file: u32, facts: &Facts, class: &str, parts: &[&str]) -> Option<Row> {
        let (&head, rest) = parts.split_first()?;
        if rest.is_empty() {
            return None;
        }
        let start = if head == "self" {
            (!class.is_empty()).then(|| class.to_string())
        } else if let Some(ty) = self.type_of(file, facts, head) {
            Some(ty)
        } else if !class.is_empty() {
            self.swift_member_type(file, facts, class, head, 0).or_else(|| {
                (self.index.class_in(file, hash(head)) || !self.swift_type_files(hash(head)).is_empty())
                    .then(|| head.to_string())
            })
        } else {
            (self.index.class_in(file, hash(head)) || !self.swift_type_files(hash(head)).is_empty())
                .then(|| head.to_string())
        }?;
        self.swift_chain_from(file, facts, &start, rest)
    }

    /// The sorted deduplicated Visual Basic files that declare `class_hash`
    /// (including `Partial` classes split across files).
    fn vb_type_files(&self, class_hash: u64) -> Option<Rc<[u32]>> {
        if let Some(files) = self.links.vb_types.borrow().get(&class_hash) {
            return (!files.is_empty()).then(|| files.clone());
        }
        let named = self.index.named(class_hash);
        if named.is_empty() {
            return None;
        }
        let vb = family("VB");
        let mut files: Vec<u32> = named
            .into_iter()
            .filter(|row| row.kind == KIND_CLASS && self.index.families[row.file as usize] == vb)
            .map(|row| row.file)
            .collect();
        files.sort_unstable();
        files.dedup();
        let rc: Rc<[u32]> = files.into();
        let non_empty = !rc.is_empty();
        self.links.vb_types.borrow_mut().insert(class_hash, rc.clone());
        non_empty.then_some(rc)
    }

    /// A member `name_hash` of Visual Basic type `class_hash` declared in
    /// another VB file (`Partial` part, `Module`, or sibling class). Prefers a
    /// unique match in the same directory, then a unique match across VB files;
    /// returns `None` when ambiguous.
    fn vb_member(&self, file: u32, class_hash: u64, name_hash: u64) -> Option<Row> {
        let files = self.vb_type_files(class_hash)?;
        let dir = parent(&self.index.paths[file as usize]);
        let mut near_hit: Option<Row> = None;
        let mut near_count = 0u32;
        let mut any_hit: Option<Row> = None;
        let mut any_count = 0u32;
        for &owner_file in files.iter() {
            if owner_file == file {
                continue;
            }
            let Some(row) = self.index.member(owner_file, class_hash, name_hash) else {
                continue;
            };
            any_count += 1;
            if any_count == 1 {
                any_hit = Some(row);
            }
            if parent(&self.index.paths[owner_file as usize]) == dir {
                near_count += 1;
                if near_count == 1 {
                    near_hit = Some(row);
                }
            }
        }
        if near_count == 1 {
            return near_hit;
        }
        if near_count == 0 && any_count == 1 {
            return any_hit;
        }
        None
    }

    /// Bare call resolved through a Visual Basic type import such as
    /// `Imports Microsoft.VisualBasic.CompilerServices.ExceptionUtils`.
    fn vb_imported_member(&mut self, file: u32, facts: &Facts, name: &str) -> Outcome {
        let cached = self
            .vb_import_types
            .as_ref()
            .is_some_and(|(f, len, _)| *f == file && *len == facts.imports.len());
        if !cached {
            let mut leaves = Vec::new();
            for import in &facts.imports {
                if import.kind != IMPORT_STAR {
                    continue;
                }
                let leaf = import.module.rsplit('.').next().unwrap_or("");
                if leaf.is_empty() || leaves.iter().any(|seen: &String| seen == leaf) {
                    continue;
                }
                let leaf_hash = hash(leaf);
                if self.index.class_in(file, leaf_hash) || self.vb_type_files(leaf_hash).is_some() {
                    leaves.push(leaf.to_string());
                }
            }
            self.vb_import_types = Some((file, facts.imports.len(), leaves));
        }
        let Some((_, _, leaves)) = self.vb_import_types.take() else {
            return Outcome::Unknown;
        };
        if leaves.is_empty() {
            self.vb_import_types = Some((file, facts.imports.len(), leaves));
            return Outcome::Unknown;
        }
        let mut hit: Option<Row> = None;
        for leaf in &leaves {
            let Some(row) = self.method(file, leaf, name, 0) else {
                continue;
            };
            if row.file != file && row.visibility != VIS_PUBLIC {
                continue;
            }
            match hit {
                None => hit = Some(row),
                Some(prev) if prev.file == row.file && prev.owner == row.owner && prev.key_at == row.key_at => {}
                Some(_) => {
                    self.vb_import_types = Some((file, facts.imports.len(), leaves));
                    return Outcome::Ambiguous;
                }
            }
        }
        self.vb_import_types = Some((file, facts.imports.len(), leaves));
        match hit {
            Some(row) => {
                let (tag, strategy) = if row.file == file { (Tag::Extracted, "same-file") } else { (Tag::Inferred, "vb-import") };
                Outcome::Bound(Bound { row, tag, strategy, constructor: false })
            }
            None => Outcome::Unknown,
        }
    }

    /// Bare call resolved to a public member of a Visual Basic `Module`
    /// (`Module M ... Sub F() ... End Module` is callable bare across files).
    /// Prefers a unique match in the same file, then the same directory, then
    /// across all VB files; returns `Ambiguous` when multiple distinct modules
    /// define the same member name.
    fn vb_module_member(&self, file: u32, name_hash: u64) -> Outcome {
        if !self.index.has_vb_modules() {
            return Outcome::Unknown;
        }
        let vb = family("VB");
        let dir = parent(&self.index.paths[file as usize]);
        let mut same_hit: Option<Row> = None;
        let mut same_count = 0u32;
        let mut near_hit: Option<Row> = None;
        let mut near_count = 0u32;
        let mut any_hit: Option<Row> = None;
        let mut any_count = 0u32;
        let mut last_owner: Option<(u32, u64)> = None;
        for row in self.index.members_named(name_hash) {
            if row.kind != KIND_FUNCTION
                || row.owner == 0
                || self.index.families[row.file as usize] != vb
                || (row.file != file && row.visibility != VIS_PUBLIC)
                || !self.index.is_vb_module(row.file, row.owner)
            {
                continue;
            }
            // Overloads in the same `(file, module)` count as one module target.
            let key = (row.file, row.owner);
            if last_owner == Some(key) {
                continue;
            }
            last_owner = Some(key);
            any_count += 1;
            if any_count == 1 {
                any_hit = Some(row);
            }
            if row.file == file {
                same_count += 1;
                if same_count == 1 {
                    same_hit = Some(row);
                }
            }
            if parent(&self.index.paths[row.file as usize]) == dir {
                near_count += 1;
                if near_count == 1 {
                    near_hit = Some(row);
                }
            }
        }
        if same_count == 1 {
            return Outcome::Bound(Bound { row: same_hit.unwrap(), tag: Tag::Extracted, strategy: "same-file", constructor: false });
        }
        if same_count > 1 {
            return Outcome::Ambiguous;
        }
        if near_count == 1 {
            return Outcome::Bound(Bound { row: near_hit.unwrap(), tag: Tag::Inferred, strategy: "vb-module", constructor: false });
        }
        if near_count > 1 {
            return Outcome::Ambiguous;
        }
        if any_count == 1 {
            return Outcome::Bound(Bound { row: any_hit.unwrap(), tag: Tag::Inferred, strategy: "vb-module", constructor: false });
        }
        if any_count > 1 {
            return Outcome::Ambiguous;
        }
        Outcome::Unknown
    }

    /// Cross-file bare name lookup for Visual Basic: resolves type-imported
    /// members (`Imports Ns.Type`), unique types (binding `New` via `construct`
    /// when present), unique `New` when a `Partial` class is split across
    /// sibling files, and unique public members of VB `Module` declarations.
    fn vb_global(&mut self, file: u32, facts: &Facts, name: &str) -> Outcome {
        if !facts.imports.is_empty() {
            match self.vb_imported_member(file, facts, name) {
                Outcome::Unknown => {}
                found => return found,
            }
        }
        match self.global(file, name, true) {
            Outcome::Bound(mut bound) => {
                if bound.row.kind == KIND_CLASS {
                    let (row, constructor) = self.construct(bound.row, bound.row.file, name);
                    bound.row = row;
                    bound.constructor = constructor;
                }
                Outcome::Bound(bound)
            }
            Outcome::Ambiguous => {
                if let Some(row) = self.vb_member(file, hash(name), hash("new")) {
                    return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy: "vb-type", constructor: true });
                }
                Outcome::Ambiguous
            }
            Outcome::Unknown => self.vb_module_member(file, hash(name)),
            other => other,
        }
    }

    fn method(&mut self, file: u32, class: &str, name: &str, depth: usize) -> Option<Row> {
        let key = (file, hash(class), hash(name));
        if let Some(row) = self.index.member(file, key.1, key.2) {
            return Some(row);
        }
        let fam = self.index.families[file as usize];
        let is_swift = fam == family("SWIFT");
        let is_vb = fam == family("VB");
        if is_swift {
            if let Some(row) = self.swift_member(file, key.1, key.2) {
                return Some(row);
            }
        } else if is_vb {
            if let Some(row) = self.vb_member(file, key.1, key.2) {
                return Some(row);
            }
        } else if fam == family("M") {
            if let Some(row) = self.matlab_class_folder_method(file, class, name, key.2) {
                return Some(row);
            }
        }
        // A member written as a dotted declaration keeps its whole path as
        // its name: `F.prototype.m = function` is the row `F.prototype.m`,
        // and `$.fn.m` is `$.fn.m`. The call spells only the tail, so look
        // for the owner-qualified name before giving up.
        if self.index.families[file as usize] == 2 {
            for qualified in [format!("{class}.{name}"), format!("{class}.prototype.{name}")] {
                if let Some(row) = self.index.top_level(file, hash(&qualified)) {
                    return Some(row);
                }
            }
        }
        if depth >= MAX_FOLLOW || self.dead_methods.covers(key, depth) {
            return None;
        }
        if self.index.families[file as usize] == family("SOL") {
            return self.inherited(file, class, name);
        }
        let mut bases = self.source.bases_of(file, class);
        if is_swift {
            let files = self.swift_type_files(key.1);
            if files.len() <= 16 {
                for &owner_file in files.iter() {
                    if owner_file == file {
                        continue;
                    }
                    for base in self.source.bases_of(owner_file, class) {
                        if !bases.contains(&base) {
                            bases.push(base);
                        }
                    }
                }
            }
        } else if is_vb {
            if let Some(files) = self.vb_type_files(key.1) {
                if files.len() <= 16 {
                    for &owner_file in files.iter() {
                        if owner_file == file {
                            continue;
                        }
                        for base in self.source.bases_of(owner_file, class) {
                            if !bases.contains(&base) {
                                bases.push(base);
                            }
                        }
                    }
                }
            }
        }
        if bases.is_empty() {
            self.dead_methods.record(key, depth);
            return None;
        }
        for base in bases {
            if self.index.class_in(file, hash(&base)) || is_swift || is_vb {
                if let Some(row) = self.method(file, &base, name, depth + 1) {
                    return Some(row);
                }
                continue;
            }
            if self.index.families[file as usize] == family("PHP") {
                if let Some(row) = self.php_method(file, &base, name, depth + 1) {
                    return Some(row);
                }
                continue;
            }
            if self.index.families[file as usize] == family("PL") {
                if let Some(row) = self.package_file(file, &base).and_then(|owner| self.method(owner, &base, name, depth + 1)) {
                    return Some(row);
                }
                continue;
            }
            if self.index.families[file as usize] == family("M") {
                let (owner_file, owner) = match base.rsplit_once('.') {
                    Some((package, leaf)) => {
                        let package: Vec<&str> = package.split('.').collect();
                        match self.matlab_package_file(file, &package, leaf) {
                            Some(owner_file) => (owner_file, leaf),
                            None => match self.global(file, &base, true) {
                                Outcome::Bound(found) => (found.row.file, base.as_str()),
                                _ => continue,
                            },
                        }
                    }
                    None => match self.global(file, &base, true) {
                        Outcome::Bound(found) => (found.row.file, base.as_str()),
                        _ => continue,
                    },
                };
                if let Some(row) = self.method(owner_file, owner, name, depth + 1) {
                    return Some(row);
                }
                continue;
            }
            let imports = self.source.imports_of(file);
            for import in imports.iter().filter(|import| import.alias == base) {
                if self.index.families[file as usize] == family("LUA") {
                    if let Some((row, _)) = self.required(import, &[name], file, depth + 1) {
                        return Some(row);
                    }
                    continue;
                }
                if let Some((owner_file, class_name)) = self.class_through(import, file) {
                    if let Some(row) = self.method(owner_file, &class_name, name, depth + 1) {
                        return Some(row);
                    }
                }
            }
            if self.index.families[file as usize] == family("DART") {
                if let Some(row) = self.dart_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
            if self.index.families[file as usize] == family("D") {
                if let Some(row) = self.d_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
            if matches!(self.index.families[file as usize], f if f == family("RB") || f == family("CR")) {
                if let Some(row) = self.ruby_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
        }
        self.dead_methods.record(key, depth);
        None
    }

    /// The member a declaration overrides or witnesses: the same name on a
    /// superclass, mixin or implemented protocol, searched exactly like a call
    /// on the base type. The declaration itself is skipped, or every method
    /// would witness itself.
    pub(crate) fn overridden(&mut self, file: u32, class: &str, name: &str) -> Option<Row> {
        self.overridden_at(file, class, name, 0)
    }

    fn overridden_at(&mut self, file: u32, class: &str, name: &str, depth: usize) -> Option<Row> {
        if depth >= MAX_FOLLOW {
            return None;
        }
        if self.index.families[file as usize] == family("SOL") {
            return self.inherited(file, class, name);
        }
        for base in self.source.bases_of(file, class) {
            if self.index.class_in(file, hash(&base)) {
                if let Some(row) = self.method(file, &base, name, depth + 1) {
                    return Some(row);
                }
                continue;
            }
            if self.index.families[file as usize] == family("PHP") {
                if let Some(row) = self.php_method(file, &base, name, depth + 1) {
                    return Some(row);
                }
                continue;
            }
            if self.index.families[file as usize] == family("PL") {
                if let Some(row) = self.package_file(file, &base).and_then(|owner| self.method(owner, &base, name, depth + 1)) {
                    return Some(row);
                }
                continue;
            }
            let imports = self.source.imports_of(file);
            for import in imports.iter().filter(|import| import.alias == base) {
                if self.index.families[file as usize] == family("LUA") {
                    if let Some((row, _)) = self.required(import, &[name], file, depth + 1) {
                        return Some(row);
                    }
                    continue;
                }
                if let Some((owner_file, class_name)) = self.class_through(import, file) {
                    if let Some(row) = self.method(owner_file, &class_name, name, depth + 1) {
                        return Some(row);
                    }
                }
            }
            if self.index.families[file as usize] == family("DART") {
                if let Some(row) = self.dart_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
            if self.index.families[file as usize] == family("D") {
                if let Some(row) = self.d_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
            if matches!(self.index.families[file as usize], f if f == family("RB") || f == family("CR")) {
                if let Some(row) = self.ruby_base_method(file, &base, name, depth) {
                    return Some(row);
                }
            }
        }
        None
    }


    /// A bound member, swapped for its setter twin when the call writes the
    /// target. Getter and setter share owner and name, so the other row of the
    /// same pair is the other accessor.
    fn accessor(&self, file: u32, row: Row, tag: Tag, strategy: &'static str, constructor: bool) -> Outcome {
        let row = if self.prefer_setter {
            self.index
                .rows_in(file)
                .iter()
                .find(|other| {
                    other.owner == row.owner
                        && other.name == row.name
                        && other.key_at != row.key_at
                        && other.kind == KIND_FUNCTION
                })
                .copied()
                .unwrap_or(row)
        } else {
            row
        };
        Outcome::Bound(Bound { row, tag, strategy, constructor })
    }

    /// A member declaration reached by a dotted call path: `$.fn.foo` is
    /// `foo` on `$.fn`, and `Stack.nextElements` is `nextElements` on
    /// `Stack`. The longest owner prefix wins, so a nested receiver is tried
    /// before its head.
    fn member_call(&self, file: u32, path: &str) -> Option<Row> {
        // Only the JS family defines members this way; other languages keep
        // their own resolution untouched.
        if self.index.families[file as usize] != 2 {
            return None;
        }
        let mut cut = path.rfind('.')?;
        loop {
            let owner = &path[..cut];
            let name = &path[cut + 1..];
            if !owner.is_empty() && !name.is_empty() {
                // `X.prototype.m` is a method of `X`'s instances: the
                // prototype is transparent to the lookup, as it is to the
                // extractor's owner.
                let base = owner.strip_suffix(".prototype").unwrap_or(owner);
                if let Some(row) = self.index.member(file, hash(base), hash(name)) {
                    return Some(row);
                }
            }
            cut = owner.rfind('.')?;
        }
    }

    /// The one member of `name` in the file, when the receiver cannot be
    /// typed: a jQuery-style `obj.delay()` still names the only `delay` the
    /// file declares, and `{ m() {} }` is the only `m`. Two declarations of
    /// the name leave it undecided.
    fn unique_member(&mut self, file: u32, name: &str) -> Option<Row> {
        if self.unique_members.as_ref().is_none_or(|(f, _)| *f != file) {
            let mut map: HashMap<u64, Option<Row>> = HashMap::new();
            for &row in self.index.rows_in(file) {
                if row.kind == KIND_CLASS {
                    continue;
                }
                let mut keys = [row.name, 0];
                let mut count = 1;
                if let Some(tail) = self.index.key_tail_hash(&row) {
                    if tail != row.name {
                        keys[1] = tail;
                        count = 2;
                    }
                }
                for &key in &keys[..count] {
                    let entry = map.entry(key).or_insert(Some(row));
                    if entry.is_some_and(|seen| seen.key_at != row.key_at || seen.file != row.file) {
                        *entry = None;
                    }
                }
            }
            self.unique_members = Some((file, map));
        }
        *self.unique_members.as_ref()?.1.get(&hash(name))?
    }

    /// The one top-level declaration of a file, when there is exactly one:
    /// what a default export names when the record keeps no `default` row.
    fn unique_top_level(&self, file: u32) -> Option<Row> {
        let marker = hash("default");
        let mut hits = self
            .index
            .rows_in(file)
            .iter()
            .filter(|row| row.owner == 0 && row.kind != KIND_MODULE && row.name != marker);
        let first = *hits.next()?;
        hits.next().is_none().then_some(first)
    }

    /// Whether the file states a default export: the extractor writes a
    /// `default` marker row beside it.
    fn has_default_export(&self, file: u32) -> bool {
        self.index.top_level(file, hash("default")).is_some()
    }

    fn class_through(&mut self, import: &Import, from: u32) -> Option<(u32, String)> {
        let name = if import.name.is_empty() { import.alias.clone() } else { import.name.clone() };
        let target = self
            .module_file(&import.module, from)
            .or_else(|| self.jvm_class_file(&import.module, &name, from))?;
        self.index.class_in(target, hash(&name)).then_some((target, name))
    }

    /// A JVM import names a package and a type (`import a.b.ImageUtil`), not
    /// a module file: `a/b` is a directory and the file is
    /// `a/b/ImageUtil.java`. Search the file stems already indexed for the
    /// type, keeping only a path that ends in `pkg/Name`, and accept it only
    /// when it is unique in the family.
    fn jvm_class_file(&self, module: &str, name: &str, from: u32) -> Option<u32> {
        let fam = self.index.families[from as usize];
        if fam != family("JAVA") || name.is_empty() {
            return None;
        }
        let package = module.trim_matches('.').replace('.', "/");
        let mut found = None;
        for row in self.index.named(hash(name)) {
            if self.index.families[row.file as usize] != fam {
                continue;
            }
            let path = self.index.paths[row.file as usize].as_str();
            let stem = path.rsplit_once('.').map_or(path, |pair| pair.0);
            let wanted = if package.is_empty() { format!("/{name}") } else { format!("/{package}/{name}") };
            if stem.ends_with(&wanted) {
                if found.is_some_and(|seen| seen != row.file) {
                    return None;
                }
                found = Some(row.file);
            }
        }
        if found.is_none() && self.is_scala_file(from) {
            return self.scala_symbol_in_pkg(Self::clean_scala_module(module), name, from);
        }
        found
    }

    /// The one file in the family that declares a class `name`.
    fn jvm_type(&self, file: u32, name: &str) -> Option<u32> {
        let fam = self.index.families[file as usize];
        if fam != family("JAVA") {
            return None;
        }
        let mut found = None;
        for row in self.index.named(hash(name)) {
            if self.index.families[row.file as usize] != fam || row.kind != KIND_CLASS {
                continue;
            }
            if found.is_some_and(|seen| seen != row.file) {
                return None;
            }
            found = Some(row.file);
        }
        found
    }

    /// `Class.member` and `obj.MEMBER` across JVM files. A class name is the
    /// first tie-break; a constant-like receiver (all upper case) falls back
    /// to the one member of that name in the family, the same rule `global`
    /// uses for a bare name.
    fn jvm_member(&mut self, file: u32, head: &str, name: &str) -> Option<Row> {
        if let Some(target) = self.jvm_type(file, head) {
            if let Some(row) = self.method(target, head, name, 0) {
                return Some(row);
            }
        }
        let constant_like = head.bytes().any(|b| b == b'_') || head.bytes().all(|b| !b.is_ascii_lowercase());
        if !constant_like {
            return None;
        }
        let family = self.index.families[file as usize];
        let rows: Vec<Row> = self
            .index
            .named(hash(name))
            .into_iter()
            .filter(|row| self.index.families[row.file as usize] == family && row.owner != 0)
            .collect();
        match rows.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// Follow one import, with `rest` the path still to apply after it.
    fn through(&mut self, import: &Import, rest: &[&str], from: u32, depth: usize) -> Option<(Row, bool)> {
        if rest.first().copied().is_some_and(|name| self.import_hides(import, name)) {
            return None;
        }
        let key = (from, import.kind, import.module.clone(), import.name.clone(), import.alias.clone(), rest.join("\0"), depth);
        if let Some(hit) = self.through_cache.get(&key) {
            return *hit;
        }
        let rest_owned: Vec<String> = rest.iter().map(|s| (*s).to_string()).collect();
        let mut walk = Walk::default();
        self.enqueue_through(import, &rest_owned, from, depth, &mut walk);
        let found = self.search_imports(walk);
        self.through_cache.insert(key, found);
        found
    }

    fn typed_method(&mut self, file: u32, facts: &Facts, class: &str, var: &str, name: &str) -> Option<(Row, &'static str)> {
        let of = self.type_of(file, facts, var).or_else(|| {
            if facts.tag == "VB" && !class.is_empty() {
                self.vb_partial_var(file, class, var)
            } else {
                None
            }
        })?;
        self.method_of_class(file, facts, &of, name)
    }

    /// The type of a field a `Partial` class declares in another file, as the
    /// Designer file of a Form declares its controls.
    fn vb_partial_var(&mut self, file: u32, class: &str, var: &str) -> Option<String> {
        let files = self.vb_type_files(hash(class))?;
        let dir = parent(&self.index.paths[file as usize]);
        let mut near: Option<String> = None;
        let mut near_count = 0u32;
        let mut any: Option<String> = None;
        let mut any_count = 0u32;
        for &owner_file in files.iter() {
            if owner_file == file {
                continue;
            }
            let vars = self.source.vars_of(owner_file);
            let Some((_, of)) = vars.iter().find(|(name, _)| name == var) else { continue };
            any_count += 1;
            if any_count == 1 {
                any = Some(of.clone());
            }
            if parent(&self.index.paths[owner_file as usize]) == dir {
                near_count += 1;
                if near_count == 1 {
                    near = Some(of.clone());
                }
            }
        }
        if near_count == 1 {
            return near;
        }
        if near_count == 0 && any_count == 1 {
            return any;
        }
        None
    }

    /// The class that the facts of `file` give the variable `var`.
    fn type_of(&mut self, file: u32, facts: &Facts, var: &str) -> Option<String> {
        if !self
            .var_types
            .as_ref()
            .is_some_and(|(f, len, _)| *f == file && *len == facts.vars.len())
        {
            let mut map = HashMap::with_capacity(facts.vars.len().min(4096));
            for (v, c) in &facts.vars {
                map.insert(v.clone(), c.clone());
            }
            self.var_types = Some((file, facts.vars.len(), map));
        }
        self.var_types.as_ref()?.2.get(var).cloned()
    }

    /// What `a.b.name` calls in Zig, where `a` has a known type: the function
    /// `name` of the type of its field `b`. A file is a type, whose functions
    /// are those at its top level.
    fn zig(&mut self, path: &[&str], file: u32, class: &str, facts: &Facts) -> Option<Row> {
        let (name, path) = path.split_last()?;
        let (first, fields) = path.split_first()?;
        let mut of = match (*first, class) {
            ("self", "") => THIS_FILE.to_string(),
            ("self", class) => class.to_string(),
            (var, _) => self.type_of(file, facts, var)?,
        };
        for field in fields.iter().map(Some).chain([None]) {
            // `const Node = Ast.Node;`
            for _ in 0..MAX_ALIASES {
                let Some(other) = self.type_of(file, facts, &of).filter(|other| *other != of) else { break };
                of = other;
            }
            let Some(field) = field else { break };
            let own = of == THIS_FILE || self.index.class_in(file, hash(&of));
            let held = if own { self.type_of(file, facts, &format!("self.{field}")) } else { None };
            of = held.unwrap_or_else(|| format!("{of}.{field}"));
        }
        if of == THIS_FILE {
            return self.index.top_level(file, hash(name)).filter(|row| row.kind == KIND_FUNCTION);
        }
        self.ensure_imports(file, facts);
        let mut parts: Vec<&str> = of.split('.').collect();
        let imported = self.import_index.as_ref().and_then(|(_, _, by_head, _)| by_head.get(parts[0])).and_then(|found| found.first().copied());
        if let Some(at) = imported {
            parts.push(name);
            return self.through(&facts.imports[at], &parts[1..], file, 0).map(|(row, _)| row);
        }
        let last = parts.last()?;
        self.index.class_in(file, hash(last)).then(|| self.method(file, last, name, 0)).flatten()
    }

    /// The one member named `name` whose owner is a type declared in `file`.
    /// `None` when no member matches or when two owners claim the name; the
    /// first row stands for the overloads of one owner.
    fn same_file_member(&self, file: u32, name: &str) -> Option<Row> {
        let name = hash(name);
        let mut found: Option<Row> = None;
        for &row in self.index.named_in(file, name) {
            if row.owner == 0 {
                continue;
            }
            let Some((owner, _)) = self.row_parts(&row) else {
                continue;
            };
            if owner.is_empty() || !self.index.class_in(file, hash(&owner)) {
                continue;
            }
            match found {
                Some(first) if first.owner != row.owner => return None,
                Some(_) => {}
                None => found = Some(row),
            }
        }
        found
    }

    fn method_of_class(&mut self, file: u32, facts: &Facts, class: &str, name: &str) -> Option<(Row, &'static str)> {
        if facts.tag == "SOL" {
            let leaf = class.rsplit('.').next().unwrap_or(class);
            let (owner, class) = self
                .nameable(file, class)
                .or_else(|| (leaf != class).then(|| self.nameable(file, leaf)).flatten())?;
            return self.method(owner, &class, name, 0).map(|row| (row, "typed-variable"));
        }
        if self.index.class_in(file, hash(class)) {
            return self.method(file, class, name, 0).map(|row| (row, "typed-variable"));
        }
        if facts.tag == "SWIFT" {
            return self.method(file, class, name, 0).map(|row| (row, "typed-variable"));
        }
        if facts.tag == "VB" {
            if self.vb_type_files(hash(class)).is_some() {
                return self.method(file, class, name, 0).map(|row| (row, "typed-variable"));
            }
            return None;
        }
        // The classes of MATLAB are visible in every file.
        if facts.tag == "M" {
            if let Some((package, leaf)) = class.rsplit_once('.') {
                let package: Vec<&str> = package.split('.').collect();
                if let Some(owner_file) = self.matlab_package_file(file, &package, leaf) {
                    if let Some(row) = self.method(owner_file, leaf, name, 0) {
                        return Some((row, "typed-variable"));
                    }
                }
            }
            let Outcome::Bound(found) = self.global(file, class, true) else { return None };
            return self.method(found.row.file, class, name, 0).map(|row| (row, "typed-variable"));
        }
        // `Child.prototype = Object.create(Parent.prototype)`: the prototype
        // assignment states the base the class syntax would, so a member only
        // declared on the parent is found the same way.
        for base in self.prototype_bases_of(file, facts, class) {
            if let Some(row) = self.method(file, &base, name, 0) {
                return Some((row, "typed-variable"));
            }
        }
        self.ensure_imports(file, facts);
        let head = class.split('.').next().unwrap_or("");
        let import_idxs: Vec<usize> = self
            .import_index
            .as_ref()
            .and_then(|(_, _, by_head, _)| by_head.get(head))
            .cloned()
            .unwrap_or_default();
        for idx in import_idxs {
            let import = &facts.imports[idx];
            if import.alias != class {
                continue;
            }
            if let Some((owner_file, class_name)) = self.class_through(import, file) {
                if let Some(row) = self.method(owner_file, &class_name, name, 0) {
                    return Some((row, "typed-variable"));
                }
            }
            if let Some((row, _)) = self.through(import, &[name], file, 0) {
                return Some((row, "typed-variable"));
            }
        }
        // An open D import makes the types of the module visible by their bare
        // name, so a variable declared with one of them reaches its methods.
        if facts.tag == "D" {
            if let Some(owner) = self.d_type_owner(file, class) {
                let leaf = class.rsplit_once('.').map_or(class, |(_, l)| l);
                if let Some(row) = self.method(owner, leaf, name, 0) {
                    return Some((row, "typed-variable"));
                }
            }
        }
        // In Ruby and Crystal, `require` brings classes into scope for
        // variables typed by `x = Foo.new` or Crystal type restrictions.
        if matches!(facts.tag.as_str(), "RB" | "CR") {
            if let Some(owner) = self.ruby_type_owner(file, class) {
                let leaf = class.rsplit_once('.').map_or(class, |(_, l)| l);
                if let Some(row) = self.method(owner, leaf, name, 0) {
                    return Some((row, "typed-variable"));
                }
            }
        }
        // In Dart, open imports (`import 'a.dart';`, `part`, `export`) and
        // prefixed imports (`import 'a.dart' as p;`) bring classes into scope
        // for typed variables (`WidgetTester tester`, `p.Box box`).
        if facts.tag == "DART" {
            if let Some(owner) = self.dart_type_owner(file, class) {
                let leaf = class.split_once('.').map_or(class, |(_, l)| l);
                if let Some(row) = self.method(owner, leaf, name, 0) {
                    return Some((row, "typed-variable"));
                }
            }
        }
        // In Groovy, a variable's type may live in the same package or behind a
        // star import that no explicit import row names.
        if facts.tag == "GROOVY" {
            if let Some(target) = self.jvm_type(file, class) {
                if let Some(row) = self.method(target, class, name, 0) {
                    return Some((row, "typed-variable"));
                }
            }
        }
        None
    }

    /// The write-name of a class row: `A` for both `A` and `A.__init__`. A
    /// package of Perl has dots in its own name.
    fn class_name(&self, row: &Row) -> Option<String> {
        let id = self.index.id(row);
        let key = id.rsplit_once(':')?.1;
        if self.index.families[row.file as usize] == family("PL") {
            let class = if row.kind == KIND_CLASS { key } else { key.rsplit_once('.')?.0 };
            return Some(class.to_string());
        }
        Some(key.split('.').next()?.to_string())
    }

    /// The owner and the name a row was written under: `A.run` is `("A", "run")`,
    /// a class `A` is `("", "A")` and a module-level `make` is `("", "make")`.
    /// The key is the only place a row's own name survives the index (the row
    /// holds its hashes), so it is read from there.
    fn row_parts(&self, row: &Row) -> Option<(String, String)> {
        let id = self.index.id(row);
        let key = id.rsplit_once(':')?.1;
        let (owner, name) = key.rsplit_once('.').unwrap_or(("", key));
        Some((owner.to_string(), name.to_string()))
    }

    /// The call that produced this call's receiver, when the walk recorded it.
    fn receiver_call(&mut self, file: u32, symbol: &Symbol, position: usize) -> Option<u32> {
        let key = (file, hash(&symbol.key));
        if !self.receivers.contains_key(&key) {
            let table = receiver_calls(&symbol.events);
            self.receivers.insert(key, Rc::new(table));
        }
        self.receivers.get(&key)?.get(position).copied().flatten()
    }

    /// The class whose instance the call at `position` produces, and the
    /// strategy that says how it was read. `None` is a value whose class the
    /// tree does not state.
    fn call_class(
        &mut self,
        symbol: &Symbol,
        position: usize,
        file: u32,
        facts: &Facts,
        scope: Scope,
        depth: usize,
    ) -> Option<(u32, String, &'static str)> {
        if depth > MAX_RECEIVERS {
            return None;
        }
        let path = symbol.calls.get(position)?.path.clone();
        if let Some(name) = path.strip_prefix('.') {
            // `.b` on a receiver that is itself a call: `A().b().c()`. What
            // `.c` is called on is whatever `A.b` returns, and only `A.b`'s
            // body can say that.
            if name.is_empty() || name.contains('.') {
                return None;
            }
            let receiver = self.receiver_call(file, symbol, position)?;
            let (class_file, class, _) = self.call_class(symbol, receiver as usize, file, facts, scope, depth + 1)?;
            let method = self.method(class_file, &class, name, 0)?;
            if self.index.families[method.file as usize] == family("PHP") {
                if let Some((owner_file, owner)) =
                    self.php_returned_from_row(facts, &method, file, Some((class_file, &class)))
                {
                    return Some((owner_file, owner, "receiver-return"));
                }
            }
            let (owner_file, owner) = self.returned_from_row(facts, &method, file, scope, depth + 1)?;
            return Some((owner_file, owner, "receiver-return"));
        }
        match self.call(&path, file, Self::class_around(symbol, facts), facts, scope) {
            // `A(...)`, or `A` with no constructor of its own: the class is
            // the row's own name or the owner of the constructor it found.
            Outcome::Bound(bound) if bound.row.kind == KIND_CLASS || bound.constructor => {
                if self.index.families[file as usize] == family("PL") && bound.constructor {
                    if let Some((owner, "new")) = path.rsplit_once('.') {
                        if owner == "self" {
                            let class = Self::class_around(symbol, facts);
                            if !class.is_empty() {
                                return Some((file, class.to_string(), "receiver-call"));
                            }
                        } else if let Some(target) = self.package_file(file, owner) {
                            return Some((target, owner.to_string(), "receiver-call"));
                        }
                    }
                }
                Some((bound.row.file, self.class_name(&bound.row)?, "receiver-call"))
            }
            // `make()`: a function produces an instance only when its body
            // says so, and the body is its own row, not the caller's.
            Outcome::Bound(bound) => {
                if self.index.families[bound.row.file as usize] == family("PHP") {
                    let receiver = self.php_call_receiver(&path, file, Self::class_around(symbol, facts), facts);
                    if let Some((owner_file, class)) = self.php_returned_from_row(
                        facts,
                        &bound.row,
                        file,
                        receiver.as_ref().map(|(f, c)| (*f, c.as_str())),
                    ) {
                        return Some((owner_file, class, "receiver-return"));
                    }
                }
                let (owner_file, class) = self.returned_from_row(facts, &bound.row, file, scope, depth + 1)?;
                Some((owner_file, class, "receiver-return"))
            }
            _ => None,
        }
    }

    /// `returned_class` for a resolved row, with the owner and the name read
    /// from the row itself: `self.make()` is `A.make` whatever symbol calls it,
    /// and `obj.make()` at module level is still `A.make`.
    fn returned_from_row(
        &mut self,
        facts: &Facts,
        row: &Row,
        file: u32,
        scope: Scope,
        depth: usize,
    ) -> Option<(u32, String)> {
        if self.index.families[row.file as usize] == family("PHP") {
            if let Some(found) = self.php_returned_from_row(facts, row, file, None) {
                return Some(found);
            }
        }
        if self.index.families[row.file as usize] == family("SOL") {
            let (owner, name) = self.row_parts(row)?;
            let ret_key = if owner.is_empty() {
                format!("returns {name}")
            } else {
                format!("returns {owner}.{name}")
            };
            let ret_type = if row.file == file {
                self.type_of(file, facts, &ret_key)
            } else {
                self.source.vars_of(row.file).iter().find(|(v, _)| *v == ret_key).map(|(_, c)| c.clone())
            };
            if let Some(ret_type) = ret_type {
                if let Some((type_file, type_class)) = self.nameable(row.file, &ret_type) {
                    return Some((type_file, type_class));
                }
                if let Some((prefix, leaf)) = ret_type.split_once('.') {
                    if let Some((lib_file, _)) = self.nameable(row.file, prefix) {
                        return Some((lib_file, ret_type));
                    }
                    if let Some((type_file, type_class)) = self.nameable(row.file, leaf) {
                        return Some((type_file, type_class));
                    }
                }
            }
        }
        if self.index.families[row.file as usize] == family("SWIFT") {
            if let Some((owner, name)) = self.row_parts(row) {
                let ret_key = if owner.is_empty() {
                    format!("returns {name}")
                } else {
                    format!("returns {owner}.{name}")
                };
                let ret_type = if row.file == file {
                    self.type_of(file, facts, &ret_key)
                } else {
                    self.swift_var_in(row.file, &ret_key)
                };
                if let Some(ret_type) = ret_type {
                    let h = hash(&ret_type);
                    if self.index.class_in(row.file, h) {
                        return Some((row.file, ret_type));
                    }
                    if self.index.class_in(file, h) || !self.swift_type_files(h).is_empty() {
                        return Some((file, ret_type));
                    }
                }
            }
        }
        if self.index.families[row.file as usize] == family("DART") {
            if let Some((owner, name)) = self.row_parts(row) {
                let ret_type = if row.file == file {
                    let ret_key = if owner.is_empty() {
                        format!("returns {name}")
                    } else {
                        format!("returns {owner}.{name}")
                    };
                    self.type_of(file, facts, &ret_key)
                } else {
                    let h = if owner.is_empty() {
                        Self::hash_parts(&["returns ", &name])
                    } else {
                        Self::hash_parts(&["returns ", &owner, ".", &name])
                    };
                    self.dart_var_hash(row.file, h)
                };
                if let Some(ret_type) = ret_type {
                    if let Some((owner_file, leaf)) = self.dart_type_in(row.file, &ret_type) {
                        return Some((owner_file, leaf));
                    }
                }
            }
        }
        // The body is only readable in the file being resolved; a function in
        // another file needs that file's facts, which this pass does not hold.
        if row.file != file {
            return None;
        }
        let (owner, name) = self.row_parts(row)?;
        self.returned_class(facts, &owner, &name, file, scope, depth)
    }

    /// The class a same-file callable returns, when every `return` in its body
    /// is a call to the same class: `def chain(self): return A()`. A bare
    /// `return`, a second class, a name or a literal leaves it undecided.
    fn returned_class(
        &mut self,
        facts: &Facts,
        owner: &str,
        name: &str,
        file: u32,
        scope: Scope,
        depth: usize,
    ) -> Option<(u32, String)> {
        if depth > MAX_RECEIVERS {
            return None;
        }
        let symbol = facts
            .symbols
            .iter()
            .find(|symbol| symbol.name == name && symbol.owner == owner && symbol.kind == KIND_FUNCTION)?;
        let returns = returns_of(&symbol.events);
        if returns.is_empty() {
            return None;
        }
        let mut found: Option<(u32, String)> = None;
        for index in returns {
            let index = index?;
            // Every returned value is a call; what class it produces is the same
            // question as for a receiver, so it is answered by the same walk:
            // `A()`, a function whose body names a class, `self.build()`.
            let class = self.call_class(symbol, index as usize, file, facts, scope, depth + 1)?;
            let class = (class.0, class.1);            match &found {
                Some(seen) if *seen != class => return None,
                _ => found = Some(class),
            }
        }
        found
    }

    fn is_assigned_target(&mut self, file: u32, symbol: &Symbol, line: u32, path: &str) -> bool {
        if symbol.events.is_empty() || !path.contains('.') {
            return false;
        }
        let key = (file, hash(&symbol.key), symbol.line, symbol.events.len());
        let set = self.assigned_targets.entry(key).or_insert_with(|| {
            let mut out = HashSet::new();
            let bytes = symbol.events.as_bytes();
            let pat = "[\"a\",";
            let mut pos = 0usize;
            while let Some(rel) = symbol.events[pos..].find(pat) {
                let mut i = pos + rel + pat.len();
                let line_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i > line_start
                    && i + 2 < bytes.len()
                    && bytes[i] == b','
                    && bytes[i + 1] == b'['
                    && bytes[i + 2] == b'"'
                {
                    if let Ok(ev_line) = symbol.events[line_start..i].parse::<u32>() {
                        let str_start = i + 3;
                        let mut j = str_start;
                        while j < bytes.len() && bytes[j] != b'"' {
                            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                                j += 2;
                            } else {
                                j += 1;
                            }
                        }
                        if j + 1 < bytes.len() && bytes[j] == b'"' && bytes[j + 1] == b']' {
                            out.insert((ev_line, hash(&symbol.events[str_start..j])));
                        }
                        i = j;
                    }
                }
                pos = i.max(pos + rel + 1);
            }
            out
        });
        set.contains(&(line, hash(path)))
    }

    /// `call`, with the call's position in its symbol so the receiver the walk
    /// recorded can be read. `.run` on `A()` is tied to `A.run` exactly as the
    /// one-pass lexer's glued `A().run` is; the path here keeps the name the
    /// source spells, and the link is a fact of its own.
    pub fn call_at(
        &mut self,
        path: &str,
        symbol: &Symbol,
        position: usize,
        file: u32,
        facts: &Facts,
        scope: Scope,
    ) -> Outcome {
        self.call_arity_at(path, symbol, position, file, facts, scope, None)
    }

    /// `call_at`, taking the argument count the source gives the call where a
    /// language makes arity part of the name (Erlang).
    pub fn call_arity_at(
        &mut self,
        path: &str,
        symbol: &Symbol,
        position: usize,
        file: u32,
        facts: &Facts,
        scope: Scope,
        arity: Option<u16>,
    ) -> Outcome {
        // A dot is a letter of an R name: `.helper()` and `is.whole()` each name
        // one function, and only `$`, `@` and `::` write a path.
        if facts.tag == "R" && path.contains('.') && self.receiver_call(file, symbol, position).is_none() {
            if let Some(row) = self.index.top_level(file, hash(path)) {
                return Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "same-file", constructor: false });
            }
        }
        if facts.tag == "AWK" {
            if is_awk_gawk_function(path) {
                let line = symbol.calls.get(position).map_or(0, |call| call.line);
                if let Some(space) = awk_namespace(facts, line) {
                    let qualified = format!("{space}.{path}");
                    return self.call(&qualified, file, space, facts, scope);
                }
            }
            if is_awk_function(path) {
                return Outcome::Unknown;
            }
        }
        if let Some(name) = path.strip_prefix('$').filter(|_| facts.tag == "PHP") {
            return self.php_held(name, symbol, file, facts);
        }
        // In Ruby and Crystal, `super` / `super(args)` calls the same-named
        // method on a superclass or mixed-in module.
        if matches!(facts.tag.as_str(), "RB" | "CR") && path == "super" {
            if symbol.kind == KIND_FUNCTION && !symbol.owner.is_empty() && !symbol.name.is_empty() {
                if let Some(row) = self.overridden(file, &symbol.owner, &symbol.name) {
                    return Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "super", constructor: false });
                }
            }
            return Outcome::Unknown;
        }
        if let Some(name) = path.strip_prefix('.') {
            if !name.is_empty() && !name.contains('.') {
                let receiver = self.receiver_call(file, symbol, position);
                let mut sol_receiver_class: Option<String> = None;
                if let Some(receiver) = receiver {
                    if let Some((class_file, class, strategy)) =
                        self.call_class(symbol, receiver as usize, file, facts, scope, 0)
                    {
                        if let Some(row) = self.method(class_file, &class, name, 0) {
                            return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy, constructor: false });
                        }
                        if facts.tag == "SOL" {
                            sol_receiver_class = Some(class);
                        }
                    }
                }
                // The receiver is a value the tree cannot type (jQuery's
                // dynamic dispatch): the only member of that name in the file
                // is still the declaration the call names.
                if matches!(facts.tag.as_str(), "JS" | "JSX" | "TS" | "TSX") {
                    if let Some(row) = self.unique_member(file, name) {
                        return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy: "member-name", constructor: false });
                    }
                }
                if facts.tag == "SOL" {
                    return self.attached(file, facts, sol_receiver_class.as_deref(), name);
                }
                // `.active` in a switch over an enum has no receiver to hang on:
                // the member name alone is the reference, and a unique member
                // of that name in the file is what it names. A receiver that
                // exists but could not be typed is not that case: the call is
                // on a value whose class the tree does not state, so it stays
                // open rather than borrowing an unrelated member of the name.
                if receiver.is_some() || matches!(facts.tag.as_str(), "PL" | "PHP") {
                    return Outcome::Unknown;
                }
                return self.call(name, file, &symbol.owner, facts, scope);
            }
            return Outcome::Unknown;
        }
        // A bare name inside a function resolves to that function's own member
        // when the extractor declared one: a shell `local x` is a symbol owned
        // by the function, not a file-level name.
        if symbol.kind == KIND_FUNCTION && !path.contains('.') && !symbol.key.is_empty() {
            if let Some(row) = self.index.member(file, hash(&symbol.key), hash(path)) {
                return Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "function-scope", constructor: false });
            }
        }
        // `obj.x = v` writes the target, so an accessor pair resolves the
        // assignment to its setter rather than the first row (the getter).
        let assignment = symbol
            .calls
            .get(position)
            .is_some_and(|call| self.is_assigned_target(file, symbol, call.line, path));
        let saved = self.prefer_setter;
        self.prefer_setter = assignment;
        self.in_function = symbol.kind == KIND_FUNCTION;
        let outcome = self.call(path, file, Self::class_around(symbol, facts), facts, scope);
        self.in_function = false;
        self.prefer_setter = saved;
        match outcome {
            Outcome::Bound(bound) if facts.tag == "ERL" => match arity {
                Some(arity) => {
                    let row = self.erlang_arity(bound.row, arity);
                    Outcome::Bound(Bound { row, ..bound })
                }
                None => Outcome::Bound(bound),
            },
            Outcome::Unknown | Outcome::Ambiguous if facts.tag == "SOL" && symbol.kind == KIND_FUNCTION => {
                if let Some((var, member)) = path.split_once('.') {
                    if !member.contains('.') && var != "super" && var != "abi" {
                        let fn_key = if symbol.owner.is_empty() {
                            symbol.name.clone()
                        } else {
                            format!("{}.{}", symbol.owner, symbol.name)
                        };
                        let scoped = format!("local {fn_key} {var}");
                        if let Some(of) = self.type_of(file, facts, &scoped) {
                            if let Some((row, strategy)) = self.method_of_class(file, facts, &of, member) {
                                return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy, constructor: false });
                            }
                            return self.attached(file, facts, Some(&of), member);
                        }
                    }
                }
                outcome
            }
            other => other,
        }
    }

    /// Erlang distinguishes `f/0` from `f/1`; when the resolved row is another
    /// arity of the same name, the row the call's own argument count names.
    fn erlang_arity(&self, row: Row, arity: u16) -> Row {
        if row.kind != KIND_FUNCTION || row.arity == arity {
            return row;
        }
        self.index
            .named_in(row.file, row.name)
            .find(|other| other.owner == row.owner && other.kind == KIND_FUNCTION && other.arity == arity)
            .copied()
            .unwrap_or(row)
    }

    /// The tie-breaks for languages whose names are visible without an import.
    /// A class is one of them only where `classes` are visible that way too.
    fn global(&self, file: u32, name: &str, classes: bool) -> Outcome {
        let family = self.index.families[file as usize];
        let rows: Vec<Row> = self
            .index
            .named(hash(name))
            .into_iter()
            .filter(|row| self.index.families[row.file as usize] == family && (row.kind != KIND_CLASS || classes))
            .collect();
        let dir = parent(&self.index.paths[file as usize]);
        let near: Vec<&Row> = rows.iter().filter(|row| parent(&self.index.paths[row.file as usize]) == dir).collect();
        match (near.as_slice(), rows.as_slice()) {
            ([one], _) => Outcome::Bound(Bound { row: **one, tag: Tag::Inferred, strategy: "same-directory", constructor: one.kind == KIND_CLASS }),
            (_, [one]) => Outcome::Bound(Bound { row: *one, tag: Tag::Inferred, strategy: "unique-name", constructor: one.kind == KIND_CLASS }),
            (_, []) => Outcome::Unknown,
            _ => Outcome::Ambiguous,
        }
    }

    /// When `path` is inside a MATLAB `@Class` folder, returns `(dir, Class)`.
    fn matlab_class_folder(path: &str) -> Option<(&str, &str)> {
        let dir = parent(path);
        let seg = dir.rsplit('/').next().unwrap_or(dir);
        let class = seg.strip_prefix('@')?;
        (!class.is_empty()).then_some((dir, class))
    }

    /// An external method file `@class/name.m` alongside `@class/class.m`.
    fn matlab_class_folder_method(&self, file: u32, class: &str, name: &str, name_hash: u64) -> Option<Row> {
        let (dir, folder_class) = Self::matlab_class_folder(&self.index.paths[file as usize])?;
        if folder_class != class {
            return None;
        }
        let sibling = format!("{dir}/{name}.m");
        let sibling_file = self.index.file_at(&sibling)?;
        self.index.top_level(sibling_file, name_hash)
    }

    /// A private MATLAB helper `{dir}/private/{name}.m` visible to `{dir}/*.m`.
    fn matlab_private_function(&self, file: u32, name: &str) -> Option<Row> {
        let dir = parent(&self.index.paths[file as usize]);
        let path = if dir.is_empty() { format!("private/{name}.m") } else { format!("{dir}/private/{name}.m") };
        let priv_file = self.index.file_at(&path)?;
        self.index.top_level(priv_file, hash(name))
    }

    /// Resolves `head.method` in MATLAB for `@Class` folder external methods
    /// (`obj.m`, `Class.m`), `private/` helpers calling their parent class
    /// (`Class.m`), and cross-file static calls (`Class.m`).
    fn matlab_class_member(&mut self, file: u32, facts: &Facts, head: &str, method: &str) -> Option<(Row, &'static str)> {
        let path = self.index.paths[file as usize].as_str();
        if let Some((dir, folder_class)) = Self::matlab_class_folder(path) {
            let is_receiver = head == folder_class
                || facts.symbols.iter().any(|s| s.owner.is_empty() && s.params.first().is_some_and(|p| p == head));
            if is_receiver {
                let class_path = format!("{dir}/{folder_class}.m");
                if let Some(class_file) = self.index.file_at(&class_path) {
                    if let Some(row) = self.method(class_file, folder_class, method, 0) {
                        return Some((row, "same-class"));
                    }
                }
                let sibling_path = format!("{dir}/{method}.m");
                if let Some(sibling_file) = self.index.file_at(&sibling_path) {
                    if let Some(row) = self.index.top_level(sibling_file, hash(method)) {
                        return Some((row, "same-class"));
                    }
                }
            }
        }
        let dir = parent(path);
        if dir == "private" || dir.ends_with("/private") {
            let up = parent(dir);
            let candidates = if up.is_empty() {
                [format!("{head}.m"), format!("@{head}/{head}.m")]
            } else {
                [format!("{up}/{head}.m"), format!("{up}/@{head}/{head}.m")]
            };
            for cand in candidates {
                if let Some(class_file) = self.index.file_at(&cand) {
                    if self.index.class_in(class_file, hash(head)) {
                        if let Some(row) = self.method(class_file, head, method, 0) {
                            return Some((row, "same-class"));
                        }
                    }
                }
            }
            if let Some((_, folder_class)) = Self::matlab_class_folder(&format!("{up}/x.m")) {
                if folder_class == head {
                    let class_path = format!("{up}/{head}.m");
                    if let Some(class_file) = self.index.file_at(&class_path) {
                        if let Some(row) = self.method(class_file, head, method, 0) {
                            return Some((row, "same-class"));
                        }
                    }
                }
            }
        }
        if let Outcome::Bound(found) = self.global(file, head, true) {
            if found.row.kind == KIND_CLASS {
                if let Some(row) = self.method(found.row.file, head, method, 0) {
                    return Some((row, "same-class"));
                }
            }
        }
        None
    }

    /// The MATLAB file in the package folder `package` whose name is `name`:
    /// `a.b` finds `+a/+b/name.m` or `+a/+b/@name/name.m`. The package root
    /// nearest above `from` wins; otherwise a unique package file in the tree
    /// is used.
    fn matlab_package_file(&mut self, from: u32, package: &[&str], name: &str) -> Option<u32> {
        if package.is_empty() || name.is_empty() {
            return None;
        }
        let mut prefix = String::new();
        for part in package {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push('+');
            prefix.push_str(part);
        }
        let suffix = format!("{prefix}/{name}.m");
        let class_suffix = format!("{prefix}/@{name}/{name}.m");
        let key = (from, suffix);
        if let Some(found) = self.matlab_packages.get(&key) {
            return *found;
        }
        let index = self.index;
        let family = index.families[from as usize];
        let importer = index.paths[from as usize].as_str();
        let mut near: Option<(usize, u32)> = None;
        let mut tied = false;
        let mut any: Option<u32> = None;
        let mut several = false;
        for &candidate in index.candidates(name) {
            if index.families[candidate as usize] != family {
                continue;
            }
            let file = index.paths[candidate as usize].as_str();
            let root = if file == key.1.as_str() || file == class_suffix.as_str() {
                ""
            } else if let Some(root) = file
                .strip_suffix(key.1.as_str())
                .or_else(|| file.strip_suffix(class_suffix.as_str()))
                .and_then(|root| root.strip_suffix('/'))
            {
                root
            } else {
                continue;
            };
            let contains = root.is_empty() || importer.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'));
            if contains {
                match near {
                    Some((depth, _)) if depth > root.len() => {}
                    Some((depth, _)) if depth == root.len() => tied = true,
                    _ => {
                        near = Some((root.len(), candidate));
                        tied = false;
                    }
                }
            }
            if any.is_some_and(|seen| seen != candidate) {
                several = true;
            }
            any = Some(candidate);
        }
        let found = if let Some((_, candidate)) = near {
            (!tied).then_some(candidate)
        } else if !several {
            any
        } else {
            None
        };
        self.matlab_packages.insert(key, found);
        found
    }

    /// A dotted MATLAB call: a function or class in package folders, or a
    /// method of a class that such a package holds.
    fn matlab_package(&mut self, file: u32, parts: &[&str]) -> Option<(Row, bool)> {
        if parts.len() < 2 {
            return None;
        }
        let (&name, package) = parts.split_last()?;
        if let Some(owner_file) = self.matlab_package_file(file, package, name) {
            if let Some(row) = self.index.top_level(owner_file, hash(name)) {
                return Some((row, row.kind == KIND_CLASS));
            }
        }
        let (&method, class) = parts.split_last()?;
        let (&class, package) = class.split_last()?;
        let owner_file = self.matlab_package_file(file, package, class)?;
        if !self.index.class_in(owner_file, hash(class)) {
            return None;
        }
        self.method(owner_file, class, method, 0).map(|row| (row, false))
    }

    /// The file of the package `name`: the one that is read, the one that `use`
    /// would load, or the only one that declares it.
    fn package_file(&self, file: u32, name: &str) -> Option<u32> {
        let holds = |file: &u32| self.index.class_in(*file, hash(name));
        if holds(&file) {
            return Some(file);
        }
        if let Some(found) = self.module_file(name, file).filter(holds) {
            return Some(found);
        }
        let mut found = self.index.named(hash(name)).into_iter().filter(|row| row.kind == KIND_CLASS);
        let only = found.next().map(|row| row.file).filter(|only| self.index.families[*only as usize] == family("PL"))?;
        found.all(|row| row.file == only).then_some(only)
    }

    /// What `name` means outside of the contracts of a Solidity file: the file it
    /// stands in and its name there. An import without names hands on all that
    /// its file can name, also what that one has imported.
    fn nameable(&mut self, file: u32, name: &str) -> Option<(u32, String)> {
        let h = hash(name);
        if self.index.class_in(file, h) || self.index.top_level(file, h).is_some() {
            return Some((file, name.to_string()));
        }
        let mut queue = VecDeque::from([(file, name.to_string())]);
        let mut seen = HashSet::new();
        while let Some((file, name)) = queue.pop_front() {
            if self.index.class_in(file, hash(&name)) || self.index.top_level(file, hash(&name)).is_some() {
                return Some((file, name));
            }
            if !seen.insert((file, hash(&name))) {
                continue;
            }
            for import in self.source.imports_of(file).iter() {
                let wanted = if import.kind == IMPORT_STAR {
                    name.clone()
                } else if import.alias == name {
                    import.name.clone()
                } else {
                    match name.split_once('.') {
                        Some((alias, rest)) if alias == import.alias && import.name.is_empty() => rest.to_string(),
                        _ => continue,
                    }
                };
                if let Some(target) = self.module_file(&import.module, file) {
                    queue.push_back((target, wanted));
                }
            }
        }
        None
    }

    /// The function `name` that a contract has from its bases.
    fn inherited(&mut self, file: u32, class: &str, name: &str) -> Option<Row> {
        let lineage = self.lineage(file, class);
        lineage.iter().skip(1).find_map(|(owner, base)| self.index.member(*owner, *base, hash(name)))
    }

    /// The direct bases of a contract, each with the file it stands in.
    fn direct_bases(&mut self, file: u32, class: &str) -> Rc<Vec<(u32, String)>> {
        let key = (file, hash(class));
        if let Some(found) = self.bases.get(&key) {
            return found.clone();
        }
        let bases = self.source.bases_of(file, class);
        let found: Rc<Vec<(u32, String)>> = Rc::new(bases.iter().filter_map(|base| self.nameable(file, base)).collect());
        self.bases.insert(key, found.clone());
        found
    }

    /// A contract and all it inherits from, in the order in which Solidity asks
    /// them: the last base first, and one that several share after all of them.
    fn lineage(&mut self, file: u32, class: &str) -> Rc<Vec<(u32, u64)>> {
        let key = (file, hash(class));
        if let Some(found) = self.lineages.get(&key) {
            return found.clone();
        }
        let mut contracts = vec![(file, class.to_string())];
        let mut known = HashMap::from([(key, 0)]);
        let mut bases: Vec<Vec<usize>> = Vec::new();
        while let Some((at, name)) = contracts.get(bases.len()).cloned() {
            let mut own = Vec::new();
            for base in self.direct_bases(at, &name).iter() {
                let next = contracts.len();
                let index = *known.entry((base.0, hash(&base.1))).or_insert(next);
                if index == next && next < MAX_LINEAGE {
                    contracts.push(base.clone());
                }
                if index < contracts.len() {
                    own.push(index);
                }
            }
            bases.push(own);
        }
        let order = linear(0, &bases, &mut vec![None; bases.len()]);
        let found: Rc<Vec<(u32, u64)>> = Rc::new(order.iter().map(|index| (contracts[*index].0, hash(&contracts[*index].1))).collect());
        self.lineages.insert(key, found.clone());
        found
    }

    /// The function `name` of what `using A for B` names in a Solidity file. Of
    /// several only one for the type `class` of what stands before the dot is
    /// meant.
    fn attached(&mut self, file: u32, facts: &Facts, class: Option<&str>, name: &str) -> Outcome {
        // An array has these two of its own.
        if matches!(name, "push" | "pop") && class.is_none() {
            return Outcome::Unknown;
        }
        if !self
            .sol_usings
            .as_ref()
            .is_some_and(|(f, len, _)| *f == file && *len == facts.vars.len())
        {
            let usings: Vec<(String, String)> = facts
                .vars
                .iter()
                .filter_map(|(var, of)| Some((var.strip_prefix("using ")?.split(' ').next()?.to_string(), of.clone())))
                .collect();
            self.sol_usings = Some((file, facts.vars.len(), Rc::new(usings)));
        }
        let usings = match &self.sol_usings {
            Some((_, _, list)) if !list.is_empty() => Rc::clone(list),
            _ => return Outcome::Unknown,
        };
        let mut found: Vec<(Row, u8)> = Vec::new();
        let class_leaf = class.and_then(|c| c.rsplit('.').next());
        let class_owner = class.and_then(|c| c.split_once('.').map(|(o, _)| o));
        for (used, of) in usings.iter() {
            let row = match self.nameable(file, used) {
                Some((owner, used)) if used == name => self.index.top_level(owner, hash(name)),
                Some((owner, library)) => self.index.member(owner, hash(&library), hash(name)),
                None if used.rsplit('.').next() == Some(name) => match self.call(used, file, "", facts, Scope::default()) {
                    Outcome::Bound(bound) => Some(bound.row),
                    _ => None,
                },
                None => None,
            };
            let Some(row) = row else { continue };
            let tier = if class == Some(of.as_str()) {
                2
            } else if (of != "*" && class_leaf.is_some() && class_leaf == of.rsplit('.').next())
                || (of == "*" && class_owner == Some(used.as_str()))
            {
                1
            } else {
                0
            };
            match found.iter_mut().find(|(seen, _)| seen.file == row.file && seen.owner == row.owner) {
                Some((_, best)) => *best = (*best).max(tier),
                None => found.push((row, tier)),
            }
        }
        if found.len() > 1 {
            let best = found.iter().map(|(_, t)| *t).max().unwrap_or(0);
            if best > 0 {
                found.retain(|(_, t)| *t == best);
            } else {
                found.clear();
            }
        }
        match found[..] {
            [(row, _)] => Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy: "using-for", constructor: false }),
            [] => Outcome::Unknown,
            _ => Outcome::Ambiguous,
        }
    }

    /// What `path` calls in the package `class` of a Perl file. Before the last
    /// dot stands a package, `self`, or a variable; without one it is a function
    /// of this package, of the language, or one that `use` brought in.
    fn perl(&mut self, path: &str, file: u32, class: &str, facts: &Facts) -> Outcome {
        let bound = |row: Row, tag: Tag, strategy: &'static str| {
            Outcome::Bound(Bound { row, tag, strategy, constructor: false })
        };
        let Some((owner, name)) = path.rsplit_once('.') else {
            for import in facts.imports.iter().filter(|import| !import.name.is_empty() && import.alias == path) {
                let found = self.package_file(file, &import.module).and_then(|target| self.method(target, &import.module, &import.name, 0));
                return match found {
                    Some(row) => bound(row, Tag::Extracted, "import"),
                    None => Outcome::External(format!("{}.{}", import.module, import.name)),
                };
            }
            if perl_scan::arity(path.as_bytes()).is_some() {
                return Outcome::Unknown;
            }
            let own = if class.is_empty() { self.index.top_level(file, hash(path)) } else { self.index.member(file, hash(class), hash(path)) };
            if let Some(row) = own.filter(|row| row.kind != KIND_CLASS) {
                return bound(row, Tag::Extracted, if class.is_empty() { "same-file" } else { "same-class" });
            }
            // What runs in a package outside of its functions is of the file,
            // and `sub A::b` may stand in another package than `A`.
            let apart = class.is_empty() || !self.index.class_in(file, hash(class));
            if let Some(row) = self.same_file_member(file, path).filter(|_| apart) {
                return bound(row, Tag::Extracted, "same-file-member");
            }
            for import in facts.imports.iter().rev() {
                // `require "lib.pl"` adds to the package it stands in.
                let row = if import.kind == IMPORT_STAR {
                    self.package_file(file, &import.module).and_then(|target| self.index.member(target, hash(&import.module), hash(path)))
                } else if import.module.ends_with(".pl") {
                    self.module_file(&import.module, file).and_then(|target| self.index.top_level(target, hash(path)))
                } else {
                    None
                };
                if let Some(row) = row {
                    return bound(row, Tag::Inferred, "star-import");
                }
            }
            return Outcome::Unknown;
        };
        match owner {
            "self" if class.is_empty() => {
                let found = self.unique_member(file, name);
                return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Inferred, "this-member"));
            }
            "self" => {
                let found = self.method(file, class, name, 0);
                return found.map_or(Outcome::Unknown, |row| {
                    Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "same-class", constructor: name == "new" })
                });
            }
            "SUPER" => {
                let found = self.overridden(file, class, name);
                return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Extracted, "super"));
            }
            _ => {}
        }
        let known = facts.vars.iter().find(|(name, _)| name == owner).map(|(_, class)| class.as_str());
        let strategy = if known.is_some() { "typed-variable" } else { "package" };
        let package = known.unwrap_or(owner);
        let imported = facts.imports.iter().any(|import| import.alias == package);
        // `$file->close` is no function of a package `file`.
        if known.is_some() || imported || self.index.class_in(file, hash(package)) || package.starts_with(char::is_uppercase) {
            if let Some(target) = self.package_file(file, package) {
                if let Some(row) = self.method(target, package, name, 0) {
                    return Outcome::Bound(Bound {
                        row,
                        tag: Tag::Inferred,
                        strategy,
                        constructor: name == "new" && known.is_none(),
                    });
                }
                // It is made by a constructor that is not in the tree.
                if let Some(row) = self.index.top_level(target, hash(package)).filter(|_| name == "new") {
                    return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy, constructor: true });
                }
                return Outcome::Unknown;
            }
        }
        if imported { Outcome::External(format!("{package}.{name}")) } else { Outcome::Unknown }
    }

    /// What `path` calls in a function of the table `class` of a Lua file. A
    /// bare name is a function of this file, or a global that a file sets when
    /// it is required. What stands before the last dot is `self`, a table of
    /// this file, a module, or a variable that holds an object of one.
    fn lua(&mut self, path: &str, file: u32, class: &str, facts: &Facts) -> Outcome {
        let bound = |row: Row, tag: Tag, strategy: &'static str, constructor: bool| {
            Outcome::Bound(Bound { row, tag, strategy, constructor })
        };
        let (owner, name) = path.rsplit_once('.').unwrap_or(("", path));
        if owner.is_empty() {
            if let Some(row) = self.index.top_level(file, hash(name)) {
                return bound(row, Tag::Extracted, "same-file", row.kind == KIND_CLASS);
            }
        } else if owner == "self" {
            let own = if class.is_empty() { None } else { self.method(file, class, name, 0) };
            if let Some(row) = own {
                return bound(row, Tag::Extracted, "same-class", false);
            }
            // `self` is of a function around this one, or a parameter: the only
            // member of that name is meant.
            let only = if class.is_empty() || class.starts_with("<anonymous>") { self.unique_member(file, name) } else { None };
            return only.map_or(Outcome::Unknown, |row| bound(row, Tag::Inferred, "this-member", false));
        } else if let Some(row) = self.method(file, owner, name, 0) {
            return bound(row, Tag::Extracted, "same-file", false);
        } else if let Some((_, target)) = facts.vars.iter().find(|(var, _)| var.strip_prefix("alias ") == Some(path)) {
            if let Some(row) = self.lua_symbol(file, target, 0) {
                return bound(row, Tag::Extracted, "same-file", row.kind == KIND_CLASS);
            }
        }
        if let Some(outcome) = self.imported(path, file, facts) {
            return outcome;
        }
        if owner.is_empty() {
            for import in facts.imports.iter().filter(|import| import.kind == IMPORT_STAR) {
                let row = self.module_file(&import.module, file).and_then(|target| self.index.top_level(target, hash(name)));
                if let Some(row) = row.filter(|row| row.visibility == VIS_PUBLIC && row.kind == KIND_FUNCTION) {
                    return bound(row, Tag::Extracted, "star-import", false);
                }
            }
            return Outcome::Unknown;
        }
        let Some((_, held)) = facts.vars.iter().find(|(var, _)| var == owner) else { return Outcome::Unknown };
        if let Some(callee) = held.strip_prefix("call ") {
            if let Some(Outcome::Bound(maker)) = self.imported(callee, file, facts) {
                let target_file = maker.row.file;
                let target_id = self.index.id(&maker.row);
                let target_key = target_id.rsplit_once(':').map(|(_, k)| k).unwrap_or("");
                let vars = self.source.vars_of(target_file);
                if let Some((_, ret_class)) = vars.iter().find(|(var, _)| var.strip_prefix("returns ") == Some(target_key)) {
                    if let Some(row) = self.method(target_file, ret_class, name, 0) {
                        return bound(row, Tag::Inferred, "typed-variable", false);
                    }
                }
            }
            return Outcome::Unknown;
        }
        let found = self.method(file, held, name, 0).map(|row| bound(row, Tag::Inferred, "typed-variable", false));
        match found.or_else(|| self.imported(&format!("{held}.{name}"), file, facts)) {
            Some(Outcome::Bound(found)) => bound(found.row, Tag::Inferred, "typed-variable", false),
            other => other.unwrap_or(Outcome::Unknown),
        }
    }

    /// `path` in the modules that this file requires: the one with the longest
    /// name that starts it. Two functions can each require another module under
    /// one name, and then only what is the same in both is known.
    fn imported(&mut self, path: &str, file: u32, facts: &Facts) -> Option<Outcome> {
        self.ensure_imports(file, facts);
        let head = path.split('.').next().unwrap_or("");
        let indices = self.import_index.as_ref().and_then(|(_, _, by_head, _)| by_head.get(head))?.clone();
        let rest_of = |alias: &str| path.strip_prefix(alias).filter(|rest| rest.is_empty() || rest.starts_with('.'));
        let width = indices.iter().map(|at| &facts.imports[*at].alias).filter(|alias| rest_of(alias).is_some()).map(String::len).max()?;
        let rest: Vec<&str> = path[width..].split('.').skip(1).collect();
        let (mut found, mut outside, mut seen): (Option<(Row, bool)>, Option<String>, Vec<(&str, &str)>) = (None, None, Vec::new());
        for import in indices.iter().map(|at| &facts.imports[*at]).filter(|import| import.alias == path[..width]) {
            if seen.contains(&(import.module.as_str(), import.name.as_str())) {
                continue;
            }
            if seen.len() == MAX_SHARED {
                return Some(Outcome::Ambiguous);
            }
            seen.push((&import.module, &import.name));
            match self.required(import, &rest, file, 0) {
                Some(hit) if found.is_some_and(|(row, _)| (row.file, row.key_at) != (hit.0.file, hit.0.key_at)) => return Some(Outcome::Ambiguous),
                Some(hit) => found = Some(hit),
                None => {
                    let parts = [import.module.as_str(), &import.name].into_iter().chain(rest.iter().copied());
                    outside = Some(parts.filter(|part| !part.is_empty()).collect::<Vec<&str>>().join("."));
                }
            }
        }
        let bound = |(row, constructor)| Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "import", constructor });
        found.map(bound).or(outside.map(Outcome::External))
    }

    /// `names` in the value that a `require` gives in the file `from`.
    fn required(&mut self, import: &Import, names: &[&str], from: u32, depth: usize) -> Option<(Row, bool)> {
        let target = self.module_file(&import.module, from)?;
        let picked: Vec<&str> = import.name.split('.').filter(|name| !name.is_empty()).chain(names.iter().copied()).collect();
        self.exported(target, &picked, depth)
    }

    /// `names` in the value that a Lua file returns: a table of functions, one
    /// function, or what another module gave to it.
    fn exported(&mut self, file: u32, names: &[&str], depth: usize) -> Option<(Row, bool)> {
        if depth > MAX_FOLLOW {
            return None;
        }
        let table = self.returned_table(file);
        let path = |names: &[&str]| std::iter::once(&*table).chain(names.iter().copied()).filter(|name| !name.is_empty()).collect::<Vec<&str>>().join(".");
        let Some((&last, owners)) = names.split_last() else {
            let mut shown = self.index.rows_in(file).iter().filter(|row| row.owner == 0 && row.kind == KIND_FUNCTION && row.visibility == VIS_PUBLIC);
            let only = shown.next().copied().filter(|_| shown.next().is_none());
            let function = self.index.top_level(file, hash("default")).or(only);
            let class = if table.is_empty() { None } else { self.index.top_level(file, hash(&table)) };
            return match function.filter(|_| class.is_none()) {
                Some(row) => Some((row, false)),
                None => self.handed_on(file, "default", &[], depth).or(class.map(|row| (row, true))),
            };
        };
        let method_row = if owners.is_empty() {
            if table.is_empty() { None } else { self.method(file, &table, last, depth) }
        } else {
            self.method(file, &path(owners), last, depth)
        };
        if let Some(row) = method_row {
            return Some((row, false));
        }
        if owners.is_empty() {
            if let Some(row) = self.index.named_in(file, hash(last)).find(|row| row.owner == 0 && row.visibility == VIS_PUBLIC) {
                return Some((*row, row.kind == KIND_CLASS));
            }
        }
        let vars = self.source.vars_of(file);
        if !vars.is_empty() {
            let joined = if names.len() == 1 { None } else { Some(names.join(".")) };
            let lookup = joined.as_deref().unwrap_or(last);
            if let Some((_, target)) = vars.iter().find(|(var, _)| var.strip_prefix("export ") == Some(lookup)) {
                if let Some(row) = self.lua_symbol(file, target, depth) {
                    return Some((row, row.kind == KIND_CLASS));
                }
            }
        }
        if self.source.imports_of(file).is_empty() {
            return None;
        }
        for at in (1..=names.len()).rev() {
            let name = names[..at].join(".");
            for alias in [path(&names[..at]), format!("default.{name}"), name] {
                if let Some(found) = self.handed_on(file, &alias, &names[at..], depth) {
                    return Some(found);
                }
            }
        }
        self.handed_on(file, "default", names, depth)
    }

    /// Resolves a Lua symbol key (`f` or `M.f`) within `file`.
    fn lua_symbol(&mut self, file: u32, key: &str, depth: usize) -> Option<Row> {
        match key.rsplit_once('.') {
            Some((owner, name)) => self.method(file, owner, name, depth),
            None => self.index.top_level(file, hash(key)),
        }
    }

    /// `names` in what `file` itself requires as `alias`.
    fn handed_on(&mut self, file: u32, alias: &str, names: &[&str], depth: usize) -> Option<(Row, bool)> {
        let imports = self.source.imports_of(file);
        let import = imports.iter().find(|import| import.kind != IMPORT_STAR && import.alias == alias)?;
        self.required(import, names, file, depth + 1)
    }

    /// The name of the table that a Lua file returns, if functions are put into
    /// it: `default` if it has none in the file.
    fn returned_table(&mut self, file: u32) -> Rc<str> {
        let index = self.index;
        let name = self.tables.entry(file).or_insert_with(|| {
            let shown = index.rows_in(file).iter().filter(|row| row.kind == KIND_CLASS && row.visibility == VIS_PUBLIC);
            let names = shown.filter_map(|row| Some(index.id(row).rsplit_once(':')?.1.to_string()));
            let first = names.min_by_key(String::len).unwrap_or_default();
            if first.starts_with("default.") { "default".into() } else { first.into() }
        });
        name.clone()
    }

    pub fn call(&mut self, path: &str, file: u32, class: &str, facts: &Facts, scope: Scope) -> Outcome {
        if path.starts_with('.') && facts.tag != "NIM" {
            return Outcome::Unknown;
        }
        if facts.tag == "PL" {
            return self.perl(path, file, class, facts);
        }
        if facts.tag == "LUA" {
            return self.lua(path, file, class, facts);
        }
        if facts.tag == "PHP" {
            return self.php(path, file, class, facts);
        }
        if facts.tag == "CLJ" && path.contains('/') {
            return self.clojure_slash_call(path, file, facts);
        }
        if let Some((class, method)) = path.split_once("().") {
            let class = class.rsplit('.').next().unwrap_or(class);
            return match self.method_of_class(file, facts, class, method) {
                Some((row, strategy)) => Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy, constructor: false }),
                None => Outcome::Unknown,
            };
        }
        let mut parts: Vec<&str> = if facts.tag == "ELM" && is_elm_operator(path) {
            vec![path]
        } else {
            path.split('.').collect()
        };
        let bound = |row: Row, tag: Tag, strategy: &'static str, constructor: bool| {
            Outcome::Bound(Bound { row, tag, strategy, constructor })
        };
        // `super.m()` is `m` on the class this one extends, read from the
        // same base list an inherited method call follows.
        if parts[0] == "super"
            && (parts.len() == 1 || parts.len() == 2)
            && !class.is_empty()
            && matches!(facts.tag.as_str(), "JS" | "JSX" | "TS" | "TSX")
        {
            // `super()` is the base constructor; `super.m()` is its method.
            let name = parts.get(1).copied().unwrap_or("constructor");
            let mut bases = self.source.bases_of(file, class);
            for base in self.prototype_bases_of(file, facts, class) {
                if !bases.contains(&base) {
                    bases.push(base);
                }
            }
            for base in bases {
                if let Some(row) = self.method(file, &base, name, 0) {
                    return bound(row, Tag::Extracted, "super", false);
                }
            }
            return Outcome::Unknown;
        }
        if parts[0] == "super" && matches!(facts.tag.as_str(), "SOL" | "DART" | "D") {
            let found = if parts.len() == 2 && !class.is_empty() {
                self.overridden(file, class, parts[1])
            } else if facts.tag == "DART" && parts.len() == 1 && !class.is_empty() {
                self.dart_super_ctor(file, class)
            } else if facts.tag == "D" && parts.len() == 1 && !class.is_empty() {
                self.overridden(file, class, "this")
            } else {
                None
            };
            return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Extracted, "super", false));
        }
        if parts[0] == "super" && facts.tag == "SWIFT" && parts.len() >= 2 && !class.is_empty() {
            let mut bases = self.source.bases_of(file, class);
            let files = self.swift_type_files(hash(class));
            if files.len() <= 16 {
                for &owner_file in files.iter() {
                    if owner_file != file {
                        for base in self.source.bases_of(owner_file, class) {
                            if !bases.contains(&base) {
                                bases.push(base);
                            }
                        }
                    }
                }
            }
            for base in bases {
                let hit = if parts.len() == 2 {
                    self.method(file, &base, parts[1], 0)
                } else {
                    self.swift_chain_from(file, facts, &base, &parts[1..])
                };
                if let Some(row) = hit {
                    let tag = if row.file == file { Tag::Extracted } else { Tag::Inferred };
                    return bound(row, tag, "super", parts.len() == 2 && parts[1] == "init");
                }
            }
            return Outcome::Unknown;
        }
        if parts[0] == "mybase" && facts.tag == "VB" && parts.len() == 2 && !class.is_empty() {
            let mut bases = self.source.bases_of(file, class);
            if let Some(files) = self.vb_type_files(hash(class)) {
                if files.len() <= 16 {
                    for &owner_file in files.iter() {
                        if owner_file != file {
                            for base in self.source.bases_of(owner_file, class) {
                                if !bases.contains(&base) {
                                    bases.push(base);
                                }
                            }
                        }
                    }
                }
            }
            for base in bases {
                if let Some(row) = self.method(file, &base, parts[1], 0) {
                    let (tag, strategy) = if row.file == file { (Tag::Extracted, "same-class") } else { (Tag::Inferred, "vb-type") };
                    return bound(row, tag, strategy, parts[1] == "new");
                }
            }
            return Outcome::Unknown;
        }
        if facts.tag == "ZIG" && parts.len() > 1 {
            let own = parts[0] == "self";
            if let Some(row) = self.zig(&parts, file, class, facts) {
                let (tag, strategy) = if own && parts.len() == 2 { (Tag::Extracted, "same-class") } else { (Tag::Inferred, "typed-variable") };
                return bound(row, tag, strategy, false);
            }
            if own {
                return Outcome::Unknown;
            }
        }
        if parts[0] == "self" && facts.tag != "NIM" {
            if parts.len() == 2 && !class.is_empty() {
                if let Some(row) = self.method(file, class, parts[1], 0) {
                    let (tag, strategy) = if row.file == file {
                        (Tag::Extracted, "same-class")
                    } else if facts.tag == "VB" {
                        (Tag::Inferred, "vb-type")
                    } else if matches!(facts.tag.as_str(), "DART" | "D" | "RB" | "CR" | "M") {
                        (Tag::Inferred, "same-class")
                    } else {
                        (Tag::Inferred, "swift-type")
                    };
                    return bound(row, tag, strategy, false);
                }
                // `this.constructor` is the class itself, not a method of it.
                if parts[1] == "constructor" && matches!(facts.tag.as_str(), "JS" | "JSX" | "TS" | "TSX") {
                    if let Some(row) = self.index.top_level(file, hash(class)) {
                        return bound(row, Tag::Extracted, "this-constructor", false);
                    }
                }
                // In Solidity `self` is not a keyword and is the standard
                // parameter name in library functions, so `self.f()` may call
                // a `using ... for ...` attached function.
                if facts.tag == "SOL" {
                    let var_class = self.type_of(file, facts, "self");
                    return self.attached(file, facts, var_class.as_deref(), parts[1]);
                }
                return Outcome::Unknown;
            }
            // `this.m()` in a static block has no class frame of its own:
            // the only member of that name in the file is still the one.
            if parts.len() == 2 {
                if let Some(row) = self.unique_member(file, parts[1]) {
                    return bound(row, Tag::Inferred, "this-member", false);
                }
                if facts.tag == "M" {
                    if let Some((_, folder_class)) = Self::matlab_class_folder(&self.index.paths[file as usize]) {
                        let folder_class = folder_class.to_string();
                        if let Some(row) = self.method(file, &folder_class, parts[1], 0) {
                            return bound(row, Tag::Inferred, "same-class", false);
                        }
                    }
                }
            }
            if parts.len() == 3 {
                let var = format!("self.{}", parts[1]);
                if let Some((row, strategy)) = self.typed_method(file, facts, class, &var, parts[2]) {
                    return bound(row, Tag::Inferred, strategy, false);
                }
            }
            if facts.tag == "SWIFT" && parts.len() >= 3 && !class.is_empty() {
                if let Some(row) = self.swift_chain_from(file, facts, class, &parts[1..]) {
                    return self.accessor(file, row, Tag::Inferred, "typed-variable", false);
                }
            }
            if facts.tag == "DART" && parts.len() >= 3 && !class.is_empty() {
                if let Some(row) = self.dart_chain_from(file, facts, file, class, &parts[1..]) {
                    return self.accessor(file, row, Tag::Inferred, "typed-variable", false);
                }
            }
            if facts.tag == "SOL" && parts.len() > 1 {
                let var_class = (parts.len() == 2).then(|| self.type_of(file, facts, "self")).flatten();
                return self.attached(file, facts, var_class.as_deref(), parts[parts.len() - 1]);
            }
            return Outcome::Unknown;
        }
        if parts.len() == 1 && scope.members && !class.is_empty() {
            if let Some(row) = self.method(file, class, parts[0], 0) {
                let (tag, strategy) = if row.file == file {
                    (Tag::Extracted, "same-class")
                } else if facts.tag == "VB" {
                    (Tag::Inferred, "vb-type")
                } else if matches!(facts.tag.as_str(), "DART" | "D" | "RB" | "CR" | "M") {
                    (Tag::Inferred, "same-class")
                } else {
                    (Tag::Inferred, "swift-type")
                };
                return bound(row, tag, strategy, false);
            }
        }
        if parts.len() == 1 {
            if let Some(row) = self.index.top_level(file, hash(parts[0])) {
                if row.kind == KIND_CLASS {
                    let (row, constructor) = self.construct(row, file, parts[0]);
                    return bound(row, Tag::Extracted, "same-file", constructor);
                }
                return bound(row, Tag::Extracted, "same-file", false);
            }
            // `FIFO` after `import static EvictionPolicy.*`, or `active` in a
            // switch over `State`: a bare name that is a member of a type in
            // this file names that member. One match only; two owners of one
            // name is not a fact the record decides.
            // In Ruby the receiver of a bare name is `self`: a method reaches
            // the members of another type only when that type builds on its own.
            // In Haskell the types of the values choose between the instances,
            // and a contract of Solidity reaches no other one by a bare name.
            // A function of Python reaches the members of a class, its own
            // included, only through a receiver.
            let apart = facts.tag == "HS" || facts.tag == "SOL" && !class.is_empty() || facts.tag == "PY" && self.in_function;
            let found = if apart { None } else { self.same_file_member(file, parts[0]) };
            let found = found.filter(|row| {
                if facts.tag != "RB" || class.is_empty() {
                    return true;
                }
                let owner = self.row_parts(row).map(|(owner, _)| owner);
                owner.is_some_and(|owner| self.source.bases_of(file, &owner).iter().any(|base| base == class))
            });
            if let Some(row) = found {
                return bound(row, Tag::Extracted, "same-file-member", false);
            }
        }
        // The longest import binding that prefixes the path wins.
        self.ensure_imports(file, facts);
        let mut best: Option<(&Import, usize)> = None;
        if let Some(indices) = self.import_index.as_ref().and_then(|(_, _, by_head, _)| by_head.get(parts[0])) {
            for &idx in indices {
                let import = &facts.imports[idx];
                let elm_op = facts.tag == "ELM" && is_elm_operator(&import.alias);
                let width = if elm_op { 1 } else { import.alias.split('.').count() };
                let matches = if elm_op {
                    import.alias == parts[0]
                } else {
                    import.alias.split('.').zip(&parts).all(|(left, right)| left == *right)
                };
                if width <= parts.len()
                    && !(facts.tag == "ELM" && import.name.is_empty() && width == parts.len())
                    && matches
                    && best.is_none_or(|(_, seen)| width > seen)
                {
                    best = Some((import, width));
                }
            }
        }
        if let Some((import, width)) = best {
            if let Some((row, constructor)) = self.through(import, &parts[width..], file, 0) {
                return bound(row, Tag::Extracted, "import", constructor);
            }
            // Several modules of Haskell or Elm can share one name:
            // `import A as M`, `import B as M`.
            let several = matches!(facts.tag.as_str(), "HS" | "ELM");
            let shared = facts.imports.iter().filter(|other| several && other.kind == IMPORT_MODULE && other.alias == import.alias);
            for other in shared {
                if let Some((row, constructor)) = self.through(other, &parts[width..], file, 0) {
                    return bound(row, Tag::Extracted, "import", constructor);
                }
            }
            if self.index.families[file as usize] == family("JAVA") && parts.len() == 2 {
                if let Some(row) = self.jvm_member(file, parts[0], parts[1]) {
                    return bound(row, Tag::Inferred, "jvm-type", false);
                }
            }
            if facts.tag == "VB" {
                let leaf = import.module.rsplit('.').next().unwrap_or("");
                if !leaf.is_empty() {
                    let leaf_hash = hash(leaf);
                    if self.index.class_in(file, leaf_hash) || self.vb_type_files(leaf_hash).is_some() {
                        if parts.len() == width + 1 {
                            if let Some(row) = self.method(file, leaf, parts[width], 0) {
                                if row.file == file || row.visibility == VIS_PUBLIC {
                                    return self.accessor(file, row, Tag::Inferred, "vb-import", parts[width] == "new");
                                }
                            }
                        } else if parts.len() == width {
                            if let Outcome::Bound(found) = self.vb_global(file, facts, leaf) {
                                return Outcome::Bound(found);
                            }
                        }
                    }
                }
            }
            if facts.tag == "DART" && parts.len() >= width + 2 {
                if let Some(row) = self.dart_chain(file, facts, class, &parts) {
                    return self.accessor(file, row, Tag::Inferred, "typed-variable", false);
                }
            }
            let mut canonical = import.module.trim_start_matches("./").replace('/', ".").replace("::", ".");
            if !import.name.is_empty() {
                canonical.push('.');
                canonical.push_str(&import.name);
            }
            for part in &parts[width..] {
                canonical.push('.');
                canonical.push_str(part);
            }
            return Outcome::External(canonical);
        }
        if parts.len() == 2 {
            if let Some((row, strategy)) = self.typed_method(file, facts, class, parts[0], parts[1]) {
                return self.accessor(file, row, Tag::Inferred, strategy, false);
            }
            if self.index.class_in(file, hash(parts[0])) || facts.tag == "AWK" {
                if let Some(row) = self.method(file, parts[0], parts[1], 0) {
                    let (tag, strategy) = if row.file == file {
                        (Tag::Extracted, "same-file")
                    } else if facts.tag == "VB" {
                        (Tag::Inferred, "vb-type")
                    } else if matches!(facts.tag.as_str(), "DART" | "D" | "RB" | "CR" | "M") {
                        (Tag::Inferred, "same-class")
                    } else {
                        (Tag::Inferred, "swift-type")
                    };
                    return self.accessor(file, row, tag, strategy, false);
                }
            } else if facts.tag == "SWIFT" {
                if let Some(row) = self.method(file, parts[0], parts[1], 0) {
                    return self.accessor(file, row, Tag::Inferred, "swift-type", false);
                }
            } else if facts.tag == "VB" {
                if self.vb_type_files(hash(parts[0])).is_some() {
                    if let Some(row) = self.method(file, parts[0], parts[1], 0) {
                        return self.accessor(file, row, Tag::Inferred, "vb-type", parts[1] == "new");
                    }
                }
            }
            if self.index.families[file as usize] == family("JAVA") {
                if let Some(row) = self.jvm_member(file, parts[0], parts[1]) {
                    return bound(row, Tag::Inferred, "jvm-type", false);
                }
            }
        }
        if facts.tag == "M" && parts.len() > 1 {
            if let Some((row, constructor)) = self.matlab_package(file, &parts) {
                return bound(row, Tag::Inferred, "package", constructor);
            }
            if parts.len() == 2 {
                if let Some((row, strategy)) = self.matlab_class_member(file, facts, parts[0], parts[1]) {
                    return bound(row, Tag::Inferred, strategy, false);
                }
            }
        }
        // Swift cross-file/inherited property receivers and multi-segment chains:
        // `Box.shared.open()`, `validators.write()`, `mutableState.data.append()`.
        if facts.tag == "SWIFT" && parts.len() >= 2 {
            if parts.len() == 3 {
                let var = format!("{}.{}", parts[0], parts[1]);
                if let Some((row, strategy)) = self.typed_method(file, facts, class, &var, parts[2]) {
                    return self.accessor(file, row, Tag::Inferred, strategy, false);
                }
            }
            if let Some(row) = self.swift_chain(file, facts, class, &parts) {
                return self.accessor(file, row, Tag::Inferred, "typed-variable", false);
            }
        }
        // Dart cross-file top-level vars/getters (`find.byType`, `paints.rrect`),
        // class fields, and multi-segment property chains (`tester.testTextInput.receiveAction`).
        if facts.tag == "DART" && parts.len() >= 2 {
            if let Some(row) = self.dart_chain(file, facts, class, &parts) {
                return self.accessor(file, row, Tag::Inferred, "typed-variable", false);
            }
        }
        // `Reader.new(io)`, or `new(io)` in a method of `Reader` itself: Crystal
        // and Ruby hand both to `initialize`. A `def self.new` was found above
        // for two-part names; check qualified `Mod::Reader.new` and imported types.
        if matches!(facts.tag.as_str(), "CR" | "RB") && parts.last() == Some(&"new") {
            let name = parts.iter().rev().nth(1).copied().filter(|name| *name != "self").unwrap_or(class);
            if parts.len() >= 3 && self.index.class_in(file, hash(name)) {
                if let Some(row) = self.method(file, name, "new", 0) {
                    let (tag, strategy) = if row.file == file { (Tag::Extracted, "same-file") } else { (Tag::Inferred, "same-class") };
                    return bound(row, tag, strategy, false);
                }
            }
            if let Some(row) = self.index.top_level(file, hash(name)).filter(|row| row.kind == KIND_CLASS) {
                let (row, constructor) = self.construct(row, file, name);
                return bound(row, Tag::Extracted, "same-file", constructor);
            }
            if !name.is_empty() {
                if let Some(owner) = self.ruby_type_owner(file, name) {
                    if let Some(row) = self.method(owner, name, "new", 0) {
                        return bound(row, Tag::Extracted, "star-import", false);
                    }
                    if let Some(row) = self.index.top_level(owner, hash(name)).filter(|row| row.kind == KIND_CLASS) {
                        let (row, constructor) = self.construct(row, owner, name);
                        return bound(row, Tag::Extracted, "star-import", constructor);
                    }
                }
            }
        }
        // Ruby and Crystal qualified constant calls (`Mod::Cls.method`) and
        // no-paren chained constructor calls (`Cls.new.method`, `Mod::Cls.new.method`).
        if matches!(facts.tag.as_str(), "RB" | "CR") && parts.len() >= 3 {
            let method_name = parts[parts.len() - 1];
            let prev = parts[parts.len() - 2];
            if prev == "new" {
                let cls = parts[parts.len() - 3];
                if cls.starts_with(|c: char| c.is_ascii_uppercase()) {
                    let owner = if self.index.class_in(file, hash(cls)) {
                        Some(file)
                    } else {
                        self.ruby_type_owner(file, cls)
                    };
                    if let Some(owner) = owner {
                        if let Some(row) = self.method(owner, cls, method_name, 0) {
                            return bound(row, Tag::Inferred, "receiver-call", false);
                        }
                    }
                }
            } else if prev.starts_with(|c: char| c.is_ascii_uppercase()) {
                if self.index.class_in(file, hash(prev)) {
                    if let Some(row) = self.method(file, prev, method_name, 0) {
                        let (tag, strategy) = if row.file == file {
                            (Tag::Extracted, "same-file")
                        } else {
                            (Tag::Inferred, "same-class")
                        };
                        return self.accessor(file, row, tag, strategy, false);
                    }
                } else if let Some(owner) = self.ruby_type_owner(file, prev) {
                    if let Some(row) = self.method(owner, prev, method_name, 0) {
                        return self.accessor(file, row, Tag::Extracted, "star-import", false);
                    }
                }
            }
        }
        // `a.run(b)` is `run(a, b)` in Nim: what follows the dot is a procedure
        // of this file or of one it imports, whatever type `a` has.
        let called = parts.len() > 1 && facts.tag == "NIM";
        if called {
            parts.drain(..parts.len() - 1);
            if NIM_SYSTEM.contains(&parts[0]) {
                return Outcome::Unknown;
            }
            if let Some(row) = self.index.top_level(file, hash(parts[0])).filter(|row| row.kind == KIND_FUNCTION) {
                return bound(row, Tag::Inferred, "same-file", false);
            }
        }
        let tag = if called { Tag::Inferred } else { Tag::Extracted };
        self.ensure_imports(file, facts);
        let star_idxs: Vec<usize> = self
            .import_index
            .as_ref()
            .filter(|(_, _, _, stars)| !stars.is_empty() && (self.holders(parts[0]).is_some() || (facts.tag == "ML" && stars.iter().any(|&i| facts.imports[i].module.contains('.')))))
            .map(|(_, _, _, stars)| stars.clone())
            .unwrap_or_default();
        if !star_idxs.is_empty() {
            let mut star_hits: Vec<(Row, bool)> = Vec::new();
            for idx in star_idxs {
                let import = &facts.imports[idx];
                if self.import_hides(import, parts[0]) {
                    continue;
                }
                if facts.tag == "ML" {
                    if let Some((target, sub)) = self.ocaml_module_target(&import.module, file) {
                        let hit = if sub.is_empty() {
                            self.in_file(target, &parts, 0, Some(file))
                        } else {
                            let mut sub_parts: Vec<&str> = sub.split('.').collect();
                            sub_parts.extend_from_slice(&parts);
                            self.in_file(target, &sub_parts, 0, Some(file))
                        };
                        if let Some((row, constructor)) = hit {
                            if !star_hits.iter().any(|(seen, _)| seen.file == row.file && seen.name == row.name) {
                                star_hits.push((row, constructor));
                            }
                        }
                    }
                } else if let Some(target) = self.module_file(&import.module, file) {
                    if let Some((row, constructor)) = self.in_file(target, &parts, 0, Some(file)) {
                        if !star_hits.iter().any(|(seen, _)| seen.file == row.file && seen.name == row.name) {
                            star_hits.push((row, constructor));
                        }
                    }
                }
            }
            match star_hits.as_slice() {
                [(row, constructor)] => return bound(*row, tag, "star-import", *constructor),
                // Two globs name the same path: do not pick one.
                [_, _, ..] if called || [family("RS"), family("HS"), family("ELM")].contains(&self.index.families[file as usize]) => return Outcome::Unknown,
                [first, ..] => return bound(first.0, tag, "star-import", first.1),
                [] => {}
            }
        }
        // A method defined in an object literal or assigned onto an object or
        // prototype is a member declaration like a class method. The call may
        // spell the whole path (`$.fn.m`) or only its tail (`obj.m`), so try
        // the path itself and then the one member of that name in the file.
        if parts.len() >= 2 {
            if let Some(row) = self.member_call(file, path) {
                return self.accessor(file, row, Tag::Extracted, "member", false);
            }
            if self.index.families[file as usize] == 2 {
                if let Some(row) = self.index.top_level(file, hash(path)) {
                    return self.accessor(file, row, Tag::Extracted, "member-path", false);
                }
                // The owner is unknown: keep a same-named accessor reachable,
                // but only weakly - this is a reference, never a call.
                if let Some(row) = self.unique_member(file, parts[parts.len() - 1]).filter(|row| row.owner != 0) {
                    return Outcome::Bound(Bound { row, tag: Tag::Inferred, strategy: "weak-member", constructor: false });
                }
            }
        }
        if parts.len() == 1 && facts.tag == "VB" {
            return self.vb_global(file, facts, parts[0]);
        }
        if parts.len() == 1 && scope.globals {
            if facts.tag == "SWIFT" {
                return self.swift_global(file, parts[0]);
            }
            if facts.tag == "M" {
                if let Some(row) = self.matlab_private_function(file, parts[0]) {
                    return bound(row, Tag::Inferred, "same-directory", row.kind == KIND_CLASS);
                }
            }
            return self.global(file, parts[0], facts.tag == "M");
        }
        if facts.tag == "SOL" {
            if let Some((owner, name)) = self.nameable(file, parts[0]).filter(|(owner, _)| *owner != file) {
                let path: Vec<&str> = std::iter::once(name.as_str()).chain(parts[1..].iter().copied()).collect();
                if let Some((row, constructor)) = self.in_file(owner, &path, 0, Some(file)) {
                    return bound(row, tag, "star-import", constructor);
                }
            }
        }
        if parts.len() > 1 && facts.tag == "SOL" && parts[0] != "abi" {
            let class = (parts.len() == 2).then(|| self.type_of(file, facts, parts[0])).flatten();
            return self.attached(file, facts, class.as_deref(), parts[parts.len() - 1]);
        }
        if facts.tag == "ELM" {
            if let Some((row, constructor, strategy)) = self.elm_default_import(file, &parts) {
                return bound(row, Tag::Extracted, strategy, constructor);
            }
        }
        if facts.tag == "ML" {
            if parts.len() >= 2 && parts[0].as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                if parts[0] == "Stdlib" && parts.len() >= 3 {
                    if let Some(target) = self.module_file(parts[1], file) {
                        if let Some((row, constructor)) = self.in_file(target, &parts[2..], 0, None) {
                            return bound(row, Tag::Extracted, "import", constructor);
                        }
                    }
                }
                if let Some(target) = self.module_file(parts[0], file) {
                    if let Some((row, constructor)) = self.in_file(target, &parts[1..], 0, None) {
                        return bound(row, Tag::Extracted, "import", constructor);
                    }
                }
            } else if parts.len() == 1 && self.holders(parts[0]).is_some() {
                if let Some(stdlib) = self.module_file("Stdlib", file) {
                    if let Some((row, constructor)) = self.in_file(stdlib, &parts, 0, Some(file)) {
                        return bound(row, Tag::Extracted, "star-import", constructor);
                    }
                }
            }
        }
        if facts.tag == "CLJ" && parts.len() == 1 && self.holders(parts[0]).is_some() {
            let core_ns = if self.index.paths[file as usize].ends_with(".cljs") {
                "cljs.core"
            } else {
                "clojure.core"
            };
            let excluded = facts.imports.iter().any(|im| {
                im.kind == crate::facts::IMPORT_HIDE
                    && (im.module == core_ns || im.module == "clojure.core")
                    && im.name == parts[0]
            });
            if !excluded {
                if let Some(core_file) = self.clojure_module_file(core_ns, file) {
                    if let Some((row, constructor)) = self.in_file(core_file, &parts, 0, Some(file)) {
                        return bound(row, Tag::Extracted, "star-import", constructor);
                    }
                }
            }
        }
        Outcome::Unknown
    }
}

/// What Nim's `system` defines for strings, sequences, sets and files: every
/// file has it, so a procedure of that name in the tree need not be meant.
const NIM_SYSTEM: &[&str] = &[
    "add", "card", "close", "contains", "dec", "del", "delete", "excl", "find", "high", "inc", "incl", "insert", "items", "len", "low",
    "new", "pairs", "pop", "readLine", "repr", "setLen", "substr", "write", "writeLine",
];

/// Where an import statement points, for the `imports` section.
pub fn import_target<S: ImportSource>(resolver: &mut Resolver<'_, S>, import: &Import, file: u32) -> Option<String> {
    import_file(resolver, import, file).map(|target| resolver.index.paths[target as usize].clone())
}

/// The file an import statement points to.
pub fn import_file<S: ImportSource>(resolver: &mut Resolver<'_, S>, import: &Import, file: u32) -> Option<u32> {
    if resolver.index.families[file as usize] == family("PHP") {
        return resolver.php_import(import, file);
    }
    if resolver.is_scala_file(file) {
        return resolver.scala_import_file(import, file);
    }
    resolver.module_file(&import.module, file)
}

/// A small read-through cache so a barrel file is decoded once per run of files.
pub struct Cached<T> {
    pub entries: HashMap<u32, Rc<T>>,
    limit: usize,
}

impl<T> Cached<T> {
    pub fn new(limit: usize) -> Self {
        Cached { entries: HashMap::new(), limit }
    }

    pub fn get_or(&mut self, key: u32, load: impl FnOnce() -> T) -> Rc<T> {
        if self.entries.len() >= self.limit && !self.entries.contains_key(&key) {
            self.entries.clear();
        }
        self.entries.entry(key).or_insert_with(|| Rc::new(load())).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves the imports of a tree and counts how often it is asked for them.
    struct Counted {
        tree: Vec<Facts>,
        links: Rc<Links>,
        asked: usize,
    }

    impl ImportSource for Counted {
        fn imports_of(&mut self, file: u32) -> Rc<Vec<Import>> {
            self.asked += 1;
            Rc::new(self.tree[file as usize].imports.clone())
        }

        fn bases_of(&mut self, _: u32, _: &str) -> Vec<String> {
            Vec::new()
        }

        fn vars_of(&mut self, file: u32) -> Rc<Vec<(String, String)>> {
            Rc::new(self.tree[file as usize].vars.clone())
        }

        fn links(&self) -> Rc<Links> {
            self.links.clone()
        }
    }

    /// 200 modules, each of which declares `f` and its number and requires the
    /// five after it. The last one also declares `last`, for itself only.
    fn requires() -> (Index, Counted) {
        let count = 200;
        let mut index = Index::default();
        let mut tree = Vec::new();
        for file in 0..count {
            let mut facts = Facts { tag: "JS".into(), ..Facts::default() };
            let mut declare = |name: String, visibility: u8| {
                facts.symbols.push(Symbol { key: name.clone(), name, kind: KIND_FUNCTION, visibility, ..Symbol::default() });
            };
            declare(format!("f{file}"), VIS_PUBLIC);
            if file + 1 == count {
                declare("last".into(), crate::facts::VIS_PRIVATE);
            }
            let next = (file + 1..count).take(5);
            facts.imports = next.map(|to| Import { module: format!("./m{to}"), kind: IMPORT_STAR, ..Import::default() }).collect();
            index.add_file(&format!("m{file}.js"), &facts);
            tree.push(facts);
        }
        index.seal();
        (index, Counted { tree, links: Rc::default(), asked: 0 })
    }

    fn call(index: &Index, source: &mut Counted, file: u32, name: &str) -> Option<(String, &'static str)> {
        let facts = source.tree[file as usize].clone();
        match Resolver::new(index, source).call_at(name, &Symbol::default(), 0, file, &facts, Scope::default()) {
            Outcome::Bound(bound) => Some((index.id(&bound.row), bound.strategy)),
            _ => None,
        }
    }

    #[test]
    fn a_name_is_found_through_the_requires_of_a_require() {
        let (index, mut source) = requires();
        for (name, target) in [("f1", "m1.js:f1"), ("f17", "m17.js:f17"), ("f45", "m45.js:f45")] {
            assert_eq!(call(&index, &mut source, 0, name), Some((target.into(), "star-import")), "{name}");
        }
        assert_eq!(call(&index, &mut source, 0, "f46"), None, "past the longest chain that is followed");
        assert_eq!(call(&index, &mut source, 190, "last"), None, "what a module keeps to itself");
    }

    #[test]
    fn a_tree_of_requires_is_read_once_and_not_for_each_name() {
        let (index, mut source) = requires();
        // Two names that no module has, one that its module keeps to itself and
        // one of a module that none of these requires.
        for file in 1..199 {
            for name in ["missing", "gone", "last", "f0"] {
                assert_eq!(call(&index, &mut source, file, name), None, "{name} in {file}");
            }
        }
        assert!(source.asked <= 200, "the imports of 200 files were read {} times", source.asked);
    }

    /// `barrel.js` hands on what `a.js` declares, where `kept` is private, and
    /// each user imports both names from it.
    fn barrel(users: u32) -> (Index, Counted) {
        let import = |module: &str, name: &str, kind: u8| Import { module: module.into(), name: name.into(), alias: name.into(), kind, ..Import::default() };
        let symbol = |name: &str, visibility: u8| Symbol { key: name.into(), name: name.into(), kind: KIND_FUNCTION, visibility, ..Symbol::default() };
        let mut a = Facts { tag: "JS".into(), ..Facts::default() };
        a.symbols = vec![symbol("shown", VIS_PUBLIC), symbol("kept", crate::facts::VIS_PRIVATE)];
        let mut hub = Facts { tag: "JS".into(), ..Facts::default() };
        hub.imports = vec![Import { module: "./a".into(), kind: IMPORT_STAR, ..Import::default() }];
        let mut tree = vec![("a.js".to_string(), a), ("barrel.js".to_string(), hub)];
        for user in 0..users {
            let mut facts = Facts { tag: "JS".into(), ..Facts::default() };
            facts.imports = ["shown", "kept", "gone"].map(|name| import("./barrel", name, 0)).into();
            tree.push((format!("user{user}.js"), facts));
        }
        let mut index = Index::default();
        for (path, facts) in &tree {
            index.add_file(path, facts);
        }
        index.seal();
        (index, Counted { tree: tree.into_iter().map(|file| file.1).collect(), links: Rc::default(), asked: 0 })
    }

    #[test]
    fn what_a_search_finds_does_not_depend_on_who_searched_before() {
        let names = ["shown", "kept", "gone", "a.shown", "shown"];
        let (index, mut source) = barrel(6);
        for user in 2..8 {
            for at in 0..names.len() {
                let name = names[(at + user as usize) % names.len()];
                let shared = call(&index, &mut source, user, name);
                let (_, mut alone) = barrel(6);
                assert_eq!(shared, call(&index, &mut alone, user, name), "{name} in user {user}");
            }
        }
        assert_eq!(call(&index, &mut source, 2, "shown").map(|found| found.0), Some("a.js:shown".into()));
        assert_eq!(call(&index, &mut source, 2, "kept"), None, "a glob does not hand on what is private");
    }

    #[test]
    fn files_that_import_one_name_from_a_barrel_search_it_once() {
        let (index, mut source) = barrel(50);
        call(&index, &mut source, 2, "shown");
        let asked = source.asked;
        for user in 3..52 {
            assert!(call(&index, &mut source, user, "shown").is_some());
        }
        assert_eq!(source.links.searches.borrow().len(), 1);
        assert_eq!(source.asked, asked, "the barrel was read again");
    }

    #[test]
    fn events_are_read_for_the_calls_they_hold() {
        // `A().run()`, as a statement and as what is returned.
        let events = r#"["e",3,["c",1,["c",0]]], ["r",4,["c",1,["c",0]]]"#;
        assert_eq!(receiver_calls(events), [None, Some(0)]);
        assert_eq!(returns_of(events), [Some(1)]);
        let calls = r#"["e",3,["c",1,0,[["n","A"]]]],["c",0,0,[]]"#;
        assert_eq!(call_arities(calls), [Some(0), Some(1)]);
        assert!(call_arities("").is_empty());
        assert_eq!(receiver_calls(r#"["\u0063",1,["c",0]]"#), [None, Some(0)], "an escaped tag");
        assert_eq!(receiver_calls(r#"["cc",1,["c",0]],["",2],["ç",3]"#), [None], "other strings are no tags");
        for broken in ["", " ", "1,", "1]", r#"["c",1"#, r#"["c",1]]"#, r#"["c",1.5]"#, r#"["c",-1]"#, r#"["c",1,"a"#, "[,]"] {
            assert!(receiver_calls(broken).is_empty(), "{broken}");
        }
    }

    #[test]
    fn js_bare_subpath_node_protocol_and_node_modules_resolve() {
        let sym = |name: &str| Symbol {
            key: name.into(),
            name: name.into(),
            kind: KIND_FUNCTION,
            visibility: VIS_PUBLIC,
            ..Symbol::default()
        };
        let imp = |module: &str, name: &str| Import {
            module: module.into(),
            name: name.into(),
            alias: name.into(),
            kind: 0,
            ..Import::default()
        };

        let mut buf_pub = Facts { tag: "JS".into(), ..Facts::default() };
        buf_pub.symbols = vec![sym("alloc")];
        let mut buf_int = Facts { tag: "JS".into(), ..Facts::default() };
        buf_int.symbols = vec![sym("alloc")];
        let mut fs_prom = Facts { tag: "JS".into(), ..Facts::default() };
        fs_prom.symbols = vec![sym("readFile")];
        let mut url_mod = Facts { tag: "JS".into(), ..Facts::default() };
        url_mod.symbols = vec![sym("fileURLToPath")];
        let mut nm_mod = Facts { tag: "JS".into(), ..Facts::default() };
        nm_mod.symbols = vec![sym("helper")];

        let mut boot = Facts { tag: "JS".into(), ..Facts::default() };
        boot.imports = vec![imp("buffer", "alloc"), imp("fs/promises", "readFile")];
        let mut cfg = Facts { tag: "JS".into(), ..Facts::default() };
        cfg.imports = vec![imp("node:url", "fileURLToPath")];
        let mut app = Facts { tag: "JS".into(), ..Facts::default() };
        app.imports = vec![imp("tiny", "helper")];

        let tree = vec![
            ("pkg/lib/buffer.js".to_string(), buf_pub),
            ("pkg/lib/internal/buffer.js".to_string(), buf_int),
            ("pkg/lib/fs/promises.js".to_string(), fs_prom),
            ("pkg/lib/url.js".to_string(), url_mod),
            ("pkg/node_modules/tiny/index.js".to_string(), nm_mod),
            ("pkg/lib/internal/bootstrap/node.js".to_string(), boot),
            ("pkg/eslint.config.mjs".to_string(), cfg),
            ("pkg/src/app/main.js".to_string(), app),
        ];
        let mut index = Index::default();
        for (path, facts) in &tree {
            index.add_file(path, facts);
        }
        index.seal();
        let mut source = Counted {
            tree: tree.into_iter().map(|file| file.1).collect(),
            links: Rc::default(),
            asked: 0,
        };

        // Ancestor lib/ root disambiguates `buffer` from `internal/buffer.js`
        assert_eq!(
            call(&index, &mut source, 5, "alloc"),
            Some(("pkg/lib/buffer.js:alloc".into(), "import"))
        );
        // Subpath `fs/promises` resolves under ancestor `lib/`
        assert_eq!(
            call(&index, &mut source, 5, "readFile"),
            Some(("pkg/lib/fs/promises.js:readFile".into(), "import"))
        );
        // `node:` protocol prefix strips cleanly and resolves under `pkg/lib/`
        assert_eq!(
            call(&index, &mut source, 6, "fileURLToPath"),
            Some(("pkg/lib/url.js:fileURLToPath".into(), "import"))
        );
        // Ancestor `node_modules/` package resolves via `index.js`
        assert_eq!(
            call(&index, &mut source, 7, "helper"),
            Some(("pkg/node_modules/tiny/index.js:helper".into(), "import"))
        );
    }

    #[test]
    fn ts_esm_js_extension_remapping_and_scoped_monorepo_packages_resolve() {
        let sym = |name: &str| Symbol {
            key: name.into(),
            name: name.into(),
            kind: KIND_FUNCTION,
            visibility: VIS_PUBLIC,
            ..Symbol::default()
        };
        let imp = |module: &str, name: &str| Import {
            module: module.into(),
            name: name.into(),
            alias: name.into(),
            kind: 0,
            ..Import::default()
        };

        let mut shared_ts = Facts { tag: "TS".into(), ..Facts::default() };
        shared_ts.symbols = vec![sym("isUndefined")];
        let mut widget_tsx = Facts { tag: "TS".into(), ..Facts::default() };
        widget_tsx.symbols = vec![sym("renderWidget")];
        let mut esm_mts = Facts { tag: "TS".into(), ..Facts::default() };
        esm_mts.symbols = vec![sym("loadConfig")];
        let mut cjs_cts = Facts { tag: "TS".into(), ..Facts::default() };
        cjs_cts.symbols = vec![sym("parseLegacy")];
        let mut types_dts = Facts { tag: "TS".into(), ..Facts::default() };
        types_dts.symbols = vec![sym("createToken")];
        let mut literal_js = Facts { tag: "JS".into(), ..Facts::default() };
        literal_js.symbols = vec![sym("pickMe")];
        let mut shadowed_ts = Facts { tag: "TS".into(), ..Facts::default() };
        shadowed_ts.symbols = vec![sym("pickMe")];
        let mut common_idx = Facts { tag: "TS".into(), ..Facts::default() };
        common_idx.symbols = vec![sym("Injectable")];
        let mut common_int = Facts { tag: "TS".into(), ..Facts::default() };
        common_int.symbols = vec![sym("internalHelper")];
        let mut ui_src_idx = Facts { tag: "TS".into(), ..Facts::default() };
        ui_src_idx.symbols = vec![sym("Button")];
        let mut ui_src_sub = Facts { tag: "TS".into(), ..Facts::default() };
        ui_src_sub.symbols = vec![sym("Badge")];

        let mut consumer = Facts { tag: "TS".into(), ..Facts::default() };
        consumer.imports = vec![
            imp("../common/utils/shared.utils.js", "isUndefined"),
            imp("./widget.jsx", "renderWidget"),
            imp("./config.mjs", "loadConfig"),
            imp("./legacy.cjs", "parseLegacy"),
            imp("./tokens.js", "createToken"),
            imp("./both.js", "pickMe"),
            imp("@acme/common", "Injectable"),
            imp("@acme/common/internal", "internalHelper"),
            imp("@acme/common/utils/shared.utils.js", "isUndefined"),
            imp("@acme/ui", "Button"),
            imp("@acme/ui/badge.jsx", "Badge"),
        ];

        let tree = vec![
            ("repo/packages/common/utils/shared.utils.ts".to_string(), shared_ts),
            ("repo/packages/core/widget.tsx".to_string(), widget_tsx),
            ("repo/packages/core/config.mts".to_string(), esm_mts),
            ("repo/packages/core/legacy.cts".to_string(), cjs_cts),
            ("repo/packages/core/tokens.d.ts".to_string(), types_dts),
            ("repo/packages/core/both.js".to_string(), literal_js),
            ("repo/packages/core/both.ts".to_string(), shadowed_ts),
            ("repo/packages/common/index.ts".to_string(), common_idx),
            ("repo/packages/common/internal.ts".to_string(), common_int),
            ("repo/packages/ui/src/index.ts".to_string(), ui_src_idx),
            ("repo/packages/ui/src/badge.tsx".to_string(), ui_src_sub),
            ("repo/packages/core/app.ts".to_string(), consumer),
        ];
        let mut index = Index::default();
        for (path, facts) in &tree {
            index.add_file(path, facts);
        }
        index.seal();
        let mut source = Counted {
            tree: tree.into_iter().map(|file| file.1).collect(),
            links: Rc::default(),
            asked: 0,
        };

        let consumer_id = 11;
        // Relative .js -> .ts
        assert_eq!(
            call(&index, &mut source, consumer_id, "isUndefined"),
            Some(("repo/packages/common/utils/shared.utils.ts:isUndefined".into(), "import"))
        );
        // Relative .jsx -> .tsx
        assert_eq!(
            call(&index, &mut source, consumer_id, "renderWidget"),
            Some(("repo/packages/core/widget.tsx:renderWidget".into(), "import"))
        );
        // Relative .mjs -> .mts
        assert_eq!(
            call(&index, &mut source, consumer_id, "loadConfig"),
            Some(("repo/packages/core/config.mts:loadConfig".into(), "import"))
        );
        // Relative .cjs -> .cts
        assert_eq!(
            call(&index, &mut source, consumer_id, "parseLegacy"),
            Some(("repo/packages/core/legacy.cts:parseLegacy".into(), "import"))
        );
        // Relative .js -> .d.ts fallback
        assert_eq!(
            call(&index, &mut source, consumer_id, "createToken"),
            Some(("repo/packages/core/tokens.d.ts:createToken".into(), "import"))
        );
        // Exact literal .js wins over .ts when both exist
        assert_eq!(
            call(&index, &mut source, consumer_id, "pickMe"),
            Some(("repo/packages/core/both.js:pickMe".into(), "import"))
        );
        // Scoped monorepo package root & subpath
        assert_eq!(
            call(&index, &mut source, consumer_id, "Injectable"),
            Some(("repo/packages/common/index.ts:Injectable".into(), "import"))
        );
        assert_eq!(
            call(&index, &mut source, consumer_id, "internalHelper"),
            Some(("repo/packages/common/internal.ts:internalHelper".into(), "import"))
        );
        // Scoped monorepo package with `packages/<pkg>/src/` layout + `.jsx` -> `.tsx`
        assert_eq!(
            call(&index, &mut source, consumer_id, "Button"),
            Some(("repo/packages/ui/src/index.ts:Button".into(), "import"))
        );
        assert_eq!(
            call(&index, &mut source, consumer_id, "Badge"),
            Some(("repo/packages/ui/src/badge.tsx:Badge".into(), "import"))
        );
    }
}

#[inline]
fn is_elm_operator(text: &str) -> bool {
    text.bytes().next().is_some_and(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
}
