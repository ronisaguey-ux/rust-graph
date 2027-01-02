//! What a name means in PHP. A class or a function goes by its namespace and its
//! own name, wherever its file is.

use super::{parent, Bound, ImportSource, Outcome, Resolver, Tag};
use crate::facts::{Facts, Import, Symbol, IMPORT_STAR, KIND_CLASS, KIND_FUNCTION};
use crate::index::{family, hash, Row};
use std::rc::Rc;

/// The namespace that `import` says its file is in: an included file has no
/// alias.
fn namespace(import: &Import) -> Option<&str> {
    (import.kind == IMPORT_STAR && !import.alias.is_empty()).then_some(import.module.as_str())
}

/// The whole name of what `import` names.
fn whole(import: &Import) -> String {
    format!("{}.{}", import.module, import.name).trim_start_matches('.').to_string()
}

fn bound(row: Row, tag: Tag, strategy: &'static str) -> Outcome {
    Outcome::Bound(Bound { row, tag, strategy, constructor: false })
}

impl<S: ImportSource> Resolver<'_, S> {
    /// What the tree declares as `path`, a name with its namespace.
    fn php_rows(&mut self, path: &str) -> Rc<[Row]> {
        if let Some(known) = self.links.php.borrow().get(path) {
            return known.clone();
        }
        let (space, name) = path.rsplit_once('.').unwrap_or(("", path));
        let mut rows = self.index.named(hash(name));
        rows.retain(|row| self.index.families[row.file as usize] == family("PHP") && matches!(row.kind, KIND_CLASS | KIND_FUNCTION));
        // `namespace A { ... } namespace B { ... }`: the last one above it.
        rows.retain(|row| {
            let imports = self.source.imports_of(row.file);
            let above = imports.iter().filter(|import| import.line <= row.line).filter_map(namespace).last();
            above.unwrap_or_default() == space
        });
        let rows: Rc<[Row]> = rows.into();
        self.links.php.borrow_mut().insert(path.to_string(), rows.clone());
        rows
    }

    /// The one that `file` means of what the tree declares as `path`: its own,
    /// the one next to it, or the only one.
    fn php_row(&mut self, file: u32, path: &str, kind: Option<u8>) -> Option<Row> {
        let rows = self.php_rows(path);
        let rows = || rows.iter().filter(|row| kind.is_none_or(|kind| row.kind == kind));
        if let Some(own) = rows().find(|row| row.file == file) {
            return Some(*own);
        }
        let dir = |file: u32| parent(&self.index.paths[file as usize]);
        let only = |near: bool| {
            let mut rows = rows().filter(|row| !near || dir(row.file) == dir(file));
            let first = *rows.next()?;
            rows.all(|row| row.file == first.file).then_some(first)
        };
        only(true).or_else(|| only(false))
    }

    /// The names that `name` may stand for in `file`, the likeliest first, and
    /// whether an import says so.
    fn php_names(&mut self, file: u32, name: &str) -> (Vec<String>, bool) {
        let imports = self.source.imports_of(file);
        let (first, rest) = name.split_once('.').unwrap_or((name, ""));
        let mut imported = imports.iter().filter(|import| import.kind != IMPORT_STAR && import.alias == first).map(whole).peekable();
        if imported.peek().is_some() {
            let names = imported.map(|of| if rest.is_empty() { of } else { format!("{of}.{rest}") });
            return (names.collect(), true);
        }
        let spaces = imports.iter().filter_map(namespace).filter(|space| !space.is_empty()).map(|space| format!("{space}.{name}"));
        (spaces.chain([name.to_string()]).collect(), false)
    }

    /// The class that `file` calls `name`: its file and its own name.
    pub(super) fn php_class(&mut self, file: u32, name: &str) -> Option<(u32, String)> {
        let own = |name: &str| name.rsplit('.').next().unwrap_or(name).to_string();
        let row = self.php_names(file, name).0.iter().find_map(|path| Some((self.php_row(file, path, Some(KIND_CLASS))?.file, own(path))));
        row.or_else(|| self.index.class_in(file, hash(name)).then(|| (file, name.to_string())))
    }

    /// The method `name` of the class that `file` calls `class`.
    pub(super) fn php_method(&mut self, file: u32, class: &str, name: &str, depth: usize) -> Option<Row> {
        let (owner, class) = self.php_class(file, class)?;
        self.method(owner, &class, name, depth)
    }

    /// The file of what `import` names.
    pub(super) fn php_import(&mut self, import: &Import, file: u32) -> Option<u32> {
        match import.kind {
            IMPORT_STAR if namespace(import).is_some() => None,
            IMPORT_STAR => self.module_file(&import.module, file),
            _ => self.php_row(file, &whole(import), None).map(|row| row.file),
        }
    }

    /// `$name(...)`: the function that was stored in `name` in the code around
    /// the call.
    pub(super) fn php_held(&self, name: &str, symbol: &Symbol, file: u32, facts: &Facts) -> Outcome {
        let around = |other: &&Symbol| symbol.key.is_empty() || symbol.line <= other.line && other.end_line <= symbol.end_line;
        let mut held = facts.symbols.iter().filter(|other| other.kind == KIND_FUNCTION && other.name == name).filter(around);
        let (Some(only), None) = (held.next(), held.next()) else { return Outcome::Unknown };
        let row = if only.owner.is_empty() {
            self.index.top_level(file, hash(name))
        } else {
            self.index.member(file, hash(&only.owner), hash(name))
        };
        row.map_or(Outcome::Unknown, |row| bound(row, Tag::Extracted, "function-scope"))
    }

    /// The class that the code of `symbol` is in. A closure in a PHP method has
    /// no owner.
    pub(super) fn class_around<'a>(symbol: &'a Symbol, facts: &'a Facts) -> &'a str {
        if !symbol.owner.is_empty() || symbol.key.is_empty() || !matches!(facts.tag.as_str(), "PHP" | "SWIFT") {
            return &symbol.owner;
        }
        let around = |class: &&Symbol| class.kind == KIND_CLASS && class.line <= symbol.line && symbol.end_line <= class.end_line;
        facts.symbols.iter().filter(around).max_by_key(|class| class.line).map_or("", |class| &class.name)
    }

    pub(super) fn php(&mut self, path: &str, file: u32, class: &str, facts: &Facts) -> Outcome {
        let Some((owner, name)) = path.rsplit_once('.') else { return self.php_named(path, file) };
        if let Some(class) = owner.strip_suffix("()") {
            let found = self.php_method(file, class, name, 0);
            return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Inferred, "typed-variable"));
        }
        match owner {
            "self" | "super" if class.is_empty() => return Outcome::Unknown,
            "self" => {
                let found = self.method(file, class, name, 0);
                return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Extracted, "same-class"));
            }
            "super" => {
                let found = self.overridden(file, class, name);
                return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Extracted, "super"));
            }
            _ => {}
        }
        if let Some(of) = self.type_of(file, facts, owner) {
            let found = self.php_method(file, &of, name, 0);
            return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Inferred, "typed-variable"));
        }
        if let Some(prop) = owner.strip_prefix("self.") {
            if !class.is_empty() && !prop.contains('.') {
                if let Some((prop_file, prop_class)) = self.php_field_type(file, facts, file, class, prop, 0) {
                    let found = self.method(prop_file, &prop_class, name, 0);
                    return found.map_or(Outcome::Unknown, |row| bound(row, Tag::Inferred, "typed-variable"));
                }
            }
        }
        // `$user->save()` is no method of a class `user`.
        let (names, imported) = self.php_names(file, owner);
        if !imported && !owner.starts_with(char::is_uppercase) && !self.index.class_in(file, hash(owner)) {
            return self.php_named(path, file);
        }
        if let Some(found) = self.php_method(file, owner, name, 0) {
            let strategy = if found.file == file { "same-file" } else if imported { "import" } else { "package" };
            return bound(found, Tag::Extracted, strategy);
        }
        match self.php_named(path, file) {
            Outcome::Unknown | Outcome::External(_) if imported => Outcome::External(format!("{}.{name}", names[0])),
            other => other,
        }
    }

    /// `name(...)` and `new name(...)`, where the name may have a namespace.
    fn php_named(&mut self, name: &str, file: u32) -> Outcome {
        let (names, imported) = self.php_names(file, name);
        for path in &names {
            let Some(row) = self.php_row(file, path, None) else { continue };
            let strategy = if row.file == file { "same-file" } else if imported { "import" } else { "package" };
            if row.kind != KIND_CLASS {
                return bound(row, Tag::Extracted, strategy);
            }
            let class = path.rsplit('.').next().unwrap_or(path);
            let (row, constructor) = self.construct(row, row.file, class);
            return Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy, constructor });
        }
        if imported {
            return Outcome::External(names[0].clone());
        }
        // Several files declare it: the ones that this one includes come first.
        let holds = !name.contains('.') && self.holders(name).is_some();
        let imports = self.source.imports_of(file);
        for import in imports.iter().filter(|import| holds && import.kind == IMPORT_STAR && import.alias.is_empty()) {
            let Some(target) = self.module_file(&import.module, file) else { continue };
            if let Some((row, constructor)) = self.in_file(target, &[name], 0, Some(file)) {
                return Outcome::Bound(Bound { row, tag: Tag::Extracted, strategy: "star-import", constructor });
            }
        }
        if names.iter().any(|path| !self.php_rows(path).is_empty()) { Outcome::Ambiguous } else { Outcome::Unknown }
    }

    /// Loads and caches the compact sorted `(hash(key), type)` table of
    /// `returns ...` and `Owner.prop` entries for a PHP file once.
    fn ensure_php_vars(&mut self, file: u32) {
        if self.links.php_vars.borrow().contains_key(&file) {
            return;
        }
        let vars = self.source.vars_of(file);
        let mut pairs: Vec<(u64, Box<str>)> = Vec::new();
        for (k, v) in vars.iter() {
            if k.starts_with("returns ") || (k.contains('.') && !k.starts_with("self.")) {
                pairs.push((hash(k), v.as_str().into()));
            }
        }
        pairs.sort_unstable_by_key(|&(h, _)| h);
        self.links.php_vars.borrow_mut().insert(file, Rc::from(pairs));
    }

    /// Looks up a cross-file PHP `returns ...` or `Owner.prop` type by hash.
    fn php_var_hash(&mut self, file: u32, key_hash: u64) -> Option<String> {
        self.ensure_php_vars(file);
        let map = self.links.php_vars.borrow();
        let entry = map.get(&file)?;
        let pos = entry.binary_search_by_key(&key_hash, |&(h, _)| h).ok()?;
        Some(entry[pos].1.to_string())
    }

    /// The receiver class of a PHP call path (`self.foo`, `var.foo`, `Class.foo`)
    /// so fluent/static methods returning `"self"` preserve the receiver subclass.
    pub(super) fn php_call_receiver(&mut self, path: &str, file: u32, class: &str, facts: &Facts) -> Option<(u32, String)> {
        let (owner, _) = path.rsplit_once('.')?;
        if let Some(made_class) = owner.strip_suffix("()") {
            return self.php_class(file, made_class);
        }
        if owner == "self" {
            return (!class.is_empty()).then(|| (file, class.to_string()));
        }
        if let Some(of) = self.type_of(file, facts, owner) {
            return self.php_class(file, &of);
        }
        if let Some(prop) = owner.strip_prefix("self.") {
            if !class.is_empty() && !prop.contains('.') {
                return self.php_field_type(file, facts, file, class, prop, 0);
            }
        }
        if owner.starts_with(char::is_uppercase) || self.index.class_in(file, hash(owner)) {
            return self.php_class(file, owner);
        }
        None
    }

    /// The class returned by a PHP function or method `row`, from its declared
    /// return type or unanimous body return (`returns Owner.fn` / `returns fn`).
    pub(super) fn php_returned_from_row(
        &mut self,
        facts: &Facts,
        row: &Row,
        file: u32,
        receiver: Option<(u32, &str)>,
    ) -> Option<(u32, String)> {
        let (owner, name) = self.row_parts(row)?;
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
            self.php_var_hash(row.file, h)
        }?;
        if ret_type == "self" {
            if let Some((rf, rc)) = receiver {
                return Some((rf, rc.to_string()));
            }
            return (!owner.is_empty()).then(|| (row.file, owner));
        }
        self.php_class(row.file, &ret_type)
    }

    /// Declared or assigned type of a PHP property `prop` on `class` or its
    /// parent classes/traits, walking bases up to depth 4.
    fn php_field_type(
        &mut self,
        file: u32,
        facts: &Facts,
        owner_file: u32,
        class: &str,
        prop: &str,
        depth: usize,
    ) -> Option<(u32, String)> {
        if class.is_empty() || prop.is_empty() || depth > 4 {
            return None;
        }
        let cache_key = (owner_file, hash(class), hash(prop));
        if let Some(cached) = self.php_member_types.get(&cache_key) {
            return cached.as_ref().map(|(f, c)| (*f, c.to_string()));
        }
        let ty = if owner_file == file {
            self.type_of(file, facts, &format!("{class}.{prop}"))
        } else {
            self.php_var_hash(owner_file, Self::hash_parts(&[class, ".", prop]))
        };
        let found = if let Some(ty) = ty {
            self.php_class(owner_file, &ty)
        } else {
            let mut hit = None;
            let bases = self.source.bases_of(owner_file, class);
            for base in bases {
                if let Some((base_file, base_class)) = self.php_class(owner_file, &base) {
                    if let Some(res) = self.php_field_type(file, facts, base_file, &base_class, prop, depth + 1) {
                        hit = Some(res);
                        break;
                    }
                }
            }
            hit
        };
        if self.php_member_types.len() >= 16_384 {
            self.php_member_types.clear();
        }
        self.php_member_types.insert(cache_key, found.as_ref().map(|(f, c)| (*f, c.as_str().into())));
        found
    }
}
