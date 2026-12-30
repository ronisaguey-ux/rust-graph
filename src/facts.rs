//! What one file says about itself. A record depends only on that file's bytes,
//! which is what makes the SHA-256 cache sound: a change elsewhere re-resolves a
//! file's calls but never re-parses it.

pub const KIND_MODULE: u8 = 0;
pub const KIND_FUNCTION: u8 = 1;
pub const KIND_CLASS: u8 = 2;

/// How far a declaration reaches outside its own file. The default is
/// private: a fact layer that says nothing about visibility must never turn a
/// dead symbol into a live one.
pub const VIS_PRIVATE: u8 = 0;
pub const VIS_PROTECTED: u8 = 1;
pub const VIS_PUBLIC: u8 = 2;

/// A dynamic member access: the reader saw `obj.name`, but `obj`'s type is
/// what decides which declaration it names.
pub const ATTR_READ: u8 = 0;
pub const ATTR_WRITE: u8 = 1;
pub const ATTR_DELETE: u8 = 2;

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Attr {
    /// Index into the same file's `Facts::symbols`: who performs the access.
    pub caller: u32,
    /// The receiver's type when the reader knows it, else empty.
    pub owner: String,
    pub name: String,
    pub mode: u8,
    pub line: u32,
}

pub const IMPORT_MODULE: u8 = 0;
pub const IMPORT_STAR: u8 = 1;
/// A name that a Haskell `hiding` list leaves out of its import.
pub const IMPORT_HIDE: u8 = 2;

#[derive(Default, Debug, Clone)]
pub struct Import {
    pub line: u32,
    /// As written: `app.db`, `./db`, `run.h`, `..pkg`.
    pub module: String,
    /// The member taken from it, if any.
    pub name: String,
    /// The local name. May be dotted: `import a.b` binds `a.b`.
    pub alias: String,
    pub kind: u8,
}

