//! What a Ruby program does to its own classes. `attr_reader :a`, `delegate` and
//! `define_method` write methods, `&:name` and `send(:name)` call one, and
//! `Point = Struct.new(:x)` is a class. The rest of what Ruby records is in
//! `crystal_record.rs`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use super::crystal_record::Writer;
use super::crystal_tree::{definition, head, Expr, Node};
use super::r_record::Sink;
use crate::facts::{Call, Import, IMPORT_STAR, KIND_CLASS};

/// What the whole file declares. A name in a symbol is only a method when there
/// is one.
#[derive(Default)]
pub(super) struct Script {
    /// Methods, whatever they belong to.
    methods: HashSet<String>,
    /// Bare stems of declared setter methods (`size` for `size=`).
    setters: HashSet<String>,
    types: HashSet<String>,
    /// `A -> {f, ...}` for the methods of a type.
    members: HashMap<String, HashSet<String>>,
    /// `M -> {f, ...}` for what is called on a constant.
    called: HashMap<String, HashSet<String>>,
}

/// A class that code makes: `Struct.new(:x, :y)`, `Class.new(Base)`.
pub(super) struct Built {
    pub bases: Vec<String>,
    pub members: Vec<String>,
}

/// True for the words that only say who may call a method.
pub(super) fn is_silent(name: &str) -> bool {
    matches!(
        name,
        "private" | "protected" | "public" | "private_class_method" | "public_class_method" | "private_constant" | "defined?"
    )
}

