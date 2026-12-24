//! What a Ruby program does to its own classes. `attr_reader :a`, `delegate` and
//! `define_method` write methods, `&:name` and `send(:name)` call one, and
//! `Point = Struct.new(:x)` is a class. The rest of what Ruby records is in
//! `crystal_record.rs`.

use std::collections::{BTreeMap, HashSet};

use super::crystal_tree::{definition, head, Expr, Node};

/// What the whole file declares. A name in a symbol is only a method when there
/// is one.
#[derive(Default)]
pub(super) struct Script {
    /// Methods, whatever they belong to.
    methods: HashSet<String>,
    types: HashSet<String>,
    /// `A.f` for the methods of a type.
    members: HashSet<String>,
    /// `M.f` for what is called on a constant.
    called: HashSet<String>,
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
        "attr_reader" | "attr" | "delegate" => names(0).collect(),
        "attr_writer" => names(0).map(|name| name + "=").collect(),
        "attr_accessor" => names(0).flat_map(|name| [format!("{name}="), name]).collect(),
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
            if !owner.is_empty() {
                self.members.insert(format!("{owner}.{name}"));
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
                self.called.extend(head(base).map(|base| format!("{base}.{name}")));
            }
            _ => {}
        }
        let owner = inside.as_deref().unwrap_or(owner);
        expr.node.each(&mut |inner| self.survey(inner, owner));
    }
}

/// The class of each variable that only ever holds a `Class.new`.
pub(super) fn typed(program: &Expr) -> Vec<(String, String)> {
    fn see(expr: &Expr, found: &mut BTreeMap<String, Option<String>>) {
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
    let mut found = BTreeMap::new();
    see(program, &mut found);
    found.into_iter().filter_map(|(path, class)| Some((path, class?))).collect()
}