#[derive(Default, Debug, Clone)]
pub struct Call {
    pub path: String,
    pub line: u32,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// Coroner's structural metrics for one symbol (Coroner PRD section 3).
pub struct StructureMetrics {
    /// Lines the definition spans, end inclusive.
    pub loc: u32,
    /// Decision points: cyclomatic complexity is this plus one.
    pub branch_count: u32,
    /// Deepest block nesting inside the definition; its own body is 1.
    pub max_nesting_depth: u32,
    pub param_count: u32,
    /// The body is a single call handing the parameters through unchanged.
    pub is_forwarding_wrapper: bool,
    /// `(first line, last line)` of every catch/except/rescue with an empty body.
    pub empty_catch_spans: Vec<(u32, u32)>,
    /// Parameters whose default value is a mutable literal (`x=[]`, `x={}`).
    pub mutable_default_params: Vec<String>,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// Lines with a comment and nothing else, lines with code, and how much of a
/// comment's vocabulary the code beside it uses.
pub struct CommentMetrics {
    /// Lines whose only content is a comment.
    pub comment_lines: u32,
    /// Lines with code (a trailing comment does not make a line a comment).
    pub code_lines: u32,
    /// Comment identifiers also written in code within three lines, 0..=1.
    pub identifier_overlap: f32,
}

#[cfg(feature = "coroner-facts")]
pub const RESOURCE_OPEN: u8 = 0;
#[cfg(feature = "coroner-facts")]
pub const RESOURCE_CLOSE: u8 = 1;
#[cfg(feature = "coroner-facts")]
pub const RESOURCE_LOCK: u8 = 2;
#[cfg(feature = "coroner-facts")]
pub const RESOURCE_UNLOCK: u8 = 3;

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// One resource event, in source order. The language table decides which
/// callee names are which; the fact is the event, never the pairing.
pub struct ResourceEvent {
    pub line: u32,
    /// `RESOURCE_OPEN`, `RESOURCE_CLOSE`, `RESOURCE_LOCK` or `RESOURCE_UNLOCK`.
    pub event: u8,
    /// The callee as written, last segment only: `open`, `Close`, `lock`.
    pub name: String,
    /// The close is the end of a scope (`with`/`using`), not a call.
    pub scoped: bool,
}

#[cfg(feature = "coroner-facts")]
impl ResourceEvent {
    pub fn kind(&self) -> &'static str {
        match self.event {
            RESOURCE_OPEN => "open",
            RESOURCE_CLOSE => "close",
            RESOURCE_LOCK => "lock",
            _ => "unlock",
        }
    }
}

#[cfg(feature = "coroner-facts")]
pub const BINDING_PARAM: u8 = 0;
#[cfg(feature = "coroner-facts")]
pub const BINDING_LOCAL: u8 = 1;

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// One local binding: a parameter, an assignment target, a catch variable.
pub struct Binding {
    pub name: String,
    /// `BINDING_PARAM` or `BINDING_LOCAL`.
    pub kind: u8,
    pub line: u32,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// What one function's names do: where they bind, how often they are read and
/// written, which binding shadows which, and the calls whose value is dropped.
pub struct ScopeRefs {
    /// Every binding, in source order.
    pub bindings: Vec<Binding>,
    /// Reads per name, sorted by name.
    pub reads: Vec<(String, u32)>,
    /// Writes per name, sorted by name.
    pub writes: Vec<(String, u32)>,
    /// `(name, line, line of the binding it shadows)`.
    pub shadowed: Vec<(String, u32, u32)>,
    /// Calls in statement position, so their return value is discarded:
    /// `(line, start byte, end byte)`.
    pub discarded_calls: Vec<(u32, u32, u32)>,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// What one function's control flow says: where it can stop, what that makes
/// unreachable, and which conditions are constant.
pub struct CfgFacts {
    /// Terminator kinds in source order: `return`, `throw`, `break`,
    /// `continue`, `exit`, `goto`.
    pub terminators: Vec<String>,
    /// `(first line, last line, start byte, end byte)` of statements that
    /// follow a terminator in the same block.
    pub unreachable_spans: Vec<(u32, u32, u32, u32)>,
    /// Constant-false conditions: `(line, text, start byte, end byte)`.
    pub literal_folds: Vec<(u32, String, u32, u32)>,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// A canonical shape for one function: the tree with comments and whitespace
/// gone, identifiers replaced by first-occurrence placeholders and literals by
/// their type, hashed. Two functions with the same hash have the same shape.
pub struct NormalizedCst {
    /// FNV-1a over the canonical stream.
    pub hash: u64,
    /// Non-trivial nodes: grammar nodes and meaningful leaves, no layout.
    pub node_count: u32,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// Everything Coroner reads from one symbol. One field per fact extension, so
/// a later one is additive to the record and to the JSON row.
pub struct CoronerSymbol {
    pub structure: StructureMetrics,
    pub comments: CommentMetrics,
    pub resources: Vec<ResourceEvent>,
    pub scopes: ScopeRefs,
    pub cfg: CfgFacts,
    pub cst: NormalizedCst,
}

#[cfg(feature = "coroner-facts")]
#[derive(Default, Debug, Clone, PartialEq)]
/// Everything Coroner reads from one file: the per-file metrics and one entry
/// per `Facts::symbols` index (`None` where the symbol had no CST span).
pub struct CoronerFile {
    pub comments: CommentMetrics,
    pub symbols: Vec<Option<CoronerSymbol>>,
}

#[cfg(feature = "coroner-facts")]
impl CoronerFile {
    pub fn symbol(&self, index: usize) -> Option<&CoronerSymbol> {
        self.symbols.get(index).and_then(|entry| entry.as_ref())
    }
}

#[derive(Default, Debug, Clone)]
pub struct Symbol {
    /// Unique within the file; the id is `file:key`.
    pub key: String,
    pub name: String,
    pub owner: String,
    pub kind: u8,
    pub line: u32,
    pub end_line: u32,
    pub params: Vec<String>,
    pub bases: Vec<String>,
    /// `VIS_PRIVATE` (the default), `VIS_PROTECTED` or `VIS_PUBLIC`: whether
    /// the declaration is exported API of its package or module.
    pub visibility: u8,
    /// Decorators, annotations and attributes written on the declaration, in
    /// source order: `@app.route` is `app.route`. A framework reads these to
    /// register or invoke the symbol, so they are part of its identity.
    pub annotations: Vec<String>,
    /// JSON array elements, see README "flows". Calls are indexes into `calls`.
    pub events: String,
    pub calls: Vec<Call>,
}

#[derive(Default, Debug, Clone)]
pub struct Facts {
    pub tag: String,
    pub lines: u32,
    pub imports: Vec<Import>,
    /// Names the file exports through a table rather than a declaration:
    /// Python's `__all__`, CommonJS `module.exports = { … }`, and
    /// `export default { … }`. The line is where the name is written.
    pub exports: Vec<(String, u32)>,
    /// JavaScript: what the file exports of another module as its own. The
    /// module, and what is taken of it: one name (`exports.b = require('./a').b`),
    /// `*` for every name (`export * from './a'`), or nothing for the module
    /// itself (`module.exports = require('./a')`). A `require` the file only
    /// uses is not here, and its row in `imports` looks the same.
    pub reexports: Vec<(String, String)>,
    /// Member accesses whose target the resolver decides from the declared
    /// accessors.
    pub attrs: Vec<Attr>,
    pub symbols: Vec<Symbol>,
    /// Variables with a known class: `repo = new Repo()`.
    pub vars: Vec<(String, String)>,
    /// Coroner's additive facts. Present only in a `coroner-facts` build, and
    /// only on a record the CST path wrote: a lexer record has none.
    #[cfg(feature = "coroner-facts")]
    pub coroner: Option<Box<CoronerFile>>,
}

fn put_u32(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_str(out: &mut Vec<u8>, value: &str) {
    put_u32(out, value.len() as u32);
    out.extend_from_slice(value.as_bytes());
}

fn put_list(out: &mut Vec<u8>, values: &[String]) {
    put_u32(out, values.len() as u32);
    for value in values {
        put_str(out, value);
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, pos: 0 }
    }

    fn u32(&mut self) -> Option<u32> {
        let mut value = 0u32;
        let mut shift = 0;
        loop {
            let byte = *self.bytes.get(self.pos)?;
            self.pos += 1;
            value |= u32::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
            shift += 7;
            if shift > 28 {
                return None;
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let length = self.u32()? as usize;
        let slice = self.bytes.get(self.pos..self.pos + length)?;
        self.pos += length;
        String::from_utf8(slice.to_vec()).ok()
    }

    fn list(&mut self) -> Option<Vec<String>> {
        let count = self.u32()?;
        (0..count).map(|_| self.string()).collect()
    }
}

impl Facts {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1024);
        put_str(&mut out, &self.tag);
        put_u32(&mut out, self.lines);
        put_u32(&mut out, self.imports.len() as u32);
        for import in &self.imports {
            put_u32(&mut out, import.line);
            put_str(&mut out, &import.module);
            put_str(&mut out, &import.name);
            put_str(&mut out, &import.alias);
            out.push(import.kind);
        }
        put_u32(&mut out, self.vars.len() as u32);
        for (name, class) in &self.vars {
            put_str(&mut out, name);
            put_str(&mut out, class);
        }
        put_u32(&mut out, self.exports.len() as u32);
        for (name, line) in &self.exports {
            put_str(&mut out, name);
            put_u32(&mut out, *line);
        }
        put_u32(&mut out, self.reexports.len() as u32);
        for (module, name) in &self.reexports {
            put_str(&mut out, module);
            put_str(&mut out, name);
        }
        put_u32(&mut out, self.attrs.len() as u32);
        for attr in &self.attrs {
            put_u32(&mut out, attr.caller);
            put_str(&mut out, &attr.owner);
            put_str(&mut out, &attr.name);
            out.push(attr.mode);
            put_u32(&mut out, attr.line);
        }
        put_u32(&mut out, self.symbols.len() as u32);
        for symbol in &self.symbols {
            put_str(&mut out, &symbol.key);
            put_str(&mut out, &symbol.name);
            put_str(&mut out, &symbol.owner);
            out.push(symbol.kind);
            put_u32(&mut out, symbol.line);
            put_u32(&mut out, symbol.end_line);
            put_list(&mut out, &symbol.params);
            put_list(&mut out, &symbol.bases);
            out.push(symbol.visibility);
            put_list(&mut out, &symbol.annotations);
            put_str(&mut out, &symbol.events);
            put_u32(&mut out, symbol.calls.len() as u32);
            for call in &symbol.calls {
                put_str(&mut out, &call.path);
                put_u32(&mut out, call.line);
            }
        }
        #[cfg(feature = "coroner-facts")]
        {
            match &self.coroner {
                None => out.push(0),
                Some(coroner) => {
                    out.push(1);
                    coroner.encode(&mut out);
                }
            }
        }
        out
    }

    /// The imports alone. They stand at the head of a record, before the events
    /// that make it long: any part of it that holds them will do.
    pub fn decode_imports(bytes: &[u8]) -> Option<Vec<Import>> {
        Facts::decode_head(&mut Reader::new(bytes)).map(|facts| facts.imports)
    }

    fn decode_head(reader: &mut Reader) -> Option<Facts> {
        let mut facts = Facts { tag: reader.string()?, lines: reader.u32()?, ..Facts::default() };
        for _ in 0..reader.u32()? {
            let line = reader.u32()?;
            let module = reader.string()?;
            let name = reader.string()?;
            let alias = reader.string()?;
            let kind = *reader.bytes.get(reader.pos)?;
            reader.pos += 1;
            facts.imports.push(Import { line, module, name, alias, kind });
        }
        Some(facts)
    }

    pub fn decode(bytes: &[u8]) -> Option<Facts> {
        let mut reader = Reader::new(bytes);
        let mut facts = Facts::decode_head(&mut reader)?;
        for _ in 0..reader.u32()? {
            facts.vars.push((reader.string()?, reader.string()?));
        }
        for _ in 0..reader.u32()? {
            let name = reader.string()?;
            let line = reader.u32()?;
            facts.exports.push((name, line));
        }
        for _ in 0..reader.u32()? {
            facts.reexports.push((reader.string()?, reader.string()?));
        }
        for _ in 0..reader.u32()? {
            let caller = reader.u32()?;
            let owner = reader.string()?;
            let name = reader.string()?;
            let mode = *reader.bytes.get(reader.pos)?;
            reader.pos += 1;
            let line = reader.u32()?;
            facts.attrs.push(Attr { caller, owner, name, mode, line });
        }
        for _ in 0..reader.u32()? {
            let key = reader.string()?;
            let name = reader.string()?;
            let owner = reader.string()?;
            let kind = *reader.bytes.get(reader.pos)?;
            reader.pos += 1;
            let line = reader.u32()?;
            let end_line = reader.u32()?;
            let params = reader.list()?;
            let bases = reader.list()?;
            let visibility = *reader.bytes.get(reader.pos)?;
            reader.pos += 1;
            let annotations = reader.list()?;
            let events = reader.string()?;
            let mut calls = Vec::new();
            for _ in 0..reader.u32()? {
                calls.push(Call { path: reader.string()?, line: reader.u32()? });
            }
            facts.symbols.push(Symbol { key, name, owner, kind, line, end_line, params, bases, visibility, annotations, events, calls });
        }
        #[cfg(feature = "coroner-facts")]
        {
            facts.coroner = match *reader.bytes.get(reader.pos)? {
                0 => {
                    reader.pos += 1;
                    None
                }
                _ => {
                    reader.pos += 1;
                    Some(Box::new(CoronerFile::decode(&mut reader)?))
                }
            };
        }
        Some(facts)
    }
}

#[cfg(feature = "coroner-facts")]
impl StructureMetrics {
    fn encode(&self, out: &mut Vec<u8>) {
        put_u32(out, self.loc);
        put_u32(out, self.branch_count);
        put_u32(out, self.max_nesting_depth);
        put_u32(out, self.param_count);
        out.push(u8::from(self.is_forwarding_wrapper));
        put_u32(out, self.empty_catch_spans.len() as u32);
        for (first, last) in &self.empty_catch_spans {
            put_u32(out, *first);
            put_u32(out, *last);
        }
        put_u32(out, self.mutable_default_params.len() as u32);
        for param in &self.mutable_default_params {
            put_str(out, param);
        }
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let loc = reader.u32()?;
        let branch_count = reader.u32()?;
        let max_nesting_depth = reader.u32()?;
        let param_count = reader.u32()?;
        let is_forwarding_wrapper = *reader.bytes.get(reader.pos)? != 0;
        reader.pos += 1;
        let mut metrics = StructureMetrics {
            loc,
            branch_count,
            max_nesting_depth,
            param_count,
            is_forwarding_wrapper,
            ..StructureMetrics::default()
        };
        for _ in 0..reader.u32()? {
            metrics.empty_catch_spans.push((reader.u32()?, reader.u32()?));
        }
        for _ in 0..reader.u32()? {
            metrics.mutable_default_params.push(reader.string()?);
        }
        Some(metrics)
    }
}

#[cfg(feature = "coroner-facts")]
impl CommentMetrics {
    fn encode(&self, out: &mut Vec<u8>) {
        put_u32(out, self.comment_lines);
        put_u32(out, self.code_lines);
        // The bits go through the same varint the reader uses: raw LE bytes
        // desynced the stream whenever a byte had its continuation bit set.
        put_u32(out, self.identifier_overlap.to_bits());
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        Some(CommentMetrics {
            comment_lines: reader.u32()?,
            code_lines: reader.u32()?,
            identifier_overlap: f32::from_bits(reader.u32()?),
        })
    }
}

#[cfg(feature = "coroner-facts")]
impl ResourceEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        put_u32(out, self.line);
        out.push(self.event);
        put_str(out, &self.name);
        out.push(u8::from(self.scoped));
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let line = reader.u32()?;
        let event = *reader.bytes.get(reader.pos)?;
        reader.pos += 1;
        let name = reader.string()?;
        let scoped = *reader.bytes.get(reader.pos)? != 0;
        reader.pos += 1;
        Some(ResourceEvent { line, event, name, scoped })
    }
}

#[cfg(feature = "coroner-facts")]
impl CoronerSymbol {
    fn encode(&self, out: &mut Vec<u8>) {
        self.structure.encode(out);
        self.comments.encode(out);
        put_u32(out, self.resources.len() as u32);
        for event in &self.resources {
            event.encode(out);
        }
        self.scopes.encode(out);
        self.cfg.encode(out);
        self.cst.encode(out);
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let structure = StructureMetrics::decode(reader)?;
        let comments = CommentMetrics::decode(reader)?;
        let mut resources = Vec::new();
        for _ in 0..reader.u32()? {
            resources.push(ResourceEvent::decode(reader)?);
        }
        let scopes = ScopeRefs::decode(reader)?;
        Some(CoronerSymbol { structure, comments, resources, scopes, cfg: CfgFacts::decode(reader)?, cst: NormalizedCst::decode(reader)? })
    }
}

#[cfg(feature = "coroner-facts")]
impl CfgFacts {
    fn encode(&self, out: &mut Vec<u8>) {
        put_u32(out, self.terminators.len() as u32);
        for terminator in &self.terminators {
            put_str(out, terminator);
        }
        put_u32(out, self.unreachable_spans.len() as u32);
        for (first, last, start, end) in &self.unreachable_spans {
            for value in [first, last, start, end] {
                put_u32(out, *value);
            }
        }
        put_u32(out, self.literal_folds.len() as u32);
        for (line, text, start, end) in &self.literal_folds {
            put_u32(out, *line);
            put_str(out, text);
            put_u32(out, *start);
            put_u32(out, *end);
        }
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let mut cfg = CfgFacts::default();
        for _ in 0..reader.u32()? {
            cfg.terminators.push(reader.string()?);
        }
        for _ in 0..reader.u32()? {
            cfg.unreachable_spans.push((reader.u32()?, reader.u32()?, reader.u32()?, reader.u32()?));
        }
        for _ in 0..reader.u32()? {
            cfg.literal_folds.push((reader.u32()?, reader.string()?, reader.u32()?, reader.u32()?));
        }
        Some(cfg)
    }
}

#[cfg(feature = "coroner-facts")]
impl NormalizedCst {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.hash.to_le_bytes());
        put_u32(out, self.node_count);
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let mut bytes = [0u8; 8];
        for (position, byte) in bytes.iter_mut().enumerate() {
            *byte = *reader.bytes.get(reader.pos + position)?;
        }
        reader.pos += 8;
        Some(NormalizedCst { hash: u64::from_le_bytes(bytes), node_count: reader.u32()? })
    }
}

#[cfg(feature = "coroner-facts")]
impl Binding {
    fn encode(&self, out: &mut Vec<u8>) {
        put_str(out, &self.name);
        out.push(self.kind);
        put_u32(out, self.line);
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let name = reader.string()?;
        let kind = *reader.bytes.get(reader.pos)?;
        reader.pos += 1;
        Some(Binding { name, kind, line: reader.u32()? })
    }
}

#[cfg(feature = "coroner-facts")]
impl ScopeRefs {
    fn encode(&self, out: &mut Vec<u8>) {
        put_u32(out, self.bindings.len() as u32);
        for binding in &self.bindings {
            binding.encode(out);
        }
        for counts in [&self.reads, &self.writes] {
            put_u32(out, counts.len() as u32);
            for (name, count) in counts {
                put_str(out, name);
                put_u32(out, *count);
            }
        }
        put_u32(out, self.shadowed.len() as u32);
        for (name, line, shadowed) in &self.shadowed {
            put_str(out, name);
            put_u32(out, *line);
            put_u32(out, *shadowed);
        }
        put_u32(out, self.discarded_calls.len() as u32);
        for (line, start, end) in &self.discarded_calls {
            put_u32(out, *line);
            put_u32(out, *start);
            put_u32(out, *end);
        }
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let mut refs = ScopeRefs::default();
        for _ in 0..reader.u32()? {
            refs.bindings.push(Binding::decode(reader)?);
        }
        for _ in 0..reader.u32()? {
            refs.reads.push((reader.string()?, reader.u32()?));
        }
        for _ in 0..reader.u32()? {
            refs.writes.push((reader.string()?, reader.u32()?));
        }
        for _ in 0..reader.u32()? {
            refs.shadowed.push((reader.string()?, reader.u32()?, reader.u32()?));
        }
        for _ in 0..reader.u32()? {
            refs.discarded_calls.push((reader.u32()?, reader.u32()?, reader.u32()?));
        }
        Some(refs)
    }
}

#[cfg(feature = "coroner-facts")]
impl CoronerFile {
    fn encode(&self, out: &mut Vec<u8>) {
        self.comments.encode(out);
        put_u32(out, self.symbols.len() as u32);
        for entry in &self.symbols {
            match entry {
                None => out.push(0),
                Some(symbol) => {
                    out.push(1);
                    symbol.encode(out);
                }
            }
        }
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let comments = CommentMetrics::decode(reader)?;
        let mut symbols = Vec::new();
        for _ in 0..reader.u32()? {
            match *reader.bytes.get(reader.pos)? {
                0 => {
                    reader.pos += 1;
                    symbols.push(None);
                }
                _ => {
                    reader.pos += 1;
                    symbols.push(Some(CoronerSymbol::decode(reader)?));
                }
            }
        }
        Some(CoronerFile { comments, symbols })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_survives_the_round_trip() {
        let facts = Facts {
            tag: "PY".into(),
            lines: 300,
            imports: vec![Import { line: 1, module: "a.b".into(), name: "c".into(), alias: "d".into(), kind: IMPORT_STAR }],
            vars: vec![("r".into(), "Repo".into())],
            exports: vec![("f".into(), 7)],
            reexports: vec![("./a".into(), String::new()), ("./b".into(), "g".into())],
            attrs: vec![Attr { caller: 0, owner: "A".into(), name: "x".into(), mode: ATTR_READ, line: 3 }],
            symbols: vec![Symbol {
                key: "A.f".into(),
                name: "f".into(),
                owner: "A".into(),
                kind: KIND_FUNCTION,
                line: 2,
                end_line: 200,
                params: vec!["x".into()],
                bases: vec!["B".into()],
                visibility: VIS_PUBLIC,
                annotations: vec!["app.route".into()],
                events: "[\"x\",1,0]".into(),
                calls: vec![Call { path: "os.system".into(), line: 3 }],
                ..Symbol::default()
            }],
            ..Facts::default()
        };
        let back = Facts::decode(&facts.encode()).unwrap();
        assert_eq!(format!("{facts:?}"), format!("{back:?}"));
    }

    #[cfg(feature = "coroner-facts")]
    #[test]
    fn the_coroner_record_survives_the_round_trip() {
        let mut facts = Facts { tag: "PY".into(), lines: 9, ..Facts::default() };
        facts.symbols.push(Symbol { key: "f".into(), name: "f".into(), kind: KIND_FUNCTION, line: 1, end_line: 9, params: vec!["x".into()], ..Symbol::default() });
        facts.coroner = Some(Box::new(CoronerFile {
            comments: CommentMetrics { comment_lines: 3, code_lines: 6, identifier_overlap: 0.5 },
            symbols: vec![Some(CoronerSymbol {
                structure: StructureMetrics {
                    loc: 9,
                    branch_count: 4,
                    max_nesting_depth: 3,
                    param_count: 1,
                    is_forwarding_wrapper: true,
                    empty_catch_spans: vec![(4, 5)],
                    mutable_default_params: vec!["opts".into()],
                },
                comments: CommentMetrics { comment_lines: 1, code_lines: 8, identifier_overlap: 0.25 },
                resources: vec![ResourceEvent { line: 2, event: RESOURCE_OPEN, name: "open".into(), scoped: false }],
                scopes: ScopeRefs {
                    bindings: vec![Binding { name: "x".into(), kind: BINDING_PARAM, line: 1 }],
                    reads: vec![("x".into(), 2)],
                    writes: vec![("x".into(), 1)],
                    shadowed: vec![("x".into(), 5, 1)],
                    discarded_calls: vec![(6, 10, 20)],
                },
                cfg: CfgFacts {
                    terminators: vec!["return".into()],
                    unreachable_spans: vec![(7, 7, 30, 40)],
                    literal_folds: vec![(8, "false".into(), 50, 55)],
                },
                cst: NormalizedCst { hash: 0x0123_4567_89ab_cdef, node_count: 42 },
            })],
        }));
        let back = Facts::decode(&facts.encode()).expect("the record decodes");
        assert_eq!(format!("{facts:?}"), format!("{back:?}"));
    }

    #[test]
    fn the_imports_are_read_from_the_head_of_a_record() {
        let mut facts = Facts { tag: "JS".into(), lines: 9, ..Facts::default() };
        facts.imports.push(Import { line: 1, module: "./a".into(), name: "b".into(), alias: "c".into(), kind: 0 });
        facts.imports.push(Import { line: 2, module: "./d".into(), kind: IMPORT_STAR, ..Import::default() });
        facts.symbols.push(Symbol { key: "f".into(), events: "0".repeat(4096), ..Symbol::default() });
        let bytes = facts.encode();
        let read = Facts::decode_imports(&bytes[..bytes.len() / 2]).expect("the head is whole");
        assert_eq!(format!("{read:?}"), format!("{:?}", facts.imports));
        assert!(Facts::decode_imports(&bytes[..12]).is_none(), "a cut inside of the imports");
    }

    #[test]
    fn a_truncated_record_is_rejected_not_misread() {
        let facts = Facts { tag: "PY".into(), lines: 1, ..Facts::default() };
        let bytes = facts.encode();
        assert!(Facts::decode(&bytes[..bytes.len() - 1]).is_none());
    }
}