/// The name in `:name` or `"name"`.
fn literal(expr: &Expr) -> Option<&str> {
    match &expr.node {
        Node::Symbol(name) | Node::Text(name) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// The methods that a call writes into the class around it.
fn written(callee: &str, args: &[Expr]) -> Vec<String> {
    let names = |skip: usize| args.iter().skip(skip).filter_map(literal).map(str::to_string);
    match callee {
        "attr_reader"
        | "attr"
        | "delegate"
        | "cattr_reader"
        | "mattr_reader"
        | "thread_cattr_reader"
        | "thread_mattr_reader" => names(0).collect(),
        "attr_writer"
        | "cattr_writer"
        | "mattr_writer"
        | "thread_cattr_writer"
        | "thread_mattr_writer" => names(0).map(|name| name + "=").collect(),
        "attr_accessor"
        | "cattr_accessor"
        | "mattr_accessor"
        | "thread_cattr_accessor"
        | "thread_mattr_accessor"
        | "class_attribute" => names(0).flat_map(|name| [format!("{name}="), name]).collect(),
        // The first names what the others are handed to.
        "def_delegators" | "def_instance_delegators" => names(1).collect(),
        "def_delegator" | "def_instance_delegator" => names(1).last().into_iter().collect(),
        "define_method" | "define_singleton_method" | "alias_method" => args.first().and_then(literal).map(str::to_string).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The base and the members of the class that `value` makes.
pub(super) fn built(value: &Expr) -> Option<Built> {
    let (callee, args) = match &value.node {
        Node::Block(call, ..) => return built(call),
        Node::Call(callee, args) => (&**callee, &args[..]),
        _ => (value, &[][..]),
    };
    let symbols = || args.iter().filter(|arg| matches!(arg.node, Node::Symbol(_))).filter_map(literal).map(str::to_string).collect();
    match callee.path()?.as_str() {
        path @ ("Struct.new" | "Data.define") => {
            Some(Built { bases: vec![path.split('.').next()?.to_string()], members: symbols() })
        }
        "Class.new" => Some(Built { bases: args.first().and_then(head).into_iter().collect(), members: Vec::new() }),
        "Module.new" => Some(Built { bases: Vec::new(), members: Vec::new() }),
        _ => None,
    }
}

impl Script {
    pub(super) fn of(program: &Expr) -> Script {
        let mut script = Script::default();
        script.survey(program, "");
        script
    }

    fn declares(&mut self, owner: &str, names: impl IntoIterator<Item = String>) {
        for name in names {
            if let Some(stem) = name.strip_suffix('=') {
                self.setters.insert(stem.to_string());
            }
            if !owner.is_empty() {
                if let Some(set) = self.members.get_mut(owner) {
                    set.insert(name.clone());
                } else {
                    let mut set = HashSet::new();
                    set.insert(name.clone());
                    self.members.insert(owner.to_string(), set);
                }
            }
            self.methods.insert(name);
        }
    }

    fn survey(&mut self, expr: &Expr, owner: &str) {
        let mut inside = None;
        match &expr.node {
            Node::Method(signature, _) => self.declares(owner, definition(signature).map(|defined| defined.name)),
            Node::Type(of, _) => {
                let (of, base) = match &of.node {
                    Node::Merge(sides) => (&sides[0], sides.get(1)),
                    _ => (&**of, None),
                };
                inside = head(of);
                self.types.extend(inside.clone());
                self.declares(inside.as_deref().unwrap_or_default(), base.and_then(built).into_iter().flat_map(|built| built.members));
            }
            Node::Assign(target, value, _) if target.is_type() => {
                if let Some(built) = built(value) {
                    inside = head(target);
                    self.types.extend(inside.clone());
                    self.declares(inside.as_deref().unwrap_or_default(), built.members);
                }
            }
            Node::Call(callee, args) => {
                if let Node::Name(name) = &callee.node {
                    self.declares(owner, written(name, args));
                }
            }
            Node::Member(base, name, _) if base.is_type() => {
                if let Some(base) = head(base) {
                    self.called.entry(base).or_default().insert(name.clone());
                }
            }
            _ => {}
        }
        let owner = inside.as_deref().unwrap_or(owner);
        expr.node.each(&mut |inner| self.survey(inner, owner));
    }
}

/// The class of each variable that only ever holds a `Class.new`.
pub(super) fn typed(program: &Expr) -> Vec<(String, String)> {
    fn see(expr: &Expr, found: &mut HashMap<String, Option<String>>) {
        if let Node::Assign(target, value, _) = &expr.node {
            let made = match &value.node {
                Node::Call(callee, _) => &**callee,
                _ => &**value,
            };
            let class = match &made.node {
                Node::Member(base, name, _) if name == "new" && base.is_type() => head(base),
                _ => None,
            };
            if let Some(path) = target.path().filter(|_| !target.is_type()) {
                found.entry(path).and_modify(|known| *known = known.take().filter(|known| Some(known) == class.as_ref())).or_insert(class);
            }
        }
        expr.node.each(&mut |inner| see(inner, found));
    }
    let mut found = HashMap::new();
    see(program, &mut found);
    let mut out: Vec<(String, String)> = found.into_iter().filter_map(|(path, class)| Some((path, class?))).collect();
    out.sort_unstable();
    out
}

impl<S: Sink> Writer<'_, S> {
    /// Reads a Ruby program.
    pub(crate) fn ruby(sink: &mut S, program: &Expr) {
        sink.facts().vars.extend(typed(program));
        Writer::of_ruby(sink, program).statement(program);
    }

    fn call_to(&mut self, path: String, line: u32, atoms: &mut Vec<String>) {
        let index = self.sink.call(path, line);
        atoms.push(format!("[\"c\",{index},0,[]]"));
    }

    /// A reference the body of a type makes is one of the type.
    fn refers(&mut self, path: String, line: u32, atoms: &mut Vec<String>) {
        let owner = self.sink.owner();
        let symbols = &mut self.sink.facts().symbols;
        let Some(symbol) = symbols.iter_mut().rev().find(|symbol| symbol.kind == KIND_CLASS && symbol.name == owner) else {
            return self.call_to(path, line, atoms);
        };
        if !symbol.events.is_empty() {
            symbol.events.push(',');
        }
        let _ = write!(symbol.events, "[\"x\",{line},[\"c\",{},0,[]]]", symbol.calls.len());
        symbol.calls.push(Call { path, line });
    }

    /// In the body of a type a bare name is called on the type: `register(a)` is
    /// `Type.register(a)`.
    pub(super) fn on_self(&self, name: &str) -> Option<String> {
        let script = self.script.as_ref().filter(|script| !script.members.is_empty() && script.methods.contains(name))?;
        let owner = self.sink.owner();
        if owner.is_empty() {
            return None;
        }
        script.members.get(&owner).is_some_and(|set| set.contains(name)).then(|| format!("{owner}.{name}"))
    }

    /// The method a symbol names, when the file has one.
    pub(super) fn refer(&mut self, name: &str, line: u32, atoms: &mut Vec<String>) {
        if self.script.as_ref().is_some_and(|script| script.methods.contains(name)) {
            self.call_to(name.to_string(), line, atoms);
        }
    }

    /// Declares methods that have no body of their own.
    pub(super) fn members(&mut self, names: &[String], line: u32) {
        let owner = self.sink.owner();
        for name in names.iter().filter(|_| !owner.is_empty()) {
            self.sink.open_in(name.clone(), owner.clone(), Vec::new(), line);
            self.sink.close(line);
        }
    }

    /// `require "a/b"`, `require_relative "b"`, `load "c"`, and `autoload :Const, "a/b"`.
    pub(super) fn imports(&mut self, callee: &Expr, args: &[Expr]) -> bool {
        let Node::Name(name) = &callee.node else { return false };
        if self.script.is_none() {
            return false;
        }
        match (name.as_str(), args) {
            ("require" | "require_relative" | "load", [Expr { node: Node::Text(module), .. }]) => {
                let alias = module.rsplit('/').next().unwrap_or(module).trim_end_matches(".rb").to_string();
                let import = Import { line: callee.line, module: module.clone(), alias, kind: IMPORT_STAR, ..Import::default() };
                self.sink.facts().imports.push(import);
                true
            }
            ("autoload", [first, Expr { node: Node::Text(module), .. }]) => {
                let Some(const_name) = literal(first) else { return false };
                let import = Import {
                    line: callee.line,
                    module: module.clone(),
                    name: const_name.to_string(),
                    alias: const_name.to_string(),
                    ..Import::default()
                };
                self.sink.facts().imports.push(import);
                true
            }
            _ => false,
        }
    }

    /// What a call does beyond being made: it writes methods, mixes a module in
    /// or calls the method its first argument names.
    pub(super) fn meant(&mut self, callee: &Expr, args: &[Expr], line: u32, atoms: &mut Vec<String>) {
        let (Node::Name(name) | Node::Member(_, name, _)) = &callee.node else { return };
        let first = args.first().and_then(literal);
        match (name.as_str(), first) {
            ("send" | "public_send" | "__send__" | "method" | "public_method" | "instance_method", Some(first)) => return self.refer(first, line, atoms),
            _ if !matches!(callee.node, Node::Name(_)) => return,
            _ => {}
        }
        self.members(&written(name, args), line);
        let owner = self.sink.owner();
        match name.as_str() {
            "alias_method" => {
                let of = args.get(1).and_then(literal).filter(|of| self.script.as_ref().is_some_and(|script| script.methods.contains(*of)));
                if let Some(of) = of {
                    self.refers(if owner.is_empty() { of.to_string() } else { format!("{owner}.{of}") }, line, atoms);
                }
            }
            "module_function" => {
                for name in args.iter().filter_map(literal) {
                    self.refers(if owner.is_empty() { name.to_string() } else { format!("{owner}.{name}") }, line, atoms);
                }
            }
            "include" | "extend" | "prepend" => {
                for module in args.iter().filter_map(head) {
                    if self.has_type(&module) {
                        self.refers(module, line, atoms);
                    }
                }
            }
            // `raise Failure, "why"` makes a `Failure`.
            "raise" => {
                if let Some(error) = args.first().filter(|error| error.is_type()).and_then(head).filter(|error| self.has_type(error)) {
                    self.call_to(error, line, atoms);
                }
            }
            _ => {}
        }
    }

    /// A type hands out the methods the file calls on it: `M.f`.
    pub(super) fn exposes(&mut self, owner: &str, name: &str, line: u32) {
        if self.sink.owner() != owner {
            return;
        }
        let Some(script) = self.script.as_ref().filter(|script| !script.called.is_empty()) else {
            return;
        };
        if script.called.get(owner).is_some_and(|set| set.contains(name)) {
            self.refers(format!("{owner}.{name}"), line, &mut Vec::new());
        }
    }

    fn has_type(&self, name: &str) -> bool {
        self.script.as_ref().is_some_and(|script| script.types.contains(name))
    }

    /// `define_method(:name) { |a| ... }` is a method.
    pub(super) fn writes_method(&mut self, block: &Expr) -> bool {
        let Node::Block(call, params, body) = &block.node else { return false };
        let Node::Call(callee, args) = &call.node else { return false };
        let named = matches!(&callee.node, Node::Name(name) if matches!(name.as_str(), "define_method" | "define_singleton_method"));
        let owner = self.sink.owner();
        let Some(name) = args.first().and_then(literal).filter(|_| self.script.is_some() && named && !owner.is_empty()) else {
            return false;
        };
        let known = self.known.clone();
        self.define((name.to_string(), owner), params, body, (block.line, block.end), known);
        true
    }

    /// `Point = Struct.new(:x, :y) do ... end`
    pub(super) fn builds(&mut self, expr: &Expr, target: &Expr, value: &Expr) -> bool {
        let Some(built) = built(value).filter(|_| target.is_type()) else { return false };
        let Some(name) = head(target) else { return false };
        self.sink.contain_in(name, String::new(), built.bases, expr.line);
        self.members(&built.members, expr.line);
        if let Node::Block(_, _, body) = &value.node {
            let known = self.known.replace(HashSet::new());
            self.statement(body);
            self.known = known;
        }
        self.sink.close(expr.end);
        true
    }

    /// `a.size = 1` calls `size=`, when the file has one.
    pub(super) fn sets(&mut self, target: &Expr) {
        match &target.node {
            Node::Sequence(items) => items.iter().for_each(|item| self.sets(item)),
            Node::Member(base, name, line) => {
                if self.script.as_ref().is_some_and(|script| script.setters.contains(name.as_str())) {
                    let receiver = self.merge(base);
                    let path = target.path().map_or_else(|| format!(".{name}="), |path| format!("{path}="));
                    let index = self.sink.call(path, *line);
                    self.effect(&format!("[\"c\",{index},{receiver},[]]"), *line);
                }
            }
            _ => {}
        }
    }
}
