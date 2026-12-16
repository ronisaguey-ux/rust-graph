//! What one file says about itself. A record depends only on that file's bytes,
//! which is what makes the SHA-256 cache sound: a change elsewhere re-resolves a
//! file's calls but never re-parses it.

pub const KIND_MODULE: u8 = 0;
pub const KIND_FUNCTION: u8 = 1;
pub const KIND_CLASS: u8 = 2;

pub const IMPORT_MODULE: u8 = 0;
pub const IMPORT_STAR: u8 = 1;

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
    /// JSON array elements, see README "flows". Calls are indexes into `calls`.
    pub events: String,
    pub calls: Vec<Call>,
}

#[derive(Default, Debug, Clone)]
pub struct Facts {
    pub tag: String,
    pub lines: u32,
    pub imports: Vec<Import>,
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
            put_str(&mut out, &symbol.events);
            put_u32(&mut out, symbol.calls.len() as u32);
            for call in &symbol.calls {
                put_str(&mut out, &call.path);
                put_u32(&mut out, call.line);
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Facts> {
        let mut reader = Reader::new(bytes);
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
        for _ in 0..reader.u32()? {
            facts.vars.push((reader.string()?, reader.string()?));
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
            let events = reader.string()?;
            let mut calls = Vec::new();
            for _ in 0..reader.u32()? {
                calls.push(Call { path: reader.string()?, line: reader.u32()? });
            }
            facts.symbols.push(Symbol { key, name, owner, kind, line, end_line, params, bases, events, calls });
        }
        Some(facts)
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
            symbols: vec![Symbol {
                key: "A.f".into(),
                name: "f".into(),
                owner: "A".into(),
                kind: KIND_FUNCTION,
                line: 2,
                end_line: 200,
                params: vec!["x".into()],
                bases: vec!["B".into()],
                events: "[\"x\",1,0]".into(),
                calls: vec![Call { path: "os.system".into(), line: 3 }],
            }],
        };
        let back = Facts::decode(&facts.encode()).unwrap();
        assert_eq!(format!("{facts:?}"), format!("{back:?}"));
    }

    #[test]
    fn a_truncated_record_is_rejected_not_misread() {
        let facts = Facts { tag: "PY".into(), lines: 1, ..Facts::default() };
        let bytes = facts.encode();
        assert!(Facts::decode(&bytes[..bytes.len() - 1]).is_none());
    }
}
